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
    /// How deeply things are nested, so a hostile file can't exhaust the stack.
    nest: usize,
}

const MAX_NEST: usize = 60;
const MAX_CHAIN: usize = 400;

type R<T> = Result<T, Diag>;

pub fn parse(src: &str, file: usize) -> R<Program> {
    parse_all(src, file).map_err(|mut v| v.remove(0))
}

/// What a filter goes through and what it has kept so far. The space means no program can use these names.
pub const FROM: &str = "filter from";
pub const KEPT: &str = "filter kept";

/// Reads a whole file. When a part of it can't be read, it goes on with the next one, so somebody
/// fixing a program hears about each part at once instead of one per try.
pub fn parse_all(src: &str, file: usize) -> Result<Program, Vec<Diag>> {
    let toks = lex(src, file, 0).map_err(|d| vec![d])?;
    let mut p = Parser { toks, pos: 0, depth: 0, file, nest: 0 };
    let mut prog = Program::default();
    let mut bad = Vec::new();
    while !p.at(&Tok::Eof) {
        let from = p.pos;
        if let Err(d) = p.part(&mut prog) {
            bad.push(d);
            if bad.len() == 8 {
                break;
            }
            // Only a line that starts at the margin with one of these words begins the next part.
            p.pos = p.pos.max(from + 1).min(p.toks.len() - 1);
            p.depth = 0;
            p.nest = 0;
            while !p.at(&Tok::Eof) && !p.starts_part(src) {
                p.bump();
            }
        }
    }
    if bad.is_empty() { Ok(prog) } else { Err(bad) }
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
    /// A name where no word of the language could stand, so apps can call things `limit` or `type`.
    fn any_word(&mut self, what: &str) -> R<(String, Span)> {
        use Tok::*;
        match self.peek() {
            t @ (Fn | Let | Var | If | Else | While | For | In | Return | True | False | And | Or | Not | Type | Agent | Capability | Uses | Ask | Limit | Spend | Per | Match) => {
                let n = format!("{:?}", t).to_lowercase();
                Ok((n, self.bump().span))
            }
            _ => self.ident(what),
        }
    }
    /// A line break before the current token ends the expression, unless
    /// we're inside brackets.
    fn line_ends(&self) -> bool {
        self.depth == 0 && self.cur().nl_before
    }

    fn word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(n) if n == w)
    }
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.nest >= MAX_NEST {
            return Err(Diag::new("This is nested too deeply for Astac to read.", self.span()).help("Move the inner part into its own function."));
        }
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        r
    }
    fn chain(&self, n: &mut usize) -> R<()> {
        *n += 1;
        if *n > MAX_CHAIN {
            return Err(Diag::new("This expression is too long for Astac to read.", self.span()).help("Split it over a few let lines."));
        }
        Ok(())
    }

    fn starts_part(&self, src: &str) -> bool {
        let at = self.span().start;
        (at == 0 || src.as_bytes().get(at - 1) == Some(&b'\n'))
            && match self.peek() {
                Tok::Fn | Tok::Type | Tok::Agent => true,
                Tok::Ident(w) => matches!(w.as_str(), "app" | "enum" | "import" | "package" | "test" | "rule"),
                _ => false,
            }
    }

    fn part(&mut self, p: &mut Program) -> R<()> {
        {
            match self.peek() {
                Tok::Fn => p.fns.push(self.fn_decl()?),
                Tok::Type => p.types.push(self.type_decl()?),
                Tok::Agent => p.agents.push(self.agent_decl()?),
                Tok::Capability => p.caps.push(self.cap_decl(false)?),
                Tok::Ident(w) if w == "app" => p.caps.push(self.cap_decl(true)?),
                Tok::Ident(w) if w == "enum" => p.enums.push(self.enum_decl()?),
                Tok::Ident(w) if w == "import" => {
                    p.imports.push(self.import()?);
                }
                Tok::Ident(w) if w == "package" && matches!(self.peek_at(1), Tok::Text(_)) => {
                    let first = self.pos == 0;
                    let s = self.bump().span;
                    let (id, at) = self.plain_text("a name and a version, like \"dates@1.0.0\"")?;
                    if !first {
                        return Err(Diag::new("A package starts with this line. Nothing goes before it.", s.to(at)));
                    }
                    if crate::packages::id(&id).is_none() {
                        return Err(Diag::new(format!("\"{}\" isn't a package's name and version.", id), at).help("Small letters, numbers and dashes, then @ and three numbers, like \"dates@1.0.0\". One for the Store has its maker in front: \"rowan/dates@1.0.0\"."));
                    }
                    p.package = Some((id, s.to(at)));
                }
                Tok::Ident(w) if w == "rule" => p.rules.push(self.rule_decl()?),
                Tok::Ident(w) if w == "test" => {
                    let s = self.bump().span;
                    let (name, _) = self.plain_text("what the test shows, in quotes")?;
                    let body = self.block()?;
                    p.tests.push(TestDecl { name, span: s.to(body.span), body });
                }
                t => {
                    return Err(Diag::new(
                        format!("Expected import, fn, type, enum, agent or test here, but found {}.", tok_name(t)),
                        self.span(),
                    )
                    .help("At the top of a file Astac only allows declarations. Put statements inside fn main() { … }."))
                }
            }
        }
        Ok(())
    }

    fn import(&mut self) -> R<Import> {
        let start = self.bump().span;
        let (path, at) = self.plain_text("a name in quotes, like \"astac/text\", \"dates@1.0.0\" or \"shared/invoices.astc\"")?;
        let mut only = None;
        if self.word("only") {
            self.bump();
            only = Some(self.words_after("a name it has")?);
        }
        let mut uses = Vec::new();
        if self.at(&Tok::Uses) {
            let s = self.bump().span;
            uses = self.words_after("what it may use, like files")?;
            if crate::packages::id(&path).is_none() {
                return Err(Diag::new("Only a package needs to be told what it may use.", s).help("Take uses off this line."));
            }
        }
        Ok(Import { path, at, only, uses, span: start.to(self.prev_span()) })
    }

    fn words_after(&mut self, what: &str) -> R<Vec<(String, Span)>> {
        let mut v = vec![self.any_word(what)?];
        while self.eat(&Tok::Comma) {
            v.push(self.any_word(what)?);
        }
        Ok(v)
    }

    fn rule_decl(&mut self) -> R<RuleDecl> {
        let start = self.bump().span;
        let (name, name_span) = self.plain_text("what the rule is for, in quotes")?;
        self.expect(&Tok::LBrace, "'{'")?;
        if !self.word("on") {
            return Err(Diag::new(format!("A rule starts with what it's about, but found {}.", tok_name(self.peek())), self.span()).help("Write on mail.send(to), on pay, or on app slack.post_message(with)."));
        }
        let on = self.bump().span;
        let app = self.word("app") && matches!(self.peek_at(1), Tok::Ident(_));
        if app {
            self.bump();
        }
        let (cap, _) = self.any_word("what it's about, like mail or pay")?;
        let mut op = None;
        let mut with = Vec::new();
        if self.eat(&Tok::Dot) {
            op = Some(self.any_word("an action, like send")?.0);
            self.eat(&Tok::Bang);
            if self.eat(&Tok::LParen) {
                self.depth += 1;
                while !self.at(&Tok::RParen) {
                    with.push(self.ident("a name for what the action takes")?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.depth -= 1;
                self.expect(&Tok::RParen, "')'")?;
            }
        }
        let on = on.to(self.prev_span());
        let mut lines = Vec::new();
        while !self.at(&Tok::RBrace) {
            let refuse = self.word("refuse");
            if !refuse && !self.at(&Tok::Ask) {
                return Err(Diag::new(format!("Expected refuse or ask here, but found {}.", tok_name(self.peek())), self.span())
                    .help("All a rule can do is refuse something, or have a person asked: refuse when …, refuse always, ask when … or ask always. It can't allow anything."));
            }
            let from = self.bump().span;
            if self.word("always") {
                let s = from.to(self.bump().span);
                lines.push(RuleLine { refuse, when: None, words: (s.start, s.end), span: s });
                continue;
            }
            if !self.word("when") {
                return Err(Diag::new(format!("Expected when or always here, but found {}.", tok_name(self.peek())), self.span()).help("For example: refuse when amount > $500."));
            }
            self.bump();
            let first = self.span().start;
            let cond = self.expr()?;
            let end = self.prev_span();
            lines.push(RuleLine { refuse, when: Some(cond), words: (first, end.end), span: from.to(end) });
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        if lines.is_empty() {
            return Err(Diag::new("This rule doesn't say what to do.", start.to(end)).help("Add a line like refuse when amount > $500."));
        }
        Ok(RuleDecl { name, name_span, app, cap, op, with, lines, on, span: start.to(end) })
    }

    fn map_types(&mut self) -> R<(TypeExpr, TypeExpr, Span)> {
        self.expect(&Tok::LBracket, "'[' after Map, like Map[Text, Money]")?;
        let k = self.type_expr()?;
        self.expect(&Tok::Comma, "',' and what each name leads to, like Map[Text, Money]")?;
        let v = self.type_expr()?;
        let e = self.expect(&Tok::RBracket, "']'")?;
        Ok((k, v, e))
    }

    fn enum_decl(&mut self) -> R<EnumDecl> {
        let start = self.bump().span;
        let (name, _) = self.ident("a name for the enum")?;
        if !name.starts_with(|c: char| c.is_uppercase()) {
            return Err(Diag::new("Enum names start with a capital letter.", self.prev_span()).help(format!("Try {}.", capitalize(&name))));
        }
        self.expect(&Tok::LBrace, "'{'")?;
        let mut variants = Vec::new();
        while !self.at(&Tok::RBrace) {
            let (v, s) = self.ident("one of its choices, like Paid or Due(Money)")?;
            if !v.starts_with(|c: char| c.is_uppercase()) {
                return Err(Diag::new("Choices in an enum start with a capital letter.", s).help(format!("Try {}.", capitalize(&v))));
            }
            let mut holds = Vec::new();
            if self.eat(&Tok::LParen) {
                while !self.at(&Tok::RParen) {
                    holds.push(self.type_expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RParen, "')'")?;
            }
            variants.push((v, holds, s.to(self.prev_span())));
            self.eat(&Tok::Comma);
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        Ok(EnumDecl { name, variants, span: start.to(end) })
    }

    fn type_expr(&mut self) -> R<TypeExpr> {
        self.deeper(|p| p.type_expr_in())
    }
    fn type_expr_in(&mut self) -> R<TypeExpr> {
        let (name, s) = self.ident("a type, like Int, Text or Money")?;
        if name == "List" {
            self.expect(&Tok::LBracket, "'[' after List, like List[Text]")?;
            let inner = self.type_expr()?;
            let e = self.expect(&Tok::RBracket, "']'")?;
            return Ok(TypeExpr::List(Box::new(inner), s.to(e)));
        }
        if name == "Map" {
            let (k, v, e) = self.map_types()?;
            return Ok(TypeExpr::Map(Box::new(k), Box::new(v), s.to(e)));
        }
        Ok(TypeExpr::Named(name, s))
    }

    fn params(&mut self, app: bool) -> R<Vec<Param>> {
        self.expect(&Tok::LParen, "'('")?;
        self.depth += 1;
        let mut ps = Vec::new();
        while !self.at(&Tok::RParen) {
            let (name, s) = if app { self.any_word("what the app calls it")? } else { self.ident("a parameter name")? };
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
        let params = self.params(false)?;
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
            let (f, s) = self.any_word("a field name")?;
            self.expect(&Tok::Colon, "':'")?;
            let ty = self.type_expr()?;
            fields.push(Param { name: f, span: s.to(ty.span()), ty });
            self.eat(&Tok::Comma);
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        Ok(TypeDecl { name, fields, span: start.to(end) })
    }

    /// `capability files { … }` in the prelude, or `app slack { … }` in a program.
    fn cap_decl(&mut self, app: bool) -> R<CapDecl> {
        let start = self.span();
        self.bump();
        let (name, _) = self.ident(if app { "the app's name, like slack" } else { "a capability name" })?;
        self.expect(&Tok::LBrace, "'{'")?;
        let mut ops = Vec::new();
        while !self.at(&Tok::RBrace) {
            let s = self.expect(&Tok::Fn, "fn")?;
            let (op, _) = self.any_word("an action name")?;
            let irreversible = self.eat(&Tok::Bang);
            let params = self.params(app)?;
            let ret = if self.eat(&Tok::Arrow) { Some(self.type_expr()?) } else { None };
            ops.push(OpSig { name: op, irreversible, params, ret, span: s.to(self.prev_span()) });
        }
        let end = self.expect(&Tok::RBrace, "'}'")?;
        Ok(CapDecl { name, app, ops, span: start.to(end) })
    }

    fn agent_decl(&mut self) -> R<AgentDecl> {
        let start = self.expect(&Tok::Agent, "agent")?;
        let (name, _) = self.ident("an agent name")?;
        self.expect(&Tok::LBrace, "'{'")?;
        let mut a = AgentDecl { name, uses: vec![], spend_limit: None, model_limit: None, ask_limit: None, carries: vec![], team: vec![], builds: vec![], sites: vec![], helpers: vec![], runs: None, fns: vec![], span: start };
        while !self.at(&Tok::RBrace) {
            match self.peek() {
                Tok::Uses => {
                    self.bump();
                    a.uses.extend(self.uses_list()?);
                }
                Tok::Limit => {
                    let s = self.bump().span;
                    if self.word("model") || self.word("asks") {
                        let what = if self.word("model") { "model" } else { "asks" };
                        self.bump();
                        let Tok::Int(n) = *self.peek() else {
                            return Err(Diag::new(format!("Expected how many questions, like: limit {} 20 per run.", what), self.span()));
                        };
                        self.bump();
                        self.expect(&Tok::Per, "per run")?;
                        if !self.word("run") {
                            return Err(Diag::new(format!("Expected run, like: limit {} 20 per run.", what), self.span()));
                        }
                        self.bump();
                        *(if what == "model" { &mut a.model_limit } else { &mut a.ask_limit }) = Some((n, s.to(self.prev_span())));
                        continue;
                    }
                    self.expect(&Tok::Spend, "spend, model or asks, like: limit spend $500 per run")?;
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
                        if self.word("with") {
                            self.bump();
                            let site = a.sites.last().unwrap().0.clone();
                            loop {
                                let (cap, path, at) = if let Tok::Text(_) = self.peek() {
                                    let (p, s) = self.plain_text("a file or folder in quotes")?;
                                    ("files".to_string(), p, s)
                                } else {
                                    let (n, s) = self.ident("what may go in the address: a file in quotes, or mail, calendar, code, helper, start or an app")?;
                                    (n, String::new(), s)
                                };
                                a.carries.push((Carry { site: site.clone(), cap, path }, at));
                                if !self.eat(&Tok::And) {
                                    break;
                                }
                            }
                        }
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                }
                Tok::Ident(w) if w == "helpers" => {
                    self.bump();
                    loop {
                        a.helpers.push(self.plain_text("an agent's name in quotes, like \"Codex\"")?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                }
                Tok::Ident(w) if w == "team" => {
                    self.bump();
                    a.team.push(self.ident("an agent's name")?);
                    while self.eat(&Tok::Comma) {
                        a.team.push(self.ident("an agent's name")?);
                    }
                }
                Tok::Ident(w) if w == "builds" => {
                    self.bump();
                    if !self.word("with") {
                        return Err(Diag::new("Expected with, like: builds with files, mail.", self.span()));
                    }
                    self.bump();
                    a.builds.extend(self.uses_list()?);
                }
                Tok::Ident(w) if w == "runs" => {
                    self.bump();
                    a.runs = Some(self.plain_text("when it runs, in quotes, like \"every weekday at 8:00\"")?);
                }
                t => {
                    return Err(Diag::new(
                        format!("Inside an agent, expected uses, sites, helpers, runs, limit, team, builds or fn, but found {}.", tok_name(t)),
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
        self.deeper(|p| p.block_in())
    }
    fn block_in(&mut self) -> R<Block> {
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
            Tok::Ident(w) if (w == "break" || w == "continue") && (self.toks[(self.pos + 1).min(self.toks.len() - 1)].nl_before || matches!(self.peek_at(1), Tok::RBrace)) => {
                let stop = w == "break";
                let s = self.bump().span;
                Ok(if stop { Stmt::Break(s) } else { Stmt::Continue(s) })
            }
            Tok::Ident(w) if w == "expect" && !self.toks[(self.pos + 1).min(self.toks.len() - 1)].nl_before && !matches!(self.peek_at(1), Tok::Eq | Tok::PlusEq | Tok::MinusEq | Tok::Dot | Tok::LBracket) => {
                let s = self.bump().span;
                if self.word("stop") && matches!(self.peek_at(1), Tok::Text(_)) {
                    self.bump();
                    let words = self.primary(true)?;
                    let body = self.block()?;
                    return Ok(Stmt::ExpectStop { words, span: s.to(body.span), body });
                }
                let e = self.expr()?;
                let span = s.to(e.span());
                Ok(Stmt::Expect(e, span))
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
        self.or(false)
    }
    /// What if, while, for and match start with: no `Name { … }`, because the block comes next.
    fn expr_no_record(&mut self) -> R<Expr> {
        self.or(true)
    }

    fn or(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.and(nr)?;
        let mut n = 0;
        while self.at(&Tok::Or) && !self.line_ends() {
            self.chain(&mut n)?;
            self.bump();
            let r = self.and(nr)?;
            let span = l.span().to(r.span());
            l = Expr::Bin(BinOp::Or, Box::new(l), Box::new(r), span);
        }
        Ok(l)
    }
    fn and(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.not(nr)?;
        let mut n = 0;
        while self.at(&Tok::And) && !self.line_ends() {
            self.chain(&mut n)?;
            self.bump();
            let r = self.not(nr)?;
            let span = l.span().to(r.span());
            l = Expr::Bin(BinOp::And, Box::new(l), Box::new(r), span);
        }
        Ok(l)
    }
    fn not(&mut self, nr: bool) -> R<Expr> {
        if self.at(&Tok::Not) {
            let s = self.bump().span;
            let e = self.deeper(|p| p.not(nr))?;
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
        let mut n = 0;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            if self.line_ends() {
                break;
            }
            self.chain(&mut n)?;
            self.bump();
            let r = self.mul(nr)?;
            let span = l.span().to(r.span());
            l = Expr::Bin(op, Box::new(l), Box::new(r), span);
        }
        Ok(l)
    }
    fn mul(&mut self, nr: bool) -> R<Expr> {
        let mut l = self.unary(nr)?;
        let mut n = 0;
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
            self.chain(&mut n)?;
            self.bump();
            let r = self.unary(nr)?;
            let span = l.span().to(r.span());
            l = Expr::Bin(op, Box::new(l), Box::new(r), span);
        }
        Ok(l)
    }
    fn unary(&mut self, nr: bool) -> R<Expr> {
        if self.at(&Tok::Minus) {
            let s = self.bump().span;
            let e = self.deeper(|p| p.unary(nr))?;
            return Ok(Expr::Un(UnOp::Neg, Box::new(e.clone()), s.to(e.span())));
        }
        let e = self.postfix(nr)?;
        if matches!(e, Expr::Call { .. }) && self.at(&Tok::Else) && !self.line_ends() {
            self.bump();
            let other = self.deeper(|p| p.instead(nr))?;
            let span = e.span().to(other.span());
            return Ok(Expr::Or { try_: Box::new(e), other: Box::new(other), span });
        }
        Ok(e)
    }
    /// What comes after a call's else. It belongs to that call alone, so `notes.get(k) else "" == "yes"`
    /// compares whichever of the two it got. It can also leave: `else return`, or `else { … }`.
    fn instead(&mut self, nr: bool) -> R<Expr> {
        let start = self.span();
        let leaves = match self.peek() {
            Tok::Return => true,
            Tok::Ident(w) => (w == "break" || w == "continue") && !matches!(self.peek_at(1), Tok::Dot | Tok::LParen | Tok::LBracket),
            _ => false,
        };
        if leaves {
            let st = match self.peek() {
                Tok::Ident(w) => {
                    let stop = w == "break";
                    let s = self.bump().span;
                    if stop { Stmt::Break(s) } else { Stmt::Continue(s) }
                }
                _ => self.stmt()?,
            };
            let span = start.to(self.prev_span());
            return Ok(Expr::Block(Block { stmts: vec![st], span }));
        }
        if self.at(&Tok::LBrace) {
            return Ok(Expr::Block(self.block()?));
        }
        if self.at(&Tok::Not) {
            return self.not(nr);
        }
        let from = self.pos;
        let other = self.unary(nr)?;
        if self.line_ends() || !matches!(self.peek(), Tok::Plus | Tok::Minus | Tok::Star | Tok::Slash | Tok::Percent | Tok::DotDot) {
            return Ok(other);
        }
        // `owed.get(name) else 0 + 1` nearly always means one more than what's owed. It never did, so ask.
        let plain = matches!(other, Expr::Int(..) | Expr::Float(..) | Expr::Money(..) | Expr::Text(..) | Expr::List(..));
        if plain && !self.at(&Tok::DotDot) {
            return Err(Diag::new("This could be read two ways, so it needs ( ) around the call and its else.", self.span())
                .help("Write (owed.get(name) else 0) + 1. Without them it could also mean else (0 + 1)."));
        }
        // `else score - 1` is a value worked out on the spot.
        self.pos = from;
        self.range(nr)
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
        // names.filter(n => n != "") and names.filter(n: n != ""), from other languages.
        let arrow = matches!(self.peek(), Tok::Eq) && matches!(self.peek_at(1), Tok::Gt);
        if matches!(args.last(), Some(Expr::Ident(..))) && (arrow || self.at(&Tok::Colon)) {
            return Err(Diag::new("Astac doesn't have functions written inside a call.", self.span())
                .help("To keep some of a list, write names.filter(n => n != \"\"). For anything else, go through it with for x in list { … }, and push what you want."));
        }
        let e = self.expect(&Tok::RParen, "')' or ','")?;
        Ok((args, e))
    }

    fn postfix(&mut self, nr: bool) -> R<Expr> {
        let mut e = self.primary(nr)?;
        let mut n = 0;
        loop {
            self.chain(&mut n)?;
            match self.peek() {
                Tok::Bang if !self.cur().nl_before && matches!(self.peek_at(1), Tok::LParen) => {
                    self.bump();
                    let (args, end) = self.args()?;
                    e = Expr::Call { span: e.span().to(end), callee: Box::new(e), bang: true, args, empty: Default::default() };
                }
                Tok::LParen if !self.line_ends() => {
                    let (args, end) = self.args()?;
                    e = Expr::Call { span: e.span().to(end), callee: Box::new(e), bang: false, args, empty: Default::default() };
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
                    let (f, fs) = self.any_word("a field or action name after '.'")?;
                    let picks = f == "filter" && matches!((self.peek(), self.peek_at(1), self.peek_at(2), self.peek_at(3)), (Tok::LParen, Tok::Ident(_), Tok::Eq, Tok::Gt));
                    if picks {
                        e = self.deeper(|p| p.filter(e.clone()))?;
                        continue;
                    }
                    e = Expr::Field(Box::new(e.clone()), f, e.span().to(fs));
                }
                _ => break,
            }
        }
        Ok(e)
    }

    /// `names.filter(n => n != "")` is short for the loop that keeps those, and is read as that loop.
    /// So every rule about loops holds inside it, and what a yes allows is listed the same way.
    fn filter(&mut self, list: Expr) -> R<Expr> {
        self.bump();
        self.depth += 1;
        let Tok::Ident(each) = self.bump().tok else { unreachable!("looked at before") };
        self.bump();
        self.bump();
        let cond = self.expr()?;
        self.depth -= 1;
        let end = self.expect(&Tok::RParen, "')'")?;
        let (at, span) = (list.span(), list.span().to(end));
        let name = |n: &str| Box::new(Expr::Ident(n.to_string(), at));
        let call = |on: &str, action: &str, arg: Expr| Expr::Call {
            callee: Box::new(Expr::Field(name(on), action.to_string(), at)),
            bang: false,
            args: vec![arg],
            span,
            empty: Default::default(),
        };
        let keep = Block { stmts: vec![Stmt::Expr(call(KEPT, "push", Expr::Ident(each.clone(), at)))], span };
        let body = Block { stmts: vec![Stmt::Expr(Expr::If { cond: Box::new(cond), then: keep, els: None, span })], span };
        let stmts = vec![
            Stmt::Let { name: FROM.into(), mutable: false, ty: None, value: list, span },
            Stmt::Let { name: KEPT.into(), mutable: true, ty: None, value: call(FROM, "take", Expr::Int(0, at)), span },
            Stmt::For { var: each, iter: *name(FROM), body, span },
            Stmt::Expr(*name(KEPT)),
        ];
        Ok(Expr::Block(Block { stmts, span }))
    }

    fn primary(&mut self, nr: bool) -> R<Expr> {
        self.deeper(|p| p.primary_in(nr))
    }
    fn primary_in(&mut self, nr: bool) -> R<Expr> {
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
                            let mut sub = Parser { toks, pos: 0, depth: 1, file: self.file, nest: self.nest };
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
                let each = if self.word("each") && matches!(self.peek_at(1), Tok::Ident(_)) && matches!(self.peek_at(2), Tok::In) {
                    self.bump();
                    let (var, _) = self.ident("a name for each item")?;
                    self.bump();
                    Some((var, Box::new(self.expr_no_record()?)))
                } else {
                    None
                };
                let q = self.expr_no_record()?;
                let then = self.block()?;
                let (mut els, mut why) = (None, None);
                if self.eat(&Tok::Else) {
                    // `else why { … }`: what the person said with their no.
                    if matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_at(1), Tok::LBrace) {
                        why = Some(self.ident("a name for what the person said")?.0);
                    }
                    els = Some(self.block()?);
                }
                let end = els.as_ref().map(|b| b.span).unwrap_or(then.span);
                Ok(Expr::Ask { each, question: Box::new(q), then, els, why, span: t.span.to(end) })
            }
            Tok::Match => {
                self.bump();
                let subject = self.expr_no_record()?;
                self.expect(&Tok::LBrace, "'{'")?;
                let saved = self.depth;
                self.depth = 0;
                let mut arms = Vec::new();
                let mut els = None;
                while !self.at(&Tok::RBrace) {
                    let s = self.span();
                    if self.eat(&Tok::Else) {
                        els = Some(self.block()?);
                        if !self.at(&Tok::RBrace) {
                            return Err(Diag::new("else comes last in a match.", self.span()));
                        }
                        break;
                    }
                    let pat = match self.peek().clone() {
                        Tok::Ident(v) => {
                            self.bump();
                            let mut names = Vec::new();
                            if self.eat(&Tok::LParen) {
                                while !self.at(&Tok::RParen) {
                                    names.push(self.ident("a name for the value it holds")?.0);
                                    if !self.eat(&Tok::Comma) {
                                        break;
                                    }
                                }
                                self.expect(&Tok::RParen, "')'")?;
                            }
                            Pat::Variant(v, names)
                        }
                        _ => Pat::Is(self.unary(true)?),
                    };
                    let body = self.block()?;
                    arms.push(Arm { pat, span: s.to(body.span), body });
                }
                self.depth = saved;
                let end = self.expect(&Tok::RBrace, "'}'")?;
                Ok(Expr::Match { subject: Box::new(subject), arms, els, span: t.span.to(end) })
            }
            Tok::Ident(name) if name == "Map" && matches!(self.peek_at(1), Tok::LBracket) => {
                self.bump();
                let (k, v, e) = self.map_types()?;
                Ok(Expr::NewMap(k, v, t.span.to(e)))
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
                        let (f, fs) = self.any_word("a field name")?;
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
