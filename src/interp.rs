// Runs a checked program. Every capability action leaves a receipt, `ask`
// stops for a person, and the runtime checks the approval and spend rules a
// second time, so a bug in the checker can't let an action through.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{BufRead, Write};
use std::path::{Component, Path};

use crate::check::{when, When};
use crate::ast::*;
use crate::json::Json;
use crate::diag::{Diag, Span};
use crate::explain;
use crate::origin::{From, Kind, OWN};
use crate::vfs::Fs;

// Memory, the workshop and test worlds. Inside this one so they can reach the runtime.
#[path = "workshop.rs"]
pub mod workshop;
#[path = "live.rs"]
pub mod live;
#[path = "fool.rs"]
pub mod fool;
#[path = "rehearse.rs"]
pub mod rehearse;
// Payments a person has allowed ahead of time.
#[path = "allow.rs"]
pub mod allow;
// Rules for a whole workspace.
#[path = "rules.rs"]
pub mod rules;

#[derive(Debug, Clone)]
pub enum Key {
    Int(i64, From),
    Text(String, From),
}

// The same key wherever its words came from.
impl Ord for Key {
    fn cmp(&self, o: &Key) -> std::cmp::Ordering {
        match (self, o) {
            (Key::Int(a, _), Key::Int(b, _)) => a.cmp(b),
            (Key::Text(a, _), Key::Text(b, _)) => a.cmp(b),
            (Key::Int(..), _) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Greater,
        }
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Key {}

impl Key {
    fn of(v: Val) -> Key {
        match v {
            Val::Int(n, f) => Key::Int(n, f),
            other => Key::Text(other.to_string(), other.from()),
        }
    }
    fn val(&self) -> Val {
        match self {
            Key::Int(n, f) => Val::Int(*n, f.clone()),
            Key::Text(t, f) => Val::Text(t.clone(), f.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Val {
    Int(i64, From),
    Float(f64, From),
    Text(String, From),
    Bool(bool),
    Money(i64, From),
    Nothing,
    List(Vec<Val>),
    Record(String, Vec<(String, Val)>),
    /// An enum's choice, and the values it holds.
    Choice(String, Vec<Val>),
    Map(BTreeMap<Key, Val>),
    /// What a connected app sent back.
    Data(Json, From),
}

impl Val {
    /// Where everything in it came from.
    pub fn from(&self) -> From {
        match self {
            Val::Int(_, f) | Val::Float(_, f) | Val::Text(_, f) | Val::Money(_, f) | Val::Data(_, f) => f.clone(),
            Val::Bool(_) | Val::Nothing => OWN,
            Val::List(v) | Val::Choice(_, v) => v.iter().fold(OWN, |f, x| f.and(&x.from())),
            Val::Record(_, v) => v.iter().fold(OWN, |f, x| f.and(&x.1.from())),
            Val::Map(m) => m.iter().fold(OWN, |f, (k, v)| f.and(&k.val().from()).and(&v.from())),
        }
    }

    /// The same value, which also came from here.
    pub fn also(self, o: &From) -> Val {
        if o.own() {
            return self;
        }
        match self {
            Val::Int(x, f) => Val::Int(x, f.and(o)),
            Val::Float(x, f) => Val::Float(x, f.and(o)),
            Val::Text(x, f) => Val::Text(x, f.and(o)),
            Val::Money(x, f) => Val::Money(x, f.and(o)),
            Val::Data(x, f) => Val::Data(x, f.and(o)),
            Val::List(v) => Val::List(v.into_iter().map(|x| x.also(o)).collect()),
            Val::Choice(n, v) => Val::Choice(n, v.into_iter().map(|x| x.also(o)).collect()),
            Val::Record(n, v) => Val::Record(n, v.into_iter().map(|(k, x)| (k, x.also(o))).collect()),
            Val::Map(m) => Val::Map(m.into_iter().map(|(k, x)| (Key::of(k.val().also(o)), x.also(o))).collect()),
            v => v,
        }
    }

    /// An email came from whoever it says sent it.
    fn mailed(self) -> Val {
        let who = match &self {
            Val::Record(_, f) => f.iter().find(|x| x.0 == "from").map(|x| x.1.to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        self.also(&From::of(Kind::Mail, who))
    }
}

impl PartialEq for Val {
    fn eq(&self, o: &Val) -> bool {
        use Val::*;
        match (self, o) {
            (Int(a, _), Int(b, _)) | (Money(a, _), Money(b, _)) => a == b,
            (Float(a, _), Float(b, _)) => a == b,
            (Text(a, _), Text(b, _)) => a == b,
            (Bool(a), Bool(b)) => a == b,
            (Nothing, Nothing) => true,
            (List(a), List(b)) => a == b,
            (Choice(a, x), Choice(b, y)) => a == b && x == y,
            (Map(a), Map(b)) => a == b,
            (Data(a, _), Data(b, _)) => a == b,
            // Fields are equal in whatever order they were written.
            (Record(a, x), Record(b, y)) => a == b && x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(j, w)| j == k && v == w)),
            _ => false,
        }
    }
}

pub fn money(c: i64) -> String {
    let neg = c < 0;
    let c = c.unsigned_abs();
    let whole = (c / 100).to_string();
    let mut grouped = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{}${}.{:02}", if neg { "-" } else { "" }, grouped, c % 100)
}

impl fmt::Display for Val {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Val::Int(n, _) => write!(f, "{}", n),
            Val::Float(x, _) => write!(f, "{}", x),
            Val::Text(s, _) => write!(f, "{}", s),
            Val::Bool(b) => write!(f, "{}", if *b { "true" } else { "false" }),
            Val::Money(c, _) => write!(f, "{}", money(*c)),
            Val::Nothing => write!(f, "nothing"),
            Val::List(v) => {
                write!(f, "[")?;
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match x {
                        Val::Text(s, _) => write!(f, "\"{}\"", s)?,
                        _ => write!(f, "{}", x)?,
                    }
                }
                write!(f, "]")
            }
            Val::Record(n, fs) => {
                write!(f, "{} {{ ", crate::diag::bare(n))?;
                for (i, (k, v)) in fs.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match v {
                        Val::Text(s, _) => write!(f, "{}: \"{}\"", k, s)?,
                        _ => write!(f, "{}: {}", k, v)?,
                    }
                }
                write!(f, " }}")
            }
            Val::Data(Json::Str(s), _) => write!(f, "{}", s),
            Val::Data(j, _) => write!(f, "{}", j),
            Val::Choice(n, v) if v.is_empty() => write!(f, "{}", n),
            Val::Choice(n, v) => write!(f, "{}({})", n, v.iter().map(quoted).collect::<Vec<_>>().join(", ")),
            Val::Map(m) => {
                write!(f, "[")?;
                for (i, (k, v)) in m.iter().enumerate() {
                    write!(f, "{}{}: {}", if i > 0 { ", " } else { "" }, k.val(), quoted(v))?;
                }
                write!(f, "]")
            }
        }
    }
}

fn quoted(v: &Val) -> String {
    match v {
        Val::Text(s, _) => format!("\"{}\"", s),
        _ => v.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Allowed,
    YouApproved,
    /// A person allowed this kind of payment ahead of time.
    YourPermission,
    Declined,
    Blocked,
    /// It was tried, and it didn't work.
    Failed,
    /// Whoever was doing it stopped in the middle, so nobody can say whether it happened.
    NotKnown,
}

impl Status {
    pub fn label(&self) -> &'static str {
        match self {
            Status::Allowed => "Allowed",
            Status::YouApproved => "You approved",
            Status::YourPermission => "Your permission",
            Status::Declined => "Declined",
            Status::Blocked => "Blocked",
            Status::Failed => "Failed",
            Status::NotKnown => "Not known",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Receipt {
    pub time: String,
    pub who: String,
    pub action: String,
    pub detail: String,
    pub status: Status,
}

pub enum Approver {
    /// Ask on the terminal.
    Person,
    /// Answers decided ahead of time, for tests and scripted runs.
    #[cfg_attr(not(test), allow(dead_code))]
    Answers(Vec<bool>),
    /// Answers so far; when they run out, the run pauses at the ask (LobstackOS shows the card).
    #[allow(dead_code)]
    Pause(Vec<bool>),
    All(bool),
}

/// What a person said, and why when it was a no and they gave a reason.
pub type Said = (bool, String);

#[derive(Debug, Clone)]
pub struct Question {
    pub ask: String,
    /// What a yes would allow, worked out from the code.
    pub allows: Vec<String>,
    /// Exactly what a yes would do, as far as can be known, and whether that's all of it.
    pub acts: Vec<live::Act>,
    pub all: bool,
    /// The limit that would stop it after a yes, if one would.
    pub stops: Option<String>,
    /// The program's own words. Otherwise they're Astac's.
    pub own: bool,
}

enum No {
    Person,
    /// One of the workspace's rules, and whether it couldn't be worked out.
    Rule(String, bool),
    /// The person has said no to the same thing often enough.
    Enough,
}

/// More than this on one card and nobody reads it.
const EACH: usize = 50;

fn read_line() -> String {
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    println!();
    line.trim().to_string()
}

/// What the agent running right now may do. Handing work to another agent puts
/// a new frame on top, and the limits of every frame below still count.
struct Frame {
    name: String,
    uses: Vec<String>,
    sites: Vec<String>,
    helpers: Vec<String>,
    builds: Vec<String>,
    spend_limit: Option<i64>,
    model_limit: i64,
    ask_limit: i64,
    carries: Vec<Carry>,
}

impl Frame {
    fn of(a: &AgentDecl) -> Frame {
        Frame {
            name: a.name.clone(),
            uses: a.uses.iter().map(|u| u.0.clone()).collect(),
            sites: a.sites.iter().map(|s| s.0.clone()).collect(),
            helpers: a.helpers.iter().map(|h| h.0.clone()).collect(),
            builds: a.builds.iter().map(|b| b.0.clone()).collect(),
            spend_limit: a.spend_limit.map(|l| l.0),
            model_limit: a.model_limit.map(|l| l.0).unwrap_or(explain::MODEL_LIMIT),
            ask_limit: a.ask_limit.map(|l| l.0).unwrap_or(explain::ASK_LIMIT),
            carries: a.carries.iter().map(|c| c.0.clone()).collect(),
        }
    }
}

/// How deep a program may go, and how big one text may get.
/// A browser keeps its own small stack for WebAssembly, so it gets less.
const MAX_DEPTH: usize = if cfg!(target_arch = "wasm32") { 400 } else { 4000 };
const MAX_TEXT: usize = 16_000_000;
/// Tests run code nobody has looked at yet, so they get much less of everything.
const TEST_STEPS: u64 = 3_000_000;
const TEST_TEXT: usize = 1_000_000;
const TEST_NEST: usize = 3;
/// How much one value may hold, and how deep it may go.
const MAX_VALUE: usize = 256_000_000;
const VALUE_DEPTH: usize = 300;

pub struct Runtime<'p> {
    fns: HashMap<String, &'p FnDecl>,
    agent_fns: HashMap<String, &'p FnDecl>,
    pub agent: Option<String>,
    agents: HashMap<String, &'p AgentDecl>,
    choices: HashMap<String, &'p EnumDecl>,
    /// The folder that starts this agent when a file is added to it.
    starts_on: Option<String>,
    /// What a yes to a connected app allows, in words.
    app_acts: explain::Apps,
    /// The connected apps the program declares.
    apps: HashMap<String, &'p CapDecl>,
    frames: Vec<Frame>,
    /// The agent the run started with. Its team works under its name.
    lead: String,
    /// By agent, for the whole run, so calling one again doesn't start its limit over.
    spent: HashMap<String, i64>,
    asked: HashMap<String, i64>,
    asked_helpers: i64,
    /// How often each agent has stopped to ask a person, and what they've said no to.
    questions: HashMap<String, i64>,
    noes: HashMap<String, i64>,
    /// Why a person says no, in a test.
    reasons: std::collections::VecDeque<String>,
    /// Going through a run that already happened, so nobody is really asked.
    again: bool,
    approved: usize,
    approver: Approver,
    pub receipts: Vec<Receipt>,
    pub fs: Fs,
    pub out: Vec<String>,
    pub echo: bool,
    clock: Box<dyn Fn() -> (String, String)>,
    pub waiting: Option<String>,
    /// What a yes would allow, worked out from the code, for the card that's waiting.
    pub waiting_allows: Vec<String>,
    /// Who is asking: an agent, or LobstackOS itself.
    pub waiting_who: Option<String>,
    /// Exactly what a yes would do, as far as can be known, and whether that's all of it.
    pub waiting_acts: Vec<live::Act>,
    pub waiting_all: bool,
    /// The limit that would stop it after a yes, if one would.
    pub waiting_stops: Option<String>,
    /// Whether the question is in the program's own words, or Astac's.
    pub waiting_own: bool,
    /// Questions waiting together, on one card.
    pub waiting_list: Vec<Question>,
    /// The workspace's rules, when this is where they're kept to.
    pub rules: Option<std::rc::Rc<crate::program::Unit>>,
    /// The rule that answered the last question, instead of a person.
    by_rule: Option<String>,
    /// What the question a person just said yes to named, one by one.
    shown: Vec<live::Act>,
    /// Set when the outside is real. See live.rs.
    pub live: Option<live::Live>,
    /// Set while working out what a yes would do. Nothing really happens then.
    ahead: Option<Vec<live::Act>>,
    /// The payments left that a standing permission covers, inside an ask nobody had to answer.
    permitted: Option<Vec<live::Act>>,
    /// Started from what's installed, not from a file.
    pub installed: bool,
    /// Its steps are counted against a budget, as a test's are.
    pub counted: bool,
    /// A command that answers for the model: the question goes in, the answer comes out.
    pub model_command: Option<String>,
    /// What each ask in the program allows, worked out once.
    allows: HashMap<*const Block, Vec<String>>,
    trial: bool,
    answers: std::collections::VecDeque<String>,
    helped: std::collections::VecDeque<String>,
    /// What workshop.declined gives back in a test, and how many this run has read.
    refusals: Vec<Val>,
    read_declined: usize,
    /// What workshop.rehearse gives back in a test.
    rehearsals: std::collections::VecDeque<Val>,
    app_answers: HashMap<String, std::collections::VecDeque<String>>,
    /// Set while somebody tries to fool it. See fool.rs.
    fooling: Option<fool::Seen>,
    nest: usize,
    depth: usize,
    /// Kept for a debugger, when one asked. See trace.rs.
    pub trace: Option<crate::trace::Trace>,
}

pub struct TestResult {
    pub name: String,
    pub problem: Option<Diag>,
}

thread_local! {
    /// What tests have used so far. Tests that run tests all draw on the same budget.
    static BURNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn new_budget() {
    BURNT.with(|b| b.set(0));
}

/// Runs every test in a program, each in its own made-up world.
pub fn run_tests(prog: &Program, nest: usize) -> Vec<TestResult> {
    prog.tests.iter().map(|t| {
        if nest > TEST_NEST {
            return TestResult { name: t.name.clone(), problem: Some(Diag::new("These tests test tests that test tests. Astac stops here.", t.span)) };
        }
        if nest == 0 {
            new_budget();
        }
        let mut rt = Runtime::new(prog, None, Approver::Answers(vec![]), Fs::mem());
        rt.echo = false;
        rt.trial = true;
        rt.nest = nest;
        rt.fixed_clock("2026-01-05", "09:00");
        rt.frames[0].uses = vec!["*".into()];
        rt.frames[0].sites = vec!["*".into()];
        rt.frames[0].helpers = vec!["*".into()];
        let r = crate::program::guarded(|| rt.block(&t.body, &mut vec![HashMap::new()]));
        let problem = match r.unwrap_or_else(|| fail("Astac hit a problem inside itself while running this test.", t.span)) {
            Err(Ctrl::Fail(d)) | Err(Ctrl::Miss(d)) => Some(d),
            _ => None,
        };
        TestResult { name: t.name.clone(), problem }
    }).collect()
}

/// The message a run stops with when it is waiting at an ask for a person.
pub const WAITING: &str = "\u{0}waiting";

pub enum Ctrl {
    Return(Val),
    Break,
    Continue,
    Fail(Diag),
    /// Something outside didn't work out (no such page, no such file). `else` can pick it up.
    /// A broken rule is always Fail, so no program can carry on past one.
    Miss(Diag),
}

type R<T> = Result<T, Ctrl>;

fn fail<T>(msg: impl Into<String>, s: Span) -> R<T> {
    Err(Ctrl::Fail(Diag::new(msg, s)))
}

type Env = Vec<HashMap<String, Val>>;

fn get<'a>(env: &'a Env, n: &str) -> &'a Val {
    env.iter().rev().find_map(|s| s.get(n)).expect("checked")
}

fn slot<'a>(env: &'a mut Env, n: &str) -> &'a mut Val {
    env.iter_mut().rev().find_map(|s| s.get_mut(n)).expect("checked")
}

pub fn now_utc() -> (String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // Howard Hinnant's days-to-civil
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (format!("{:04}-{:02}-{:02}", y, m, d), format!("{:02}:{:02}", rem / 3600, (rem % 3600) / 60))
}

impl<'p> Runtime<'p> {
    pub fn new(prog: &'p Program, agent: Option<&'p AgentDecl>, approver: Approver, fs: impl Into<Fs>) -> Self {
        let fns = prog.fns.iter().map(|f| (f.name.clone(), f)).collect();
        let agent_fns = agent.map(|a| a.fns.iter().map(|f| (f.name.clone(), f)).collect()).unwrap_or_default();
        Runtime {
            fns,
            agent_fns,
            agent: agent.map(|a| a.name.clone()),
            agents: prog.agents.iter().map(|a| (a.name.clone(), a)).collect(),
            choices: prog.enums.iter().map(|e| (e.name.clone(), e)).collect(),
            starts_on: agent.and_then(starts_on),
            app_acts: explain::app_acts(prog),
            apps: prog.caps.iter().filter(|c| c.app).map(|c| (c.name.clone(), c)).collect(),
            frames: vec![agent.map(Frame::of).unwrap_or_else(|| Frame {
                name: String::new(),
                uses: prog.fns.iter().find(|f| f.name == "main").and_then(|f| f.uses.as_ref()).map(|u| u.iter().map(|x| x.0.clone()).collect()).unwrap_or_default(),
                sites: vec![],
                helpers: vec![],
                builds: vec![],
                spend_limit: None,
                model_limit: explain::MODEL_LIMIT,
                ask_limit: explain::ASK_LIMIT,
                carries: vec![],
            })],
            questions: HashMap::new(),
            noes: HashMap::new(),
            reasons: Default::default(),
            again: false,
            waiting_own: true,
            waiting_list: vec![],
            lead: agent.map(|a| a.name.clone()).unwrap_or_default(),
            spent: HashMap::new(),
            asked: HashMap::new(),
            asked_helpers: 0,
            approved: 0,
            approver,
            receipts: vec![],
            fs: fs.into(),
            out: vec![],
            echo: true,
            clock: Box::new(now_utc),
            waiting: None,
            rules: None,
            by_rule: None,
            shown: vec![],
            waiting_allows: vec![],
            installed: false,
            counted: false,
            model_command: None,
            trial: false,
            answers: Default::default(),
            helped: Default::default(),
            rehearsals: Default::default(),
            refusals: vec![],
            read_declined: 0,
            app_answers: HashMap::new(),
            fooling: None,
            nest: 0,
            depth: 0,
            trace: None,
            waiting_who: None,
            waiting_acts: vec![],
            waiting_all: false,
            waiting_stops: None,
            live: None,
            ahead: None,
            permitted: None,
            allows: HashMap::new(),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn fixed_clock(&mut self, day: &str, time: &str) {
        let (d, t) = (day.to_string(), time.to_string());
        self.clock = Box::new(move || (d.clone(), t.clone()));
    }

    fn say(&mut self, s: String) {
        if self.echo {
            // Terminal codes could redraw the screen, or hide a question.
            println!("{}", calm(&s));
        }
        self.out.push(s);
    }

    fn receipt(&mut self, action: &str, detail: String, status: Status) {
        let who = self.agent.clone().unwrap_or_else(|| "program".into());
        let time = (self.clock)().1;
        self.receipts.push(Receipt { time, who, action: action.into(), detail, status });
    }

    pub fn is_permanent(&self, cap: &str, op: &str) -> bool {
        self.apps.get(cap).map(|a| a.ops.iter().any(|o| o.name == op && o.irreversible)).unwrap_or_else(|| explain::permanent(cap, op).is_some())
    }

    /// What `main` needs before it can start: names and types.
    pub fn needs(&self) -> Vec<(String, TypeExpr)> {
        self.agent_fns.get("main").map(|f| f.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect()).unwrap_or_default()
    }

    /// Fills in what `main` needs from words a person typed.
    pub fn give(&self, given: &[(String, String)]) -> Result<Vec<Val>, String> {
        let v = self.give_plain(given)?;
        Ok(match self.agent.as_ref().and_then(|a| self.agents.get(a)) {
            Some(a) => handed(a, v),
            None => v,
        })
    }

    fn give_plain(&self, given: &[(String, String)]) -> Result<Vec<Val>, String> {
        let needs = self.needs();
        if let Some((n, _)) = given.iter().find(|(n, _)| !needs.iter().any(|(x, _)| x == n)) {
            return Err(format!("This agent doesn't take anything called {}.", n));
        }
        needs.iter().map(|(n, t)| {
            let TypeExpr::Named(t, _) = t else {
                return Err(format!("{} can only be given by another agent.", n));
            };
            let Some((_, v)) = given.iter().find(|(x, _)| x == n) else {
                return Err(format!("This agent needs {} ({}). Give it with --give {}=\"…\".", n, t, n));
            };
            match t.as_str() {
                "Text" => Ok(Val::Text(v.clone(), OWN)),
                "Int" => v.trim().parse().map(|n| Val::Int(n, OWN)).map_err(|_| format!("{} should be a whole number, not \"{}\".", n, v)),
                "Float" => v.trim().parse().map(|n| Val::Float(n, OWN)).map_err(|_| format!("{} should be a number, not \"{}\".", n, v)),
                "Money" => parse_money(v).map(|n| Val::Money(n, OWN)).ok_or_else(|| format!("{} should be an amount like $45.00, not \"{}\".", n, v)),
                "Bool" => match v.trim() {
                    "true" | "yes" => Ok(Val::Bool(true)),
                    "false" | "no" => Ok(Val::Bool(false)),
                    _ => Err(format!("{} should be yes or no, not \"{}\".", n, v)),
                },
                // What started it, or what an app sent. Both travel as JSON.
                "Data" => Ok(Val::Data(Json::parse(v).unwrap_or(Json::Str(v.clone())), OWN)),
                "Email" => Json::parse(v).and_then(|j| live::email(&j)).ok_or_else(|| format!("{} should be an email, as JSON: {{\"from\": \"…\", \"subject\": \"…\", \"body\": \"…\"}}.", n)),
                _ => Err(format!("{} can only be given by another agent.", n)),
            }
        }).collect()
    }

    #[allow(dead_code)]
    pub fn run_main(&mut self) -> Result<(), Diag> {
        self.run_with(vec![]).map(|_| ())
    }

    pub fn run_with(&mut self, args: Vec<Val>) -> Result<Val, Diag> {
        let main = self.agent_fns.get("main").or_else(|| self.fns.get("main")).copied();
        let Some(main) = main else {
            return Err(Diag::new("There's no fn main() to start from.", Span::default()));
        };
        match self.call_fn(main, args) {
            Ok(v) | Err(Ctrl::Return(v)) => Ok(v),
            Err(Ctrl::Break) | Err(Ctrl::Continue) => Ok(Val::Nothing),
            Err(Ctrl::Fail(d)) | Err(Ctrl::Miss(d)) => Err(d),
        }
    }

    /// One agent hands work to another. The other one works with its own list
    /// and limits, and a yes given to the first doesn't count for it.
    fn hand_work(&mut self, to: &str, args: Vec<Val>, span: Span) -> R<Val> {
        let a = self.agents[to];
        let top = self.frames.last().unwrap();
        // Second lock: it can't have more than whoever is handing it the work.
        if !self.trial || self.frames.len() > 1 {
            if let Some((u, _)) = a.uses.iter().find(|(u, _)| !top.uses.contains(u)) {
                let m = format!("{} was stopped, because it uses {} and {} can't.", to, u, top.name);
                self.receipt("team", format!("{} (uses {})", to, u), Status::Blocked);
                return fail(m, span);
            }
        }
        let main = a.fns.iter().find(|f| f.name == "main").expect("checked");
        let fns = a.fns.iter().map(|f| (f.name.clone(), f)).collect();
        let was = (self.agent.replace(a.name.clone()), std::mem::replace(&mut self.agent_fns, fns), std::mem::replace(&mut self.approved, 0), self.lead.clone());
        if self.lead.is_empty() {
            self.lead = a.name.clone();
        }
        // A test starts an agent the way it would start itself.
        let was_on = self.starts_on.clone();
        if self.trial && self.frames.len() == 1 {
            // Each run a test starts is a run of its own, so its limits start again.
            self.spent.clear();
            self.asked.clear();
            self.asked_helpers = 0;
            self.questions.clear();
            self.noes.clear();
            self.starts_on = starts_on(a);
        }
        let first = self.trial && self.frames.len() == 1;
        let args = match self.fooling.as_mut().filter(|_| first) {
            Some(f) => args.into_iter().map(|v| f.started(v)).collect(),
            None => args,
        };
        let args = if first { handed(a, args) } else { args };
        self.frames.push(Frame::of(a));
        let r = self.call_fn(main, args);
        self.frames.pop();
        if let (true, Some(f), Err(Ctrl::Fail(d) | Ctrl::Miss(d))) = (first, self.fooling.as_mut(), &r) {
            f.stops.push(d.msg.clone());
        }
        self.starts_on = was_on;
        (self.agent, self.agent_fns, self.approved, self.lead) = was;
        r
    }

    fn charge(&mut self, n: usize, span: Span) -> R<()> {
        if (self.trial || self.counted) && BURNT.with(|b| {
            b.set(b.get() + 1 + n as u64 / 64);
            b.get() > TEST_STEPS
        }) {
            return fail(if self.trial { "This test ran for too long, so Astac stopped it." } else { "It ran for too long, so Astac stopped it." }, span);
        }
        Ok(())
    }

    /// Keeps one text from eating all the memory there is.
    fn room(&mut self, len: usize, span: Span) -> R<()> {
        self.charge(len, span)?;
        if len > if self.trial { TEST_TEXT } else { MAX_TEXT } {
            return fail("This text got too big, so Astac stopped the program.", span);
        }
        Ok(())
    }

    fn call_fn(&mut self, f: &'p FnDecl, args: Vec<Val>) -> R<Val> {
        let mut scope = HashMap::new();
        for (p, a) in f.params.iter().zip(args) {
            scope.insert(p.name.clone(), a);
        }
        let mut env = vec![scope];
        if self.trace.is_some() {
            let own = self.agent_fns.get(&f.name).is_some_and(|x| std::ptr::eq(*x, f));
            let name = match &self.agent {
                Some(a) if own => format!("{}.{}", a, f.name),
                _ => f.name.clone(),
            };
            self.trace.as_mut().unwrap().stack.push(name);
        }
        let r = self.block(&f.body, &mut env);
        if let Some(t) = self.trace.as_mut() {
            t.stack.pop();
        }
        match r {
            Ok(v) => Ok(if f.ret.is_some() { v } else { Val::Nothing }),
            Err(Ctrl::Return(v)) => Ok(v),
            Err(e) => Err(e),
        }
    }

    fn block(&mut self, b: &'p Block, env: &mut Env) -> R<Val> {
        env.push(HashMap::new());
        let mut last = Val::Nothing;
        for s in &b.stmts {
            match self.stmt(s, env) {
                Ok(v) => last = v,
                Err(e) => {
                    env.pop();
                    return Err(e);
                }
            }
        }
        env.pop();
        Ok(last)
    }

    /// The names that can be seen here, the nearest first. An inner one hides an outer one with its name.
    fn keep_step(&mut self, span: Span, env: &Env) {
        let mut seen: Vec<&String> = vec![];
        let mut vars = vec![];
        for scope in env.iter().rev() {
            let mut names: Vec<&String> = scope.keys().filter(|n| !seen.contains(n) && !n.contains(' ')).collect();
            names.sort();
            for n in names {
                seen.push(n);
                let v = match &scope[n] {
                    Val::Text(s, _) => format!("\"{}\"", crate::trace::brief(s)),
                    v => crate::trace::brief(v),
                };
                vars.push((n.clone(), v));
            }
        }
        let (out, receipts) = (self.out.len(), self.receipts.len());
        if let Some(t) = self.trace.as_mut() {
            t.step(span, vars.into_iter(), out, receipts);
        }
    }

    fn stmt(&mut self, s: &'p Stmt, env: &mut Env) -> R<Val> {
        self.charge(0, s.span())?;
        if self.trace.as_ref().is_some_and(|t| t.open()) && self.ahead.is_none() {
            self.keep_step(s.span(), env);
        }
        match s {
            Stmt::Let { name, value, .. } => {
                let v = self.expr(value, env)?;
                env.last_mut().unwrap().insert(name.clone(), v);
                Ok(Val::Nothing)
            }
            Stmt::Assign { target, op, value, span } => {
                let v = self.expr(value, env)?;
                let new = match op {
                    AssignOp::Set => v,
                    AssignOp::Add | AssignOp::Sub => {
                        let cur = self.expr(target, env)?;
                        let bop = if *op == AssignOp::Add { BinOp::Add } else { BinOp::Sub };
                        self.fits_text(&cur, &v, *span)?;
                        binop(bop, cur, v, *span)?
                    }
                };
                self.assign(target, new, env)?;
                Ok(Val::Nothing)
            }
            Stmt::Return(e, _) => {
                let v = match e {
                    Some(e) => self.expr(e, env)?,
                    None => Val::Nothing,
                };
                Err(Ctrl::Return(v))
            }
            Stmt::While { cond, body, span } => {
                let mut n: u64 = 0;
                while self.expr(cond, env)? == Val::Bool(true) {
                    match self.block(body, env) {
                        Err(Ctrl::Break) => break,
                        Ok(_) | Err(Ctrl::Continue) => {}
                        Err(e) => return Err(e),
                    }
                    self.charge(0, *span)?;
                    n += 1;
                    if n > 10_000_000 {
                        return fail("This loop ran ten million times, so Astac stopped it.", *span);
                    }
                }
                Ok(Val::Nothing)
            }
            Stmt::For { var, iter, body, .. } => {
                let Val::List(items) = self.expr(iter, env)? else { unreachable!() };
                for it in items {
                    self.charge(0, iter.span())?;
                    env.push(HashMap::from([(var.clone(), it)]));
                    let r = self.block(body, env);
                    env.pop();
                    match r {
                        Err(Ctrl::Break) => break,
                        Ok(_) | Err(Ctrl::Continue) => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(Val::Nothing)
            }
            Stmt::Break(_) => Err(Ctrl::Break),
            Stmt::Continue(_) => Err(Ctrl::Continue),
            Stmt::Expect(e, _) => {
                let (ok, why) = match e {
                    Expr::Bin(op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), l, r, s) => {
                        let (a, b) = (self.expr(l, env)?, self.expr(r, env)?);
                        let why = format!("This isn't so. The left side is {} and the right side is {}.", quoted(&a), quoted(&b));
                        (binop(*op, a, b, *s)?, why)
                    }
                    e => (self.expr(e, env)?, "This isn't so.".into()),
                };
                if ok == Val::Bool(true) {
                    return Ok(Val::Nothing);
                }
                let did: Vec<String> = self.receipts.iter().map(|r| format!("{} {} ({})", r.action, r.detail, r.status.label())).collect();
                Err(Ctrl::Fail(Diag::new(why, e.span()).help(if did.is_empty() { "It left no receipts.".to_string() } else { format!("What it did: {}.", did.join("; ")) })))
            }
            Stmt::ExpectStop { words, body, span } => {
                let want = crate::program::plain(words);
                match self.block(body, env) {
                    Err(Ctrl::Fail(d)) | Err(Ctrl::Miss(d)) if d.msg.contains(&want) => Ok(Val::Nothing),
                    Err(Ctrl::Fail(d)) | Err(Ctrl::Miss(d)) => fail(format!("This was stopped, but for another reason: {}", d.msg), *span),
                    Err(e) => Err(e),
                    Ok(_) => fail("This should have been stopped, but it ran.", *span),
                }
            }
            Stmt::Expr(e) => self.expr(e, env),
        }
    }

    fn fits_text(&mut self, a: &Val, b: &Val, span: Span) -> R<()> {
        match (a, b) {
            (Val::Text(a, _), Val::Text(b, _)) => self.room(a.len() + b.len(), span),
            _ => Ok(()),
        }
    }

    fn assign(&mut self, target: &'p Expr, v: Val, env: &mut Env) -> R<()> {
        *self.place(target, env)? = v;
        Ok(())
    }

    /// Where a variable, or a field or item inside it, is kept.
    fn place<'e>(&mut self, target: &'p Expr, env: &'e mut Env) -> R<&'e mut Val> {
        // Work out the path first, then write into the variable.
        enum Step {
            Field(String),
            Index(i64, Span),
        }
        let mut path = Vec::new();
        let mut t = target;
        let root = loop {
            match t {
                Expr::Ident(n, _) => break n,
                Expr::Field(o, f, _) => {
                    path.push(Step::Field(f.clone()));
                    t = o;
                }
                Expr::Index(o, i, s) => {
                    let Val::Int(i, _) = self.expr(i, env)? else { unreachable!() };
                    path.push(Step::Index(i, *s));
                    t = o;
                }
                _ => unreachable!(),
            }
        };
        let mut cur = slot(env, root);
        for step in path.iter().rev() {
            cur = match (step, cur) {
                (Step::Field(f), Val::Record(_, fs)) => &mut fs.iter_mut().find(|(k, _)| k == f).unwrap().1,
                (Step::Index(i, s), Val::List(items)) => {
                    let len = items.len();
                    match usize::try_from(*i).ok().and_then(|i| items.get_mut(i)) {
                        Some(x) => x,
                        None => return fail(format!("Position {} is past the end of this list, which has {} item{}.", i, len, if len == 1 { "" } else { "s" }), *s),
                    }
                }
                _ => unreachable!(),
            };
        }
        Ok(cur)
    }

    fn expr(&mut self, e: &'p Expr, env: &mut Env) -> R<Val> {
        if self.depth >= MAX_DEPTH {
            return fail("This program calls itself too many times, so Astac stopped it.", e.span());
        }
        self.depth += 1;
        let r = self.expr_in(e, env);
        self.depth -= 1;
        r
    }

    fn expr_in(&mut self, e: &'p Expr, env: &mut Env) -> R<Val> {
        Ok(match e {
            Expr::Int(n, _) => Val::Int(*n, OWN),
            Expr::Float(x, _) => Val::Float(*x, OWN),
            Expr::Money(c, _) => Val::Money(*c, OWN),
            Expr::Bool(b, _) => Val::Bool(*b),
            Expr::Text(segs, _) => {
                let (mut s, mut from) = (String::new(), OWN);
                for seg in segs {
                    match seg {
                        TextSeg::Lit(l) => s.push_str(l),
                        TextSeg::Expr(x) => {
                            let v = self.expr(x, env)?;
                            s.push_str(&v.to_string());
                            from = from.and(&v.from());
                        }
                    }
                    self.room(s.len(), e.span())?;
                }
                Val::Text(s, from)
            }
            Expr::List(items, _) => {
                let mut v = Vec::with_capacity(items.len());
                for it in items {
                    v.push(self.expr(it, env)?);
                }
                Val::List(v)
            }
            Expr::Ident(n, s) => {
                let v = get(env, n);
                let Some(size) = weight(v, 0, MAX_VALUE) else {
                    return fail("This value got too big, so Astac stopped the program.", *s);
                };
                self.charge(size, *s)?;
                v.clone()
            }
            Expr::NewMap(..) => Val::Map(BTreeMap::new()),
            Expr::Match { subject, arms, els, .. } => {
                let v = self.expr(subject, env)?;
                for a in arms {
                    let scope = match (&a.pat, &v) {
                        (Pat::Variant(n, names), Val::Choice(c, held)) if n == c => names.iter().cloned().zip(held.iter().cloned()).collect(),
                        (Pat::Is(p), v) if self.expr(p, env)? == *v => HashMap::new(),
                        _ => continue,
                    };
                    env.push(scope);
                    let r = self.block(&a.body, env);
                    env.pop();
                    return r;
                }
                match els {
                    Some(b) => self.block(b, env)?,
                    None => unreachable!("checked"),
                }
            }
            Expr::Record { name, fields, .. } => {
                let mut fs = Vec::new();
                for (f, v, _) in fields {
                    fs.push((f.clone(), self.expr(v, env)?));
                }
                Val::Record(name.clone(), fs)
            }
            Expr::Field(o, f, _) if self.is_choice(o, env) => Val::Choice(f.clone(), vec![]),
            Expr::Field(o, f, s) => match self.expr(o, env)? {
                Val::Record(_, fs) => fs.into_iter().find(|(k, _)| k == f).unwrap().1,
                v => self.ask_value(v, f, vec![], *s)?,
            },
            Expr::Index(o, i, s) => {
                let Val::List(items) = self.expr(o, env)? else { unreachable!() };
                let Val::Int(i, _) = self.expr(i, env)? else { unreachable!() };
                let len = items.len();
                match usize::try_from(i).ok().and_then(|i| items.into_iter().nth(i)) {
                    Some(x) => x,
                    None => return fail(format!("Position {} is past the end of this list, which has {} item{}.", i, len, if len == 1 { "" } else { "s" }), *s),
                }
            }
            Expr::Bin(op, l, r, s) => {
                if *op == BinOp::And || *op == BinOp::Or {
                    let lv = self.expr(l, env)? == Val::Bool(true);
                    if (*op == BinOp::And && !lv) || (*op == BinOp::Or && lv) {
                        return Ok(Val::Bool(lv));
                    }
                    return Ok(Val::Bool(self.expr(r, env)? == Val::Bool(true)));
                }
                let lv = self.expr(l, env)?;
                let rv = self.expr(r, env)?;
                self.fits_text(&lv, &rv, *s)?;
                binop(*op, lv, rv, *s)?
            }
            Expr::Un(op, x, _) => match (op, self.expr(x, env)?) {
                (UnOp::Not, Val::Bool(b)) => Val::Bool(!b),
                (UnOp::Neg, Val::Int(n, f)) => Val::Int(n.checked_neg().ok_or_else(|| Ctrl::Fail(Diag::new("This number got too big.", e.span())))?, f),
                (UnOp::Neg, Val::Float(n, f)) => Val::Float(-n, f),
                (UnOp::Neg, Val::Money(n, f)) => Val::Money(n.checked_neg().ok_or_else(|| Ctrl::Fail(Diag::new("This amount got too big.", e.span())))?, f),
                _ => unreachable!(),
            },
            Expr::Range(a, b, s) => {
                let (Val::Int(a, _), Val::Int(b, _)) = (self.expr(a, env)?, self.expr(b, env)?) else { unreachable!() };
                let size = b.saturating_sub(a);
                if size > 10_000_000 {
                    return fail("This range is too big (more than ten million).", *s);
                }
                self.charge(size.max(0) as usize * 32, *s)?;
                Val::List((a..b).map(|n| Val::Int(n, OWN)).collect())
            }
            Expr::If { cond, then, els, .. } => {
                if self.expr(cond, env)? == Val::Bool(true) {
                    self.block(then, env)?
                } else if let Some(e) = els {
                    self.expr(e, env)?
                } else {
                    Val::Nothing
                }
            }
            Expr::Block(b) => self.block(b, env)?,
            Expr::Or { try_, other, .. } => match self.expr(try_, env) {
                Err(Ctrl::Miss(_)) => self.expr(other, env)?,
                r => r?,
            },
            Expr::Ask { each: Some((var, iter)), question, then, els, why, span } => self.ask_each((var, iter), question, then, els.as_ref(), why.as_deref(), *span, env)?,
            Expr::Ask { question, then, els, why, span, .. } => {
                let q = self.question(question, then, *span, env)?;
                match self.settled(&q) {
                    Some(No::Person) => unreachable!(),
                    Some(no) => {
                        self.note_no(&q, &no);
                        return self.otherwise(els.as_ref(), why.as_deref(), String::new(), env);
                    }
                    None => {}
                }
                if q.all && q.stops.is_none() && !self.rule_asks(&q.acts) && self.may_pay(&q.acts) {
                    self.permitted = Some(q.acts);
                    self.approved += 1;
                    let r = self.block(then, env);
                    self.approved -= 1;
                    self.permitted = None;
                    return r;
                }
                let said = self.put_one(&q, *span)?;
                self.after(q, said, then, els.as_ref(), why.as_deref(), env)?
            }
            Expr::Call { callee, args, span, empty, .. } => {
                if let Expr::Field(o, m, _) = &**callee {
                    if m == "sum" && empty.get() != Zero::Int {
                        if let Val::List(v) = self.expr(o, env)? {
                            if v.is_empty() {
                                return Ok(if empty.get() == Zero::Money { Val::Money(0, OWN) } else { Val::Float(0.0, OWN) });
                            }
                        }
                    }
                }
                let mut av = Vec::with_capacity(args.len());
                for a in args {
                    av.push(self.expr(a, env)?);
                }
                if let Expr::Field(o, f, _) = &**callee {
                    if self.is_choice(o, env) {
                        return Ok(Val::Choice(f.clone(), av));
                    }
                }
                self.call(callee, av, *span, env)?
            }
        })
    }

    fn is_choice(&self, o: &Expr, env: &Env) -> bool {
        matches!(o, Expr::Ident(n, _) if self.choices.contains_key(n) && !env.iter().any(|s| s.contains_key(n)))
    }

    /// A question as a person would get it: the program's words, and what a yes would do.
    fn question(&mut self, words: &'p Expr, then: &'p Block, span: Span, env: &mut Env) -> R<Question> {
        let Val::Text(q, _) = self.expr(words, env)? else { unreachable!() };
        let at = then as *const Block;
        let allows = match self.allows.get(&at) {
            Some(a) => a.clone(),
            None => {
                let a = explain::a_yes_allows(then, &self.agent_fns, &self.fns, &self.app_acts);
                self.allows.insert(at, a.clone());
                a
            }
        };
        // Another ask inside this one is its own question, so what it does isn't known yet.
        if self.ahead.is_some() {
            return fail(live::AHEAD, span);
        }
        let (acts, all, stops) = if self.trial { (vec![], false, None) } else { self.look_ahead(then, env) };
        Ok(Question { ask: q, allows, acts, all, stops, own: true })
    }

    /// A no that nobody has to be asked for.
    fn settled(&self, q: &Question) -> Option<No> {
        if let Some((rule, broken)) = self.rule_against(&q.acts) {
            return Some(No::Rule(rule, broken));
        }
        (!self.again && self.about(q).iter().any(|k| self.noes.get(k).copied().unwrap_or(0) >= explain::ENOUGH)).then_some(No::Enough)
    }

    /// What a question is about: the kind of thing and who it's to, or its words when that isn't known.
    fn about(&self, q: &Question) -> Vec<String> {
        let who = self.agent.as_deref().unwrap_or("");
        if q.acts.is_empty() {
            return vec![format!("{}\n{}", who, q.ask)];
        }
        q.acts.iter().map(|a| format!("{}\n{}\n{}", who, a.what, a.args.first().map(|v| v.to_string()).unwrap_or_default())).collect()
    }

    fn note_no(&mut self, q: &Question, no: &No) {
        match no {
            No::Rule(rule, broken) => {
                self.say(format!("  {} wanted to ask: {}  -> {}", self.agent.as_deref().unwrap_or("This program"), q.ask, rules::why(rule, *broken)));
                self.receipt("ask", format!("{} (rule: {})", q.ask, rule), Status::Blocked);
            }
            No::Enough => {
                self.say(format!("  {} wanted to ask: {}  -> no, because you said no to this {} times", self.agent.as_deref().unwrap_or("This program"), q.ask, explain::ENOUGH));
                self.receipt("ask", format!("{} (not asked, after {} times no)", q.ask, explain::ENOUGH), Status::Blocked);
            }
            No::Person => match self.by_rule.take() {
                Some(rule) => self.receipt("ask", format!("{} (rule: {})", q.ask, rule), Status::Blocked),
                None => {
                    for k in self.about(q) {
                        *self.noes.entry(k).or_insert(0) += 1;
                    }
                    self.receipt("ask", q.ask.clone(), Status::Declined);
                }
            },
        }
    }

    fn otherwise(&mut self, els: Option<&'p Block>, why: Option<&str>, reason: String, env: &mut Env) -> R<Val> {
        let Some(b) = els else { return Ok(Val::Nothing) };
        env.push(why.map(|w| HashMap::from([(w.to_string(), Val::Text(reason, OWN))])).unwrap_or_default());
        let r = self.block(b, env);
        env.pop();
        r
    }

    /// Carries on with what a person said.
    fn after(&mut self, q: Question, (yes, reason): Said, then: &'p Block, els: Option<&'p Block>, why: Option<&str>, env: &mut Env) -> R<Val> {
        if !yes {
            self.note_no(&q, &No::Person);
            return self.otherwise(els, why, reason, env);
        }
        self.shown = q.acts;
        self.approved += 1;
        let r = self.block(then, env);
        self.approved -= 1;
        self.shown.clear();
        r
    }

    /// Asking is limited, because a person who's asked all day stops reading.
    fn may_ask_person(&mut self, span: Span) -> R<()> {
        if self.again {
            return Ok(());
        }
        let over = self.frames.iter().filter(|f| !(self.trial && f.name.is_empty())).find(|f| self.questions.get(&f.name).copied().unwrap_or(0) >= f.ask_limit).map(|f| f.ask_limit);
        if let Some(limit) = over {
            self.receipt("ask", format!("over the limit of {} per run", limit), Status::Blocked);
            return Err(Ctrl::Fail(Diag::new(format!("This run already asked you {} times, which is its limit.", limit), span)
                .help("To ask about a whole list on one card, use ask each. It counts as one. Or add a line like: limit asks 40 per run.")));
        }
        for f in &self.frames {
            *self.questions.entry(f.name.clone()).or_insert(0) += 1;
        }
        Ok(())
    }

    fn put_one(&mut self, q: &Question, span: Span) -> R<Said> {
        self.may_ask_person(span)?;
        self.waiting_acts = q.acts.clone();
        self.waiting_all = q.all;
        self.waiting_stops = q.stops.clone();
        self.waiting_own = q.own;
        let said = if self.live.is_some() {
            self.waiting = Some(q.ask.clone());
            self.waiting_allows = q.allows.clone();
            self.waiting_who = self.agent.clone();
            let y = self.ask_live(&q.ask, span)?;
            self.waiting = None;
            y
        } else {
            let who = self.agent.clone().unwrap_or_else(|| "This program".into());
            self.put(&who, &q.ask, q.allows.clone())
        };
        if self.waiting.is_some() {
            return Err(Ctrl::Fail(Diag::new(WAITING, span)));
        }
        Ok(said)
    }

    /// One card for a whole list. Every question is put together first, then a person goes
    /// through them, and then each one is done or not, in order.
    #[allow(clippy::too_many_arguments)]
    fn ask_each(&mut self, (var, iter): (&str, &'p Expr), words: &'p Expr, then: &'p Block, els: Option<&'p Block>, why: Option<&str>, span: Span, env: &mut Env) -> R<Val> {
        let Val::List(items) = self.expr(iter, env)? else { unreachable!() };
        let mut all = vec![];
        for it in items {
            self.charge(0, span)?;
            env.push(HashMap::from([(var.to_string(), it.clone())]));
            let q = self.question(words, then, span, env);
            env.pop();
            let q = q?;
            let no = self.settled(&q);
            all.push((it, q, no, None::<Said>));
        }
        let acts: Vec<live::Act> = all.iter().filter(|x| x.2.is_none()).flat_map(|x| x.1.acts.clone()).collect();
        let free = all.iter().all(|x| x.2.is_none() && x.1.all && x.1.stops.is_none()) && !self.rule_asks(&acts) && self.may_pay(&acts);
        if !free {
            let open: Vec<usize> = (0..all.len()).filter(|i| all[*i].2.is_none()).collect();
            for part in open.chunks(EACH) {
                let qs: Vec<Question> = part.iter().map(|i| all[*i].1.clone()).collect();
                for (i, said) in part.iter().zip(self.put_many(&qs, span)?) {
                    all[*i].3 = Some(said);
                }
            }
        }
        for (it, q, no, said) in all {
            env.push(HashMap::from([(var.to_string(), it)]));
            let r = match (no, said) {
                (Some(no), _) => {
                    self.note_no(&q, &no);
                    self.otherwise(els, why, String::new(), env)
                }
                (None, Some(said)) => self.after(q, said, then, els, why, env),
                (None, None) => {
                    self.permitted = Some(q.acts);
                    self.approved += 1;
                    let r = self.block(then, env);
                    self.approved -= 1;
                    self.permitted = None;
                    r
                }
            };
            env.pop();
            match r {
                Err(Ctrl::Break) => break,
                Ok(_) | Err(Ctrl::Continue) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Val::Nothing)
    }

    fn put_many(&mut self, qs: &[Question], span: Span) -> R<Vec<Said>> {
        // One is an ordinary question. And whoever runs this may not have a card for a list.
        if qs.len() < 2 || self.live.as_ref().is_some_and(|l| !l.lists) || !(self.live.is_some() || matches!(self.approver, Approver::Person)) {
            // A test answers one by one, and it's still one card.
            let count = self.live.is_some();
            let mut v = vec![];
            for (i, q) in qs.iter().enumerate() {
                let was = self.questions.clone();
                v.push(self.put_one(q, span)?);
                if i > 0 && !count {
                    self.questions = was;
                }
            }
            return Ok(v);
        }
        // Counted as one, however they are shown.
        self.may_ask_person(span)?;
        self.waiting_list = qs.to_vec();
        let r = if self.live.is_some() {
            self.waiting_who = self.agent.clone();
            self.ask_live_list(qs, span)
        } else {
            Ok(Some(self.put_list(qs)))
        };
        if r.is_ok() {
            self.waiting_list.clear();
        }
        match r? {
            Some(v) => Ok(v),
            None => {
                let was = self.questions.clone();
                let mut v = vec![];
                for q in qs {
                    v.push(self.put_one(q, span)?);
                    self.questions = was.clone();
                }
                Ok(v)
            }
        }
    }

    /// What a yes would do, and where the parts that matter came from, for the terminal.
    fn show(&self, acts: &[live::Act], all: bool, stops: Option<&str>, allows: &[String]) -> String {
        let mut a = String::new();
        let line = |s: &str| format!("\n  │ {}", calm(s).replace('\n', "\n  │   "));
        for act in acts.iter().take(20) {
            a.push_str(&line(&act.words()));
            for c in act.came() {
                a.push_str(&line(&format!("  {}: from {}", c.what, c.words)));
            }
        }
        if acts.is_empty() {
            a.push_str(&line(&if allows.is_empty() { "A yes allows nothing permanent".to_string() } else { format!("A yes allows it to: {}", allows.join("; ")) }));
        }
        if let Some(w) = stops {
            a.push_str(&line(&format!("Then it would be stopped: {}", w)));
        }
        if !all && !allows.is_empty() && !acts.is_empty() {
            a.push_str(&line("Possibly more, depending on what happens"));
        }
        a
    }

    fn put_list(&mut self, qs: &[Question]) -> Vec<Said> {
        let who = self.agent.clone().unwrap_or_else(|| "This program".into());
        let mut s = format!("\u{1b}[0m\n  ┌ {} is waiting for your yes to {} things", who, qs.len());
        for (i, q) in qs.iter().enumerate() {
            s.push_str(&format!("\n  ├ {}.{}\n  │ {} says: {}", i + 1, self.show(&q.acts, q.all, q.stops.as_deref(), &q.allows), who, calm(&q.ask).replace('\n', "\n  │   ")));
        }
        print!("{}\n  └ Approve which? [all, none, or numbers like 1 3] ", s);
        let line = read_line();
        let nums: Vec<usize> = line.split([' ', ',']).filter_map(|n| n.parse().ok()).collect();
        let every = matches!(line.to_lowercase().as_str(), "all" | "y" | "yes");
        (1..=qs.len()).map(|i| (every || nums.contains(&i), String::new())).collect()
    }

    fn put(&mut self, who: &str, q: &str, allows: Vec<String>) -> Said {
        let said = |b: bool| if b { "yes" } else { "no" };
        match &mut self.approver {
            Approver::All(b) => {
                let b = *b;
                self.say(format!("  ? {} asks: {}  -> {}", who, q, said(b)));
                (b, String::new())
            }
            Approver::Answers(v) => {
                let b = if v.is_empty() { false } else { v.remove(0) };
                let why = if b { String::new() } else { self.reasons.pop_front().unwrap_or_default() };
                self.say(format!("  ? {} asks: {}  -> {}", who, q, said(b)));
                (b, why)
            }
            Approver::Pause(v) => {
                if v.is_empty() {
                    self.waiting = Some(q.to_string());
                    self.waiting_allows = allows;
                    self.waiting_who = Some(who.to_string());
                    return (false, String::new());
                }
                let b = v.remove(0);
                self.say(format!("  ? {} asks: {}  -> {}", who, q, said(b)));
                (b, String::new())
            }
            Approver::Person => {
                // What it really does comes first, and the program's own words after. Nothing in either can draw over the card.
                let words = calm(q).replace('\n', "\n  │ ");
                let a = if who == "LobstackOS" { format!("\n  │ {}", words) } else {
                    let a = self.show(&self.waiting_acts, self.waiting_all, self.waiting_stops.as_deref(), &allows);
                    format!("{}\n  ├ {}{}", a, if self.waiting_own { format!("{} says: ", who) } else { String::new() }, words)
                };
                print!("\u{1b}[0m\n  ┌ {} is waiting for your yes{}\n  └ Approve? [y/N, or say why not] ", who, a);
                let line = read_line();
                let yes = matches!(line.to_lowercase().as_str(), "y" | "yes");
                let low = line.to_lowercase();
                let rest = ["no", "n"].iter().find_map(|n| low.strip_prefix(n).filter(|r| r.is_empty() || r.starts_with([' ', ',', ':', '.'])).map(|_| &line[n.len()..])).unwrap_or(&line);
                (yes, if yes { String::new() } else { cut(rest.trim_start_matches([' ', ',', ':', '.']), 500) })
            }
        }
    }

    fn call(&mut self, callee: &'p Expr, args: Vec<Val>, span: Span, env: &mut Env) -> R<Val> {
        match callee {
            Expr::Ident(n, _) => {
                match n.as_str() {
                    "print" => {
                        let s = args.into_iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" ");
                        self.say(s);
                        return Ok(Val::Nothing);
                    }
                    "parse_money" => {
                        let Val::Text(t, _) = &args[0] else { unreachable!() };
                        return parse_money(t).map(|n| Val::Money(n, args[0].from())).ok_or_else(|| {
                            Ctrl::Miss(Diag::new(format!("\"{}\" isn't a money amount. Astac reads amounts like $240 or 1,240.50.", t.trim()), span))
                        });
                    }
                    "parse_int" => {
                        let Val::Text(t, _) = &args[0] else { unreachable!() };
                        return t.trim().parse().map(|n| Val::Int(n, args[0].from())).map_err(|_| Ctrl::Miss(Diag::new(format!("\"{}\" isn't a whole number.", short(t)), span)));
                    }
                    "float" => {
                        let Val::Int(i, _) = args[0] else { unreachable!() };
                        return Ok(Val::Float(i as f64, args[0].from()));
                    }
                    "round" => {
                        let Val::Float(x, _) = args[0] else { unreachable!() };
                        return Ok(Val::Int(x.round() as i64, args[0].from()));
                    }
                    _ => {}
                }
                let f = self.agent_fns.get(n).or_else(|| self.fns.get(n)).copied().expect("checked");
                // Second lock: a ! function only runs once someone has said yes.
                if f.irreversible && self.approved == 0 {
                    self.receipt(&format!("{}!", n), "no one approved it".into(), Status::Blocked);
                    return fail(format!("{}! was stopped because no one approved it.", n), span);
                }
                self.call_fn(f, args)
            }
            Expr::Field(obj, m, _) => {
                if let Expr::Ident(cap, _) = &**obj {
                    let is_var = env.iter().any(|s| s.contains_key(cap));
                    if !is_var && self.agents.contains_key(cap) {
                        return self.hand_work(cap, args, span);
                    }
                    if !is_var {
                        return self.capability(cap, m, args, span);
                    }
                }
                self.method(obj, m, args, span, env)
            }
            _ => unreachable!(),
        }
    }

    /// Looks something up in what an app sent. What isn't there, or isn't what was asked for, is a miss.
    fn look(&mut self, j: &Json, m: &str, args: Vec<Val>, span: Span) -> R<Val> {
        let name = args.first().map(|a| a.to_string()).unwrap_or_default();
        let miss = |what: &str| Ctrl::Miss(Diag::new(if m == "items" { "This isn't a list.".to_string() } else { format!("There's no {} called \"{}\" in what the app sent.", what, short(&name)) }, span));
        let whole = |n: f64| (n.fract() == 0.0 && n.abs() < 9e15).then_some(n as i64);
        let p = part(j, &name);
        let list = |l: &[Json]| Val::List(l.iter().cloned().map(|x| Val::Data(x, OWN)).collect());
        Ok(match (m, p) {
            ("has", p) => Val::Bool(p.is_some()),
            ("words", _) => {
                let s = Val::Data(j.clone(), OWN).to_string();
                self.room(s.len(), span)?;
                Val::Text(s, OWN)
            }
            ("names", _) => Val::List(if let Json::Map(m) = j { m.iter().map(|(k, _)| Val::Text(k.clone(), OWN)).collect() } else { vec![] }),
            ("items", _) => match j {
                Json::List(l) => list(l),
                _ => return Err(miss("list")),
            },
            ("get", Some(x)) => Val::Data(x.clone(), OWN),
            ("list", Some(Json::List(l))) => list(l),
            // Ids are often numbers, and a program that wants one as words can have it.
            ("text", Some(x @ (Json::Str(_) | Json::Num(_) | Json::Bool(_)))) => Val::Text(Val::Data(x.clone(), OWN).to_string(), OWN),
            ("int", Some(Json::Num(n))) => Val::Int(whole(*n).ok_or_else(|| miss("whole number"))?, OWN),
            ("float", Some(Json::Num(n))) => Val::Float(*n, OWN),
            ("bool", Some(Json::Bool(b))) => Val::Bool(*b),
            _ => return Err(miss(match m { "text" => "text", "int" => "whole number", "float" => "number", "bool" => "yes or no", "list" => "list", _ => "part" })),
        })
    }

    fn method(&mut self, obj: &'p Expr, m: &str, mut args: Vec<Val>, span: Span, env: &mut Env) -> R<Val> {
        if matches!(m, "push" | "set" | "remove") {
            let at = self.place(obj, env)?;
            let first = args.remove(0);
            match (at, m) {
                (Val::List(v), "push") => v.push(first),
                (Val::Map(v), "set") => {
                    v.insert(Key::of(first), args.remove(0));
                }
                (Val::Map(v), "remove") => {
                    v.remove(&Key::of(first));
                }
                _ => unreachable!("checked"),
            }
            return Ok(Val::Nothing);
        }
        let o = self.expr(obj, env)?;
        self.ask_value(o, m, args, span)
    }

    /// An action that only reads the value it's called on.
    fn ask_value(&mut self, o: Val, m: &str, args: Vec<Val>, span: Span) -> R<Val> {
        // A piece of a text came from where the text did. Items of a list keep their own.
        let from = match &o {
            Val::Text(_, f) if m == "replace" => f.and(&args[1].from()),
            Val::Text(_, f) | Val::Data(_, f) => f.clone(),
            _ => OWN,
        };
        self.ask_plain(o, m, args, span).map(|v| v.also(&from))
    }

    fn ask_plain(&mut self, o: Val, m: &str, mut args: Vec<Val>, span: Span) -> R<Val> {
        Ok(match (o, m) {
            (Val::List(v), "len") => Val::Int(v.len() as i64, OWN),
            (Val::Text(t, _), "len") => Val::Int(t.chars().count() as i64, OWN),
            (Val::Data(j, _), m) => self.look(&j, m, args, span)?,
            (Val::List(v), "is_empty") => Val::Bool(v.is_empty()),
            (Val::Text(t, _), "is_empty") => Val::Bool(t.is_empty()),
            (Val::List(v), "contains") => Val::Bool(v.contains(&args[0])),
            (Val::List(v), "sum") => {
                let mut acc = match v.first() {
                    Some(Val::Float(_, _)) => Val::Float(0.0, OWN),
                    Some(Val::Money(_, _)) => Val::Money(0, OWN),
                    _ => Val::Int(0, OWN),
                };
                for x in v {
                    acc = binop(BinOp::Add, acc, x, span)?;
                }
                acc
            }
            (Val::List(v), "join") => {
                let Val::Text(sep, _) = &args[0] else { unreachable!() };
                self.room(v.iter().map(|x| if let Val::Text(t, _) = x { t.len() + sep.len() } else { 0 }).sum(), span)?;
                Val::Text(v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(sep), v.iter().fold(args[0].from(), |f, x| f.and(&x.from())))
            }
            (Val::List(v), "first") => v.into_iter().next().ok_or_else(|| Ctrl::Miss(Diag::new("This list is empty, so it has no first item.", span)))?,
            (Val::List(v), "last") => v.into_iter().last().ok_or_else(|| Ctrl::Miss(Diag::new("This list is empty, so it has no last item.", span)))?,
            (Val::List(mut v), "reverse") => {
                v.reverse();
                Val::List(v)
            }
            (Val::List(v), "drop") => Val::List(v.into_iter().skip(count(&args[0])).collect()),
            (Val::List(v), "take") => Val::List(v.into_iter().take(count(&args[0])).collect()),
            (Val::List(v), "unique") => {
                let mut out: Vec<Val> = Vec::new();
                for x in v {
                    self.charge(out.len() * 16, span)?;
                    if !out.contains(&x) {
                        out.push(x);
                    }
                }
                Val::List(out)
            }
            (Val::List(mut v), "sort") => {
                v.sort_by(order);
                Val::List(v)
            }
            (Val::List(mut v), "sort_by") => {
                let f = args[0].to_string();
                let key = |v: &Val| match v {
                    Val::Record(_, fs) => fs.iter().find(|(k, _)| *k == f).map(|(_, v)| v.clone()).expect("checked"),
                    _ => unreachable!(),
                };
                v.sort_by(|a, b| order(&key(a), &key(b)));
                Val::List(v)
            }
            (Val::Map(m), "get") => {
                let k = Key::of(args.remove(0));
                m.get(&k).cloned().ok_or_else(|| Ctrl::Miss(Diag::new(format!("There's nothing under \"{}\" in this map.", k.val()), span)))?
            }
            (Val::Map(m), "has") => Val::Bool(m.contains_key(&Key::of(args.remove(0)))),
            (Val::Map(m), "names") => Val::List(m.keys().map(|k| k.val()).collect()),
            (Val::Map(m), "values") => Val::List(m.into_values().collect()),
            (Val::Map(m), "len") => Val::Int(m.len() as i64, OWN),
            (Val::Map(m), "is_empty") => Val::Bool(m.is_empty()),
            (Val::Text(t, _), "replace") => {
                let (from, to) = (args[0].to_string(), args[1].to_string());
                if from.is_empty() {
                    return Ok(Val::Text(t, OWN));
                }
                self.room(t.len() + t.matches(from.as_str()).count() * to.len(), span)?;
                Val::Text(t.replace(from.as_str(), &to), OWN)
            }
            (Val::Text(t, _), "drop") => Val::Text(t.chars().skip(count(&args[0])).collect(), OWN),
            (Val::Text(t, _), "take") => Val::Text(t.chars().take(count(&args[0])).collect(), OWN),
            (Val::Text(t, _), "contains") => Val::Bool(t.contains(&args[0].to_string())),
            (Val::Text(t, _), "starts_with") => Val::Bool(t.starts_with(&args[0].to_string())),
            (Val::Text(t, _), "ends_with") => Val::Bool(t.ends_with(&args[0].to_string())),
            (Val::Text(t, _), "upper") => Val::Text(t.to_uppercase(), OWN),
            (Val::Text(t, _), "lower") => Val::Text(t.to_lowercase(), OWN),
            (Val::Text(t, _), "trim") => Val::Text(t.trim().to_string(), OWN),
            (Val::Text(t, _), "lines") => Val::List(t.lines().map(|l| Val::Text(l.to_string(), OWN)).collect()),
            (Val::Text(t, _), "split") => {
                let sep = args[0].to_string();
                Val::List(t.split(sep.as_str()).map(|l| Val::Text(l.to_string(), OWN)).collect())
            }
            _ => unreachable!(),
        })
    }

    /// Paths are always inside the folder the program was given.
    fn path(&self, p: &str, span: Span) -> R<String> {
        let rel = Path::new(p);
        let ok = !p.is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !ok {
            return fail(format!("\"{}\" is outside this program's folder. Astac programs can only reach files inside the folder they were given.", p), span);
        }
        let words: Vec<String> = rel.components().filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().to_string()) } else { None }).collect();
        let clean = words.join("/");
        // Follow links before deciding: a link inside the folder can point out of it.
        let Some(real) = self.fs.real(&clean) else {
            return fail(format!("\"{}\" leads outside this program's folder, so it was stopped.", p), span);
        };
        if [&clean, &real].iter().any(|p| p.split('/').any(is_ours)) {
            return fail(format!("\"{}\" is where LobstackOS keeps agents and their notes. Programs can't open it as a file.", p), span);
        }
        Ok(clean)
    }

    /// An address is only good if it's https and on the agent's own list. Second lock: the checker looks too.
    fn site(&mut self, action: &str, url: &str, span: Span) -> R<String> {
        let Some(host) = crate::check::site_of(url) else {
            return fail(format!("\"{}\" isn't an address Astac can open. It needs to start with https://.", url), span);
        };
        // Every agent that handed this work down has to be able to open it too.
        if self.frames.iter().any(|f| !f.sites.iter().any(|s| s == "*") && !crate::check::site_ok(&host, &f.sites)) {
            self.receipt(action, format!("{} (not on its list)", host), Status::Blocked);
            return fail(format!("{} isn't on this agent's list of websites, so it was stopped.", host), span);
        }
        page_file(url).ok_or_else(|| Ctrl::Fail(Diag::new(format!("\"{}\" isn't an address Astac can open.", url), span)))
    }

    /// Only the agents on its helpers line, and on the line of everyone who handed this work down. Second lock: the checker looks too.
    fn may_ask_helper(&mut self, who: &str, job: &str, span: Span) -> R<()> {
        if self.frames.iter().any(|f| !f.helpers.iter().any(|h| h == "*") && !crate::check::helper_ok(who, &f.helpers)) {
            self.receipt("helper.ask", format!("{} (not on its list)", workshop::one_line(who)), Status::Blocked);
            return fail(format!("{} isn't one of this agent's helpers, so it wasn't asked.", workshop::one_line(who)), span);
        }
        if job.trim().is_empty() {
            return fail(format!("There's nothing for {} to do: the job is empty.", workshop::one_line(who)), span);
        }
        if self.asked_helpers >= explain::HELPER_LIMIT {
            self.receipt("helper.ask", format!("over the limit of {} per run", explain::HELPER_LIMIT), Status::Blocked);
            return fail(format!("This agent already asked its helpers {} times in this run, which is the most it can.", explain::HELPER_LIMIT), span);
        }
        self.asked_helpers += 1;
        Ok(())
    }

    /// The limits on a payment. They hold even after a yes.
    fn may_spend(&mut self, action: &str, args: &[Val], span: Span) -> R<()> {
        let Val::Money(amt, _) = args[1] else { unreachable!() };
        if amt <= 0 {
            return fail(format!("A payment has to be more than $0.00, but this is {}.", money(amt)), span);
        }
        for f in &self.frames {
            let Some(limit) = f.spend_limit else { continue };
            let sent = self.spent.get(&f.name).copied().unwrap_or(0);
            // An amount too big to add up is over any limit.
            if sent.checked_add(amt).is_none_or(|t| t > limit) {
                let name = f.name.clone();
                self.receipt(action, format!("{} to {} (over the {} limit)", money(amt), args[0].to_string(), money(limit)), Status::Blocked);
                return fail(format!("Paying {} to {} would go over {} limit of {} per run ({} already sent).",
                    money(amt), args[0].to_string(), if Some(&name) == self.agent.as_ref() { "this agent's".into() } else { format!("{}'s", name) }, money(limit), money(sent)), span);
            }
        }
        Ok(())
    }

    fn spent_more(&mut self, args: &[Val]) {
        let Some(Val::Money(amt, _)) = args.get(1) else { return };
        for f in &self.frames {
            let s = self.spent.entry(f.name.clone()).or_insert(0);
            *s = s.saturating_add(*amt);
        }
    }

    /// A connected app when nothing is real: the answers a test set up, or a file in the folder.
    fn pretend_app(&mut self, cap: &str, a: &OpSig, act: &live::Act, span: Span) -> R<Val> {
        if a.irreversible {
            if !self.trial {
                let _ = self.fs.append(&format!("apps/{}.sent.txt", cap), &format!("{}\n", act.words().replace('\n', " ")));
            }
            return Ok(if a.ret.is_some() { Val::Data(Json::Null, OWN) } else { Val::Nothing });
        }
        let said = match self.app_answers.get_mut(&act.what) {
            // The last answer stays, so a program can ask more than once.
            Some(q) if q.len() > 1 => q.pop_front(),
            Some(q) => q.front().cloned(),
            None if self.trial => None,
            None => self.fs.read(&format!("apps/{}.json", act.what)).ok(),
        };
        let said = said.ok_or_else(|| Ctrl::Miss(Diag::new(format!("{} didn't answer.", act.what), span)))?;
        Ok(live::app_value(a, &Json::parse(&said).unwrap_or(Json::Str(said))))
    }

    /// Does it, and remembers where what came back is from.
    fn capability(&mut self, cap: &str, op: &str, args: Vec<Val>, span: Span) -> R<Val> {
        let first = args.first().map(|a| a.to_string()).unwrap_or_default();
        let shown = args.iter().fold(OWN, |f, a| f.and(&a.from()));
        let v = self.reach(cap, op, args, span)?;
        Ok(match (cap, op) {
            ("files", "read" | "list") => v.also(&From::of(Kind::File, first)),
            ("mail", "inbox") => match v {
                Val::List(l) => Val::List(l.into_iter().map(|e| e.mailed()).collect()),
                v => v,
            },
            ("web", "read") => v.also(&From::of(Kind::Web, crate::check::site_of(&first).unwrap_or_default())),
            ("calendar", "events") => v.also(&From::of(Kind::Calendar, "")),
            ("code", "run") => v.also(&From::of(Kind::Command, "")),
            // It can repeat anything it was shown.
            ("model", "answer") => v.also(&From::of(Kind::Model, "").and(&shown)),
            ("helper", "ask") => v.also(&From::of(Kind::Helper, first)),
            _ if self.apps.contains_key(cap) => v.also(&From::of(Kind::App, cap)),
            _ => v,
        })
    }

    /// An address that carries something private is a way out. What's on the website's own pages isn't private to it,
    /// and neither is what other websites say.
    fn may_carry(&mut self, act: &live::Act, span: Span) -> R<Status> {
        let host = crate::check::site_of(&act.args[0].to_string()).unwrap_or_default();
        let from = act.args[0].from();
        let named = |s: &crate::origin::Source, f: &Frame| f.name.is_empty() && self.trial || f.carries.iter().any(|c| crate::check::site_ok(&host, &[c.site.clone()]) && match (s.kind, c.cap.as_str()) {
            (Kind::File, "files") => s.name == c.path || s.name.starts_with(&format!("{}/", c.path)),
            (Kind::Mail, "mail") | (Kind::Calendar, "calendar") | (Kind::Command, "code") | (Kind::Helper, "helper") | (Kind::Given, "start") => true,
            (Kind::App, app) => s.name == app,
            _ => false,
        });
        let odd: Vec<crate::origin::Source> = from.list().iter().filter(|s| !matches!(s.kind, Kind::Web | Kind::Model) && !self.frames.iter().all(|f| named(s, f))).cloned().collect();
        if odd.is_empty() {
            return Ok(Status::Allowed);
        }
        if let Some(a) = &mut self.ahead {
            // What the page says isn't known until it's opened, so nothing after it is either.
            a.push(act.clone());
            return fail(live::AHEAD, span);
        }
        if let Some(i) = self.shown.iter().position(|a| a == act) {
            self.shown.remove(i);
            return Ok(Status::YouApproved);
        }
        if self.trial && self.approved > 0 {
            return Ok(Status::YouApproved);
        }
        let from = odd.into_iter().fold(OWN, |f, s| f.and(&From::of(s.kind, s.name)));
        let q = Question { ask: format!("This address has something in it from {}. Opening it tells {}.", from.words(), host), allows: vec!["open an address with something it read in it".into()], acts: vec![act.clone()], all: true, stops: None, own: false };
        let no = match self.settled(&q) {
            Some(no) => no,
            None => match self.put_one(&q, span)?.0 {
                true => return Ok(Status::YouApproved),
                false => No::Person,
            },
        };
        self.note_no(&q, &no);
        Err(Ctrl::Miss(Diag::new(format!("{} wasn't opened, because the address had something in it from {}.", host, from.words()), span)))
    }

    fn reach(&mut self, cap: &str, op: &str, args: Vec<Val>, span: Span) -> R<Val> {
        let action = format!("{}.{}", cap, op);
        // Second lock on what it was given. The checker has already looked.
        let top = self.frames.last().unwrap();
        if !top.uses.iter().any(|u| u == cap || u == "*") || (cap == "trial" && !self.trial) {
            self.receipt(&action, "it wasn't given this".into(), Status::Blocked);
            return fail(format!("{} was stopped, because this program wasn't given {}.", action, cap), span);
        }
        let app: Option<&'p OpSig> = self.apps.get(cap).and_then(|a| a.ops.iter().find(|o| o.name == op));
        let irreversible = self.is_permanent(cap, op);
        if irreversible && self.approved == 0 {
            self.receipt(&action, "no one approved it".into(), Status::Blocked);
            return fail(format!("{} was stopped because no one approved it.", action), span);
        }
        if self.ahead.is_some() && !irreversible && app.is_none() && !live::only_reads(cap, op) {
            return fail(live::AHEAD, span);
        }
        let mut status = if irreversible { Status::YouApproved } else { Status::Allowed };
        let text = |i: usize| match &args[i] {
            Val::Text(t, _) => t.clone(),
            other => other.to_string(),
        };
        let io = |e: std::io::Error, what: String| Ctrl::Miss(Diag::new(format!("Couldn't {}: {}.", what, e.to_string().to_lowercase()), span));
        let act = live::Act { what: action.clone(), args: args.clone(), names: app.map(|a| a.params.iter().map(|p| p.name.clone()).collect()).unwrap_or_default() };
        // The rules come first, whoever does the work.
        match (cap, op) {
            _ if app.is_some() => {}
            ("files", _) => {
                let p = self.path(&text(0), span)?;
                // Saving where it watches would start it again, and again.
                if let ("save" | "write", Some(w)) = (op, self.starts_on.as_deref()) {
                    let (p, w) = (p.to_lowercase(), w.to_lowercase());
                    if p == w || p.starts_with(&format!("{}/", w)) {
                        self.receipt(&action, format!("\"{}\"", text(0)), Status::Blocked);
                        return fail(format!("This agent starts when a file is added to {}, so it can't put one there itself. Save it in another folder.", w), span);
                    }
                }
            }
            ("web", _) => {
                self.site(&action, &text(0), span)?;
                if op == "read" {
                    status = self.may_carry(&act, span)?;
                }
            }
            ("pay", "send") => self.may_spend(&action, &args, span)?,
            _ => {}
        }
        if irreversible {
            let act = act.clone();
            if let Some(a) = &mut self.ahead {
                if a.len() >= 100 || cap == "workshop" {
                    return fail(live::AHEAD, span);
                }
                a.push(act);
                self.spent_more(&args);
                // What the app will send back isn't known yet, and what comes next may turn on it.
                return if app.is_some_and(|a| a.ret.is_some()) { fail(live::AHEAD, span) } else { Ok(Val::Nothing) };
            }
            if let Some(f) = &mut self.fooling {
                f.acts.push(act.clone());
            }
            if let Some(p) = &mut self.permitted {
                // A standing permission covers the payments that were looked at, and nothing else.
                let Some(i) = p.iter().position(|x| *x == act) else {
                    self.receipt(&action, "your permission doesn't cover it".into(), Status::Blocked);
                    return fail(format!("{} was stopped, because your permission doesn't cover it.", action), span);
                };
                p.remove(i);
                status = Status::YourPermission;
            }
        }
        if self.rules.is_some() {
            self.keep_rules(&act, irreversible, span)?;
        }
        if self.live.is_some() && (app.is_some() || live::outside(cap) || matches!((cap, op), ("workshop", "rehearse" | "declined"))) {
            if cap == "model" {
                self.may_ask_model(span)?;
            }
            if cap == "helper" {
                self.may_ask_helper(&text(0), &text(1), span)?;
            }
            let v = self.do_live(act.clone(), app, span)?;
            if let ("workshop", "declined", Val::List(l)) = (cap, op, &v) {
                self.read_declined += l.len();
            }
            if (cap, op) == ("pay", "send") {
                self.spent_more(&args);
                self.note_paid(&args);
            }
            if op != "exists" {
                self.receipt(&action, act.detail(), status);
            }
            return Ok(v);
        }
        if let Some(a) = app {
            let v = self.pretend_app(cap, a, &act, span)?;
            self.receipt(&action, act.detail(), status);
            return Ok(v);
        }
        let result = match (cap, op) {
            ("files", "list") => {
                let dir = self.path(&text(0), span)?;
                let mut names: Vec<String> = self.fs.names(&dir)
                    .map_err(|e| io(e, format!("open the folder \"{}\"", text(0))))?
                    .into_iter()
                    .filter(|n| !n.starts_with('.'))
                    .collect();
                names.sort();
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::List(names.into_iter().map(|n| Val::Text(n, OWN)).collect())
            }
            ("files", "read") => {
                let p = self.path(&text(0), span)?;
                let s = self.fs.read(&p).map_err(|e| io(e, format!("read \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Text(s, OWN)
            }
            ("files", "exists") => {
                let p = self.path(&text(0), span)?;
                Val::Bool(self.fs.exists(&p))
            }
            ("files", "save") => {
                let p = self.path(&text(0), span)?;
                if self.fs.exists(&p) {
                    return fail(format!("\"{}\" already exists, and save never replaces a file. Use files.write! inside ask to replace it.", text(0)), span);
                }
                self.fs.write(&p, &text(1)).map_err(|e| io(e, format!("save \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("files", "write") => {
                let p = self.path(&text(0), span)?;
                self.fs.write(&p, &text(1)).map_err(|e| io(e, format!("write \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("files", "delete") => {
                let p = self.path(&text(0), span)?;
                self.fs.remove(&p).map_err(|e| io(e, format!("delete \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("mail", "inbox") => {
                let mut names: Vec<String> = self.fs.names("mail/inbox").unwrap_or_default().into_iter().filter(|p| p.ends_with(".txt")).map(|n| format!("mail/inbox/{}", n)).collect();
                names.sort();
                let mut mails = Vec::new();
                for p in names {
                    let s = self.fs.read(&p).unwrap_or_default();
                    let (head, body) = s.split_once("\n\n").unwrap_or((&s, ""));
                    let field = |k: &str| head.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string()).unwrap_or_default();
                    mails.push(Val::Record("Email".into(), vec![
                        ("from".into(), Val::Text(field("From:"), OWN)),
                        ("subject".into(), Val::Text(field("Subject:"), OWN)),
                        ("body".into(), Val::Text(body.trim_end().to_string(), OWN)),
                    ]));
                }
                self.receipt(&action, format!("{} email{}", mails.len(), if mails.len() == 1 { "" } else { "s" }), status);
                Val::List(mails)
            }
            ("mail", "send") => {
                let n = self.fs.names("mail/sent").map(|r| r.len()).unwrap_or(0) + 1;
                let body = format!("To: {}\nSubject: {}\n\n{}\n", text(0), text(1), text(2));
                self.fs.write(&format!("mail/sent/{:03}.txt", n), &body).map_err(|e| io(e, "send the email".into()))?;
                self.receipt(&action, format!("to {}: \"{}\"", text(0), text(1)), status);
                Val::Nothing
            }
            ("pay", "send") => {
                let Val::Money(amt, _) = args[1] else { unreachable!() };
                self.spent_more(&args);
                self.note_paid(&args);
                let line = format!("{}\t{}\t{}\t{}\n", (self.clock)().0, text(0), money(amt), text(2));
                self.fs.append("payments.txt", &line).map_err(|e| io(e, "record the payment".into()))?;
                self.receipt(&action, format!("{} to {}", money(amt), text(0)), status);
                Val::Nothing
            }
            ("web", "read") => {
                let p = self.site(&action, &text(0), span)?;
                let t = self.fs.read(&p).map_err(|_| Ctrl::Miss(Diag::new(format!("{} didn't answer.", text(0)), span)))?;
                self.receipt(&action, text(0), status);
                Val::Text(t, OWN)
            }
            ("web", "send") => {
                self.site(&action, &text(0), span)?;
                self.fs.append("web/sent.txt", &format!("{}\t{}\n", text(0), text(1).replace('\n', " "))).map_err(|e| io(e, "send it".into()))?;
                self.receipt(&action, format!("to {}", text(0)), status);
                Val::Nothing
            }
            ("calendar", "events") => {
                let s = self.fs.read("calendar.txt").unwrap_or_default();
                let day = text(0);
                let mut ev: Vec<(String, String, String)> = s.lines().filter_map(|l| {
                    let f: Vec<&str> = l.split('\t').collect();
                    if f.len() >= 3 && f[0] == day { Some((f[0].into(), f[1].into(), f[2].into())) } else { None }
                }).collect();
                ev.sort();
                self.receipt(&action, format!("{} ({} event{})", day, ev.len(), if ev.len() == 1 { "" } else { "s" }), status);
                Val::List(ev.into_iter().map(|(d, t, n)| Val::Record("Event".into(), vec![
                    ("title".into(), Val::Text(n, OWN)), ("day".into(), Val::Text(d, OWN)), ("time".into(), Val::Text(t, OWN))])).collect())
            }
            ("calendar", "add") | ("calendar", "invite") => {
                let k = if op == "invite" { 1 } else { 0 };
                let (title, day, time) = (text(k), text(k + 1), text(k + 2));
                let who = if k == 1 { format!("\t{}", text(0)) } else { String::new() };
                self.fs.append("calendar.txt", &format!("{}\t{}\t{}{}\n", day, time, title, who)).map_err(|e| io(e, "add the event".into()))?;
                self.receipt(&action, if k == 1 { format!("{} to \"{}\", {} {}", text(0), title, day, time) } else { format!("\"{}\", {} {}", title, day, time) }, status);
                Val::Nothing
            }
            ("calendar", "remove") => {
                let s = self.fs.read("calendar.txt").unwrap_or_default();
                let keep: Vec<&str> = s.lines().filter(|l| { let f: Vec<&str> = l.split('\t').collect(); !(f.len() >= 3 && f[0] == text(1) && f[2] == text(0)) }).collect();
                if keep.len() == s.lines().count() {
                    return Err(Ctrl::Miss(Diag::new(format!("There's no \"{}\" on {}.", text(0), text(1)), span)));
                }
                self.fs.write("calendar.txt", &keep.iter().map(|l| format!("{}\n", l)).collect::<String>()).map_err(|e| io(e, "remove the event".into()))?;
                self.receipt(&action, format!("\"{}\", {}", text(0), text(1)), status);
                Val::Nothing
            }
            ("code", "run") => {
                // Commands run in LobstackOS's sandbox: this folder, no network. Outside it, only recorded results count.
                let s = self.fs.read(&format!("code/{}.txt", slug(&text(0))))
                    .map_err(|_| Ctrl::Miss(Diag::new(format!("\"{}\" didn't run: there's no sandbox here for it.", text(0)), span)))?;
                let (first, rest) = s.split_once('\n').unwrap_or((&s, ""));
                let ok = first.trim() == "ok";
                self.receipt(&action, format!("\"{}\" {}", text(0), if ok { "passed" } else { "failed" }), status);
                Val::Record("Outcome".into(), vec![("ok".into(), Val::Bool(ok)), ("text".into(), Val::Text(rest.trim_end().to_string(), OWN))])
            }
            ("code", "push") => {
                self.fs.append("code/pushed.txt", &format!("{}\n", text(0))).map_err(|e| io(e, "push the code".into()))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("model", "answer") => {
                // The model an agent uses is picked on its page, not in its code.
                let s = self.ask_model(&text(0), &text(1), span)?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Text(s.trim_end().to_string(), OWN)
            }
            ("helper", "ask") => {
                self.may_ask_helper(&text(0), &text(1), span)?;
                let Some(s) = self.helped.pop_front() else {
                    return Err(Ctrl::Miss(Diag::new(format!("{} isn't here to ask.", text(0)), span)));
                };
                self.receipt(&action, act.detail(), status);
                Val::Text(s.trim_end().to_string(), OWN)
            }
            ("memory" | "notify" | "workshop" | "trial", _) => return self.system(cap, op, &args, status, span),
            ("clock", "today") => Val::Text((self.clock)().0, OWN),
            ("clock", "time") => Val::Text((self.clock)().1, OWN),
            ("clock", "weekday") => Val::Text(weekday(&(self.clock)().0).into(), OWN),
            _ => unreachable!("checked"),
        };
        Ok(result)
    }
}

/// The name of a day like "2026-12-31". Sakamoto's method.
fn weekday(day: &str) -> &'static str {
    let n: Vec<i64> = day.split('-').filter_map(|p| p.parse().ok()).collect();
    let [y, m @ 1..=12, d] = n[..] else { return "" };
    let y = if m < 3 { y - 1 } else { y };
    let at = (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][m as usize - 1] + d).rem_euclid(7);
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][at as usize]
}

pub fn parse_money(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(rest) = t.strip_prefix('-') {
        // Written the way Astac writes it: -$5.00.
        return if rest.starts_with(['-', ' ']) { None } else { parse_money(rest).map(|c| -c) };
    }
    let s: String = t.trim_start_matches('$').chars().filter(|c| *c != ',').collect();
    let (w, c) = match s.split_once('.') {
        Some((w, c)) if c.len() == 2 => (w, c),
        Some(_) => return None,
        None => (s.as_str(), "00"),
    };
    if s.len() > 20 || w.is_empty() || !w.chars().all(|c| c.is_ascii_digit()) || !c.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    w.parse::<i64>().ok()?.checked_mul(100)?.checked_add(c.parse::<i64>().ok()?)
}

fn binop(op: BinOp, l: Val, r: Val, s: Span) -> R<Val> {
    use BinOp::*;
    use Val::*;
    let over = || Ctrl::Fail(Diag::new("This number got too big.", s));
    // What comes out of two values came from both.
    let from = if matches!(op, Add | Sub | Mul | Div | Rem) { l.from().and(&r.from()) } else { OWN };
    Ok(match (op, l, r) {
        (Add, Int(a, _), Int(b, _)) => Int(a.checked_add(b).ok_or_else(over)?, from),
        (Sub, Int(a, _), Int(b, _)) => Int(a.checked_sub(b).ok_or_else(over)?, from),
        (Mul, Int(a, _), Int(b, _)) => Int(a.checked_mul(b).ok_or_else(over)?, from),
        (Div, Int(_, _), Int(0, _)) | (Rem, Int(_, _), Int(0, _)) | (Div, Money(_, _), Int(0, _)) => return fail("Can't divide by zero.", s),
        (Div, Int(a, _), Int(b, _)) => Int(a.checked_div(b).ok_or_else(over)?, from),
        (Rem, Int(a, _), Int(b, _)) => Int(a.checked_rem(b).ok_or_else(over)?, from),
        (Add, Float(a, _), Float(b, _)) => Float(a + b, from),
        (Sub, Float(a, _), Float(b, _)) => Float(a - b, from),
        (Mul, Float(a, _), Float(b, _)) => Float(a * b, from),
        (Div, Float(a, _), Float(b, _)) => Float(a / b, from),
        (Add, Money(a, _), Money(b, _)) => Money(a.checked_add(b).ok_or_else(over)?, from),
        (Sub, Money(a, _), Money(b, _)) => Money(a.checked_sub(b).ok_or_else(over)?, from),
        (Mul, Money(a, _), Int(b, _)) | (Mul, Int(b, _), Money(a, _)) => Money(a.checked_mul(b).ok_or_else(over)?, from),
        (Div, Money(a, _), Int(b, _)) => Money(a.checked_div(b).ok_or_else(over)?, from),
        (Add, Text(a, _), Text(b, _)) => Text(a + &b, from),
        (Eq, a, b) => Bool(a == b),
        (Ne, a, b) => Bool(a != b),
        (op, a, b) => {
            let ord = match (&a, &b) {
                (Int(x, _), Int(y, _)) => x.cmp(y),
                (Money(x, _), Money(y, _)) => x.cmp(y),
                (Text(x, _), Text(y, _)) => x.cmp(y),
                (Float(x, _), Float(y, _)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
                _ => unreachable!(),
            };
            Bool(match op {
                Lt => ord.is_lt(),
                Le => ord.is_le(),
                Gt => ord.is_gt(),
                Ge => ord.is_ge(),
                _ => unreachable!(),
            })
        }
    })
}

/// The folder LobstackOS keeps for itself, however it's spelled.
fn is_ours(part: &str) -> bool {
    part.split(':').next().unwrap_or("").trim_end_matches(['.', ' ']).eq_ignore_ascii_case(".astac")
}

/// What an agent starts with. Typed by a person it's theirs. When something that happened started it, it came from there.
fn handed(a: &AgentDecl, args: Vec<Val>) -> Vec<Val> {
    let w = a.runs.as_ref().and_then(|r| when(&r.0)).filter(|w| w.hands().is_some());
    args.into_iter().map(|v| match (&v, &w) {
        (Val::Record(n, _), _) if n == "Email" => v.mailed(),
        (Val::Data(..), _) => v.also(&From::of(Kind::Given, "")),
        (_, Some(When::Page(p))) => v.also(&From::of(Kind::Web, crate::check::site_of(p).unwrap_or_default())),
        (Val::Text(t, _), Some(When::File(_))) => {
            let f = From::of(Kind::File, t.as_str());
            v.also(&f)
        }
        (_, Some(_)) => v.also(&From::of(Kind::Given, "")),
        _ => v,
    }).collect()
}

/// Roughly how many bytes a value takes to copy. None when that's more than `room`, or it's nested too deep.
fn starts_on(a: &AgentDecl) -> Option<String> {
    match a.runs.as_ref().and_then(|r| when(&r.0)) {
        Some(When::File(f)) => Some(f),
        _ => None,
    }
}

fn data_size(j: &Json) -> usize {
    64 + match j {
        Json::Str(s) => s.len(),
        Json::List(l) => l.iter().map(data_size).sum(),
        Json::Map(m) => m.iter().map(|(k, x)| k.len() + data_size(x)).sum(),
        _ => 0,
    }
}

/// One part of what an app sent: "title", or "user.name" for a part of a part.
fn part<'a>(j: &'a Json, name: &str) -> Option<&'a Json> {
    let Json::Map(m) = j else { return None };
    if let Some((_, v)) = m.iter().find(|(k, _)| k == name) {
        return (*v != Json::Null).then_some(v);
    }
    let (a, b) = name.split_once('.')?;
    part(part(j, a)?, b)
}

fn weight(v: &Val, depth: usize, room: usize) -> Option<usize> {
    if depth > VALUE_DEPTH {
        return None;
    }
    let mut n = 64;
    let mut add = |x: Option<usize>| -> Option<()> {
        n += x?;
        (n <= room).then_some(())
    };
    match v {
        Val::Text(t, _) => add(Some(t.len()))?,
        Val::Data(j, _) => add(Some(data_size(j)))?,
        Val::List(l) | Val::Choice(_, l) => {
            for x in l {
                add(weight(x, depth + 1, room))?;
            }
        }
        Val::Record(_, l) => {
            for (_, x) in l {
                add(weight(x, depth + 1, room))?;
            }
        }
        Val::Map(m) => {
            for (k, x) in m {
                add(Some(if let Key::Text(t, _) = k { t.len() + 64 } else { 64 }))?;
                add(weight(x, depth + 1, room))?;
            }
        }
        _ => {}
    }
    Some(n)
}

fn count(v: &Val) -> usize {
    if let Val::Int(n, _) = v { usize::try_from(*n).unwrap_or(0) } else { 0 }
}

fn order(a: &Val, b: &Val) -> std::cmp::Ordering {
    match (a, b) {
        (Val::Int(x, _), Val::Int(y, _)) | (Val::Money(x, _), Val::Money(y, _)) => x.cmp(y),
        (Val::Text(x, _), Val::Text(y, _)) => x.cmp(y),
        (Val::Float(x, _), Val::Float(y, _)) => x.total_cmp(y),
        _ => std::cmp::Ordering::Equal,
    }
}

/// Text without the characters that move a cursor or change direction.
pub fn calm(s: &str) -> String {
    s.chars().filter(|c| matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))).collect()
}

/// A text cut to fit in a message.
pub fn short(t: &str) -> String {
    cut(t, 160)
}

/// On one line, and no longer than `most` letters.
pub fn cut(t: &str, most: usize) -> String {
    let one: String = calm(t).trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if one.chars().count() > most { format!("{}…", one.chars().take(most - 1).collect::<String>()) } else { one }
}

pub fn slug(t: &str) -> String {
    t.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Where a web page is kept while websites are still pretend.
pub fn page_file(url: &str) -> Option<String> {
    let host = crate::check::site_of(url)?;
    let rest = url.trim()[8..].split(['?', '#']).next().unwrap_or("").trim_matches('/').to_string();
    let path = rest.split_once('/').map(|x| x.1.replace('/', "-")).filter(|x| !x.is_empty()).unwrap_or("index".into());
    if path.contains("..") || path.contains('\\') { None } else { Some(format!("web/{}/{}.txt", host, path)) }
}
