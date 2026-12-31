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
use std::rc::Rc;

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
    Enum(String),
    /// Whatever a connected app sent back. Its parts are looked up by name.
    Data,
    Map(Box<Ty>, Box<Ty>),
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
            Ty::Data => write!(f, "Data"),
            Ty::List(t) => write!(f, "List[{}]", t),
            Ty::Record(n) | Ty::Enum(n) => write!(f, "{}", n),
            Ty::Map(k, v) => write!(f, "Map[{}, {}]", k, v),
            Ty::Unknown => write!(f, "?"),
        }
    }
}

pub fn fits(want: &Ty, got: &Ty) -> bool {
    match (want, got) {
        (Ty::Unknown, _) | (_, Ty::Unknown) => true,
        (Ty::List(a), Ty::List(b)) => fits(a, b),
        (Ty::Map(a, b), Ty::Map(c, d)) => fits(a, c) && fits(b, d),
        _ => want == got,
    }
}

/// Two types that fit, joined into the one that says more: List[?] and List[Int] make List[Int].
fn join(a: Ty, b: Ty) -> Ty {
    match (a, b) {
        (Ty::Unknown, t) | (t, Ty::Unknown) => t,
        (Ty::List(a), Ty::List(b)) => Ty::List(Box::new(join(*a, *b))),
        (Ty::Map(a, b), Ty::Map(c, d)) => Ty::Map(Box::new(join(*a, *c)), Box::new(join(*b, *d))),
        (a, _) => a,
    }
}

fn has_unknown(t: &Ty) -> bool {
    match t {
        Ty::Unknown => true,
        Ty::List(t) => has_unknown(t),
        Ty::Map(k, v) => has_unknown(k) || has_unknown(v),
        _ => false,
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
    pub types: HashMap<String, Rc<Vec<(String, Ty)>>>,
    pub enums: HashMap<String, Rc<Vec<(String, Vec<Ty>)>>>,
    pub caps: HashMap<String, HashMap<String, Sig>>,
    pub fns: HashMap<String, Sig>,
    /// agent name -> its functions
    pub agent_fns: HashMap<String, HashMap<String, Sig>>,
    pub agent_uses: HashMap<String, Vec<String>>,
    pub agent_sites: HashMap<String, Vec<String>>,
    pub agent_helpers: HashMap<String, Vec<String>>,
    pub agent_team: HashMap<String, Vec<String>>,
    errors: Vec<Diag>,
}

struct Ctx {
    agent: Option<String>,
    fn_name: String,
    uses: HashSet<String>,
    irreversible: bool,
    asks: usize,
    loops: usize,
    test: bool,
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
        ("workshop", "install") => "Installing an agent".into(),
        _ => format!("{}.{}", cap, op),
    }
}

/// When an agent runs by itself.
#[derive(Debug, Clone, PartialEq)]
pub enum When {
    /// Five cron fields.
    Time(String),
    Mail,
    /// A new file in one of its folders.
    File(String),
    /// A new row in one of the person's tables, by its name.
    Row(String),
    /// A page that says something else than it did.
    Page(String),
}

impl When {
    /// What happened, as `main` can take it: its type, and what that is in words.
    pub fn hands(&self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            When::Time(_) => return None,
            When::Mail => ("Email", "the email"),
            When::File(_) => ("Text", "where the file is"),
            When::Row(_) => ("Data", "the row"),
            When::Page(_) => ("Text", "what the page says now"),
        })
    }
    pub fn json(&self) -> String {
        let (kind, of) = match self {
            When::Time(_) => return "null".into(),
            When::Mail => ("mail", ""),
            When::File(f) => ("file", f.as_str()),
            When::Row(t) => ("row", t.as_str()),
            When::Page(p) => ("page", p.as_str()),
        };
        format!("{{\"kind\":{},\"of\":{}}}", crate::json::q(kind), crate::json::q(of))
    }
}

pub fn when(s: &str) -> Option<When> {
    // Names and addresses keep their capitals. The words around them don't matter.
    let low = s.to_ascii_lowercase();
    let around = |a: &str, b: &str| {
        let x = s.get(a.len()..s.len().checked_sub(b.len())?)?;
        (low.starts_with(a) && low.ends_with(b) && !x.is_empty() && x.trim() == x && x.len() <= 200 && !x.contains(['"', '\n', '\r'])).then(|| x.to_string())
    };
    if let Some(f) = around("when a file is added to ", "") {
        let f = f.trim_end_matches('/').to_string();
        return f.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && !p.contains(['\\', ':'])).then_some(When::File(f));
    }
    if let Some(t) = around("when a row is added to ", "") {
        return Some(When::Row(t));
    }
    if let Some(p) = around("when ", " changes") {
        return (site_of(&p).is_some() && !p.contains(' ')).then_some(When::Page(p));
    }
    let v: Vec<&str> = low.split(' ').collect();
    let time = |t: &str| {
        let (h, m) = t.split_once(':')?;
        let (h, m) = (h.parse::<u32>().ok()?, if m.len() == 2 { m.parse::<u32>().ok()? } else { return None });
        (h < 24 && m < 60).then_some((h, m))
    };
    let days = [("day", "*"), ("weekday", "1-5"), ("monday", "1"), ("tuesday", "2"), ("wednesday", "3"), ("thursday", "4"), ("friday", "5"), ("saturday", "6"), ("sunday", "0")];
    match v.as_slice() {
        ["every", "hour"] => Some(When::Time("0 * * * *".into())),
        ["when", "mail", "arrives"] => Some(When::Mail),
        ["every", d, "at", t] => {
            let (h, m) = time(t)?;
            let d = days.iter().find(|x| x.0 == *d)?.1;
            Some(When::Time(format!("{} {} * * {}", m, h, d)))
        }
        _ => None,
    }
}

fn plain_site(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && s.split('.').all(|p| !p.is_empty())
}

/// The website in an address. Only https addresses count.
pub fn site_of(url: &str) -> Option<String> {
    let r = url.trim().strip_prefix("https://")?;
    let h = r.split(['/', '?', '#']).next().unwrap_or("").to_lowercase();
    if !h.contains('.') || !plain_site(&h) { None } else { Some(h) }
}

/// Names are people's, so capitals don't count.
pub fn helper_ok(who: &str, helpers: &[String]) -> bool {
    helpers.iter().any(|h| h.to_lowercase() == who.trim().to_lowercase())
}

/// A name that can stand on an install card and only be read as a name.
fn plain_name(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 40 && s.trim() == s && !s.contains("  ")
        && s.chars().all(|c| c.is_alphanumeric() || " .-_'’".contains(c)) && s.chars().any(|c| c.is_alphanumeric())
}

/// A file or folder, written plainly enough to put in the install question.
fn plain_path(p: &str) -> bool {
    p.len() <= 120 && !p.split('/').any(|x| x.is_empty() || x == "." || x == "..") && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | ' ')) && p.trim() == p
}

pub fn site_ok(host: &str, sites: &[String]) -> bool {
    sites.iter().any(|s| { let s = s.to_lowercase(); host == s || host.ends_with(&format!(".{}", s)) })
}

pub const BUILTINS: &[&str] = &["print", "parse_money", "parse_int", "float", "round"];

impl Checker {
    pub fn new() -> Self {
        Checker {
            types: HashMap::new(),
            caps: HashMap::new(),
            fns: HashMap::new(),
            agent_fns: HashMap::new(),
            agent_uses: HashMap::new(),
            agent_sites: HashMap::new(),
            agent_helpers: HashMap::new(),
            agent_team: HashMap::new(),
            enums: HashMap::new(),
            errors: Vec::new(),
        }
    }

    fn err(&mut self, d: Diag) {
        // One problem per line is plenty; later ones are often the same mistake.
        // And nobody reads past the first twenty.
        if self.errors.len() < 20 && !self.errors.iter().any(|e| e.span.file == d.span.file && e.span.start == d.span.start) {
            self.errors.push(d);
        }
    }

    fn resolve(&mut self, t: &TypeExpr) -> Ty {
        match t {
            TypeExpr::List(inner, _) => Ty::List(Box::new(self.resolve(inner))),
            TypeExpr::Map(k, v, _) => {
                let kt = self.resolve(k);
                if !matches!(kt, Ty::Text | Ty::Int | Ty::Unknown) {
                    self.err(Diag::new(format!("A map looks things up by Text or Int, not {}.", kt), k.span()));
                }
                Ty::Map(Box::new(kt), Box::new(self.resolve(v)))
            }
            TypeExpr::Named(n, s) => match n.as_str() {
                "Int" => Ty::Int,
                "Float" => Ty::Float,
                "Text" => Ty::Text,
                "Bool" => Ty::Bool,
                "Money" => Ty::Money,
                "Nothing" => Ty::Nothing,
                "Data" => Ty::Data,
                "String" => {
                    self.err(Diag::new("Astac calls this type Text.", *s).help("Write Text instead of String."));
                    Ty::Text
                }
                _ if self.types.contains_key(n) => Ty::Record(n.clone()),
                _ if self.enums.contains_key(n) => Ty::Enum(n.clone()),
                _ => {
                    self.err(Diag::new(format!("There's no type called {}.", n), *s).help(match n.as_str() {
                        "Date" | "Day" => "A day is Text, like \"2026-12-31\". Days compare and sort in order as they are.",
                        "Time" => "A time is Text, like \"09:41\". Times compare and sort in order as they are.",
                        "str" | "string" => "It's Text.",
                        "Integer" | "Number" | "int" => "A whole number is Int, and one with a part is Float.",
                        "Boolean" | "bool" => "It's Bool.",
                        _ => "Built-in types are Int, Float, Text, Bool, Money, List[…] and Map[…]. Declare your own with type Name { … } or enum Name { … }.",
                    }));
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
                self.types.insert(t.name.clone(), Default::default());
            }
        }
        for e in &prog.enums {
            if self.types.contains_key(&e.name) || self.enums.contains_key(&e.name) {
                self.err(Diag::new(format!("There's already something called {}.", e.name), e.span));
            }
            self.enums.insert(e.name.clone(), Default::default());
        }
        for e in &prog.enums {
            let mut vs: Vec<(String, Vec<Ty>)> = Vec::new();
            for (n, holds, s) in &e.variants {
                if vs.iter().any(|(v, _)| v == n) {
                    self.err(Diag::new(format!("{} already has a choice called {}.", e.name, n), *s));
                }
                let tys = holds.iter().map(|t| self.resolve(t)).collect();
                vs.push((n.clone(), tys));
            }
            if vs.is_empty() {
                self.err(Diag::new(format!("{} needs at least one choice.", e.name), e.span));
            }
            self.enums.insert(e.name.clone(), Rc::new(vs));
        }
        for p in [system, prog] {
            for t in &p.types {
                let fields: Vec<(String, Ty)> = t.fields.iter().map(|f| (f.name.clone(), self.resolve(&f.ty))).collect();
                self.types.insert(t.name.clone(), Rc::new(fields));
            }
        }
        for c in prog.caps.iter().filter(|c| !c.app) {
            self.err(Diag::new("Only LobstackOS defines capabilities.", c.span).help("For a connected app, write app instead: app slack { fn … }."));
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
        for c in prog.caps.iter().filter(|c| c.app) {
            self.app(c);
        }

        for f in &prog.fns {
            if self.fns.contains_key(&f.name) || BUILTINS.contains(&f.name.as_str()) {
                self.err(Diag::new(format!("There's already a function called {}.", f.name), f.span));
            }
            let s = self.sig_of(f, &[]);
            self.fns.insert(f.name.clone(), s);
        }
        for a in &prog.agents {
            if self.agent_fns.contains_key(&a.name) || self.types.contains_key(&a.name) || self.enums.contains_key(&a.name) || self.caps.contains_key(&a.name) {
                self.err(Diag::new(format!("There's already something called {}.", a.name), a.span));
            }
            if ["lobstack", "astac"].iter().any(|n| a.name.to_lowercase().starts_with(n)) || !a.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                self.err(Diag::new(format!("An agent can't be called {}.", a.name), a.span)
                    .help("Use plain letters and numbers, and nothing that starts with Lobstack or Astac, so nobody mistakes its questions for the system's."));
            }
            let uses: Vec<String> = a.uses.iter().map(|(n, _)| n.clone()).collect();
            self.team_and_builds(a, &uses, prog);
            for (n, s) in &a.uses {
                if n == "trial" {
                    self.err(Diag::new("trial is only for tests. An agent can't use it.", *s).help("Use it inside test \"…\" { … }."));
                }
                if !self.caps.contains_key(n) {
                    let known = self.known_caps();
                    self.err(Diag::new(format!("There's no capability called {}.", n), *s).help(format!("Available: {}.", known)));
                }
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
                // Shown on the install card, so nothing but a plain name gets through.
                if !s.contains('.') || !plain_site(s) {
                    self.err(Diag::new(format!("\"{}\" isn't a website name.", s), *sp).help("Write just the name, like \"ecb.europa.eu\". It covers everything under that name."));
                }
            }
            if let Some((n, sp)) = a.ask_limit {
                if !(1..=crate::explain::MOST_ASKS).contains(&n) {
                    self.err(Diag::new(format!("An agent can ask from 1 to {} times in one run.", crate::explain::MOST_ASKS), sp).help("To ask about a whole list at once, use ask each. It counts as one."));
                }
            }
            for (c, sp) in &a.carries {
                if c.cap == "files" {
                    if !uses.iter().any(|u| u == "files") {
                        self.err(Diag::new(format!("{} can't read files, so none can go in an address.", a.name), *sp).help("Add files to its uses line, or remove this."));
                    } else if c.path.is_empty() || !plain_path(&c.path) {
                        self.err(Diag::new(format!("\"{}\" isn't a file or folder this agent can read.", c.path), *sp).help("Name it the way files.read does, like \"cities.txt\"."));
                    }
                } else if c.cap == "start" {
                    if a.runs.as_ref().and_then(|r| when(&r.0)).is_none_or(|w| w.hands().is_none()) {
                        self.err(Diag::new("Nothing is handed to this agent when it starts.", *sp).help("start is for an agent with a runs line like \"when a row is added to Leads\"."));
                    }
                } else if !(matches!(c.cap.as_str(), "mail" | "calendar" | "code" | "helper") || prog.caps.iter().any(|x| x.app && x.name == c.cap)) {
                    self.err(Diag::new(format!("{} isn't something that can go in an address.", c.cap), *sp).help("Name a file or folder in quotes, or mail, calendar, code, helper, start, or one of its connected apps."));
                } else if !uses.iter().any(|u| *u == c.cap) {
                    self.err(Diag::new(format!("{} doesn't use {}, so nothing from it can go in an address.", a.name, c.cap), *sp).help(format!("Add {} to its uses line, or remove this.", c.cap)));
                }
            }
            let helps = uses.iter().any(|u| u == "helper");
            if helps && a.helpers.is_empty() {
                let at = a.uses.iter().find(|(n, _)| n == "helper").unwrap().1;
                self.err(Diag::new(format!("{} can ask other agents for help, but doesn't say which.", a.name), at)
                    .help("Add a line under uses, like: helpers \"Codex\", \"Claude\". People see it before they install the agent."));
            } else if !helps && !a.helpers.is_empty() {
                self.err(Diag::new("This agent lists helpers but can't ask them.", a.helpers[0].1).help("Add helper to its uses line, or remove helpers."));
            }
            for (i, (h, sp)) in a.helpers.iter().enumerate() {
                if !plain_name(h) {
                    self.err(Diag::new(format!("\"{}\" can't be an agent's name.", h), *sp).help("Write the name the agent has in Lobstack, like \"Codex\"."));
                } else if a.helpers[..i].iter().any(|x| x.0.to_lowercase() == h.to_lowercase()) {
                    self.err(Diag::new(format!("{} is on this line twice.", h), *sp));
                } else if prog.agents.iter().any(|x| x.name.to_lowercase() == h.to_lowercase()) {
                    self.err(Diag::new(format!("{} is in this program, so it isn't a helper.", h), *sp).help(format!("Put it on the team line, and hand it work with {}.run(…).", h)));
                }
            }
            self.agent_helpers.insert(a.name.clone(), a.helpers.iter().map(|h| h.0.clone()).collect());
            self.agent_sites.insert(a.name.clone(), a.sites.iter().map(|(s, _)| s.clone()).collect());
            if let Some((r, sp)) = &a.runs {
                match when(r) {
                    None => self.err(Diag::new(format!("Astac doesn't know when \"{}\" is.", r), *sp)
                        .help("Try \"every weekday at 8:00\", \"every hour\", \"when mail arrives\", \"when a file is added to invoices\", \"when a row is added to Leads\" or \"when https://ecb.europa.eu/rates changes\".")),
                    Some(w) => self.starts(a, &w, *sp),
                }
            }
            let mut m = HashMap::new();
            for f in &a.fns {
                if BUILTINS.contains(&f.name.as_str()) {
                    self.err(Diag::new(format!("There's already a function called {}.", f.name), f.span));
                }
                // A shared function calling this name would mean one thing to the checker and another to the runtime.
                if self.fns.contains_key(&f.name) && f.name != "main" {
                    self.err(Diag::new(format!("There's already a function called {} outside {}.", f.name, a.name), f.span).help("Give one of them another name."));
                }
                if m.contains_key(&f.name) {
                    self.err(Diag::new(format!("{} already has a function called {}.", a.name, f.name), f.span));
                }
                if let Some(fu) = &f.uses {
                    for (n, s) in fu {
                        if !uses.contains(n) {
                            self.err(Diag::new(format!("{} can't use {}. It was only given: {}.", a.name, n, list_or_none(&uses)), *s)
                                .help(format!("If {} really needs it, make the agent's line: uses {}. Whoever installs it sees that line.", a.name, with(&uses, n))));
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
        for t in &prog.tests {
            let mut ctx = Ctx {
                agent: None,
                fn_name: "this test".into(),
                uses: self.caps.keys().cloned().collect(),
                irreversible: false,
                asks: 0,
                loops: 0,
                test: true,
                ret: Ty::Nothing,
                scopes: vec![HashMap::new()],
            };
            self.block(&t.body, &mut ctx);
        }
        std::mem::take(&mut self.errors)
    }

    /// An agent can only hand work to agents that can touch no more than it can,
    /// and can only build agents from what its `builds` line says.
    fn team_and_builds(&mut self, a: &AgentDecl, uses: &[String], prog: &Program) {
        self.agent_team.insert(a.name.clone(), a.team.iter().map(|t| t.0.clone()).collect());
        let sites: Vec<String> = a.sites.iter().map(|s| s.0.clone()).collect();
        for (n, s) in &a.team {
            let Some(t) = prog.agents.iter().find(|x| x.name == *n) else {
                self.err(Diag::new(format!("There's no agent called {} in this program.", n), *s).help("Declare it in this file, or import the file it's in."));
                continue;
            };
            for (u, _) in &t.uses {
                if !uses.contains(u) {
                    self.err(Diag::new(format!("{} can't be on {}'s team, because it uses {} and {} can't.", n, a.name, u, a.name), *s)
                        .help(format!("An agent never hands out more than it has. Add {} to {}'s uses line, where people see it before they install it.", u, a.name)));
                }
            }
            for (site, _) in &t.sites {
                if !site_ok(&site.to_lowercase(), &sites) {
                    self.err(Diag::new(format!("{} can't be on {}'s team, because it opens {} and {} can't.", n, a.name, site, a.name), *s)
                        .help(format!("Add \"{}\" to {}'s sites line.", site, a.name)));
                }
            }
            for (c, _) in t.carries.iter().filter(|c| !a.carries.iter().any(|x| crate::explain::covers(&x.0, &c.0))) {
                self.err(Diag::new(format!("{} can't be on {}'s team, because it can put {} in the addresses it opens on {} and {} can't.", n, a.name, crate::explain::carried(c), c.site, a.name), *s)
                    .help(format!("Add the same words after with on {}'s sites line, where people see them before they install it.", a.name)));
            }
            let helpers: Vec<String> = a.helpers.iter().map(|h| h.0.clone()).collect();
            for (h, _) in t.helpers.iter().filter(|h| !helper_ok(&h.0, &helpers)) {
                self.err(Diag::new(format!("{} can't be on {}'s team, because it asks {} for help and {} can't.", n, a.name, h, a.name), *s)
                    .help(format!("Add \"{}\" to {}'s helpers line.", h, a.name)));
            }
            // Does the work ever come back around to this agent?
            let mut seen: Vec<&str> = vec![];
            let mut next: Vec<&str> = vec![n];
            while let Some(x) = next.pop() {
                if x == a.name {
                    self.err(Diag::new(format!("{} and {} hand work to each other, so it could go round forever.", a.name, n), *s));
                    break;
                }
                if !seen.contains(&x) {
                    seen.push(x);
                    if let Some(d) = prog.agents.iter().find(|d| d.name == x) {
                        next.extend(d.team.iter().map(|t| t.0.as_str()));
                    }
                }
            }
        }
        if crate::explain::powers(prog, a).declined {
            for (u, s) in uses.iter().zip(a.uses.iter().map(|u| u.1)).filter(|(u, _)| !crate::explain::QUIET.contains(&u.as_str())) {
                self.err(Diag::new(format!("{} reads what a person said no to, so it can't also use {}.", a.name, u), s)
                    .help(format!("That's for learning from, and never leaves. Such an agent can only use {}.", crate::explain::QUIET.join(", "))));
            }
            if let Some((_, s)) = a.builds.first() {
                self.err(Diag::new(format!("{} reads what a person said no to, so it can't also build new agents.", a.name), *s).help("Remove its builds line. It can still improve agents that are here."));
            }
        }
        if let Some((_, s)) = a.builds.first() {
            if !uses.iter().any(|u| u == "workshop") {
                self.err(Diag::new("This agent says what it builds with, but can't use the workshop.", *s).help("Add workshop to its uses line, or remove builds."));
            }
        }
        for (n, s) in &a.builds {
            if n == "workshop" || n == "trial" {
                self.err(Diag::new(format!("An agent can't give {} to the agents it builds.", n), *s).help("Only a person can install an agent that builds agents."));
            } else if !self.caps.contains_key(n) {
                let known = self.known_caps();
                self.err(Diag::new(format!("There's no capability called {}.", n), *s).help(format!("Available: {}.", known)));
            }
        }
    }

    /// What starts an agent has to be something it can see, and `main` takes what happened or nothing.
    fn starts(&mut self, a: &AgentDecl, w: &When, at: Span) {
        let needs = match w {
            When::File(_) => Some("files"),
            When::Page(_) => Some("web"),
            When::Mail => Some("mail"),
            _ => None,
        };
        if let Some(c) = needs.filter(|c| !a.uses.iter().any(|u| u.0 == *c)) {
            self.err(Diag::new(format!("{} starts on something it can't see, because it doesn't use {}.", a.name, c), at).help(format!("Add {} to its uses line.", c)));
        }
        if let When::Page(p) = w {
            let sites: Vec<String> = a.sites.iter().map(|s| s.0.clone()).collect();
            if needs.is_some() && !site_of(p).is_some_and(|h| site_ok(&h, &sites)) {
                self.err(Diag::new("The page this agent starts on isn't on one of its sites.", at).help("Add the website to its sites line."));
            }
        }
        let Some(main) = a.fns.iter().find(|f| f.name == "main") else { return };
        let Some((ty, words)) = w.hands() else { return };
        match main.params.as_slice() {
            [] => {}
            [p] => {
                let t = self.resolve(&p.ty);
                if t != Ty::Unknown && t.to_string() != ty {
                    self.err(Diag::new(format!("What starts this agent is {}, so main takes it as {}, not {}.", words, ty, t), p.span));
                }
            }
            [_, p, ..] => self.err(Diag::new(format!("Nobody is there to give {} when this agent starts by itself.", p.name), p.span).help(format!("main can take one thing: {}, as {}.", words, ty))),
        }
    }

    /// A connected app and the actions this program uses. Lobstack compares them with the real app when it's installed.
    fn app(&mut self, c: &CapDecl) {
        if self.caps.contains_key(&c.name) {
            self.err(Diag::new(format!("There's already something called {} here.", c.name), c.span));
            return;
        }
        if c.ops.is_empty() {
            self.err(Diag::new(format!("{} needs at least one action.", c.name), c.span).help("List the ones this program uses, like: fn list_channels() -> Data."));
        }
        let mut ops: HashMap<String, Sig> = HashMap::new();
        for o in &c.ops {
            let params: Vec<(String, Ty)> = o.params.iter().map(|p| (p.name.clone(), self.resolve(&p.ty))).collect();
            for (p, (_, t)) in o.params.iter().zip(&params) {
                if !self.sendable(t, 0) {
                    self.err(Diag::new(format!("{} can't be sent to an app.", t), p.span).help("Use Text, Int, Float, Bool, Data, a type of your own made of those, or a List or Map of them."));
                }
            }
            let ret = o.ret.as_ref().map(|t| self.resolve(t)).unwrap_or(Ty::Nothing);
            if !matches!(ret, Ty::Data | Ty::Text | Ty::Nothing | Ty::Unknown) {
                self.err(Diag::new(format!("{}.{} can't promise {}, because the app decides what it sends.", c.name, o.name, ret), o.span).help("Give back Data and look up the parts you need, or Text for all of it as it came."));
            }
            if ops.contains_key(&o.name) {
                self.err(Diag::new(format!("{} already has an action called {}.", c.name, o.name), o.span));
            }
            ops.insert(o.name.clone(), Sig { params, ret, irreversible: o.irreversible, uses: vec![c.name.clone()] });
        }
        self.caps.insert(c.name.clone(), ops);
    }

    fn sendable(&self, t: &Ty, depth: usize) -> bool {
        match t {
            Ty::Text | Ty::Int | Ty::Float | Ty::Bool | Ty::Data | Ty::Unknown => true,
            Ty::List(x) => self.sendable(x, depth + 1),
            Ty::Map(k, v) => **k == Ty::Text && self.sendable(v, depth + 1),
            Ty::Record(n) => depth < 8 && self.types.get(n).is_some_and(|f| f.iter().all(|x| self.sendable(&x.1, depth + 1))),
            _ => false,
        }
    }

    fn known_caps(&self) -> String {
        let mut v: Vec<_> = self.caps.keys().filter(|k| *k != "trial").cloned().collect();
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
        let in_agent = agent.is_some();
        let mut ctx = Ctx {
            agent,
            fn_name: f.name.clone(),
            uses: sig.uses.iter().cloned().collect(),
            irreversible: sig.irreversible,
            asks: 0,
            loops: 0,
            test: false,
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
        if f.name == "main" && !in_agent && (!sig.params.is_empty() || sig.ret != Ty::Nothing) {
            self.err(Diag::new("main takes nothing and gives nothing back: fn main() { … }", f.span)
                .help("An agent's main can take values and give one back, so other agents can hand it work."));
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
                let before = self.errors.len();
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
                        if got == Ty::Unknown && self.errors.len() == before {
                            self.err(Diag::new(format!("Astac can't tell what {} would be.", name), value.span()).help(format!("Say the type: let {}: Text = …", name)));
                        }
                        if got != Ty::Unknown && has_unknown(&got) {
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
                if self.is_answer(target, ctx) {
                    self.err(Diag::new("This is worked out from the value, so it can't be set.", target.span()));
                }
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
                // Nothing after this runs, so it fits wherever a value is expected.
                Ty::Unknown
            }
            Stmt::Break(s) | Stmt::Continue(s) => {
                if ctx.loops == 0 {
                    self.err(Diag::new("This only makes sense inside a loop.", *s));
                }
                Ty::Unknown
            }
            Stmt::Expect(e, s) => {
                if !ctx.test {
                    self.err(Diag::new("expect is only for tests.", *s).help("Put it inside test \"…\" { … }."));
                }
                let t = self.expr(e, ctx);
                if t != Ty::Bool && t != Ty::Unknown {
                    self.err(Diag::new(format!("expect needs a yes/no (Bool), but this is {}.", t), e.span()).help("For example: expect total == $45"));
                }
                Ty::Nothing
            }
            Stmt::ExpectStop { words, body, span } => {
                if !ctx.test {
                    self.err(Diag::new("expect is only for tests.", *span).help("Put it inside test \"…\" { … }."));
                }
                self.expr(words, ctx);
                self.block(body, ctx);
                Ty::Nothing
            }
            Stmt::While { cond, body, .. } => {
                let c = self.expr(cond, ctx);
                if c != Ty::Bool {
                    self.err(Diag::new(format!("while needs a yes/no (Bool) condition, but this is {}.", c), cond.span()));
                }
                ctx.loops += 1;
                self.block(body, ctx);
                ctx.loops -= 1;
                Ty::Nothing
            }
            Stmt::For { var, iter, body, .. } => {
                let it = self.expr(iter, ctx);
                let item = match it {
                    Ty::List(t) => *t,
                    Ty::Unknown => Ty::Unknown,
                    _ if matches!(iter, Expr::Ident(n, _) if n == crate::parser::FROM) => Ty::Unknown,
                    other => {
                        self.err(Diag::new(format!("for goes through a list, but this is {}.", other), iter.span()));
                        Ty::Unknown
                    }
                };
                ctx.scopes.push(HashMap::new());
                ctx.declare(var, item, false);
                ctx.loops += 1;
                self.block(body, ctx);
                ctx.loops -= 1;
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
                    if fits(&t, &it_t) {
                        t = join(t, it_t);
                    } else {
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
                } else if self.agent_fns.contains_key(n) {
                    self.err(Diag::new(format!("{} is an agent. Hand it work with {}.run(…).", n, n), *s));
                } else if let Some(v) = self.enums.get(n).and_then(|v| v.first()).map(|v| v.0.clone()) {
                    self.err(Diag::new(format!("{} is an enum. Pick one of its choices, like {}.{}.", n, n, v), *s));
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
                            .help(format!("Its fields are: {}.", decl.iter().map(|(n, _)| n.as_str()).take(12).collect::<Vec<_>>().join(", ")))),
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
                    if ctx.lookup(n).is_none() && self.enums.contains_key(n) {
                        return self.variant(n, f, None, *s, ctx);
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
                                    .help(format!("Its fields are: {}.", decl.iter().map(|(n, _)| n.as_str()).take(12).collect::<Vec<_>>().join(", "))));
                                Ty::Unknown
                            }
                        }
                    }
                    Ty::Unknown => Ty::Unknown,
                    // A plain question about a value reads the same with or without the ( ).
                    _ if plain_question(f) => self.method(&ot, obj, f, &[], *s, ctx),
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
            Expr::Call { callee, bang, args, span, empty } => {
                let t = self.call(callee, *bang, args, *span, ctx);
                if matches!(&**callee, Expr::Field(_, m, _) if m == "sum") {
                    empty.set(match t {
                        Ty::Money => Zero::Money,
                        Ty::Float => Zero::Float,
                        _ => Zero::Int,
                    });
                }
                t
            }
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
                            } else if matches!((&lt, &rt), (Ty::Money, Ty::Int) | (Ty::Int, Ty::Money)) {
                                d = d.help("To turn a number into money, multiply: days * $1 is that many dollars, and cents * $0.01 that many cents.");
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
                        if fits(&tt, &et) { join(tt, et) } else { Ty::Nothing }
                    }
                    None => Ty::Nothing,
                }
            }
            Expr::Block(b) => self.block(b, ctx),
            Expr::Or { try_, other, span } => {
                let t = self.expr(try_, ctx);
                let o = self.expr(other, ctx);
                let outside = self.may_miss(try_, ctx);
                if !outside {
                    self.err(Diag::new("else after a call is for things that might not work out, like web.read(…), files.read(…) or prices.get(…).", *span)
                        .help("A ! action that's refused already stops at ask, so it doesn't take an else."));
                } else if !fits(&t, &o) {
                    let mut d = Diag::new(format!("This gives {}, but the else gives {}.", t, o), other.span());
                    if matches!(&**other, Expr::Block(_)) {
                        d = d.help(format!("End it with a {} to use instead, or leave with return, break or continue.", t));
                    }
                    self.err(d);
                    return t;
                }
                join(t, o)
            }
            Expr::NewMap(k, v, s) => self.resolve(&TypeExpr::Map(Box::new(k.clone()), Box::new(v.clone()), *s)),
            Expr::Match { subject, arms, els, span } => self.match_(subject, arms, els.as_ref(), *span, ctx),
            Expr::Ask { each, question, then, els, why, .. } => {
                let loops = ctx.loops;
                if let Some((var, iter)) = each {
                    let item = match self.expr(iter, ctx) {
                        Ty::List(t) => *t,
                        Ty::Unknown => Ty::Unknown,
                        other => {
                            self.err(Diag::new(format!("ask each goes through a list, but this is {}.", other), iter.span()));
                            Ty::Unknown
                        }
                    };
                    ctx.scopes.push(HashMap::new());
                    ctx.declare(var, item, false);
                    ctx.loops += 1;
                }
                let q = self.expr(question, ctx);
                if q != Ty::Text && q != Ty::Unknown {
                    self.err(Diag::new(format!("ask needs a question in Text, but this is {}.", q), question.span()));
                }
                ctx.asks += 1;
                let tt = self.block(then, ctx);
                ctx.asks -= 1;
                let gives = match els {
                    Some(b) => {
                        ctx.scopes.push(HashMap::new());
                        if let Some(w) = why {
                            ctx.declare(w, Ty::Text, false);
                        }
                        let et = self.block(b, ctx);
                        ctx.scopes.pop();
                        if fits(&tt, &et) { join(tt, et) } else { Ty::Nothing }
                    }
                    None => Ty::Nothing,
                };
                if each.is_some() {
                    ctx.scopes.pop();
                    ctx.loops = loops;
                    return Ty::Nothing;
                }
                gives
            }
        }
    }

    /// Whether a call, or anything it's called on, might not work out:
    /// `files.list("a")`, and so `files.list("a").sort()` too.
    fn may_miss(&self, e: &Expr, ctx: &Ctx) -> bool {
        let Expr::Call { callee, bang: false, .. } = e else { return false };
        match &**callee {
            Expr::Ident(n, _) => n == "parse_money" || n == "parse_int",
            Expr::Field(on, m, _) => {
                let own = match &**on {
                    Expr::Ident(n, _) if ctx.lookup(n).is_none() => self.caps.contains_key(n) || (m == "run" && self.agent_fns.contains_key(n)),
                    _ => false,
                };
                own || matches!(m.as_str(), "get" | "first" | "last" | "text" | "int" | "float" | "bool" | "list" | "items") || self.may_miss(on, ctx)
            }
            _ => false,
        }
    }

    /// `Kind.Invoice($45)` or `Kind.Question`.
    fn variant(&mut self, en: &str, v: &str, args: Option<&[Expr]>, span: Span, ctx: &mut Ctx) -> Ty {
        let all = self.enums[en].clone();
        let Some((_, holds)) = all.iter().find(|(n, _)| n == v) else {
            self.err(Diag::new(format!("{} has no choice called {}.", en, v), span)
                .help(format!("Its choices are: {}.", all.iter().map(|(n, _)| n.as_str()).take(12).collect::<Vec<_>>().join(", "))));
            return Ty::Enum(en.into());
        };
        let params: Vec<(String, Ty)> = holds.iter().enumerate().map(|(i, t)| (format!("value {}", i + 1), t.clone())).collect();
        match args {
            None if !holds.is_empty() => self.err(Diag::new(format!("{}.{} holds {}. Put it in ( ).", en, v,
                holds.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", ")), span)),
            None => {}
            Some(a) if holds.is_empty() => {
                for x in a {
                    self.expr(x, ctx);
                }
                self.err(Diag::new(format!("{}.{} holds nothing, so it takes no ( ).", en, v), span));
            }
            Some(a) => self.check_args(&format!("{}.{}", en, v), &params, a, span, ctx),
        }
        Ty::Enum(en.into())
    }

    fn match_(&mut self, subject: &Expr, arms: &[Arm], els: Option<&Block>, span: Span, ctx: &mut Ctx) -> Ty {
        let st = self.expr(subject, ctx);
        let choices = match &st {
            Ty::Enum(n) => Some(self.enums[n].clone()),
            Ty::Text | Ty::Int | Ty::Money | Ty::Bool | Ty::Unknown => None,
            other => {
                self.err(Diag::new(format!("match works on an enum, Text, Int, Money or Bool, but this is {}.", other), subject.span()));
                None
            }
        };
        let mut seen: Vec<String> = Vec::new();
        let mut out: Option<Ty> = None;
        for a in arms {
            let mut scope = HashMap::new();
            let key = match &a.pat {
                Pat::Variant(v, names) => {
                    match &choices {
                        Some(cs) => match cs.iter().find(|(n, _)| n == v) {
                            Some((_, holds)) => {
                                if names.len() != holds.len() {
                                    self.err(Diag::new(format!("{} holds {} value{}, but this names {}.", v, holds.len(), if holds.len() == 1 { "" } else { "s" }, names.len()), a.span));
                                }
                                for (n, t) in names.iter().zip(holds) {
                                    scope.insert(n.clone(), (t.clone(), false));
                                }
                            }
                            None => self.err(Diag::new(format!("{} has no choice called {}.", st, v), a.span)
                                .help(format!("Its choices are: {}.", cs.iter().map(|(n, _)| n.as_str()).take(12).collect::<Vec<_>>().join(", ")))),
                        },
                        None if st != Ty::Unknown => self.err(Diag::new(format!("This is matching {}, so compare it with a value, like \"paid\" {{ … }}.", st), a.span)),
                        None => {}
                    }
                    v.clone()
                }
                Pat::Is(e) => {
                    let plain = match e {
                        Expr::Text(segs, _) => segs.iter().all(|s| matches!(s, TextSeg::Lit(_))),
                        Expr::Int(..) | Expr::Money(..) | Expr::Bool(..) => true,
                        Expr::Un(UnOp::Neg, x, _) => matches!(**x, Expr::Int(..) | Expr::Money(..)),
                        _ => false,
                    };
                    let t = self.expr(e, ctx);
                    if !plain {
                        self.err(Diag::new("match compares with plain values only.", e.span()).help("Use if for anything that has to be worked out."));
                    } else if choices.is_some() || !fits(&st, &t) {
                        self.err(Diag::new(format!("This is matching {}, but this value is {}.", st, t), e.span()));
                    }
                    lit_key(e)
                }
            };
            if seen.contains(&key) {
                self.err(Diag::new("This case is already covered above.", a.span));
            }
            seen.push(key);
            ctx.scopes.push(scope);
            let t = self.block(&a.body, ctx);
            ctx.scopes.pop();
            out = Some(match out {
                None => t,
                Some(o) if fits(&o, &t) => join(o, t),
                Some(_) => Ty::Nothing,
            });
        }
        match els {
            Some(b) => {
                let t = self.block(b, ctx);
                out = Some(match out {
                    None => t,
                    Some(o) if fits(&o, &t) => join(o, t),
                    Some(_) => Ty::Nothing,
                });
            }
            None => match &choices {
                Some(cs) => {
                    let left: Vec<&str> = cs.iter().map(|(n, _)| n.as_str()).filter(|n| !seen.iter().any(|s| s == n)).collect();
                    if !left.is_empty() {
                        self.err(Diag::new(format!("This match doesn't say what to do for: {}.", left.iter().take(12).copied().collect::<Vec<_>>().join(", ")), span).help("Add a case for each one, or an else { … }."));
                    }
                }
                None if st == Ty::Bool && seen.len() == 2 => {}
                None if st == Ty::Unknown => {}
                None => self.err(Diag::new("This match needs an else { … }, for when nothing above fits.", span)),
            },
        }
        out.unwrap_or(Ty::Nothing)
    }

    /// `Research.run("…")`: one agent hands work to another.
    fn hand_work(&mut self, to: &str, op: &str, bang: bool, args: &[Expr], span: Span, ctx: &mut Ctx) -> Ty {
        if op != "run" || bang {
            self.err(Diag::new(format!("Hand work to {} with {}.run(…).", to, to), span));
        }
        let sig = self.agent_fns[to].get("main").cloned();
        match &ctx.agent {
            Some(a) => {
                if !self.agent_team.get(a).is_some_and(|t| t.iter().any(|x| x == to)) {
                    self.err(Diag::new(format!("{} isn't on {}'s team.", to, a), span).help(format!("Add a line under uses: team {}", to)));
                }
                let missing: Vec<String> = self.agent_uses[to].iter().filter(|u| !ctx.uses.contains(*u)).cloned().collect();
                if !missing.is_empty() && missing.iter().all(|m| self.agent_uses[a].contains(m)) {
                    self.err(Diag::new(format!("{} uses {}, but {} doesn't list it.", to, missing.join(", "), ctx.who()), span));
                }
            }
            None if !ctx.test => self.err(Diag::new("Only an agent can hand work to another agent.", span)),
            None => {}
        }
        let Some(sig) = sig else { return Ty::Unknown };
        self.check_args(&format!("{}.run", to), &sig.params, args, span, ctx);
        sig.ret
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
                        .help(format!("If {} really needs it, make the agent's line: uses {}. Whoever installs it sees that line.", a, with(&self.agent_uses[a], u))),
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
                    "parse_int" => {
                        self.check_args("parse_int", &[("text".into(), Ty::Text)], args, span, ctx);
                        return Ty::Int;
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
                    if let Some(h) = habit(&crate::diag::bare(n)) {
                        d = d.help(h);
                    } else if let Some(h) = self.similar(n, ctx) {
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
                            if cap == "helper" {
                                self.helper(args.first(), ctx);
                            }
                            return sig.ret;
                        }
                        if self.agent_fns.contains_key(cap) {
                            return self.hand_work(cap, m, bang, args, span, ctx);
                        }
                        if self.enums.contains_key(cap) {
                            return self.variant(cap, m, Some(args), span, ctx);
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

    /// So is the name of a helper.
    fn helper(&mut self, a: Option<&Expr>, ctx: &Ctx) {
        let (Some(Expr::Text(segs, s)), Some(agent)) = (a, &ctx.agent) else { return };
        let [TextSeg::Lit(t)] = segs.as_slice() else { return };
        let helpers = self.agent_helpers.get(agent).cloned().unwrap_or_default();
        if !helpers.is_empty() && !helper_ok(t, &helpers) {
            self.err(Diag::new(format!("{} isn't one of {}'s helpers.", t, agent), *s)
                .help(format!("It can ask: {}. Add \"{}\" to its helpers line if it really needs it.", helpers.join(", "), t)));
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
        if matches!(obj, Expr::Ident(n, _) if n == crate::parser::FROM) && !matches!(ot, Ty::List(_) | Ty::Unknown) {
            self.err(Diag::new(format!("filter keeps some of a list, but this is {}.", ot), obj.span()));
            return Ty::List(Box::new(Ty::Unknown));
        }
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
                self.needs_var("push changes the list, so it needs a list made with var.", obj, ctx);
                (vec![t("item", (**i).clone())], Ty::Nothing)
            }
            (Ty::List(i), "sum") if matches!(**i, Ty::Int | Ty::Float | Ty::Money) => (vec![], (**i).clone()),
            (Ty::List(i), "join") if **i == Ty::Text => (vec![t("between", Ty::Text)], Ty::Text),
            (Ty::List(i), "first") | (Ty::List(i), "last") => (vec![], (**i).clone()),
            (Ty::List(_), "reverse") => (vec![], ot.clone()),
            (Ty::List(_), "take" | "drop") => (vec![t("count", Ty::Int)], ot.clone()),
            (Ty::List(_), "unique") => (vec![], ot.clone()),
            (Ty::List(i), "sort") if matches!(**i, Ty::Int | Ty::Float | Ty::Money | Ty::Text) => (vec![], ot.clone()),
            (Ty::List(i), "sort_by") if matches!(**i, Ty::Record(_)) => {
                let Ty::Record(r) = &**i else { unreachable!() };
                let ok: Vec<String> = self.types[r].iter().filter(|(_, t)| matches!(t, Ty::Int | Ty::Float | Ty::Money | Ty::Text)).map(|(n, _)| n.clone()).collect();
                match args.first() {
                    Some(Expr::Text(segs, _)) if matches!(segs.as_slice(), [TextSeg::Lit(f)] if ok.contains(f)) => {}
                    Some(a) => self.err(Diag::new(format!("sort_by needs the name of one of {}'s fields, in quotes.", r), a.span()).help(format!("It can sort by: {}.", ok.join(", ")))),
                    None => {}
                }
                (vec![t("field", Ty::Text)], ot.clone())
            }
            (Ty::Data, "get") => (vec![t("name", Ty::Text)], Ty::Data),
            (Ty::Data, "text") => (vec![t("name", Ty::Text)], Ty::Text),
            (Ty::Data, "int") => (vec![t("name", Ty::Text)], Ty::Int),
            (Ty::Data, "float") => (vec![t("name", Ty::Text)], Ty::Float),
            (Ty::Data, "bool") => (vec![t("name", Ty::Text)], Ty::Bool),
            (Ty::Data, "list") => (vec![t("name", Ty::Text)], Ty::List(Box::new(Ty::Data))),
            (Ty::Data, "has") => (vec![t("name", Ty::Text)], Ty::Bool),
            (Ty::Data, "items") => (vec![], Ty::List(Box::new(Ty::Data))),
            (Ty::Data, "names") => (vec![], Ty::List(Box::new(Ty::Text))),
            (Ty::Data, "words") => (vec![], Ty::Text),
            (Ty::Map(k, v), "get") => (vec![t("name", (**k).clone())], (**v).clone()),
            (Ty::Map(k, _), "has") => (vec![t("name", (**k).clone())], Ty::Bool),
            (Ty::Map(k, v), "set") => {
                self.needs_var("set changes the map, so it needs a map made with var.", obj, ctx);
                (vec![t("name", (**k).clone()), t("value", (**v).clone())], Ty::Nothing)
            }
            (Ty::Map(k, _), "remove") => {
                self.needs_var("remove changes the map, so it needs a map made with var.", obj, ctx);
                (vec![t("name", (**k).clone())], Ty::Nothing)
            }
            (Ty::Map(k, _), "names") => (vec![], Ty::List(k.clone())),
            (Ty::Map(_, v), "values") => (vec![], Ty::List(v.clone())),
            (Ty::Map(..), "len") => (vec![], Ty::Int),
            (Ty::Map(..), "is_empty") => (vec![], Ty::Bool),
            (Ty::Text, "replace") => (vec![t("from", Ty::Text), t("to", Ty::Text)], Ty::Text),
            (Ty::Text, "take" | "drop") => (vec![t("count", Ty::Int)], Ty::Text),
            (Ty::Text, "contains") | (Ty::Text, "starts_with") | (Ty::Text, "ends_with") => (vec![t("text", Ty::Text)], Ty::Bool),
            (Ty::Text, "upper") | (Ty::Text, "lower") | (Ty::Text, "trim") => (vec![], Ty::Text),
            (Ty::Text, "lines") => (vec![], Ty::List(Box::new(Ty::Text))),
            (Ty::Text, "split") => (vec![t("by", Ty::Text)], Ty::List(Box::new(Ty::Text))),
            _ => {
                let have = match ot {
                    Ty::List(i) if matches!(**i, Ty::Int | Ty::Float | Ty::Money) => "len, is_empty, contains, push, first, last, take, drop, filter, reverse, unique, sort, sum",
                    Ty::List(i) if **i == Ty::Text => "len, is_empty, contains, push, first, last, take, drop, filter, reverse, unique, sort, join",
                    Ty::List(i) if matches!(**i, Ty::Record(_)) => "len, is_empty, contains, push, first, last, take, drop, filter, reverse, unique, sort_by",
                    Ty::List(_) => "len, is_empty, contains, push, first, last, take, drop, filter, reverse, unique",
                    Ty::Map(..) => "get, set, has, remove, names, values, len, is_empty",
                    Ty::Text => "len, is_empty, contains, starts_with, ends_with, upper, lower, trim, lines, split, replace, take, drop",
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

    /// `names.sort` is a new list, not a place inside names, so nothing can be put into it.
    fn is_answer(&mut self, e: &Expr, ctx: &mut Ctx) -> bool {
        match e {
            Expr::Field(o, f, _) => {
                let told = self.errors.len();
                let t = self.expr(o, ctx);
                self.errors.truncate(told);
                (plain_question(f) && !matches!(t, Ty::Record(_) | Ty::Unknown)) || self.is_answer(o, ctx)
            }
            Expr::Index(o, _, _) => self.is_answer(o, ctx),
            _ => false,
        }
    }

    fn needs_var(&mut self, why: &str, obj: &Expr, ctx: &mut Ctx) {
        let changes = assign_root(obj).map(|(n, _)| ctx.lookup(&n).map(|v| v.1).unwrap_or(false)) == Some(true);
        if !changes || self.is_answer(obj, ctx) {
            self.err(Diag::new(why, obj.span()));
        }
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

fn lit_key(e: &Expr) -> String {
    match e {
        Expr::Text(segs, _) => segs.iter().map(|s| if let TextSeg::Lit(l) = s { format!("t{}", l) } else { String::new() }).collect(),
        Expr::Int(n, _) => format!("i{}", n),
        Expr::Money(n, _) => format!("m{}", n),
        Expr::Bool(b, _) => format!("b{}", b),
        Expr::Un(_, x, _) => format!("-{}", lit_key(x)),
        _ => String::new(),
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

/// The uses line with one more on it.
fn with(uses: &[String], more: &str) -> String {
    uses.iter().map(|u| u.as_str()).chain([more]).collect::<Vec<_>>().join(", ")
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

/// Actions that take nothing, change nothing and always work out, so `name.len` can stand for `name.len()`.
fn plain_question(m: &str) -> bool {
    matches!(m, "len" | "is_empty" | "upper" | "lower" | "trim" | "lines" | "sort" | "reverse" | "unique" | "names" | "values")
}

/// What to write in Astac for a function other languages have. People and models both reach for these.
fn habit(name: &str) -> Option<&'static str> {
    Some(match name {
        "today" | "now" | "date" => "Put clock on the uses line and call clock.today() or clock.time().",
        "max" | "min" => "Compare them yourself: if a > b { a } else { b }.",
        "len" | "length" | "count" | "size" => "It comes after the value: names.len().",
        "str" | "string" | "to_text" | "to_string" | "text" | "format" => "Put the value in text: \"{x}\".",
        "int" | "parse_number" => "To read a number from text, write parse_int(text) else 0.",
        "tell" | "notify" => "Put notify on the uses line and call notify.tell(text).",
        "Map" => "A new map is Map[Text, Int], with the types you need and nothing after it.",
        "List" => "An empty list is [], with its type on the variable: var names: List[Text] = [].",
        "field" | "between" | "code_in" | "real_lines" => "It comes with Astac, but has to be asked for. Put this line at the top: import \"astac/text\"",
        "mark" | "best_of" => "It comes with Astac, but has to be asked for. Put this line at the top: import \"astac/judge\"",
        "write_agent" | "improve_agent" | "improve_on_past" => "It comes with Astac, but has to be asked for. Put this line at the top: import \"astac/build\"",
        "sum" | "sort" | "reverse" | "join" | "unique" => "It comes after the list, like list.sort().",
        _ => return None,
    })
}
