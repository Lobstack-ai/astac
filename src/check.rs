// The checker runs before anything executes. Besides ordinary type checking
// it enforces Astac's three rules:
//
//   1. A function can only touch the outside world through capabilities it
//      lists in `uses`, and an agent's functions can only list what the agent
//      itself was given.
//   2. An action that can't be undone ends in `!`, and the `!` must be
//      written at every call.
//   3. A `!` action only runs inside `ask "…" { }`, where a person decides,
//      or inside a function that is itself marked `!`, which moves the
//      question to its caller.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::ast::*;
use crate::diag::{Diag, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Int,
    Float,
    Text,
    Bool,
    Money,
    Nothing,
    List(Box<Ty>),
    Record(String),
    /// Only for the items of an empty list, until we learn what goes in it.
    Unknown,
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Ty::Int => write!(f, "Int"),
            Ty::Float => write!(f, "Float"),
            Ty::Text => write!(f, "Text"),
            Ty::Bool => write!(f, "Bool"),
            Ty::Money => write!(f, "Money"),
            Ty::Nothing => write!(f, "Nothing"),
            Ty::List(t) => write!(f, "List[{}]", t),
            Ty::Record(n) => write!(f, "{}", n),
            Ty::Unknown => write!(f, "?"),
        }
    }
}

pub fn fits(want: &Ty, got: &Ty) -> bool {
    match (want, got) {
        (Ty::Unknown, _) | (_, Ty::Unknown) => true,
        (Ty::List(a), Ty::List(b)) => fits(a, b),
        _ => want == got,
    }
}

#[derive(Debug, Clone)]
pub struct Sig {
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub irreversible: bool,
    pub uses: Vec<String>,
}

pub struct Checker {
    pub types: HashMap<String, Vec<(String, Ty)>>,
    pub caps: HashMap<String, HashMap<String, Sig>>,
    pub fns: HashMap<String, Sig>,
    /// agent name -> its functions
    pub agent_fns: HashMap<String, HashMap<String, Sig>>,
    pub agent_uses: HashMap<String, Vec<String>>,
    pub agent_sites: HashMap<String, Vec<String>>,
    errors: Vec<Diag>,
}

struct Ctx {
    agent: Option<String>,
    fn_name: String,
    uses: HashSet<String>,
    irreversible: bool,
    asks: usize,
    ret: Ty,
    scopes: Vec<HashMap<String, (Ty, bool)>>,
}

impl Ctx {
    fn lookup(&self, n: &str) -> Option<&(Ty, bool)> {
        self.scopes.iter().rev().find_map(|s| s.get(n))
    }
    fn declare(&mut self, n: &str, t: Ty, m: bool) {
        self.scopes.last_mut().unwrap().insert(n.to_string(), (t, m));
    }
    fn who(&self) -> String {
        match &self.agent {
            Some(a) => format!("{}.{}", a, self.fn_name),
            None => self.fn_name.clone(),
        }
    }
}

fn plain_action(cap: &str, op: &str) -> String {
    match (cap, op) {
        ("mail", "send") => "Sending email".into(),
        ("pay", "send") => "Sending money".into(),
        ("files", "delete") => "Deleting a file".into(),
        ("files", "write") => "Replacing a file".into(),
        ("web", "send") => "Sending something to a website".into(),
        ("calendar", "invite") => "Inviting someone".into(),
        ("calendar", "remove") => "Removing an event".into(),
        ("code", "push") => "Pushing code".into(),
        _ => format!("{}.{}", cap, op),
    }
}

/// When an agent runs, if Astac understands it.
pub fn when(s: &str) -> Option<String> {
    let w: Vec<String> = s.to_lowercase().split_whitespace().map(|x| x.to_string()).collect();
    let v: Vec<&str> = w.iter().map(|x| x.as_str()).collect();
    let time = |t: &str| t.split_once(':').is_some_and(|(h, m)| m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60));
    let days = ["day", "weekday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    match v.as_slice() {
        ["every", "hour"] | ["when", "mail", "arrives"] => Some(s.into()),
        ["every", d, "at", t] if days.contains(d) && time(t) => Some(s.into()),
        _ => None,
    }
}

/// The website in an address. Only https addresses count.
pub fn site_of(url: &str) -> Option<String> {
    let r = url.trim().strip_prefix("https://")?;
    let h = r.split(['/', '?', '#']).next().unwrap_or("").to_lowercase();
    if h.is_empty() || h.contains(['@', ':', ' ', '\\']) || !h.contains('.') { None } else { Some(h) }
}

pub fn site_ok(host: &str, sites: &[String]) -> bool {
    sites.iter().any(|s| { let s = s.to_lowercase(); host == s || host.ends_with(&format!(".{}", s)) })
}

pub const BUILTINS: &[&str] = &["print", "parse_money", "float", "round"];

impl Checker {
    pub fn new() -> Self {
        Checker {
            types: HashMap::new(),
            caps: HashMap::new(),
            fns: HashMap::new(),
            agent_fns: HashMap::new(),
            agent_uses: HashMap::new(),
            agent_sites: HashMap::new(),
            errors: Vec::new(),
        }
    }

    fn err(&mut self, d: Diag) {
        // One problem per line is plenty; later ones are often the same mistake.
        if !self.errors.iter().any(|e| e.span.file == d.span.file && e.span.start == d.span.start) {
            self.errors.push(d);
        }
    }

    fn resolve(&mut self, t: &TypeExpr) -> Ty {
        match t {
            TypeExpr::List(inner, _) => Ty::List(Box::new(self.resolve(inner))),
            TypeExpr::Named(n, s) => match n.as_str() {
                "Int" => Ty::Int,
                "Float" => Ty::Float,
                "Text" => Ty::Text,
                "Bool" => Ty::Bool,
                "Money" => Ty::Money,
                "Nothing" => Ty::Nothing,
                "String" => {
                    self.err(Diag::new("Astac calls this type Text.", *s).help("Write Text instead of String."));
                    Ty::Text
                }
                _ if self.types.contains_key(n) => Ty::Record(n.clone()),
                _ => {
                    self.err(Diag::new(format!("There's no type called {}.", n), *s)
                        .help("Built-in types are Int, Float, Text, Bool, Money and List[…]. Declare your own with type Name { … }."));
                    Ty::Unknown
                }
            },
        }
    }

    fn sig_of(&mut self, f: &FnDecl, default_uses: &[String]) -> Sig {
        let params = f.params.iter().map(|p| (p.name.clone(), self.resolve(&p.ty))).collect();
        let ret = f.ret.as_ref().map(|t| self.resolve(t)).unwrap_or(Ty::Nothing);
        let uses = match &f.uses {
            Some(u) => u.iter().map(|(n, _)| n.clone()).collect(),
            None => default_uses.to_vec(),
        };
        Sig { params, ret, irreversible: f.irreversible, uses }
    }

    /// `system` is the prelude, which is the only place capabilities may be declared.
    pub fn check(&mut self, system: &Program, prog: &Program) -> Vec<Diag> {
        for p in [system, prog] {
            for t in &p.types {
                if self.types.contains_key(&t.name) {
                    self.err(Diag::new(format!("The type {} is already declared.", t.name), t.span));
                }
                self.types.insert(t.name.clone(), vec![]);
            }
        }
        for p in [system, prog] {
            for t in &p.types {
                let fields: Vec<(String, Ty)> = t.fields.iter().map(|f| (f.name.clone(), self.resolve(&f.ty))).collect();
                self.types.insert(t.name.clone(), fields);
            }
        }
        for c in &prog.caps {
            self.err(Diag::new("Only LobstackOS defines capabilities in this version.", c.span)
                .help("Use files, mail, pay, web, calendar, code, model or clock. Your own capabilities (connectors) come in a later version."));
        }
        for c in &system.caps {
            let mut ops = HashMap::new();
            for o in &c.ops {
                let params = o.params.iter().map(|p| (p.name.clone(), self.resolve(&p.ty))).collect();
                let ret = o.ret.as_ref().map(|t| self.resolve(t)).unwrap_or(Ty::Nothing);
                ops.insert(o.name.clone(), Sig { params, ret, irreversible: o.irreversible, uses: vec![c.name.clone()] });
            }
            self.caps.insert(c.name.clone(), ops);
        }

        for f in &prog.fns {
            if self.fns.contains_key(&f.name) || BUILTINS.contains(&f.name.as_str()) {
                self.err(Diag::new(format!("There's already a function called {}.", f.name), f.span));
            }
            let s = self.sig_of(f, &[]);
            self.fns.insert(f.name.clone(), s);
        }
        for a in &prog.agents {
            let uses: Vec<String> = a.uses.iter().map(|(n, _)| n.clone()).collect();
            for (n, s) in &a.uses {
                if !self.caps.contains_key(n) {
                    let known = self.known_caps();
                    self.err(Diag::new(format!("There's no capability called {}.", n), *s).help(format!("Available: {}.", known)));
                }
            }
            if a.spend_limit.is_some() && !uses.iter().any(|u| u == "pay") {
                self.err(Diag::new("This agent has a spend limit but can't pay anyone.", a.spend_limit.unwrap().1)
                    .help("Add pay to its uses line, or remove the limit."));
            }
            let web = uses.iter().any(|u| u == "web");
            if web && a.sites.is_empty() {
                let at = a.uses.iter().find(|(n, _)| n == "web").unwrap().1;
                self.err(Diag::new(format!("{} can use the web, but doesn't say which websites.", a.name), at)
                    .help("Add a line under uses, like: sites \"ecb.europa.eu\", \"oaklinefencing.com\". People see it before they install the agent."));
            } else if !web && !a.sites.is_empty() {
                self.err(Diag::new("This agent lists websites but can't use the web.", a.sites[0].1).help("Add web to its uses line, or remove sites."));
            }
            for (s, sp) in &a.sites {
                if s.contains('/') || s.contains('*') || s.contains(' ') || !s.contains('.') {
                    self.err(Diag::new(format!("\"{}\" isn't a website name.", s), *sp).help("Write just the name, like \"ecb.europa.eu\". It covers everything under that name."));
                }
            }
            self.agent_sites.insert(a.name.clone(), a.sites.iter().map(|(s, _)| s.clone()).collect());
            if let Some((r, sp)) = &a.runs {
                if when(r).is_none() {
                    self.err(Diag::new(format!("Astac doesn't know when \"{}\" is.", r), *sp)
                        .help("Try \"every day at 8:00\", \"every weekday at 8:00\", \"every Friday at 16:00\", \"every hour\" or \"when mail arrives\"."));
                }
            }
            let mut m = HashMap::new();
            for f in &a.fns {
                if m.contains_key(&f.name) {
                    self.err(Diag::new(format!("{} already has a function called {}.", a.name, f.name), f.span));
                }
                if let Some(fu) = &f.uses {
                    for (n, s) in fu {
                        if !uses.contains(n) {
                            self.err(Diag::new(format!("{} can't use {}. It was only given: {}.", a.name, n, list_or_none(&uses)), *s)
                                .help(format!("If {} really needs it, add {} to the agent's uses line, where it's visible to whoever installs the agent.", a.name, n)));
                        }
                    }
                }
                let s = self.sig_of(f, &uses);
                m.insert(f.name.clone(), s);
            }
            if !m.contains_key("main") {
                self.err(Diag::new(format!("{} needs a fn main() to start from.", a.name), a.span));
            }
            self.agent_fns.insert(a.name.clone(), m);
            self.agent_uses.insert(a.name.clone(), uses);
        }

        for f in &prog.fns {
            for (n, s) in f.uses.iter().flatten() {
                if !self.caps.contains_key(n) {
                    let known = self.known_caps();
                    self.err(Diag::new(format!("There's no capability called {}.", n), *s).help(format!("Available: {}.", known)));
                }
            }
            self.check_fn(f, None);
        }
        for a in &prog.agents {
            for f in &a.fns {
                self.check_fn(f, Some(a.name.clone()));
            }
        }
        std::mem::take(&mut self.errors)
    }

    fn known_caps(&self) -> String {
        let mut v: Vec<_> = self.caps.keys().cloned().collect();
        v.sort();
        v.join(", ")
    }

    fn check_fn(&mut self, f: &FnDecl, agent: Option<String>) {
        let sig = match &agent {
            Some(a) => self.agent_fns[a][&f.name].clone(),
            None => self.fns[&f.name].clone(),
        };
        let mut scope = HashMap::new();
        for (n, t) in &sig.params {
            scope.insert(n.clone(), (t.clone(), false));
        }
        let mut ctx = Ctx {
            agent,
            fn_name: f.name.clone(),
            uses: sig.uses.iter().cloned().collect(),
            irreversible: sig.irreversible,
            asks: 0,
            ret: sig.ret.clone(),
            scopes: vec![scope],
        };
        let got = self.block(&f.body, &mut ctx);
        let ends_in_return = matches!(f.body.stmts.last(), Some(Stmt::Return(..)));
        if sig.ret != Ty::Nothing && !ends_in_return && !fits(&sig.ret, &got) {
            let at = f.body.stmts.last().map(|s| s.span()).unwrap_or(f.body.span);
            self.err(Diag::new(format!("{} should give back {}, but its last line gives {}.", f.name, sig.ret, got), at)
                .help("The value of the last line is what a function gives back. Or use return."));
        }
        if f.name == "main" && sig.irreversible {
            self.err(Diag::new("main can't be marked !, because nobody would be asked before it runs.", f.span)
                .help("Put the actions that can't be undone inside ask \"…?\" { } instead."));
        }
        if f.name == "main" && (!sig.params.is_empty() || sig.ret != Ty::Nothing) {
            self.err(Diag::new("main takes nothing and gives nothing back: fn main() { … }", f.span));
        }
    }

    fn block(&mut self, b: &Block, ctx: &mut Ctx) -> Ty {
        ctx.scopes.push(HashMap::new());
        let mut last = Ty::Nothing;
        for s in &b.stmts {
            last = self.stmt(s, ctx);
        }
        ctx.scopes.pop();
        last
    }

    fn stmt(&mut self, s: &Stmt, ctx: &mut Ctx) -> Ty {
        match s {
            Stmt::Let { name, mutable, ty, value, .. } => {
                let got = self.expr(value, ctx);
                let t = match ty {
                    Some(te) => {
                        let want = self.resolve(te);
                        if !fits(&want, &got) {
                            self.err(Diag::new(format!("{} is declared as {}, but this is {}.", name, want, got), value.span()));
                        }
                        want
                    }
                    None => {
                        if got == Ty::Nothing {
                            self.err(Diag::new(format!("This gives nothing back, so there's nothing to put in {}.", name), value.span()));
                        }
                        if got == Ty::List(Box::new(Ty::Unknown)) {
                            self.err(Diag::new(format!("Astac can't tell what goes in this empty list."), value.span())
                                .help(format!("Say the type: var {}: List[Text] = []", name)));
                        }
                        got
                    }
                };
                ctx.declare(name, t, *mutable);
                Ty::Nothing
            }
            Stmt::Assign { target, op, value, span } => {
                let vt = self.expr(value, ctx);
                let root = assign_root(target);
                match root {
                    Some((n, ns)) => match ctx.lookup(&n).cloned() {
                        None => self.err(Diag::new(format!("There's nothing called {} here.", n), ns)),
                        Some((_, false)) => self.err(Diag::new(format!("{} can't be changed, because it was made with let.", n), *span)
                            .help(format!("Use var {} = … if it needs to change.", n))),
                        Some(_) => {}
                    },
                    None => self.err(Diag::new("You can only change a variable, its fields, or its list items.", target.span())),
                }
                let tt = self.expr(target, ctx);
                match op {
                    AssignOp::Set => {
                        if !fits(&tt, &vt) {
                            self.err(Diag::new(format!("This is {}, but it's being set to {}.", tt, vt), value.span()));
                        }
                    }
                    AssignOp::Add | AssignOp::Sub => {
                        let bop = if *op == AssignOp::Add { BinOp::Add } else { BinOp::Sub };
                        match arith(bop, &tt, &vt) {
                            Some(r) if r == tt => {}
                            _ => self.err(Diag::new(format!("Can't do {} with {} and {}.", if *op == AssignOp::Add { "+=" } else { "-=" }, tt, vt), *span)),
                        }
                    }
                }
                Ty::Nothing
            }
            Stmt::Return(e, span) => {
                let got = e.as_ref().map(|e| self.expr(e, ctx)).unwrap_or(Ty::Nothing);
                if !fits(&ctx.ret, &got) {
                    self.err(Diag::new(format!("{} gives back {}, but this returns {}.", ctx.fn_name, ctx.ret, got), *span));
                }
                Ty::Nothing
            }
            Stmt::While { cond, body, .. } => {
                let c = self.expr(cond, ctx);
                if c != Ty::Bool {
                    self.err(Diag::new(format!("while needs a yes/no (Bool) condition, but this is {}.", c), cond.span()));
                }
                self.block(body, ctx);
                Ty::Nothing
            }
            Stmt::For { var, iter, body, .. } => {
                let it = self.expr(iter, ctx);
                let item = match it {
                    Ty::List(t) => *t,
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.err(Diag::new(format!("for goes through a list, but this is {}.", other), iter.span()));
                        Ty::Unknown
                    }
                };
                ctx.scopes.push(HashMap::new());
                ctx.declare(var, item, false);
                self.block(body, ctx);
                ctx.scopes.pop();
                Ty::Nothing
            }
            Stmt::Expr(e) => self.expr(e, ctx),
        }
    }

    fn expr(&mut self, e: &Expr, ctx: &mut Ctx) -> Ty {
        match e {
            Expr::Int(..) => Ty::Int,
            Expr::Float(..) => Ty::Float,
            Expr::Money(..) => Ty::Money,
            Expr::Bool(..) => Ty::Bool,
            Expr::Text(segs, _) => {
                for s in segs {
                    if let TextSeg::Expr(x) = s {
                        let t = self.expr(x, ctx);
                        if t == Ty::Nothing {
                            self.err(Diag::new("This gives nothing back, so there's nothing to show in the text.", x.span()));
                        }
                    }
                }
                Ty::Text
            }
            Expr::List(items, s) => {
                let mut t = Ty::Unknown;
                for it in items {
                    let it_t = self.expr(it, ctx);
                    if t == Ty::Unknown {
                        t = it_t;
                    } else if !fits(&t, &it_t) {
                        self.err(Diag::new(format!("Every item in a list has the same type. This list holds {}, but this item is {}.", t, it_t), it.span()));
                    }
                }
                let _ = s;
                Ty::List(Box::new(t))
            }
            Expr::Ident(n, s) => {
                if let Some((t, _)) = ctx.lookup(n) {
                    return t.clone();
                }
                if self.caps.contains_key(n) {
                    self.err(Diag::new(format!("{} is a capability. Use one of its actions, like {}.{}(…).", n, n,
                        self.caps[n].keys().next().cloned().unwrap_or_default()), *s));
                } else if self.fns.contains_key(n) || BUILTINS.contains(&n.as_str()) {
                    self.err(Diag::new(format!("{} is a function. Call it with {}(…).", n, n), *s));
                } else {
                    let hint = self.similar(n, ctx);
                    let mut d = Diag::new(format!("There's nothing called {} here.", n), *s);
                    if let Some(h) = hint {
                        d = d.help(format!("Did you mean {}?", h));
                    }
                    self.err(d);
                }
                Ty::Unknown
            }
            Expr::Record { name, fields, span } => {
                let Some(decl) = self.types.get(name).cloned() else {
                    self.err(Diag::new(format!("There's no type called {}.", name), *span));
                    return Ty::Unknown;
                };
                for (f, v, fs) in fields {
                    let vt = self.expr(v, ctx);
                    match decl.iter().find(|(n, _)| n == f) {
                        None => self.err(Diag::new(format!("{} has no field called {}.", name, f), *fs)
                            .help(format!("Its fields are: {}.", decl.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")))),
                        Some((_, ft)) => {
                            if !fits(ft, &vt) {
                                self.err(Diag::new(format!("{} should be {}, but this is {}.", f, ft, vt), v.span()));
                            }
                        }
                    }
                }
                let missing: Vec<_> = decl.iter().filter(|(n, _)| !fields.iter().any(|(f, _, _)| f == n)).map(|(n, _)| n.as_str()).collect();
                if !missing.is_empty() {
                    self.err(Diag::new(format!("This {} is missing: {}.", name, missing.join(", ")), *span));
                }
                Ty::Record(name.clone())
            }
            Expr::Field(obj, f, s) => {
                if let Expr::Ident(n, _) = &**obj {
                    if ctx.lookup(n).is_none() && self.caps.contains_key(n) {
                        self.err(Diag::new(format!("{}.{} is an action. Call it with ( ).", n, f), *s));
                        return Ty::Unknown;
                    }
                }
                let ot = self.expr(obj, ctx);
                match &ot {
                    Ty::Record(r) => {
                        let decl = self.types[r].clone();
                        match decl.iter().find(|(n, _)| n == f) {
                            Some((_, t)) => t.clone(),
                            None => {
                                self.err(Diag::new(format!("{} has no field called {}.", r, f), *s)
                                    .help(format!("Its fields are: {}.", decl.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "))));
                                Ty::Unknown
                            }
                        }
                    }
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.err(Diag::new(format!("{} has no field called {}. If it's an action, call it with ( ).", other, f), *s));
                        Ty::Unknown
                    }
                }
            }
            Expr::Index(obj, idx, _) => {
                let ot = self.expr(obj, ctx);
                let it = self.expr(idx, ctx);
                if it != Ty::Int && it != Ty::Unknown {
                    self.err(Diag::new(format!("List positions are Int, but this is {}.", it), idx.span()));
                }
                match ot {
                    Ty::List(t) => *t,
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.err(Diag::new(format!("Only lists can use [ ], but this is {}.", other), obj.span()));
                        Ty::Unknown
                    }
                }
            }
            Expr::Call { callee, bang, args, span } => self.call(callee, *bang, args, *span, ctx),
            Expr::Bin(op, l, r, s) => {
                let lt = self.expr(l, ctx);
                let rt = self.expr(r, ctx);
                if lt == Ty::Unknown || rt == Ty::Unknown {
                    return match op {
                        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or => Ty::Bool,
                        _ => Ty::Unknown,
                    };
                }
                match op {
                    BinOp::And | BinOp::Or => {
                        for (t, x) in [(&lt, l), (&rt, r)] {
                            if *t != Ty::Bool {
                                self.err(Diag::new(format!("and/or work on yes/no (Bool) values, but this is {}.", t), x.span()));
                            }
                        }
                        Ty::Bool
                    }
                    BinOp::Eq | BinOp::Ne => {
                        if !fits(&lt, &rt) {
                            self.err(Diag::new(format!("Can't compare {} with {}.", lt, rt), *s));
                        }
                        Ty::Bool
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let ok = lt == rt && matches!(lt, Ty::Int | Ty::Float | Ty::Money | Ty::Text);
                        if !ok {
                            self.err(Diag::new(format!("Can't order {} against {}.", lt, rt), *s));
                        }
                        Ty::Bool
                    }
                    _ => match arith(*op, &lt, &rt) {
                        Some(t) => t,
                        None => {
                            let mut d = Diag::new(format!("Can't {} {} and {}.", op_word(*op), lt, rt), *s);
                            if (lt == Ty::Int && rt == Ty::Float) || (lt == Ty::Float && rt == Ty::Int) {
                                d = d.help("Turn the Int into a Float first with float(…).");
                            } else if lt == Ty::Money && rt == Ty::Money && *op == BinOp::Mul {
                                d = d.help("Money can be multiplied by an Int, like price * 3.");
                            } else if lt == Ty::Text || rt == Ty::Text {
                                d = d.help("To put values into text, use {…}: \"Total: {amount}\"");
                            }
                            self.err(d);
                            Ty::Unknown
                        }
                    },
                }
            }
            Expr::Un(op, x, _) => {
                let t = self.expr(x, ctx);
                match (op, &t) {
                    (_, Ty::Unknown) => Ty::Unknown,
                    (UnOp::Not, Ty::Bool) => Ty::Bool,
                    (UnOp::Neg, Ty::Int | Ty::Float | Ty::Money) => t,
                    (UnOp::Not, _) => {
                        self.err(Diag::new(format!("not works on yes/no (Bool) values, but this is {}.", t), x.span()));
                        Ty::Bool
                    }
                    (UnOp::Neg, _) => {
                        self.err(Diag::new(format!("Can't make {} negative.", t), x.span()));
                        Ty::Unknown
                    }
                }
            }
            Expr::Range(a, b, _) => {
                for x in [a, b] {
                    let t = self.expr(x, ctx);
                    if t != Ty::Int && t != Ty::Unknown {
                        self.err(Diag::new(format!("A range goes between two Ints, but this is {}.", t), x.span()));
                    }
                }
                Ty::List(Box::new(Ty::Int))
            }
            Expr::If { cond, then, els, .. } => {
                let c = self.expr(cond, ctx);
                if c != Ty::Bool && c != Ty::Unknown {
                    self.err(Diag::new(format!("if needs a yes/no (Bool) condition, but this is {}.", c), cond.span()));
                }
                let tt = self.block(then, ctx);
                match els {
                    Some(e) => {
                        let et = self.expr(e, ctx);
                        if fits(&tt, &et) { if tt == Ty::Unknown { et } else { tt } } else { Ty::Nothing }
                    }
                    None => Ty::Nothing,
                }
            }
            Expr::Block(b) => self.block(b, ctx),
            Expr::Or { try_, other, span } => {
                let t = self.expr(try_, ctx);
                let o = self.expr(other, ctx);
                let outside = matches!(&**try_, Expr::Call { callee, bang: false, .. }
                    if matches!(&**callee, Expr::Field(c, _, _) if matches!(&**c, Expr::Ident(n, _) if self.caps.contains_key(n) && ctx.lookup(n).is_none()))
                    || matches!(&**callee, Expr::Ident(n, _) if n == "parse_money"));
                if !outside {
                    self.err(Diag::new("else after a call is for things that might not work out, like web.read(…) or files.read(…).", *span)
                        .help("A ! action that's refused already stops at ask, so it doesn't take an else."));
                } else if !fits(&t, &o) {
                    self.err(Diag::new(format!("This gives {}, but the else gives {}.", t, o), other.span()));
                }
                t
            }
            Expr::Ask { question, then, els, .. } => {
                let q = self.expr(question, ctx);
                if q != Ty::Text && q != Ty::Unknown {
                    self.err(Diag::new(format!("ask needs a question in Text, but this is {}.", q), question.span()));
                }
                ctx.asks += 1;
                let tt = self.block(then, ctx);
                ctx.asks -= 1;
                match els {
                    Some(b) => {
                        let et = self.block(b, ctx);
                        if fits(&tt, &et) { tt } else { Ty::Nothing }
                    }
                    None => Ty::Nothing,
                }
            }
        }
    }

    fn similar(&self, n: &str, ctx: &Ctx) -> Option<String> {
        let mut names: Vec<String> = ctx.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
        names.extend(self.fns.keys().cloned());
        if let Some(a) = &ctx.agent {
            names.extend(self.agent_fns[a].keys().cloned());
        }
        names.into_iter().filter(|c| edit_distance(c, n) <= 2 && c != n).min_by_key(|c| edit_distance(c, n))
    }

    fn check_args(&mut self, what: &str, params: &[(String, Ty)], args: &[Expr], span: Span, ctx: &mut Ctx) {
        let ats: Vec<Ty> = args.iter().map(|a| self.expr(a, ctx)).collect();
        if args.len() != params.len() {
            let want = params.iter().map(|(n, t)| format!("{}: {}", n, t)).collect::<Vec<_>>().join(", ");
            self.err(Diag::new(format!("{} takes {} value{}, but got {}.", what, params.len(), if params.len() == 1 { "" } else { "s" }, args.len()), span)
                .help(format!("It's {}({}).", what, want)));
            return;
        }
        for ((pn, pt), (a, at)) in params.iter().zip(args.iter().zip(ats.iter())) {
            if !fits(pt, at) {
                self.err(Diag::new(format!("{} should be {}, but this is {}.", pn, pt, at), a.span()));
            }
        }
    }

    /// The rules about who may do what, for a call to `name` with signature `sig`.
    fn effects(&mut self, display: &str, plain: &str, sig: &Sig, bang: bool, span: Span, ctx: &Ctx) {
        if sig.irreversible && !bang {
            self.err(Diag::new(format!("{} can't be undone, so Astac makes that visible: write {}!(…).", display, display), span));
        } else if !sig.irreversible && bang {
            self.err(Diag::new(format!("{} can be undone, so it doesn't take a !.", display), span)
                .help(format!("Write {}(…).", display)));
        }
        for u in &sig.uses {
            if !ctx.uses.contains(u) {
                let d = match &ctx.agent {
                    Some(a) if !self.agent_uses[a].contains(u) => Diag::new(
                        format!("{} can't use {}. It was only given: {}.", a, u, list_or_none(&self.agent_uses[a])), span)
                        .help(format!("If {} really needs it, add {} to the agent's uses line, where it's visible to whoever installs the agent.", a, u)),
                    Some(_) => Diag::new(format!("{} uses {}, but {} doesn't list it.", display, u, ctx.who()), span)
                        .help(format!("Add {} to the uses after {}'s parameters, or leave uses off to get all of the agent's.", u, ctx.fn_name)),
                    None => Diag::new(format!("{} uses {}, but {} doesn't say so.", display, u, ctx.who()), span)
                        .help(format!("Add uses {} after the parameters: fn {}(…) uses {} {{ … }}", u, ctx.fn_name, u)),
                };
                self.err(d);
            }
        }
        if sig.irreversible && ctx.asks == 0 && !ctx.irreversible {
            let mut help = format!("Put it inside ask: ask \"…?\" {{ {}!(…) }}", display);
            if ctx.fn_name != "main" {
                help.push_str(&format!(". Or mark {} with ! so whoever calls it has to ask.", ctx.fn_name));
            }
            self.err(Diag::new(format!("{} can't be undone, so a person has to say yes first.", plain), span).help(help));
        }
    }

    fn call(&mut self, callee: &Expr, bang: bool, args: &[Expr], span: Span, ctx: &mut Ctx) -> Ty {
        match callee {
            Expr::Ident(n, s) => {
                if ctx.lookup(n).is_some() {
                    self.err(Diag::new(format!("{} is a value, not a function.", n), *s));
                    return Ty::Unknown;
                }
                match n.as_str() {
                    "print" => {
                        if args.len() != 1 {
                            self.err(Diag::new("print takes one value. Join things with text: print(\"{a} {b}\")", span));
                        }
                        for a in args {
                            self.expr(a, ctx);
                        }
                        return Ty::Nothing;
                    }
                    "parse_money" => {
                        self.check_args("parse_money", &[("text".into(), Ty::Text)], args, span, ctx);
                        return Ty::Money;
                    }
                    "float" => {
                        self.check_args("float", &[("n".into(), Ty::Int)], args, span, ctx);
                        return Ty::Float;
                    }
                    "round" => {
                        self.check_args("round", &[("x".into(), Ty::Float)], args, span, ctx);
                        return Ty::Int;
                    }
                    _ => {}
                }
                let sig = ctx.agent.as_ref().and_then(|a| self.agent_fns[a].get(n).cloned()).or_else(|| self.fns.get(n).cloned());
                let Some(sig) = sig else {
                    let mut d = Diag::new(format!("There's no function called {}.", n), *s);
                    if let Some(h) = self.similar(n, ctx) {
                        d = d.help(format!("Did you mean {}?", h));
                    }
                    self.err(d);
                    for a in args {
                        self.expr(a, ctx);
                    }
                    return Ty::Unknown;
                };
                if n == "main" {
                    self.err(Diag::new("main is where the program starts. It can't be called.", *s));
                }
                self.check_args(n, &sig.params, args, span, ctx);
                self.effects(n, &format!("{} does something that", n), &sig, bang, span, ctx);
                sig.ret
            }
            Expr::Field(obj, m, _) => {
                if let Expr::Ident(cap, _) = &**obj {
                    if ctx.lookup(cap).is_none() {
                        if let Some(ops) = self.caps.get(cap) {
                            let Some(sig) = ops.get(m).cloned() else {
                                let mut names: Vec<_> = ops.keys().cloned().collect();
                                names.sort();
                                self.err(Diag::new(format!("{} has no action called {}.", cap, m), callee.span())
                                    .help(format!("It has: {}.", names.join(", "))));
                                return Ty::Unknown;
                            };
                            let display = format!("{}.{}", cap, m);
                            self.check_args(&display, &sig.params, args, span, ctx);
                            self.effects(&display, &plain_action(cap, m), &sig, bang, span, ctx);
                            if cap == "web" {
                                self.address(args.first(), ctx);
                            }
                            return sig.ret;
                        }
                    }
                }
                let ot = self.expr(obj, ctx);
                if bang {
                    self.err(Diag::new(format!("{} can be undone, so it doesn't take a !.", m), span));
                }
                self.method(&ot, obj, m, args, span, ctx)
            }
            other => {
                self.err(Diag::new("Only functions and actions can be called.", other.span()));
                Ty::Unknown
            }
        }
    }

    /// An address written out in the code is checked against the agent's list before anything runs.
    fn address(&mut self, a: Option<&Expr>, ctx: &Ctx) {
        let (Some(Expr::Text(segs, s)), Some(agent)) = (a, &ctx.agent) else { return };
        let Some(TextSeg::Lit(t)) = segs.first() else { return };
        // "https://site.com/{x}" is safe to check. "https://site.com{x}" isn't finished yet.
        if segs.len() > 1 && !t.trim_start_matches("https://").contains('/') {
            return;
        }
        let sites = self.agent_sites.get(agent).cloned().unwrap_or_default();
        match site_of(t) {
            None => self.err(Diag::new(format!("\"{}\" isn't an address Astac can open.", t), *s).help("Start with https://, like \"https://oaklinefencing.com/prices\".")),
            Some(h) if !site_ok(&h, &sites) && !sites.is_empty() => {
                let on = sites.join(", ");
                self.err(Diag::new(format!("{} isn't on {}'s list of websites.", h, agent), *s)
                    .help(format!("It can open: {}. Add \"{}\" to its sites line if it really needs it.", on, h)));
            }
            _ => {}
        }
    }

    fn method(&mut self, ot: &Ty, obj: &Expr, m: &str, args: &[Expr], span: Span, ctx: &mut Ctx) -> Ty {
        let t = |n: &str, ty: Ty| (n.to_string(), ty);
        let (params, ret): (Vec<(String, Ty)>, Ty) = match (ot, m) {
            (Ty::Unknown, _) => {
                for a in args {
                    self.expr(a, ctx);
                }
                return Ty::Unknown;
            }
            (Ty::List(_), "len") | (Ty::Text, "len") => (vec![], Ty::Int),
            (Ty::List(_), "is_empty") | (Ty::Text, "is_empty") => (vec![], Ty::Bool),
            (Ty::List(i), "contains") => (vec![t("item", (**i).clone())], Ty::Bool),
            (Ty::List(i), "push") => {
                if assign_root(obj).map(|(n, _)| ctx.lookup(&n).map(|v| v.1).unwrap_or(false)) != Some(true) {
                    self.err(Diag::new("push changes the list, so it needs a list made with var.", obj.span()));
                }
                (vec![t("item", (**i).clone())], Ty::Nothing)
            }
            (Ty::List(i), "sum") if matches!(**i, Ty::Int | Ty::Float | Ty::Money) => (vec![], (**i).clone()),
            (Ty::List(i), "join") if **i == Ty::Text => (vec![t("between", Ty::Text)], Ty::Text),
            (Ty::Text, "contains") | (Ty::Text, "starts_with") | (Ty::Text, "ends_with") => (vec![t("text", Ty::Text)], Ty::Bool),
            (Ty::Text, "upper") | (Ty::Text, "lower") | (Ty::Text, "trim") => (vec![], Ty::Text),
            (Ty::Text, "lines") => (vec![], Ty::List(Box::new(Ty::Text))),
            (Ty::Text, "split") => (vec![t("by", Ty::Text)], Ty::List(Box::new(Ty::Text))),
            _ => {
                let have = match ot {
                    Ty::List(i) if matches!(**i, Ty::Int | Ty::Float | Ty::Money) => "len, is_empty, contains, push, sum",
                    Ty::List(i) if **i == Ty::Text => "len, is_empty, contains, push, join",
                    Ty::List(_) => "len, is_empty, contains, push",
                    Ty::Text => "len, is_empty, contains, starts_with, ends_with, upper, lower, trim, lines, split",
                    _ => "",
                };
                let mut d = Diag::new(format!("{} has no action called {}.", ot, m), span);
                if !have.is_empty() {
                    d = d.help(format!("It has: {}.", have));
                }
                self.err(d);
                for a in args {
                    self.expr(a, ctx);
                }
                return Ty::Unknown;
            }
        };
        self.check_args(m, &params, args, span, ctx);
        ret
    }
}

pub fn arith(op: BinOp, l: &Ty, r: &Ty) -> Option<Ty> {
    use BinOp::*;
    use Ty::*;
    match (op, l, r) {
        (Add | Sub | Mul | Div | Rem, Int, Int) => Some(Int),
        (Add | Sub | Mul | Div, Float, Float) => Some(Float),
        (Add | Sub, Money, Money) => Some(Money),
        (Mul, Money, Int) | (Mul, Int, Money) | (Div, Money, Int) => Some(Money),
        (Add, Text, Text) => Some(Text),
        _ => None,
    }
}

fn op_word(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "subtract",
        BinOp::Mul => "multiply",
        BinOp::Div => "divide",
        BinOp::Rem => "take the remainder of",
        _ => "combine",
    }
}

pub fn assign_root(e: &Expr) -> Option<(String, Span)> {
    match e {
        Expr::Ident(n, s) => Some((n.clone(), *s)),
        Expr::Field(o, _, _) | Expr::Index(o, _, _) => assign_root(o),
        _ => None,
    }
}

fn list_or_none(v: &[String]) -> String {
    if v.is_empty() { "nothing".into() } else { v.join(", ") }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c);
        }
        prev = cur;
    }
    prev[b.len()]
}
