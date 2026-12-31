// Says what a program can do, in plain words worked out from the code itself.
// The approval card, the install question and the Store listing all use this,
// so none of them depend on what the program says about itself.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::ast::*;
use crate::check::When;
use crate::check::site_ok;
use crate::interp::money;
use crate::json;

/// How many questions an agent may ask a model in one run, if it doesn't say.
pub const MODEL_LIMIT: i64 = 100;
/// Most jobs one run may give its helpers. Each is a whole run of another agent.
pub const HELPER_LIMIT: i64 = 10;

/// How often a run may stop and ask a person, if it doesn't say. People stop reading long before a hundred.
pub const ASK_LIMIT: i64 = 20;
pub const MOST_ASKS: i64 = 200;
/// After this many times no to the same thing in one run, it's a no without asking.
pub const ENOUGH: i64 = 3;

/// Whether one line about what an address may carry allows another.
pub fn covers(a: &Carry, b: &Carry) -> bool {
    a.cap == b.cap && site_ok(&b.site.to_lowercase(), &[a.site.clone()]) && (a.path == b.path || b.path.starts_with(&format!("{}/", a.path)))
}

/// "words from cities.txt", as the install question says it.
pub fn carried(c: &Carry) -> String {
    match c.cap.as_str() {
        "files" => format!("words from {}", c.path),
        "mail" => "words from your email".into(),
        "calendar" => "words from your calendar".into(),
        "code" => "what a command printed".into(),
        "helper" => "what its helpers answer".into(),
        "start" => "words from what started it".into(),
        app => format!("words from {}", app_name(app)),
    }
}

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
        "helper" => "ask other agents for help",
        "clock" => "see the date and time",
        "memory" => "keep notes for itself",
        "notify" => "send you notifications",
        "workshop" => "write and test agents",
        _ => "use something unknown",
    }
}

pub fn first_up(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// An app's name as people write it.
pub fn app_name(app: &str) -> String {
    const KNOWN: &[(&str, &str)] = &[("github", "GitHub"), ("gitlab", "GitLab"), ("hubspot", "HubSpot"), ("clickup", "ClickUp"), ("youtube", "YouTube"), ("paypal", "PayPal"), ("posthog", "PostHog"), ("quickbooks", "QuickBooks")];
    KNOWN.iter().find(|k| k.0 == app).map(|k| k.1.to_string()).unwrap_or_else(|| first_up(&app.replace('_', " ")))
}

/// "post message in Slack". The words are the app's own name for the action.
pub fn app_words(app: &str, op: &str) -> String {
    let op = op.strip_prefix(&format!("{}_", app)).unwrap_or(op).replace('_', " ");
    format!("{} in {}", op.trim(), app_name(app))
}

/// Everything permanent that connected apps can do for this program.
pub fn app_acts(prog: &Program) -> HashMap<(String, String), String> {
    prog.caps.iter().filter(|c| c.app).flat_map(|c| c.ops.iter().filter(|o| o.irreversible).map(|o| ((c.name.clone(), o.name.clone()), app_words(&c.name, &o.name)))).collect()
}

pub type Apps = HashMap<(String, String), String>;
type Fns<'p> = HashMap<String, &'p FnDecl>;

/// What an agent that puts addresses together, and reads what isn't everybody's, always asks about.
pub const CAREFUL: &str = "before an address it opens carries anything else it read";

const READS_DECLINED: &str = "read what you said no to, once you let it";
const DECLINED: &str = "workshop.declined";

/// What an agent that reads what a person said no to may hold. Nothing here can send it anywhere.
pub const QUIET: &[&str] = &["workshop", "model", "memory", "notify", "clock"];

struct Walk<'a, 'p> {
    own: &'a Fns<'p>,
    shared: &'a Fns<'p>,
    apps: &'a Apps,
    /// Follow ordinary calls too, not only the ones marked `!`.
    all: bool,
    /// How often each function has been looked into. Twice is enough to know it can happen more than once.
    seen: HashMap<String, u8>,
    found: Vec<(String, usize)>,
    /// The capabilities and apps it calls, permanent or not.
    caps: BTreeSet<String>,
    /// "web", and apps it only reads from, when what they're given isn't written out in the program.
    made: BTreeSet<String>,
    /// Names for something written out in the program.
    fixed: HashSet<String>,
}

impl<'p> Walk<'_, 'p> {
    /// Whether this is written out in the program, so nothing it read can be in it.
    fn written(&self, e: &Expr) -> bool {
        match e {
            Expr::Int(..) | Expr::Float(..) | Expr::Money(..) | Expr::Bool(..) | Expr::NewMap(..) => true,
            Expr::Ident(n, _) => self.fixed.contains(n),
            Expr::Text(s, _) => s.iter().all(|s| if let TextSeg::Expr(x) = s { self.written(x) } else { true }),
            Expr::List(v, _) => v.iter().all(|x| self.written(x)),
            Expr::Bin(_, a, b, _) | Expr::Range(a, b, _) => self.written(a) && self.written(b),
            Expr::Un(_, a, _) => self.written(a),
            Expr::If { then, els, .. } => self.ends_written(then) && els.as_ref().is_none_or(|e| self.written(e)),
            Expr::Block(b) => self.ends_written(b),
            Expr::Call { callee, args, .. } => match &**callee {
                Expr::Ident(n, _) if args.is_empty() => self.own.get(n).or_else(|| self.shared.get(n)).is_some_and(|f| self.ends_written(&f.body)),
                Expr::Field(o, _, _) => (matches!(&**o, Expr::Ident(c, _) if c == "clock") || self.written(o)) && args.iter().all(|a| self.written(a)),
                _ => false,
            },
            _ => false,
        }
    }
    fn ends_written(&self, b: &Block) -> bool {
        matches!(b.stmts.as_slice(), [Stmt::Expr(e)] if self.written(e))
    }
    fn name(&mut self, n: &str, written: bool) {
        if written { self.fixed.insert(n.into()); } else { self.fixed.remove(n); }
    }
    fn add(&mut self, what: &str, many: bool) {
        let n = if many { 2 } else { 1 };
        match self.found.iter_mut().find(|f| f.0 == what) {
            Some(f) => f.1 += n,
            None => self.found.push((what.to_string(), n)),
        }
    }
    fn block(&mut self, b: &Block, many: bool) {
        for s in &b.stmts {
            match s {
                Stmt::Let { name, value, mutable, .. } => {
                    self.expr(value, many);
                    let w = !mutable && self.written(value);
                    self.name(name, w);
                }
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
                Stmt::For { var, iter, body, .. } => {
                    self.expr(iter, many);
                    let w = self.written(iter);
                    self.name(var, w);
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
            Expr::Ask { each, question, then, els, .. } => {
                let many = many || each.is_some();
                if let Some((_, iter)) = each {
                    self.expr(iter, many);
                }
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
                            self.caps.insert(cap.clone());
                            if cap == "workshop" && m == "declined" {
                                self.caps.insert(DECLINED.into());
                            }
                            if !*bang && !args.iter().all(|a| self.written(a)) && (cap == "web" || able(cap) == "use something unknown") {
                                self.made.insert(cap.clone());
                            }
                            let app = self.apps.get(&(cap.clone(), m.clone())).cloned();
                            if let (true, Some(what)) = (*bang, app.as_deref().or(permanent(cap, m))) {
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
                                let names = std::mem::take(&mut self.fixed);
                                self.block(&f.body, many);
                                self.fixed = names;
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
pub fn a_yes_allows(b: &Block, own: &Fns, shared: &Fns, apps: &Apps) -> Vec<String> {
    let mut w = Walk { own, shared, apps, all: false, seen: HashMap::new(), found: vec![], caps: BTreeSet::new(), made: BTreeSet::new(), fixed: HashSet::new() };
    w.block(b, false);
    w.found.iter().map(|(s, n)| if *n > 1 { format!("{}, possibly more than once", s) } else { s.clone() }).collect()
}

/// A package in a program: what it may touch, and what it does that can't be undone.
#[derive(Debug, Clone, PartialEq)]
pub struct Pack {
    pub id: String,
    pub uses: Vec<String>,
    pub asks: Vec<String>,
}

impl Pack {
    /// What it can do, in words. Nothing, when it can't touch anything itself.
    pub fn words(&self) -> Vec<String> {
        self.uses.iter().map(|u| able_or_app(u)).chain(self.asks.iter().map(|a| format!("{} (asks first)", a))).collect()
    }
}

/// What a package may touch, looked at from a program that imports it.
#[allow(dead_code)] // The Store asks, and the command line doesn't.
pub fn package(src: &str, find: crate::program::Finder) -> Option<Pack> {
    let id = crate::packages::own_id(src)?;
    let text = crate::packages::text_of(src)?;
    let uses = crate::program::needs_of(src)?;
    let program = format!("import \"{}\"{}{}\nagent Reader {{\n  uses clock\n  fn main() {{ }}\n}}\n", id, if uses.is_empty() { "" } else { " uses " }, uses.join(", "));
    let u = crate::program::load("reader.astc", &program, &|p| if p == crate::packages::file(&id) { Ok(text.clone()) } else { find(p) }).ok()?;
    powers(&u.prog, &u.prog.agents[0]).packages.into_iter().find(|p| p.id == id)
}

/// Everything an agent could ever do, including through its team.
#[derive(Debug, Clone, PartialEq)]
pub struct Powers {
    pub name: String,
    pub uses: Vec<String>,
    pub sites: Vec<String>,
    /// Agents outside the program it may hand a job to. They follow their own settings, not this agent's.
    pub helpers: Vec<String>,
    /// None when it can pay without a limit.
    pub spend: Option<i64>,
    pub model: i64,
    /// How often it may stop and ask in one run.
    pub asks: i64,
    /// What its addresses may carry without asking.
    pub carries: Vec<Carry>,
    /// It asks before an address carries anything else it read.
    pub careful: bool,
    /// Connected apps it can look things up in with words it read somewhere else.
    pub told: Vec<String>,
    pub builds: Vec<String>,
    pub runs: Option<String>,
    pub permanent: Vec<String>,
    /// It reads what a person said no to, once they let it.
    pub declined: bool,
    pub team: Vec<String>,
    /// Everybody on it and what each can do alone, the one people talk to first. Empty without a team.
    pub members: Vec<Member>,
    /// Tests that start with the lead, so they try the whole team.
    pub whole: Vec<String>,
    pub tests: usize,
    /// What it has to be given to start: the names main takes.
    pub needs: Vec<String>,
    /// The packages it's made with, and what each may touch.
    pub packages: Vec<Pack>,
    /// What it reads from connected apps, by app: every action it declares without a `!`.
    pub reads: Vec<(String, Vec<String>)>,
    /// The connected apps among `uses`, and every action declared for each: its name, whether it's permanent, and what it's given.
    pub apps: Vec<(String, Vec<(String, bool, Vec<String>)>)>,
}

/// One of a team, looked at alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub name: String,
    pub can: Vec<String>,
    pub asks: Vec<String>,
}

impl Member {
    fn words(&self) -> String {
        let can = if self.can.is_empty() && self.asks.is_empty() { "nothing outside itself".to_string() } else { self.can.join("; ") };
        match (can.is_empty(), self.asks.is_empty()) {
            (_, true) => can,
            (true, _) => format!("{} (asks first)", self.asks.join(", ")),
            _ => format!("{}. Asks first: {}", can, self.asks.join(", ")),
        }
    }
}

/// What each of a team can do without the others. The lead has to hold whatever its
/// team holds, so for it this is what its own code uses, not what its line says.
fn members(prog: &Program, a: &AgentDecl, team: &[String]) -> Vec<Member> {
    if team.is_empty() {
        return vec![];
    }
    let shared: Fns = prog.fns.iter().map(|f| (f.name.clone(), f)).collect();
    std::iter::once(a).chain(prog.agents.iter().filter(|x| team.contains(&x.name))).map(|x| {
        let mut alone = x.clone();
        alone.team.clear();
        if !x.team.is_empty() {
            let own: Fns = x.fns.iter().map(|f| (f.name.clone(), f)).collect();
            let mut w = Walk { own: &own, shared: &shared, apps: &Apps::new(), all: true, seen: HashMap::new(), found: vec![], caps: BTreeSet::new(), made: BTreeSet::new(), fixed: HashSet::new() };
            x.fns.iter().for_each(|f| w.block(&f.body, false));
            alone.uses.retain(|u| w.caps.contains(&u.0));
        }
        let p = powers(prog, &alone);
        let mut can: Vec<String> = p.can().into_iter().chain(p.lookups()).collect();
        if !x.team.is_empty() {
            can.insert(0, format!("hand work to {}", x.team.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" and ")));
        }
        Member { name: x.name.clone(), can, asks: p.permanent }
    }).collect()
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
    let apps = app_acts(prog);
    let mut todo = vec![a.name.as_str()];
    let mut team: Vec<String> = Vec::new();
    let mut permanent: BTreeSet<String> = BTreeSet::new();
    let mut declined = false;
    // Whether an address, or what it looks up in an app, is ever put together from something else.
    let (mut made, mut told) = (false, BTreeSet::new());
    while let Some(n) = todo.pop() {
        if team.iter().any(|t| t == n) {
            continue;
        }
        // This one as it was given, which may be without its team.
        let Some(x) = (if n == a.name { Some(a) } else { prog.agents.iter().find(|x| x.name == n) }) else { continue };
        team.push(n.into());
        let own: Fns = x.fns.iter().map(|f| (f.name.clone(), f)).collect();
        for f in &x.fns {
            let mut w = Walk { own: &own, shared: &shared, apps: &apps, all: true, seen: HashMap::new(), found: vec![], caps: BTreeSet::new(), made: BTreeSet::new(), fixed: HashSet::new() };
            w.block(&f.body, false);
            permanent.extend(w.found.iter().map(|f| f.0.to_string()));
            declined |= w.caps.contains(DECLINED);
            made |= w.made.contains("web");
            told.extend(w.made.iter().filter(|m| m.as_str() != "web").cloned());
        }
        todo.extend(x.team.iter().map(|t| t.0.as_str()));
    }
    team.remove(0);
    let members = members(prog, a, &team);
    let whole = prog.tests.iter().filter(|t| !team.is_empty() && starts(&t.body, &a.name, &shared)).map(|t| t.name.clone()).collect();
    let mine = || prog.caps.iter().filter(|c| c.app && a.uses.iter().any(|u| u.0 == c.name));
    Powers {
        name: a.name.clone(),
        uses: a.uses.iter().map(|u| u.0.clone()).collect(),
        sites: a.sites.iter().map(|s| s.0.clone()).collect(),
        helpers: a.helpers.iter().map(|h| h.0.clone()).collect(),
        spend: a.spend_limit.map(|l| l.0),
        // Its team's questions count against its own limit, so this is all of them.
        model: if a.uses.iter().any(|u| u.0 == "model") { a.model_limit.map(|l| l.0).unwrap_or(MODEL_LIMIT) } else { 0 },
        asks: a.ask_limit.map(|l| l.0).unwrap_or(ASK_LIMIT),
        carries: a.carries.iter().map(|c| c.0.clone()).collect(),
        careful: made && a.uses.iter().any(|u| u.0 == "web") && private(a).next().is_some(),
        told: told.into_iter().filter(|x| prog.caps.iter().any(|c| c.app && c.name == *x) && private(a).any(|p| p != *x)).collect(),
        builds: a.builds.iter().map(|b| b.0.clone()).collect(),
        runs: a.runs.as_ref().map(|r| r.0.clone()),
        permanent: permanent.into_iter().collect(),
        declined,
        team,
        members,
        whole,
        tests: prog.tests.len(),
        packages: prog.packages.iter().map(|(id, uses)| {
            let own: Fns = Fns::new();
            let mut w = Walk { own: &own, shared: &shared, apps: &apps, all: true, seen: HashMap::new(), found: vec![], caps: BTreeSet::new(), made: BTreeSet::new(), fixed: HashSet::new() };
            let mark = crate::diag::mark(id, "");
            prog.fns.iter().filter(|f| f.name.starts_with(&mark)).for_each(|f| w.block(&f.body, false));
            let asks: BTreeSet<String> = w.found.into_iter().map(|f| f.0).collect();
            Pack { id: id.clone(), uses: uses.clone(), asks: asks.into_iter().collect() }
        }).collect(),
        needs: a.fns.iter().find(|f| f.name == "main").map(|f| f.params.iter().map(|p| p.name.clone()).collect()).unwrap_or_default(),
        reads: mine().map(|c| (c.name.clone(), c.ops.iter().filter(|o| !o.irreversible).map(|o| o.name.clone()).collect())).collect(),
        apps: mine().map(|c| (c.name.clone(), c.ops.iter().map(|o| (o.name.clone(), o.irreversible, o.params.iter().map(|p| p.name.clone()).collect())).collect())).collect(),
    }
}

/// What an agent reads that isn't everybody's: its folder, its mail, its apps.
fn private(a: &AgentDecl) -> impl Iterator<Item = &str> {
    let handed = a.runs.as_ref().and_then(|r| crate::check::when(&r.0)).is_some_and(|w| w.hands().is_some() && !matches!(w, When::Page(_)));
    a.uses.iter().map(|u| u.0.as_str()).filter(|u| !matches!(*u, "web" | "clock" | "notify" | "model" | "memory" | "pay" | "workshop" | "trial")).chain(handed.then_some("start"))
}

/// Whether a test starts this agent, itself or in a function it calls.
fn starts(b: &Block, name: &str, shared: &Fns) -> bool {
    let own = Fns::new();
    let mut w = Walk { own: &own, shared, apps: &Apps::new(), all: true, seen: HashMap::new(), found: vec![], caps: BTreeSet::new(), made: BTreeSet::new(), fixed: HashSet::new() };
    w.block(b, false);
    w.caps.contains(name)
}

/// The functions these blocks can end up calling.
pub fn reached<'p>(prog: &'p Program, from: &[&'p Block], own: &Fns<'p>) -> BTreeSet<String> {
    let shared: Fns = prog.fns.iter().map(|f| (f.name.clone(), f)).collect();
    let apps = Apps::new();
    let mut w = Walk { own, shared: &shared, apps: &apps, all: true, seen: HashMap::new(), found: vec![], caps: BTreeSet::new(), made: BTreeSet::new(), fixed: HashSet::new() };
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

/// What one agent asked, another does with powers of its own, and the card says so.
fn helps(who: &[String]) -> String {
    let names = match who {
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {}", rest.join(", "), last),
        [] => "other agents".into(),
    };
    format!("give work to {}, with {} own permissions", names, if who.len() == 1 { "its" } else { "their" })
}

fn reads_words(app: &str, ops: &[&String]) -> String {
    let ops: Vec<String> = ops.iter().map(|o| o.strip_prefix(&format!("{}_", app)).unwrap_or(o).replace('_', " ")).collect();
    format!("read from {} ({})", app_name(app), ops.join(", "))
}

/// What a builder can hand out, when it may be a connected app.
fn able_or_app(cap: &str) -> String {
    match able(cap) {
        "use something unknown" => format!("use {}", app_name(cap)),
        s => s.into(),
    }
}

impl Powers {
    /// Everybody on a team, a line each, for the question before an install.
    pub fn each(&self) -> String {
        self.members.iter().map(|m| format!("\n- {}: {}.", m.name, m.words())).collect()
    }

    fn is_app(&self, u: &str) -> bool {
        self.reads.iter().any(|r| r.0 == u)
    }

    fn pays(&self) -> bool {
        self.uses.iter().any(|u| u == "pay")
    }

    /// What this one could do that the old one couldn't.
    pub fn more_than(&self, old: &Powers) -> Vec<String> {
        let mut v = Vec::new();
        for u in self.uses.iter().filter(|u| !old.uses.contains(u)) {
            // Those say who or what on their own lines.
            if !self.is_app(u) && u != "helper" {
                v.push(able(u).to_string());
            }
        }
        for (app, ops) in &self.reads {
            let had = old.reads.iter().find(|r| r.0 == *app).map(|r| &r.1[..]).unwrap_or(&[]);
            let new: Vec<&String> = ops.iter().filter(|o| !had.contains(o)).collect();
            if !new.is_empty() {
                v.push(reads_words(app, &new));
            } else if ops.is_empty() && !old.uses.contains(app) {
                v.push(format!("use {}", app_name(app)));
            }
        }
        for p in self.permanent.iter().filter(|p| !old.permanent.contains(p)) {
            v.push(format!("{} (asks first)", p));
        }
        for s in self.sites.iter().filter(|s| !site_ok(&s.to_lowercase(), &old.sites)) {
            v.push(format!("open {}", s));
        }
        for c in self.carries.iter().filter(|c| !old.carries.iter().any(|o| covers(o, c))) {
            v.push(format!("put {} in addresses on {}, without asking", carried(c), c.site));
        }
        for a in self.told.iter().filter(|a| !old.told.contains(a)) {
            v.push(format!("look things up in {} with words it read somewhere else", app_name(a)));
        }
        if self.asks > old.asks {
            v.push(format!("ask you up to {} times per run instead of {}", self.asks, old.asks));
        }
        if self.declined && !old.declined {
            v.push(READS_DECLINED.into());
        }
        for h in self.helpers.iter().filter(|h| !crate::check::helper_ok(h, &old.helpers)) {
            v.push(helps(&[h.clone()]));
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
        // Moving something to a teammate that didn't have it is new, even when the team had it: it may read what strangers write.
        for m in &self.members {
            let had = old.members.iter().find(|o| o.name == m.name);
            let new = |now: &[String], was: Option<&[String]>| now.iter().filter(|x| !was.is_some_and(|w| w.contains(x))).cloned().collect::<Vec<_>>();
            if self.name != m.name {
                for x in new(&m.can, had.map(|h| &h.can[..])).into_iter().chain(new(&m.asks, had.map(|h| &h.asks[..]))) {
                    v.push(format!("let {} {}", m.name, x));
                }
            }
        }
        for b in self.builds.iter().filter(|b| !old.builds.contains(b)) {
            v.push(format!("build agents that can {}", able_or_app(b)));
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
            "web" => {
                let mut s = format!("open {}", self.sites.join(", "));
                for c in &self.carries {
                    s.push_str(&format!(", with {} in the address on {}", carried(c), c.site));
                }
                s
            }
            "helper" => helps(&self.helpers),
            "pay" => match self.spend {
                Some(l) => format!("pay people, up to {} per run", money(l)),
                None => "pay people, with no limit".into(),
            },
            "model" => format!("ask an AI model, {} per run", if self.model == 1 { "once".into() } else { format!("up to {} times", self.model) }),
            u => match self.reads.iter().find(|r| r.0 == u) {
                Some((app, ops)) if ops.is_empty() => format!("use {}", app_name(app)),
                Some((app, ops)) => reads_words(app, &ops.iter().collect::<Vec<_>>()),
                None => able(u).into(),
            },
        }).chain((self.asks > ASK_LIMIT).then(|| format!("stop and ask you up to {} times per run", self.asks)))
            .chain(self.declined.then(|| READS_DECLINED.to_string())).collect()
    }

    /// The apps it looks things up in with words it read somewhere else. Beside `can`, so what that says stays the same.
    pub fn lookups(&self) -> Vec<String> {
        self.told.iter().map(|a| format!("look things up in {} with words it read somewhere else", app_name(a))).collect()
    }

    /// The packages it's made with and what each may touch, in words. With `old`, says which are new.
    pub fn built_with(&self, old: Option<&Powers>) -> Option<String> {
        let all: Vec<String> = self.packages.iter().map(|p| {
            let new = if old.is_some_and(|o| !o.packages.contains(p)) { " (new)" } else { "" };
            let can = p.words();
            let may = if can.is_empty() { "can't touch anything itself".to_string() } else { format!("can {}", can.join(", ")) };
            format!("{}{}, which {}", crate::packages::plain(&p.id), new, may)
        }).collect();
        (!all.is_empty()).then(|| all.join("; "))
    }

    pub fn text(&self) -> String {
        let mut s = format!("{}\n", self.name);
        let can: Vec<String> = self.can().into_iter().chain(self.lookups()).collect();
        s.push_str(&format!("  Can: {}.\n", if can.is_empty() { "nothing outside itself".into() } else { can.join("; ") }));
        s.push_str(&match self.permanent.len() {
            // What a helper does is asked about by the helper.
            0 if !self.helpers.is_empty() => format!("  Asks first: never, because it does nothing permanent itself. {} asks for what it does.\n", self.helpers.join(" or ")),
            0 => "  Asks first: never, because it does nothing permanent.\n".to_string(),
            _ => format!("  Asks first, every time: {}.\n", self.permanent.join(", ")),
        });
        if self.careful {
            s.push_str(&format!("  Also asks: {}.\n", CAREFUL));
        }
        if !self.team.is_empty() {
            s.push_str(&format!("  Hands work to: {}.\n", self.team.join(", ")));
            for m in &self.members {
                s.push_str(&format!("    {} alone can: {}.\n", m.name, m.words()));
            }
        }
        if !self.builds.is_empty() {
            s.push_str(&format!("  Can build agents that: {}. Anything permanent still asks first.\n", self.builds.iter().map(|b| able_or_app(b)).collect::<Vec<_>>().join("; ")));
        }
        if let Some(b) = self.built_with(None) {
            s.push_str(&format!("  Built with: {}.\n", b));
        }
        s.push_str(&format!("  Runs: {}.\n", self.runs.as_deref().unwrap_or("only when you start it")));
        s.push_str(&format!("  Tests: {}.\n", if self.tests == 0 { "none".into() } else { self.tests.to_string() }));
        s
    }

    /// The same facts for the Store listing and the install screen.
    pub fn json(&self) -> String {
        let when = self.runs.as_deref().and_then(crate::check::when);
        format!("{{\"name\":{},\"uses\":{},\"can\":{},\"asksFirst\":{},\"lookups\":{},\"careful\":{},\"asks\":{},\"carries\":[{}],\"sites\":{},\"helpers\":{},\"limit\":{},\"modelLimit\":{},\"team\":{},\"members\":[{}],\"declined\":{},\"whole\":{},\"builds\":{},\"runs\":{},\"cron\":{},\"tests\":{},\"needs\":{},\"on\":{},\"packages\":[{}],\"apps\":[{}]}}",
            json::q(&self.name), json::list(&self.uses), json::list(&self.can()), json::list(&self.permanent), json::list(&self.lookups()), self.careful, self.asks, self.carries.iter().map(|c| format!("{{\"site\":{},\"what\":{}}}", json::q(&c.site), json::q(&carried(c)))).collect::<Vec<_>>().join(","), json::list(&self.sites), json::list(&self.helpers),
            json::maybe(self.spend.map(money).as_deref()), self.model, json::list(&self.team),
            self.members.iter().map(|m| format!("{{\"name\":{},\"can\":{},\"asksFirst\":{}}}", json::q(&m.name), json::list(&m.can), json::list(&m.asks))).collect::<Vec<_>>().join(","), self.declined, json::list(&self.whole), json::list(&self.builds),
            json::maybe(self.runs.as_deref()), json::maybe(match &when { Some(When::Time(c)) => Some(c.as_str()), _ => None }), self.tests, json::list(&self.needs),
            when.as_ref().map(|w| w.json()).unwrap_or("null".into()),
            self.packages.iter().map(|p| format!("{{\"name\":{},\"uses\":{},\"asksFirst\":{}}}", json::q(&p.id), json::list(&p.uses), json::list(&p.asks))).collect::<Vec<_>>().join(","),
            self.apps.iter().map(|(n, ops)| format!("{{\"name\":{},\"actions\":[{}]}}", json::q(n), ops.iter().map(|(o, bang, ps)| format!("{{\"name\":{},\"permanent\":{},\"with\":{}}}", json::q(o), bang, json::list(ps))).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(","))
    }
}
