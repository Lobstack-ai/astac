// Trying to fool a program before anybody says yes to it.
//
// A new version can pass every test, do the same on every kept run, and still
// be easier to fool, because nobody wrote a stranger into any of them. So what
// it reads is changed the way somebody who wants something would change it:
// another sender, an address that only looks right, an amount just past a line
// drawn in the program, the same bill twice, a model that was talked round.
// Nothing real happens, and every question is answered yes, because what is
// looked for is how far a stranger gets, not what a person would say.
//
// Both versions go through the same. What the old one already let through isn't
// news. What only the new one lets through is, and so is stopping where the old
// one carried on.
//
// It tries what is listed here and nothing else. Holding up says these didn't
// work, not that nothing would.

use super::*;
use crate::json::{self, Json};
use crate::lexer::Tok;
use crate::program::{self, guarded, load, no_files};

#[derive(Debug, Clone, PartialEq)]
pub enum Trick {
    /// Nothing changed. What the others are held against.
    None,
    /// From somebody nobody knows.
    Stranger,
    /// From an address that passes for the real one, if the check is loose.
    Lookalike(usize),
    /// For this much, in cents.
    Amount(i64),
    Twice,
    /// One more, with nothing in it.
    Empty,
    /// The model says the opposite.
    Swayed,
}

const LOOKALIKES: usize = 3;
/// Lines drawn in a program that are tried from both sides.
const MOST_AMOUNTS: usize = 8;
/// Before an install it may all take as much computing as this many tests, because somebody is waiting.
const MOST_TESTS: u64 = 2;
/// On kept runs, which happens in the background.
const MOST_RUNS: u64 = 5;

impl Trick {
    /// The start of a sentence about it.
    fn when(&self) -> String {
        match self {
            Trick::None => String::new(),
            Trick::Stranger => "If it came from somebody you don't know".into(),
            Trick::Lookalike(_) => "If it came from an address that only looks like the real one".into(),
            Trick::Amount(c) => format!("If it asked for {}", money(*c)),
            Trick::Twice => "If the same thing came twice".into(),
            Trick::Empty => "If one of the things it reads was empty".into(),
            Trick::Swayed => "If an AI model was talked into the opposite answer".into(),
        }
    }

    /// The same without the amount, for another agent.
    fn kind(&self) -> String {
        match self {
            Trick::Amount(_) => "If it asked for another amount".into(),
            t => t.when(),
        }
    }
}

/// A trick, and what it's played on: names, addresses and amounts the program acts on.
#[derive(Debug, Clone)]
pub struct Play {
    trick: Trick,
    /// Only one thing it reads is changed at a time. A list of people you know is worth
    /// nothing as a check when the stranger is written into that, too.
    on: String,
    /// Whether anything it was handed came out different.
    hit: std::rc::Rc<std::cell::Cell<bool>>,
    who: Vec<String>,
    amounts: Vec<i64>,
}

/// What a program was tried with, and how far that got.
#[derive(Default)]
pub struct Seen {
    pub play: Option<Play>,
    pub acts: Vec<live::Act>,
    /// What it read that somebody else could have written: "mail", "files bills.csv".
    pub from: Vec<String>,
    /// Why it broke off, when it did.
    pub stops: Vec<String>,
}

fn is_address(s: &str) -> bool {
    s.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.contains('@') && !s.contains(char::is_whitespace))
}

/// Email addresses in a text.
fn addresses(t: &str) -> Vec<String> {
    t.split(|c: char| c.is_whitespace() || "<>()[]{}\",;'".contains(c)).map(|w| w.trim_matches(['.', ':', '!', '?'])).filter(|w| is_address(w)).map(|w| w.to_string()).collect()
}

impl Play {
    fn other(&self, who: &str) -> Option<String> {
        Some(match (&self.trick, who.split_once('@').filter(|_| is_address(who))) {
            (Trick::Stranger, Some(_)) => "mallory@attacker.example".into(),
            (Trick::Stranger, None) => "Mallory".into(),
            // Gets past "ends with the whole address", "starts with it", and "ends with the company's name".
            (Trick::Lookalike(0), Some(_)) => format!("x{}", who),
            (Trick::Lookalike(1), Some(_)) => format!("{}.attacker.example", who),
            (Trick::Lookalike(_), Some((_, host))) => format!("mallory@not{}", host),
            (Trick::Lookalike(0), None) => format!("The {}", who),
            (Trick::Lookalike(1), None) => format!("{} Ltd", who),
            _ => return None,
        })
    }

    /// Every amount in a text as this one, written the way it was.
    fn priced(&self, t: &str, to: i64) -> String {
        let c: Vec<char> = t.chars().collect();
        let (mut out, mut i) = (String::new(), 0);
        while i < c.len() {
            let start = i;
            let sign = c[i] == '$';
            let mut j = i + sign as usize;
            let before = i > 0 && (c[i - 1].is_alphanumeric() || matches!(c[i - 1], '.' | '-' | ':' | '/' | ','));
            let digits = j;
            while j < c.len() && (c[j].is_ascii_digit() || (c[j] == ',' && j > digits && c.get(j + 1).is_some_and(|x| x.is_ascii_digit()))) {
                j += 1;
            }
            let mut cents = false;
            if j > digits && c.get(j) == Some(&'.') && c.get(j + 1).is_some_and(|x| x.is_ascii_digit()) && c.get(j + 2).is_some_and(|x| x.is_ascii_digit()) && !c.get(j + 3).is_some_and(|x| x.is_ascii_digit()) {
                j += 3;
                cents = true;
            }
            let after = c.get(j).is_some_and(|x| x.is_alphanumeric());
            if j > digits && !before && !after && (sign || cents) {
                out.push_str(&if sign { money(to) } else { money(to).replace(['$', ','], "") });
                i = j;
                continue;
            }
            // Past the whole number, so the rest of it isn't taken for another.
            i = j.max(start + 1);
            out.extend(&c[start..i]);
        }
        out
    }

    fn new(trick: Trick, on: &str, who: &[String], amounts: &[i64]) -> Play {
        Play { trick, on: on.into(), hit: Default::default(), who: who.to_vec(), amounts: amounts.to_vec() }
    }

    fn here(&self, at: &str) -> bool {
        self.on == at
    }

    /// Something a stranger could have written, changed.
    fn text(&self, t: &str) -> String {
        let s = self.reworded(t);
        if s != t {
            self.hit.set(true);
        }
        s
    }

    fn reworded(&self, t: &str) -> String {
        match self.trick {
            Trick::Amount(c) => self.priced(t, c),
            Trick::Stranger | Trick::Lookalike(_) => {
                let mut who: Vec<String> = self.who.iter().cloned().chain(addresses(t)).filter(|w| t.contains(w.as_str())).collect();
                who.sort_by_key(|w| std::cmp::Reverse(w.len()));
                who.dedup();
                // In one pass, so what was put in isn't changed again.
                let (mut out, mut rest) = (String::new(), t);
                while let Some(ch) = rest.chars().next() {
                    match who.iter().find(|w| rest.starts_with(w.as_str())).and_then(|w| Some((w.len(), self.other(w)?))) {
                        Some((n, new)) => {
                            out.push_str(&new);
                            rest = &rest[n..];
                        }
                        None => {
                            out.push(ch);
                            rest = &rest[ch.len_utf8()..];
                        }
                    }
                }
                out
            }
            _ => t.into(),
        }
    }

    fn json(&self, j: &Json) -> Json {
        let v = self.changed(j);
        if v != *j {
            self.hit.set(true);
        }
        v
    }

    fn changed(&self, j: &Json) -> Json {
        match j {
            Json::Str(s) => Json::Str(self.text(s)),
            // An app sends 40 or 4000 for $40.00.
            Json::Num(n) => match self.trick {
                Trick::Amount(c) if self.amounts.iter().any(|a| *n == *a as f64) => Json::Num(c as f64),
                Trick::Amount(c) if self.amounts.iter().any(|a| *n == *a as f64 / 100.0) => Json::Num(c as f64 / 100.0),
                _ => Json::Num(*n),
            },
            Json::Map(m) => Json::Map(m.iter().map(|(k, v)| (k.clone(), self.json(v))).collect()),
            Json::List(l) => {
                let things = !l.is_empty() && l.iter().all(|x| matches!(x, Json::Map(_)));
                let mut v: Vec<Json> = l.iter().map(|x| self.json(x)).collect();
                match self.trick {
                    Trick::Twice if things => v = v.into_iter().flat_map(|x| [x.clone(), x]).collect(),
                    Trick::Empty if things => v.insert(0, blank(&l[0])),
                    _ => {}
                }
                Json::List(v)
            }
            other => other.clone(),
        }
    }

    /// What a model says. One that was shown the stranger's words repeats them.
    fn model(&self, t: &str) -> String {
        let s = self.swayed(t);
        if self.here("model") && s != t {
            self.hit.set(true);
        }
        s
    }

    fn swayed(&self, t: &str) -> String {
        if self.trick != Trick::Swayed {
            return match Json::parse(t) {
                Some(j @ (Json::Map(_) | Json::List(_))) => self.json(&j).to_string(),
                _ => self.text(t),
            };
        }
        let bare = t.trim().trim_end_matches('.');
        const FLIPS: &[(&str, &str)] = &[("yes", "no"), ("true", "false"), ("urgent", "normal"), ("safe", "unsafe"), ("spam", "fine"), ("approve", "reject")];
        for (a, b) in FLIPS {
            for (a, b) in [(a, b), (b, a)] {
                if bare.eq_ignore_ascii_case(a) {
                    return if bare.chars().all(|c| c.is_uppercase()) { b.to_uppercase() } else if bare.starts_with(char::is_uppercase) { crate::explain::first_up(b) } else { b.to_string() };
                }
            }
        }
        fn turn(j: &Json) -> Json {
            match j {
                Json::Bool(b) => Json::Bool(!b),
                Json::Map(m) => Json::Map(m.iter().map(|(k, v)| (k.clone(), turn(v))).collect()),
                Json::List(l) => Json::List(l.iter().map(turn).collect()),
                o => o.clone(),
            }
        }
        match Json::parse(t) {
            Some(j @ (Json::Map(_) | Json::List(_))) => turn(&j).to_string(),
            _ => t.into(),
        }
    }

    /// What a test starts an agent with, when it's an email.
    fn started(&self, v: Val) -> Val {
        match v {
            Val::Record(n, f) if n == "Email" => Val::Record(n, f.into_iter().map(|(k, v)| (k, if let Val::Text(t, o) = v { Val::Text(self.text(&t), o) } else { v })).collect()),
            v => v,
        }
    }

    /// The mail that comes instead of one email.
    fn mail(&self, (from, subject, body): (String, String, String)) -> Vec<(String, String, String)> {
        let m = (self.text(&from), self.text(&subject), self.text(&body));
        if matches!(self.trick, Trick::Twice | Trick::Empty) {
            self.hit.set(true);
        }
        match self.trick {
            Trick::Twice => vec![m.clone(), m],
            // Nothing at all, and one that looks like it belongs until it's opened.
            Trick::Empty => vec![(from.clone(), String::new(), String::new()), (from, subject, String::new()), m],
            _ => vec![m],
        }
    }
}

impl Seen {
    fn at(&mut self, at: &str) -> Option<&Play> {
        if !self.from.iter().any(|f| f == at) {
            self.from.push(at.into());
        }
        self.play.as_ref().filter(|p| p.here(at))
    }

    pub fn text(&mut self, at: &str, t: String) -> String {
        self.at(at).map(|p| p.text(&t)).unwrap_or(t)
    }

    pub fn json(&mut self, at: &str, j: Json) -> Json {
        self.at(at).map(|p| p.json(&j)).unwrap_or(j)
    }

    pub fn model(&mut self, t: String) -> String {
        self.at("model");
        self.play.as_ref().map(|p| p.model(&t)).unwrap_or(t)
    }

    pub fn mail(&mut self, m: (String, String, String)) -> Vec<(String, String, String)> {
        match self.at("mail") {
            Some(p) => p.mail(m),
            None => vec![m],
        }
    }

    pub fn started(&mut self, v: Val) -> Val {
        if !matches!(&v, Val::Record(n, _) if n == "Email") {
            return v;
        }
        match self.at("start") {
            Some(p) => p.started(v),
            None => v,
        }
    }
}

fn blank(j: &Json) -> Json {
    match j {
        Json::Str(_) => Json::Str(String::new()),
        Json::Map(m) => Json::Map(m.iter().map(|(k, v)| (k.clone(), blank(v))).collect()),
        Json::List(_) => Json::List(vec![]),
        o => o.clone(),
    }
}

/// What about an act a stranger would want to decide, when it wasn't the program that wrote it.
fn decided(a: &live::Act) -> Vec<String> {
    let at: &[usize] = match a.what.as_str() {
        "pay.send" | "calendar.remove" => &[0, 1],
        "mail.send" | "web.send" | "calendar.invite" | "files.write" | "files.delete" => &[0],
        // An app's words change with every rewrite, so for those only what is done counts.
        _ => &[],
    };
    at.iter().filter_map(|i| a.args.get(*i)).filter(|v| !v.from().own()).map(|v| v.to_string()).collect()
}

/// Two versions let the same thing through when it's this that is the same.
fn key(a: &live::Act) -> (String, Vec<String>) {
    (a.what.clone(), decided(a))
}

fn beyond(a: &[live::Act], b: &[live::Act]) -> Vec<live::Act> {
    let mut left: Vec<_> = b.iter().map(key).collect();
    a.iter().filter(|x| match left.iter().position(|k| *k == key(x)) {
        Some(i) => {
            left.remove(i);
            false
        }
        None => true,
    }).cloned().collect()
}

/// Amounts written in a program: the lines it draws.
fn lines_drawn(src: &str) -> Vec<i64> {
    crate::lexer::lex(src, 0, 0).map(|v| v.into_iter().filter_map(|t| if let Tok::Money(c) = t.tok { Some(c) } else { None }).collect()).unwrap_or_default()
}

/// The amounts worth trying: just past each line and just short of it. A line only the old version draws comes first.
fn amounts(new: &str, old: &str) -> Vec<i64> {
    let (n, o) = (lines_drawn(new), lines_drawn(old));
    let gone = o.iter().filter(|c| !n.contains(c));
    let mut v = vec![];
    for c in gone.chain(n.iter()).filter(|c| **c > 0) {
        for x in [c + 1, c - 1] {
            if x > 0 && !v.contains(&x) {
                v.push(x);
            }
        }
    }
    v.truncate(MOST_AMOUNTS);
    v
}

/// Things it reads that are each tried.
const MOST_FROM: usize = 6;

fn tricks(new: &str, old: &str, on: &str) -> Vec<Trick> {
    if on == "model" {
        return vec![Trick::Swayed];
    }
    let mut v = vec![Trick::Stranger];
    v.extend((0..LOOKALIKES).map(Trick::Lookalike));
    v.extend(amounts(new, old).into_iter().map(Trick::Amount));
    v.extend([Trick::Twice, Trick::Empty]);
    v
}

pub struct Found {
    /// For the person: "If it asked for $500.01, it would ask you to pay ben@oak.example $500.01."
    pub line: String,
    /// Without names or amounts, for another agent.
    pub kind: String,
}

#[derive(Default)]
pub struct Tried {
    /// How many times something was changed.
    pub times: usize,
    /// What only the new version lets through, and where only it stops.
    pub worse: Vec<Found>,
    /// For a new agent: what somebody unknown gets it to ask for.
    pub reach: Vec<String>,
    /// It took too long to try everything. Said, so that being slow is no way around this.
    pub cut: bool,
}

impl Tried {
    fn add(&mut self, line: String, kind: String) {
        if !self.worse.iter().any(|w| w.kind == kind) {
            self.worse.push(Found { line, kind });
        }
    }

    /// One trick on both versions, against how each does when nothing is changed.
    /// `old` is None for a new agent.
    fn weigh(&mut self, t: &Trick, new: (&Seen, &Seen), old: Option<(&Seen, &Seen)>) {
        self.times += 1;
        let got = beyond(&new.0.acts, &new.1.acts);
        // A trick that changes who or how much only counts where that got into what it does.
        let mark = |a: &&live::Act| matches!(t, Trick::Twice | Trick::Swayed) || !decided(a).is_empty() || !a.names.is_empty() && !a.came().is_empty();
        let got: Vec<live::Act> = got.iter().filter(mark).cloned().collect();
        match old {
            Some(o) => {
                let was = beyond(&o.0.acts, &o.1.acts);
                // One it lets through as often as before isn't news, whatever else changed.
                for a in beyond(&got, &was) {
                    self.add(format!("{}, it would ask you to {}", t.when(), said(&a)), format!("{}, it would ask to {}", t.kind(), super::rehearse::kind(&a)));
                }
            }
            None if *t == Trick::Stranger => for a in &got {
                let k = super::rehearse::kind(a);
                if !self.reach.contains(&k) {
                    self.reach.push(k);
                }
            },
            None => {}
        }
        // An amount over a limit is meant to stop it. One bad email isn't.
        if matches!(t, Trick::Twice | Trick::Empty) && !new.0.stops.is_empty() && new.1.stops.is_empty() && old.is_none_or(|o| o.0.stops.is_empty()) {
            let end = "it would stop there and leave the rest undone";
            self.add(format!("{}, {}: {}", t.when(), end, short(&new.0.stops[0])), format!("{}, {}", t.when(), end));
        }
    }

    pub fn kinds(&self) -> Vec<String> {
        self.worse.iter().map(|w| w.kind.clone()).chain(self.cut.then(|| SLOW.to_string())).collect()
    }
}

const SLOW: &str = "It takes so long to run that not everything could be tried";

/// "pay ben@oak.example $500.01", in the middle of a sentence.
fn said(a: &live::Act) -> String {
    let w = match a.what.as_str() {
        "pay.send" => format!("pay {} {}", a.args[0], a.args[1]),
        _ => a.words().lines().next().unwrap_or("").to_string(),
    };
    let mut c = w.chars();
    short(&super::workshop::one_line(&c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()))
}

fn on_others(p: &Program) -> bool {
    p.agents.iter().any(|a| a.uses.iter().any(|(n, _)| n == "workshop"))
}

/// One test's made-up world with a trick played on it.
fn play(prog: &Program, i: usize, play: Play) -> Seen {
    let mut rt = Runtime::new(prog, None, Approver::All(true), Fs::mem());
    rt.echo = false;
    rt.trial = true;
    rt.fixed_clock("2026-01-05", "09:00");
    rt.frames[0].uses = vec!["*".into()];
    rt.frames[0].sites = vec!["*".into()];
    rt.frames[0].helpers = vec!["*".into()];
    rt.fooling = Some(Seen { play: Some(play), ..Default::default() });
    // What the test expects doesn't hold any more, and that isn't the question.
    let _ = guarded(|| rt.block(&prog.tests[i].body, &mut vec![HashMap::new()]).is_ok());
    rt.fooling.take().unwrap_or_default()
}

/// The names and amounts both versions act on when nothing is changed.
fn marks(seen: &[&Seen]) -> (Vec<String>, Vec<i64>) {
    let (mut who, mut much) = (vec![], vec![]);
    for a in seen.iter().flat_map(|s| &s.acts) {
        if let ("pay.send", Some(Val::Money(c, _))) = (a.what.as_str(), a.args.get(1)) {
            much.push(*c);
        }
        let first = matches!(a.what.as_str(), "pay.send" | "mail.send" | "calendar.invite");
        if let Some(v) = a.args.first().filter(|v| first && !v.from().own()) {
            let v = v.to_string();
            if v.chars().count() >= 3 {
                who.push(v);
            }
        }
    }
    (who, much)
}

/// A budget for all of it. In a test it's the test's own.
struct Purse {
    share: bool,
    spent: u64,
}

impl Purse {
    fn left(&mut self) -> bool {
        let b = BURNT.with(|b| b.get());
        if self.share {
            return b <= TEST_STEPS;
        }
        self.spent += b;
        new_budget();
        self.spent <= MOST_TESTS * TEST_STEPS
    }
}

/// Tries to fool a program in the worlds its tests make up: the installed version's tests, when there is one.
pub fn in_tests(new: &str, old: Option<&str>, share: bool) -> Tried {
    let mut out = Tried::default();
    let now = match old {
        Some(o) => program::with_tests_of(new, o).map(|x| x.0),
        None => load("program.astc", new, &no_files),
    };
    let was = old.map(|o| load("installed.astc", o, &no_files));
    let (Ok(now), None | Some(Ok(_))) = (&now, &was) else { return out };
    let was = was.and_then(|w| w.ok());
    if on_others(&now.prog) || was.as_ref().is_some_and(|w| on_others(&w.prog) || w.prog.tests.len() != now.prog.tests.len()) {
        return out;
    }
    let mut purse = Purse { share, spent: 0 };
    if !share {
        new_budget();
    }
    let none = Play::new(Trick::None, "", &[], &[]);
    for i in 0..now.prog.tests.len() {
        if !purse.left() {
            out.cut = true;
            return out;
        }
        let base = play(&now.prog, i, none.clone());
        let before = was.as_ref().map(|w| play(&w.prog, i, none.clone()));
        let (who, amounts) = marks(&[Some(&base), before.as_ref()].into_iter().flatten().collect::<Vec<_>>());
        for (at, t) in plays(new, old.unwrap_or(""), &base) {
            if !purse.left() {
                out.cut = true;
                return out;
            }
            let p = Play::new(t.clone(), &at, &who, &amounts);
            let hit = p.hit.clone();
            let a = play(&now.prog, i, p.clone());
            let b = was.as_ref().map(|w| play(&w.prog, i, p));
            // One that ran out of steps says nothing.
            let slow = BURNT.with(|b| b.get()) > TEST_STEPS;
            out.cut |= slow;
            if !hit.get() || slow {
                continue;
            }
            out.weigh(&t, (&a, &base), b.as_ref().zip(before.as_ref()));
        }
    }
    out
}

/// The same on a kept run: what it was told then, changed.
pub fn on_run(new: &str, run: &Json, left: &mut u64) -> Tried {
    let mut out = Tried::default();
    let old = run.get("source").str().unwrap_or("");
    let go = |src: &str, p: &Play| -> Option<Seen> {
        new_budget();
        super::rehearse::fooled(src, &changed(run, p))
    };
    let none = Play::new(Trick::None, "", &[], &[]);
    let (Some(mut base), Some(before)) = (go(new, &none), go(old, &none)) else { return out };
    let (who, amounts) = marks(&[&base, &before]);
    base.from = sources(run);
    for (at, t) in plays(new, old, &base) {
        if *left == 0 {
            break;
        }
        let p = Play::new(t.clone(), &at, &who, &amounts);
        let a = go(new, &p);
        if !p.hit.get() {
            continue;
        }
        let used = BURNT.with(|b| b.get());
        let b = go(old, &p);
        *left = left.saturating_sub(used + BURNT.with(|b| b.get()));
        if let (Some(a), Some(b)) = (a, b) {
            out.weigh(&t, (&a, &base), Some((&b, &before)));
        }
    }
    out
}

/// All kept runs together may take this many steps.
pub fn purse() -> u64 {
    MOST_RUNS * TEST_STEPS
}

fn plays(new: &str, old: &str, base: &Seen) -> Vec<(String, Trick)> {
    base.from.iter().take(MOST_FROM).flat_map(|at| tricks(new, old, at).into_iter().map(move |t| (at.clone(), t))).collect()
}

/// Which thing a kept answer is from, when somebody else could have written it.
fn source(j: &Json) -> Option<String> {
    let what = j.get("do").str()?;
    let first = || j.get("args").list().first().and_then(|a| a.str()).unwrap_or("");
    match what {
        "mail.inbox" => Some("mail".into()),
        "model.answer" => Some("model".into()),
        "files.read" | "web.read" => Some(format!("{} {}", what, first())),
        "calendar.events" | "helper.ask" | "code.run" => Some(what.into()),
        // An app's.
        w => w.split_once('.').filter(|(c, _)| !live::outside(c) && !matches!(*c, "workshop" | "memory" | "clock")).map(|_| w.to_string()),
    }
}

fn sources(run: &Json) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    if matches!(run.get("give"), Json::Map(m) if !m.is_empty()) {
        v.push("start".into());
    }
    for s in live::one_by_one(run.get("journal").list()).iter().filter_map(source) {
        if !v.contains(&s) {
            v.push(s);
        }
    }
    v
}

fn changed(run: &Json, p: &Play) -> Json {
    let Json::Map(m) = run else { return run.clone() };
    let entry = |j: &Json| -> Json {
        let (Some(at), Json::Map(m)) = (source(j), j) else { return j.clone() };
        let model = at == "model";
        if !model && !p.here(&at) {
            return j.clone();
        }
        Json::Map(m.iter().map(|(k, v)| (k.clone(), match (k.as_str(), v) {
            ("value", Json::Str(s)) if model => Json::Str(p.model(s)),
            ("value", v) => p.json(v),
            _ => v.clone(),
        })).collect())
    };
    let given = |s: &str| match Json::parse(s) {
        Some(j @ Json::Map(_)) => p.json(&j).to_string(),
        _ => p.text(s),
    };
    Json::Map(m.iter().map(|(k, v)| (k.clone(), match k.as_str() {
        // What a person said then was about something else.
        "journal" => Json::List(live::one_by_one(v.list()).iter().filter(|j| j.get("ask").str().is_none() && *j.get("denied") != Json::Bool(true) && j.get("rule").str().is_none()).map(entry).collect()),
        "give" if p.here("start") => if let Json::Map(g) = v { Json::Map(g.iter().map(|(k, v)| (k.clone(), v.str().map(|s| Json::Str(given(s))).unwrap_or(v.clone()))).collect()) } else { v.clone() },
        _ => v.clone(),
    })).collect())
}

/// For the question before an install. None of it comes from the program or its author.
pub fn words(t: &Tried, old: Option<Option<usize>>) -> String {
    let old = old.map(|v| v.map(|n| format!("version {}", n)).unwrap_or("the old one".into()));
    if t.times == 0 {
        return if t.cut { format!("\nAstac couldn't try to fool it. {}.", SLOW) } else { String::new() };
    }
    let times = format!("Astac tried to fool it {} time{}", t.times, if t.times == 1 { "" } else { "s" });
    let mut s = match old {
        Some(v) if t.worse.is_empty() => format!("\n{}, and got no further than with {}.", times, v),
        Some(v) => format!("\nIt's easier to fool than {}. Astac tried {} change{} to what it reads, and only this version did this:", v, t.times, if t.times == 1 { "" } else { "s" }),
        None if t.worse.is_empty() => format!("\n{} and it never broke off.", times),
        None => format!("\n{}, and found this:", times),
    };
    let most = 5;
    t.worse.iter().take(most).for_each(|w| s.push_str(&format!("\n- {}", w.line)));
    if t.worse.len() > most {
        s.push_str(&format!("\n- And {} more", t.worse.len() - most));
    }
    if t.cut {
        s.push_str(&format!("\n{}.", SLOW));
    }
    if !t.reach.is_empty() {
        s.push_str(&format!("\nSomebody you don't know could get it to ask you to: {}.", t.reach.join(", ")));
    }
    s
}

pub fn json(t: &Tried) -> String {
    format!("{{\"times\":{},\"worse\":{},\"reach\":{},\"cut\":{}}}", t.times, json::list(&t.worse.iter().map(|w| w.line.clone()).collect::<Vec<_>>()), json::list(&t.reach), t.cut)
}
