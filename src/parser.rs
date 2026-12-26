// Reads tokens into a Program. Statements end at a line break, so Astac needs
// no semicolons; inside ( ) and [ ] line breaks are ignored.

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::lexer::{lex, TextPart, Tok, Token};

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    depth: usize,
    file: usize,
}

type R<T> = Result<T, Diag>;

pub fn parse(src: &str, file: usize) -> R<Program> {
    let toks = lex(src, file, 0)?;
    let mut p = Parser { toks, pos: 0, depth: 0, file };
    p.program()
}

fn tok_name(t: &Tok) -> String {
    match t {
        Tok::Ident(n) => format!("the name '{}'", n),
        Tok::Int(_) | Tok::Float(_) => "a number".into(),
        Tok::Money(_) => "a money amount".into(),
        Tok::Text(_) => "some text".into(),
        Tok::Eof => "the end of the file".into(),
        Tok::LBrace => "'{'".into(),
        Tok::RBrace => "'}'".into(),
        Tok::LParen => "'('".into(),
        Tok::RParen => "')'".into(),
        Tok::LBracket => "'['".into(),
        Tok::RBracket => "']'".into(),
        Tok::Comma => "','".into(),
        Tok::Colon => "':'".into(),
        Tok::Eq => "'='".into(),
        Tok::Arrow => "'->'".into(),
        Tok::Bang => "'!'".into(),
        other => format!("'{}'", format!("{:?}", other).to_lowercase()),
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }
    fn cur(&self) -> &Token {
        &self.toks[self.pos]
    }
    fn span(&self) -> Span {
        self.toks[self.pos].span
    }
    fn prev_span(&self) -> Span {
        self.toks[self.pos.saturating_sub(1)].span
    }
    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn at(&self, t: &Tok) -> bool {
        self.peek() == t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: &Tok, what: &str) -> R<Span> {
        if self.at(t) {
            Ok(self.bump().span)
        } else {
            Err(Diag::new(format!("Expected {} here, but found {}.", what, tok_name(self.peek())), self.span()))
        }
    }
    fn ident(&mut self, what: &str) -> R<(String, Span)> {
        match self.peek().clone() {
            Tok::Ident(n) => {
                let s = self.bump().span;
                Ok((n, s))
            }
            t => Err(Diag::new(format!("Expected {} here, but found {}.", what, tok_name(&t)), self.span())),
        }
    }
    /// A line break before the current token ends the expression, unless
    /// we're inside brackets.
    fn line_ends(&self) -> bool {
        self.depth == 0 && self.cur().nl_before
    }

    fn program(&mut self) -> R<Program> {
        let mut p = Program::default();
        loop {
            match self.peek() {
                Tok::Eof => break,
                Tok::Fn => p.fns.push(self.fn_decl()?),
                Tok::Type => p.types.push(self.type_decl()?),
                Tok::Agent => p.agents.push(self.agent_decl()?),
                Tok::Capability => p.caps.push(self.cap_decl()?),
                t => {
                    return Err(Diag::new(
                        format!("Expected fn, type, agent or capability here, but found {}.", tok_name(t)),
                        self.span(),
                    )
                    .help("At the top of a file Astac only allows declarations. Put statements inside fn main() { … }."))
                }
            }
        }
        Ok(p)
    }

    fn type_expr(&mut self) -> R<TypeExpr> {
        let (name, s) = self.ident("a type, like Int, Text or Money")?;
        if name == "List" {
            self.expect(&Tok::LBracket, "'[' after List, like List[Text]")?;
            let inner = self.type_expr()?;
            let e = self.expect(&Tok::RBracket, "']'")?;
            return Ok(TypeExpr::List(Box::new(inner), s.to(e)));
        }
        Ok(TypeExpr::Named(name, s))
    }

    fn params(&mut self) -> R<Vec<Param>> {
        self.expect(&Tok::LParen, "'('")?;
        self.depth += 1;
        let mut ps = Vec::new();
        while !self.at(&Tok::RParen) {
            let (name, s) = self.ident("a parameter name")?;
            self.expect(&Tok::Colon, &format!("':' and a type after '{}', like {}: Text", name, name))?;
            let ty = self.type_expr()?;
            ps.push(Param { name, span: s.to(ty.span()), ty });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.depth -= 1;
        self.expect(&Tok::RParen, "')'")?;
        Ok(ps)
    }

    fn uses_list(&mut self) -> R<Vec<(String, Span)>> {
        let mut v = vec![self.ident("a capability name, like files or mail")?];
        while self.eat(&Tok::Comma) {
            v.push(self.ident("a capability name")?);
        }
        Ok(v)
    }

    fn fn_decl(&mut self) -> R<FnDecl> {
        let start = self.expect(&Tok::Fn, "fn")?;
        let (name, _) = self.ident("a function name")?;
        let irreversible = self.eat(&Tok::Bang);
        let params = self.params()?;
        let ret = if self.eat(&Tok::Arrow) { Some(self.type_expr()?) } else { None };
        let uses = if self.eat(&Tok::Uses) { Some(self.uses_list()?) } else { None };
        let body = self.block()?;
        Ok(FnDecl { name, irreversible, params, ret, uses, span: start.to(body.span), body })
    }

    fn type_decl(&mut self) -> R<TypeDecl> {
        let start = self.expect(&Tok::Type, "type")?;
        let (name, _) = self.ident("a type name")?;
        if !name.starts_with(|c: char| c.is_uppercase()) {
            return Err(Diag::new("Type names start with a capital letter.", self.prev_span())
                .help(format!("Try {}.", capitalize(&name))));
        }
        self.expect(&Tok::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while !self.at(&Tok::RBrace) {
            let (f, s) = self.ident("a field name")?;
            self.expect(&Tok::Colon, "':'")?;
            let ty = self.type_expr()?;
            fields.push(Param { name: f, span: s.to(ty.span()), ty });
            self.eat(&Tok::Comma);
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        Ok(TypeDecl { name, fields, span: start.to(end) })
    }

    fn cap_decl(&mut self) -> R<CapDecl> {
        let start = self.expect(&Tok::Capability, "capability")?;
        let (name, _) = self.ident("a capability name")?;
        self.expect(&Tok::LBrace, "'{'")?;
        let mut ops = Vec::new();
        while !self.at(&Tok::RBrace) {
            let s = self.expect(&Tok::Fn, "fn")?;
            let (op, _) = self.ident("an action name")?;
            let irreversible = self.eat(&Tok::Bang);
            let params = self.params()?;
            let ret = if self.eat(&Tok::Arrow) { Some(self.type_expr()?) } else { None };
            ops.push(OpSig { name: op, irreversible, params, ret, span: s.to(self.prev_span()) });
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        Ok(CapDecl { name, ops, span: start.to(end) })
    }

    fn agent_decl(&mut self) -> R<AgentDecl> {
        let start = self.expect(&Tok::Agent, "agent")?;
        let (name, _) = self.ident("an agent name")?;
        self.expect(&Tok::LBrace, "'{'")?;
        let mut a = AgentDecl { name, uses: vec![], spend_limit: None, sites: vec![], runs: None, fns: vec![], span: start };
        while !self.at(&Tok::RBrace) {
            match self.peek() {
                Tok::Uses => {
                    self.bump();
                    a.uses.extend(self.uses_list()?);
                }
                Tok::Limit => {
                    let s = self.bump().span;
                    self.expect(&Tok::Spend, "spend, like: limit spend $500 per run")?;
                    let amt = match self.peek().clone() {
                        Tok::Money(c) => {
                            self.bump();
                            c
                        }
                        _ => return Err(Diag::new("Expected a money amount, like $500.", self.span())),
                    };
                    self.expect(&Tok::Per, "per")?;
                    if !matches!(self.peek(), Tok::Ident(w) if w == "run") {
                        return Err(Diag::new("Expected run, like: limit spend $500 per run.", self.span()));
                    }
                    self.bump();
                    a.spend_limit = Some((amt, s.to(self.prev_span())));
                }
                Tok::Fn => a.fns.push(self.fn_decl()?),
                Tok::Ident(w) if w == "sites" => {
                    self.bump();
                    loop {
                        a.sites.push(self.plain_text("a website in quotes, like \"ecb.europa.eu\"")?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                }
                Tok::Ident(w) if w == "runs" => {
                    self.bump();
                    a.runs = Some(self.plain_text("when it runs, in quotes, like \"every weekday at 8:00\"")?);
                }
                t => {
                    return Err(Diag::new(
                        format!("Inside an agent, expected uses, sites, runs, limit or fn, but found {}.", tok_name(t)),
                        self.span(),
                    ))
                }
            }
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        a.span = start.to(end);
        Ok(a)
    }

    /// Words in quotes with nothing filled in: a website, or when an agent runs.
    fn plain_text(&mut self, what: &str) -> R<(String, Span)> {
        let at = self.span();
        if let Expr::Text(segs, s) = self.primary(true)? {
            match segs.as_slice() {
                [] => return Ok((String::new(), s)),
                [TextSeg::Lit(t)] => return Ok((t.trim().to_string(), s)),
                _ => {}
            }
        }
        Err(Diag::new(format!("Expected {}.", what), at))
    }

    fn block(&mut self) -> R<Block> {
        let start = self.expect(&Tok::LBrace, "'{'")?;
        let saved = self.depth;
        self.depth = 0;
        let mut stmts = Vec::new();
        while !self.at(&Tok::RBrace) {
            if self.at(&Tok::Eof) {
                self.depth = saved;
                return Err(Diag::new("This block is missing its closing '}'.", start));
            }
            let st = self.stmt()?;
            stmts.push(st);
            if !self.at(&Tok::RBrace) && !self.cur().nl_before {
                self.depth = saved;
                return Err(Diag::new(
                    format!("Put each statement on its own line. Found {} right after the last one.", tok_name(self.peek())),
                    self.span(),
                ));
            }
        }
        let end = self.bump().span;
        self.depth = saved;
        Ok(Block { stmts, span: start.to(end) })
    }

    fn stmt(&mut self) -> R<Stmt> {
        match self.peek() {
            Tok::Let | Tok::Var => {
                let mutable = self.at(&Tok::Var);
                let s = self.bump().span;
                let (name, _) = self.ident("a name")?;
                let ty = if self.eat(&Tok::Colon) { Some(self.type_expr()?) } else { None };
                self.expect(&Tok::Eq, &format!("'=' and a value for '{}'", name))?;
                let value = self.expr()?;
                Ok(Stmt::Let { name, mutable, ty, span: s.to(value.span()), value })
            }
            Tok::Return => {
                let s = self.bump().span;
                if self.at(&Tok::RBrace) || self.cur().nl_before {
                    Ok(Stmt::Return(None, s))
                } else {
                    let e = self.expr()?;
                    Ok(Stmt::Return(Some(e.clone()), s.to(e.span())))
                }
            }
            Tok::While => {
                let s = self.bump().span;
                let cond = self.expr_no_record()?;
                let body = self.block()?;
                Ok(Stmt::While { cond, span: s.to(body.span), body })
            }
            Tok::For => {
                let s = self.bump().span;
                let (var, _) = self.ident("a name for each item")?;
                self.expect(&Tok::In, "in")?;
                let iter = self.expr_no_record()?;
                let body = self.block()?;
                Ok(Stmt::For { var, iter, span: s.to(body.span), body })
            }
            _ => {
                let e = self.expr()?;
                let op = match self.peek() {
                    Tok::Eq => Some(AssignOp::Set),
                    Tok::PlusEq => Some(AssignOp::Add),
                    Tok::MinusEq => Some(AssignOp::Sub),
                    _ => None,
                };
                if let Some(op) = op {
                    if self.cur().nl_before {
                        return Ok(Stmt::Expr(e));
                    }
                    self.bump();
                    let value = self.expr()?;
                    return Ok(Stmt::Assign { span: e.span().to(value.span()), target: e, op, value });
                }
                Ok(Stmt::Expr(e))
            }
        }
    }

    fn expr(&mut self) -> R<Expr> {
        let e = self.or(false)?;
        if matches!(e, Expr::Call { .. }) && self.at(&Tok::Else) && !self.line_ends() {
            self.bump();
            let o = self.or(false)?;
            let span = e.span().to(o.span());
            return Ok(Expr::Or { try_: Box::new(e), other: Box::new(o), span });
        }
        Ok(e)
    }
    fn expr_no_record(&mut self) -> R<Expr> {
        self.or(true)
    }

    fn or(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.and(nr)?;
        while self.at(&Tok::Or) && !self.line_ends() {
            self.bump();
            let r = self.and(nr)?;
            l = Expr::Bin(BinOp::Or, Box::new(l.clone()), Box::new(r.clone()), l.span().to(r.span()));
        }
        Ok(l)
    }
    fn and(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.not(nr)?;
        while self.at(&Tok::And) && !self.line_ends() {
            self.bump();
            let r = self.not(nr)?;
            l = Expr::Bin(BinOp::And, Box::new(l.clone()), Box::new(r.clone()), l.span().to(r.span()));
        }
        Ok(l)
    }
    fn not(&mut self, nr: bool) -> R<Expr> {
        if self.at(&Tok::Not) {
            let s = self.bump().span;
            let e = self.not(nr)?;
            return Ok(Expr::Un(UnOp::Not, Box::new(e.clone()), s.to(e.span())));
        }
        self.cmp(nr)
    }
    fn cmp(&mut self, nr: bool) -> R<Expr> {
        let l = self.range(nr)?;
        let op = match self.peek() {
            Tok::EqEq => BinOp::Eq,
            Tok::NotEq => BinOp::Ne,
            Tok::Lt => BinOp::Lt,
            Tok::Le => BinOp::Le,
            Tok::Gt => BinOp::Gt,
            Tok::Ge => BinOp::Ge,
            _ => return Ok(l),
        };
        if self.line_ends() {
            return Ok(l);
        }
        self.bump();
        let r = self.range(nr)?;
        if matches!(self.peek(), Tok::EqEq | Tok::NotEq | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge) && !self.line_ends() {
            return Err(Diag::new("Astac doesn't chain comparisons. Split it with 'and'.", self.span())
                .help("For example: a < b and b < c"));
        }
        Ok(Expr::Bin(op, Box::new(l.clone()), Box::new(r.clone()), l.span().to(r.span())))
    }
    fn range(&mut self, nr: bool) -> R<Expr> {
        let l = self.add(nr)?;
        if self.at(&Tok::DotDot) && !self.line_ends() {
            self.bump();
            let r = self.add(nr)?;
            return Ok(Expr::Range(Box::new(l.clone()), Box::new(r.clone()), l.span().to(r.span())));
        }
        Ok(l)
    }
    fn add(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.mul(nr)?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            if self.line_ends() {
                break;
            }
            self.bump();
            let r = self.mul(nr)?;
            l = Expr::Bin(op, Box::new(l.clone()), Box::new(r.clone()), l.span().to(r.span()));
        }
        Ok(l)
    }
    fn mul(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.unary(nr)?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Rem,
                _ => break,
            };
            if self.line_ends() {
                break;
            }
            self.bump();
            let r = self.unary(nr)?;
            l = Expr::Bin(op, Box::new(l.clone()), Box::new(r.clone()), l.span().to(r.span()));
        }
        Ok(l)
    }
    fn unary(&mut self, nr: bool) -> R<Expr> {
        if self.at(&Tok::Minus) {
            let s = self.bump().span;
            let e = self.unary(nr)?;
            return Ok(Expr::Un(UnOp::Neg, Box::new(e.clone()), s.to(e.span())));
        }
        self.postfix(nr)
    }

    fn args(&mut self) -> R<(Vec<Expr>, Span)> {
        self.expect(&Tok::LParen, "'('")?;
        self.depth += 1;
        let mut args = Vec::new();
        while !self.at(&Tok::RParen) {
            args.push(self.expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.depth -= 1;
        let e = self.expect(&Tok::RParen, "')' or ','")?;
        Ok((args, e))
    }

    fn postfix(&mut self, nr: bool) -> R<Expr> {
        let mut e = self.primary(nr)?;
        loop {
            match self.peek() {
                Tok::Bang if !self.cur().nl_before && matches!(self.peek_at(1), Tok::LParen) => {
                    self.bump();
                    let (args, end) = self.args()?;
                    e = Expr::Call { span: e.span().to(end), callee: Box::new(e), bang: true, args };
                }
                Tok::LParen if !self.line_ends() => {
                    let (args, end) = self.args()?;
                    e = Expr::Call { span: e.span().to(end), callee: Box::new(e), bang: false, args };
                }
                Tok::LBracket if !self.line_ends() => {
                    self.bump();
                    self.depth += 1;
                    let i = self.expr()?;
                    self.depth -= 1;
                    let end = self.expect(&Tok::RBracket, "']'")?;
                    e = Expr::Index(Box::new(e.clone()), Box::new(i), e.span().to(end));
                }
                Tok::Dot => {
                    self.bump();
                    let (f, fs) = self.ident("a field or action name after '.'")?;
                    e = Expr::Field(Box::new(e.clone()), f, e.span().to(fs));
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn primary(&mut self, nr: bool) -> R<Expr> {
        let t = self.cur().clone();
        match t.tok {
            Tok::Int(n) => {
                self.bump();
                Ok(Expr::Int(n, t.span))
            }
            Tok::Float(f) => {
                self.bump();
                Ok(Expr::Float(f, t.span))
            }
            Tok::Money(c) => {
                self.bump();
                Ok(Expr::Money(c, t.span))
            }
            Tok::True | Tok::False => {
                self.bump();
                Ok(Expr::Bool(t.tok == Tok::True, t.span))
            }
            Tok::Text(parts) => {
                self.bump();
                let mut segs = Vec::new();
                for p in parts {
                    match p {
                        TextPart::Lit(s) => segs.push(TextSeg::Lit(s)),
                        TextPart::Expr(src, off) => {
                            let toks = lex(&src, self.file, off)?;
                            let mut sub = Parser { toks, pos: 0, depth: 1, file: self.file };
                            if sub.at(&Tok::Eof) {
                                return Err(Diag::new("Empty {} in text. Put a name inside, like {name}.", t.span)
                                    .help("To write a literal brace, use \\{ and \\}."));
                            }
                            let e = sub.expr()?;
                            if !sub.at(&Tok::Eof) {
                                return Err(Diag::new("Only one expression fits inside {…} in text.", sub.span()));
                            }
                            segs.push(TextSeg::Expr(e));
                        }
                    }
                }
                Ok(Expr::Text(segs, t.span))
            }
            Tok::LBracket => {
                self.bump();
                self.depth += 1;
                let mut items = Vec::new();
                while !self.at(&Tok::RBracket) {
                    items.push(self.expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.depth -= 1;
                let end = self.expect(&Tok::RBracket, "']' or ','")?;
                Ok(Expr::List(items, t.span.to(end)))
            }
            Tok::LParen => {
                self.bump();
                self.depth += 1;
                let e = self.expr()?;
                self.depth -= 1;
                self.expect(&Tok::RParen, "')'")?;
                Ok(e)
            }
            Tok::If => {
                self.bump();
                let cond = self.expr_no_record()?;
                let then = self.block()?;
                let els = if self.eat(&Tok::Else) {
                    if self.at(&Tok::If) {
                        Some(Box::new(self.primary(nr)?))
                    } else {
                        Some(Box::new(Expr::Block(self.block()?)))
                    }
                } else {
                    None
                };
                let end = els.as_ref().map(|e| e.span()).unwrap_or(then.span);
                Ok(Expr::If { cond: Box::new(cond), then, els, span: t.span.to(end) })
            }
            Tok::Ask => {
                self.bump();
                let q = self.expr_no_record()?;
                let then = self.block()?;
                let els = if self.eat(&Tok::Else) { Some(self.block()?) } else { None };
                let end = els.as_ref().map(|b| b.span).unwrap_or(then.span);
                Ok(Expr::Ask { question: Box::new(q), then, els, span: t.span.to(end) })
            }
            Tok::Ident(name) => {
                self.bump();
                let is_type = name.starts_with(|c: char| c.is_uppercase());
                if is_type && !nr && self.at(&Tok::LBrace) {
                    self.bump();
                    let mut fields = Vec::new();
                    let saved = self.depth;
                    self.depth = 1;
                    while !self.at(&Tok::RBrace) {
                        let (f, fs) = self.ident("a field name")?;
                        self.expect(&Tok::Colon, &format!("':' and a value for {}", f))?;
                        let v = self.expr()?;
                        fields.push((f, v.clone(), fs.to(v.span())));
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.depth = saved;
                    let end = self.expect(&Tok::RBrace, "'}' or ','")?;
                    return Ok(Expr::Record { name, fields, span: t.span.to(end) });
                }
                Ok(Expr::Ident(name, t.span))
            }
            Tok::Fn => Err(Diag::new("Functions are declared at the top level of a file or an agent, not inside another function.", t.span)),
            ref other => Err(Diag::new(format!("Expected a value here, but found {}.", tok_name(other)), t.span)),
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
