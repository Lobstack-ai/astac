// Says what a program can do, in plain words worked out from the code itself.
// The approval card, the install question and the Store listing all use this,
// so none of them depend on what the program says about itself.

use std::collections::{BTreeSet, HashMap};

use crate::ast::*;
use crate::check::site_ok;
use crate::interp::money;
use crate::json;

/// How many questions an agent may ask a model in one run, if it doesn't say.
pub const MODEL_LIMIT: i64 = 100;

/// Everything that can't be undone, and how a person would say it.
pub const PERMANENT: &[(&str, &str, &str)] = &[
    ("files", "write", "replace files"),
    ("files", "delete", "delete files"),
    ("mail", "send", "send email"),
    ("pay", "send", "send money"),
    ("web", "send", "send something to a website"),
    ("calendar", "invite", "invite people"),
    ("calendar", "remove", "remove events"),
    ("code", "push", "push code"),
    ("workshop", "install", "install or change an agent"),
];

pub fn permanent(cap: &str, op: &str) -> Option<&'static str> {
    PERMANENT.iter().find(|(c, o, _)| *c == cap && *o == op).map(|p| p.2)
}

fn able(cap: &str) -> &'static str {
    match cap {
        "files" => "read files and save new ones",
        "mail" => "read email",
        "pay" => "pay people",
        "web" => "open websites",
        "calendar" => "read the calendar and add events",
        "code" => "run code in a sandbox",
        "model" => "ask an AI model",
        "clock" => "see the date and time",
        "memory" => "keep notes for itself",
        "notify" => "send you notifications",
        "workshop" => "write and test agents",
        _ => "use something unknown",
    }
}

type Fns<'p> = HashMap<String, &'p FnDecl>;

struct Walk<'a, 'p> {
    own: &'a Fns<'p>,
    shared: &'a Fns<'p>,
    /// Follow ordinary calls too, not only the ones marked `!`.
    all: bool,
    /// How often each function has been looked into. Twice is enough to know it can happen more than once.
    seen: HashMap<String, u8>,
    found: Vec<(&'static str, usize)>,
}

impl<'p> Walk<'_, 'p> {
    fn add(&mut self, what: &'static str, many: bool) {
        let n = if many { 2 } else { 1 };
        match self.found.iter_mut().find(|f| f.0 == what) {
            Some(f) => f.1 += n,
            None => self.found.push((what, n)),
        }
    }
    fn block(&mut self, b: &Block, many: bool) {
        for s in &b.stmts {
            match s {
                Stmt::Let { value, .. } => self.expr(value, many),
                Stmt::Assign { target, value, .. } => {
                    self.expr(target, many);
                    self.expr(value, many);
                }
                Stmt::Return(Some(e), _) | Stmt::Expect(e, _) | Stmt::Expr(e) => self.expr(e, many),
                Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
                Stmt::While { cond, body, .. } => {
                    self.expr(cond, true);
                    self.block(body, true);
                }
                Stmt::For { iter, body, .. } => {
                    self.expr(iter, many);
                    self.block(body, true);
                }
                Stmt::ExpectStop { body, .. } => self.block(body, many),
            }
        }
    }
    fn expr(&mut self, e: &Expr, many: bool) {
        match e {
            Expr::Int(..) | Expr::Float(..) | Expr::Money(..) | Expr::Bool(..) | Expr::Ident(..) | Expr::NewMap(..) => {}
            Expr::Text(segs, _) => {
                for s in segs {
                    if let TextSeg::Expr(x) = s {
                        self.expr(x, many);
                    }
                }
            }
            Expr::List(v, _) => v.iter().for_each(|x| self.expr(x, many)),
            Expr::Record { fields, .. } => fields.iter().for_each(|f| self.expr(&f.1, many)),
            Expr::Field(o, _, _) | Expr::Un(_, o, _) => self.expr(o, many),
            Expr::Index(a, b, _) | Expr::Bin(_, a, b, _) | Expr::Range(a, b, _) => {
                self.expr(a, many);
                self.expr(b, many);
            }
            Expr::If { cond, then, els, .. } => {
                self.expr(cond, many);
                self.block(then, many);
                if let Some(e) = els {
                    self.expr(e, many);
                }
            }
            Expr::Block(b) => self.block(b, many),
            Expr::Ask { question, then, els, .. } => {
                self.expr(question, many);
                self.block(then, many);
                if let Some(b) = els {
                    self.block(b, many);
                }
            }
            Expr::Or { try_, other, .. } => {
                self.expr(try_, many);
                self.expr(other, many);
            }
            Expr::Match { subject, arms, els, .. } => {
                self.expr(subject, many);
                for a in arms {
                    self.block(&a.body, many);
                }
                if let Some(b) = els {
                    self.block(b, many);
                }
            }
            Expr::Call { callee, args, bang, .. } => {
                args.iter().for_each(|a| self.expr(a, many));
                match &**callee {
                    Expr::Field(o, m, _) => {
                        if let Expr::Ident(cap, _) = &**o {
                            if let (true, Some(what)) = (*bang, permanent(cap, m)) {
                                self.add(what, many);
                            }
                        } else {
                            self.expr(o, many);
                        }
                    }
                    Expr::Ident(n, _) if *bang || self.all => {
                        // A ! function called twice can do its part twice.
                        let times = self.seen.entry(n.clone()).or_insert(0);
                        if *times < 2 {
                            *times += 1;
                            if let Some(f) = self.own.get(n).or_else(|| self.shared.get(n)).copied() {
                                self.block(&f.body, many);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// What one yes would allow, for the approval card: "send email", "send money, more than once".
pub fn a_yes_allows(b: &Block, own: &Fns, shared: &Fns) -> Vec<String> {
    let mut w = Walk { own, shared, all: false, seen: HashMap::new(), found: vec![] };
    w.block(b, false);
    w.found.iter().map(|(s, n)| if *n > 1 { format!("{}, possibly more than once", s) } else { s.to_string() }).collect()
}

/// Everything an agent could ever do, including through its team.
#[derive(Debug, Clone, PartialEq)]
pub struct Powers {
    pub name: String,
    pub uses: Vec<String>,
    pub sites: Vec<String>,
    /// None when it can pay without a limit.
    pub spend: Option<i64>,
    pub model: i64,
    pub builds: Vec<String>,
    pub runs: Option<String>,
    pub permanent: Vec<String>,
    pub team: Vec<String>,
    pub tests: usize,
    /// What it has to be given to start: the names main takes.
    pub needs: Vec<String>,
}

/// The agent a program is for: the one that isn't on another agent's team.
pub fn lead(prog: &Program) -> Result<Option<&AgentDecl>, String> {
    let own: Vec<&AgentDecl> = prog.agents.iter().filter(|a| a.span.file == 1).collect();
    let leads: Vec<&AgentDecl> = own.iter().copied().filter(|a| !prog.agents.iter().any(|b| b.team.iter().any(|t| t.0 == a.name))).collect();
    match leads.as_slice() {
        [] => Ok(None),
        [a] => Ok(Some(a)),
        _ => Err(leads.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")),
    }
}

pub fn powers(prog: &Program, a: &AgentDecl) -> Powers {
    let shared: Fns = prog.fns.iter().map(|f| (f.name.clone(), f)).collect();
    let mut todo = vec![a.name.as_str()];
    let mut team: Vec<String> = Vec::new();
    let mut permanent: BTreeSet<String> = BTreeSet::new();
    while let Some(n) = todo.pop() {
        if team.iter().any(|t| t == n) {
            continue;
        }
        let Some(x) = prog.agents.iter().find(|x| x.name == n) else { continue };
        team.push(n.into());
        let own: Fns = x.fns.iter().map(|f| (f.name.clone(), f)).collect();
        for f in &x.fns {
            let mut w = Walk { own: &own, shared: &shared, all: true, seen: HashMap::new(), found: vec![] };
            w.block(&f.body, false);
            permanent.extend(w.found.iter().map(|f| f.0.to_string()));
        }
        todo.extend(x.team.iter().map(|t| t.0.as_str()));
    }
    team.remove(0);
    Powers {
        name: a.name.clone(),
        uses: a.uses.iter().map(|u| u.0.clone()).collect(),
        sites: a.sites.iter().map(|s| s.0.clone()).collect(),
        spend: a.spend_limit.map(|l| l.0),
        // Its team's questions count against its own limit, so this is all of them.
        model: if a.uses.iter().any(|u| u.0 == "model") { a.model_limit.map(|l| l.0).unwrap_or(MODEL_LIMIT) } else { 0 },
        builds: a.builds.iter().map(|b| b.0.clone()).collect(),
        runs: a.runs.as_ref().map(|r| r.0.clone()),
        permanent: permanent.into_iter().collect(),
        team,
        tests: prog.tests.len(),
        needs: a.fns.iter().find(|f| f.name == "main").map(|f| f.params.iter().map(|p| p.name.clone()).collect()).unwrap_or_default(),
    }
}

/// The functions these blocks can end up calling.
pub fn reached<'p>(prog: &'p Program, from: &[&'p Block], own: &Fns<'p>) -> BTreeSet<String> {
    let shared: Fns = prog.fns.iter().map(|f| (f.name.clone(), f)).collect();
    let mut w = Walk { own, shared: &shared, all: true, seen: HashMap::new(), found: vec![] };
    for b in from {
        w.block(b, false);
    }
    w.seen.into_keys().collect()
}

pub fn reached_by_agents(prog: &Program) -> BTreeSet<String> {
    prog.agents.iter().flat_map(|a| {
        let own: Fns = a.fns.iter().map(|f| (f.name.clone(), f)).collect();
        reached(prog, &a.fns.iter().map(|f| &f.body).collect::<Vec<_>>(), &own)
    }).collect()
}

impl Powers {
    fn pays(&self) -> bool {
        self.uses.iter().any(|u| u == "pay")
    }

    /// What this one could do that the old one couldn't.
    pub fn more_than(&self, old: &Powers) -> Vec<String> {
        let mut v = Vec::new();
        for u in self.uses.iter().filter(|u| !old.uses.contains(u)) {
            v.push(able(u).to_string());
        }
        for p in self.permanent.iter().filter(|p| !old.permanent.contains(p)) {
            v.push(format!("{} (asks first)", p));
        }
        for s in self.sites.iter().filter(|s| !site_ok(&s.to_lowercase(), &old.sites)) {
            v.push(format!("open {}", s));
        }
        if self.pays() && old.pays() {
            match (old.spend, self.spend) {
                (Some(a), Some(b)) if b > a => v.push(format!("spend up to {} per run instead of {}", money(b), money(a))),
                (Some(a), None) => v.push(format!("spend without a limit instead of up to {} per run", money(a))),
                _ => {}
            }
        }
        if self.model > old.model && old.uses.iter().any(|u| u == "model") {
            v.push(format!("ask a model {} times per run instead of {}", self.model, old.model));
        }
        for b in self.builds.iter().filter(|b| !old.builds.contains(b)) {
            v.push(format!("build agents that can {}", able(b)));
        }
        if self.runs != old.runs {
            if let Some(r) = &self.runs {
                v.push(format!("run by itself {}", r));
            }
        }
        v
    }

    pub fn can(&self) -> Vec<String> {
        self.uses.iter().map(|u| match u.as_str() {
            "web" => format!("open {}", self.sites.join(", ")),
            "pay" => match self.spend {
                Some(l) => format!("pay people, up to {} per run", money(l)),
                None => "pay people, with no limit".into(),
            },
            "model" => format!("ask an AI model, up to {} times per run", self.model),
            u => able(u).into(),
        }).collect()
    }

    pub fn text(&self) -> String {
        let mut s = format!("{}\n", self.name);
        let can = self.can();
        s.push_str(&format!("  Can: {}.\n", if can.is_empty() { "nothing outside itself".into() } else { can.join("; ") }));
        s.push_str(&match self.permanent.len() {
            0 => "  Asks first: never, because it does nothing permanent.\n".to_string(),
            _ => format!("  Asks first, every time: {}.\n", self.permanent.join(", ")),
        });
        if !self.team.is_empty() {
            s.push_str(&format!("  Hands work to: {}.\n", self.team.join(", ")));
        }
        if !self.builds.is_empty() {
            s.push_str(&format!("  Can build agents that: {}. Anything permanent still asks first.\n", self.builds.iter().map(|b| able(b)).collect::<Vec<_>>().join("; ")));
        }
        s.push_str(&format!("  Runs: {}.\n", self.runs.as_deref().unwrap_or("only when you start it")));
        s.push_str(&format!("  Tests: {}.\n", if self.tests == 0 { "none".into() } else { self.tests.to_string() }));
        s
    }

    /// The same facts for the Store listing and the install screen.
    pub fn json(&self) -> String {
        format!("{{\"name\":{},\"uses\":{},\"can\":{},\"asksFirst\":{},\"sites\":{},\"limit\":{},\"modelLimit\":{},\"team\":{},\"builds\":{},\"runs\":{},\"cron\":{},\"tests\":{},\"needs\":{}}}",
            json::q(&self.name), json::list(&self.uses), json::list(&self.can()), json::list(&self.permanent), json::list(&self.sites),
            json::maybe(self.spend.map(money).as_deref()), self.model, json::list(&self.team), json::list(&self.builds),
            json::maybe(self.runs.as_deref()), json::maybe(self.runs.as_deref().and_then(crate::check::when).as_deref()), self.tests, json::list(&self.needs))
    }
}
