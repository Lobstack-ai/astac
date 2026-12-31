// Doing things for real.
//
// A program never reaches the outside itself. It says what it wants next, and
// whoever is running it (the Lobstack app) does that with the person's real
// mail, calendar or wallet and hands back the result. What came back is kept
// in a journal. To go on, the program runs again from the start with the
// journal: everything already done is answered from it, nothing happens twice,
// and the first thing that isn't in it is what's wanted next.
//
// Because a program always does the same with the same answers, a run can wait
// days for a yes, or outlive a restart, and carry on exactly where it was.
//
//   { "do": "mail.send", "args": ["ana@a.com", "Hi", "…"], "ok": true, "value": null }
//   { "do": "web.read", "args": ["https://…"], "ok": false, "error": "It didn't answer." }
//   { "do": "pay.send", "args": […], "ok": false, "known": false, "error": "It isn't known whether …" }
//   { "do": "mail.send", "args": […], "denied": true }
//   { "ask": "Send this?", "yes": true }

#![allow(dead_code)] // Used by the browser build, not by the command.

use super::*;
use crate::json::{self, Json};

/// Something permanent, exactly as it would happen.
#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    pub what: String,
    pub args: Vec<Val>,
    /// For a connected app: what it calls each of them.
    pub names: Vec<String>,
}

pub enum Want {
    Do(Act),
    Ask,
    /// Several questions, for one card. See waiting_list.
    AskList,
}

#[derive(Default)]
pub struct Live {
    pub journal: Vec<Json>,
    pub at: usize,
    pub want: Option<Want>,
    /// Asks the outside and waits for its answer, when the run can keep its place while it waits.
    /// Without it the run stops at the first thing it wants, and starts over with the answer.
    pub host: Option<Host>,
    /// Whoever runs it can show several questions on one card. Otherwise they come one by one.
    pub lists: bool,
    /// How much of the output and the receipts the outside has been told about.
    pub told: (usize, usize, Option<u64>),
    /// For going through a kept run again (rehearse.rs).
    pub past: super::rehearse::Past,
}

/// Hands over what's wanted and gives back what came of it.
pub type Host = for<'p> fn(&mut Runtime<'p>, &Want) -> Json;

/// More than this and starting over each time gets slow.
pub const MAX_JOURNAL: usize = 2000;
/// A run that keeps its place can go on much longer. This only stops a runaway program.
pub const MAX_RUN: usize = 100_000;

pub fn val_json(v: &Val) -> String {
    match v {
        Val::Int(n, _) => n.to_string(),
        Val::Float(x, _) => if x.is_finite() { x.to_string() } else { "null".into() },
        // An amount travels as words, so nobody downstream rounds it.
        Val::Money(c, _) => json::q(&money(*c)),
        Val::Text(t, _) => json::q(t),
        Val::Bool(b) => b.to_string(),
        Val::Nothing => "null".into(),
        Val::List(l) => format!("[{}]", l.iter().map(val_json).collect::<Vec<_>>().join(",")),
        Val::Record(_, f) => format!("{{{}}}", f.iter().map(|(k, v)| format!("{}:{}", json::q(k), val_json(v))).collect::<Vec<_>>().join(",")),
        Val::Data(j, _) => j.to_string(),
        Val::Map(m) => format!("{{{}}}", m.iter().map(|(k, v)| format!("{}:{}", json::q(&k.val().to_string()), val_json(v))).collect::<Vec<_>>().join(",")),
        other => json::q(&other.to_string()),
    }
}

pub fn act_json(a: &Act) -> String {
    let with = if a.names.is_empty() { String::new() } else { format!(",\"with\":{{{}}}", a.names.iter().zip(&a.args).map(|(n, v)| format!("{}:{}", json::q(n), val_json(v))).collect::<Vec<_>>().join(",")) };
    format!("{{\"do\":{},\"args\":[{}]{}}}", json::q(&a.what), a.args.iter().map(val_json).collect::<Vec<_>>().join(","), with)
}

pub(super) fn same(a: &Json, v: &[Val]) -> bool {
    a.list().len() == v.len() && a.list().iter().zip(v).all(|(j, v)| Json::parse(&val_json(v)).as_ref() == Some(j))
}

/// What came back, as the type the action gives. None if it isn't that.
fn read_value(what: &str, j: &Json) -> Option<Val> {
    let texts = |name: &str, keys: &[&str], j: &Json| -> Option<Val> {
        Some(Val::Record(name.into(), keys.iter().map(|k| Some((k.to_string(), Val::Text(j.get(k).str()?.to_string(), OWN)))).collect::<Option<_>>()?))
    };
    let list = |f: &dyn Fn(&Json) -> Option<Val>| -> Option<Val> {
        if let Json::List(l) = j { l.iter().map(f).collect::<Option<Vec<_>>>().map(Val::List) } else { None }
    };
    match what {
        "mail.inbox" => list(&|x| texts("Email", &["from", "subject", "body"], x)),
        "calendar.events" => list(&|x| texts("Event", &["title", "day", "time"], x)),
        "files.list" => list(&|x| Some(Val::Text(x.str()?.to_string(), OWN))),
        "files.read" | "web.read" | "model.answer" | "helper.ask" => Some(Val::Text(j.str()?.to_string(), OWN)),
        "files.exists" => if let Json::Bool(b) = j { Some(Val::Bool(*b)) } else { None },
        "workshop.declined" => list(&|x| match texts("DeclinedAction", &["day", "question", "about"], x)? {
            Val::Record(n, mut f) => {
                f.push(("why".into(), Val::Text(x.get("why").str().unwrap_or("").to_string(), OWN)));
                Some(Val::Record(n, f))
            }
            v => Some(v),
        }),
        "workshop.rehearse" => {
            let n = |k: &str| if let Json::Num(x) = j.get(k) { Some(Val::Int(*x as i64, OWN)) } else { None };
            let mut f: Vec<(String, Val)> = vec![];
            for k in ["runs", "same", "better", "worse", "different", "unknown"] {
                f.push((k.into(), n(k)?));
            }
            f.push(("text".into(), Val::Text(j.get("text").str()?.to_string(), OWN)));
            Some(Val::Record("Rehearsal".into(), f))
        }
        "code.run" => match j.get("ok") {
            Json::Bool(b) => Some(Val::Record("Outcome".into(), vec![("ok".into(), Val::Bool(*b)), ("text".into(), Val::Text(j.get("text").str()?.to_string(), OWN))])),
            _ => None,
        },
        _ => Some(Val::Nothing),
    }
}

pub fn email(j: &Json) -> Option<Val> {
    read_value("mail.inbox", &Json::List(vec![j.clone()])).and_then(|v| if let Val::List(l) = v { l.into_iter().next() } else { None })
}

/// What an app sent, as the program declared it.
pub fn app_value(a: &OpSig, j: &Json) -> Val {
    match &a.ret {
        None => Val::Nothing,
        Some(TypeExpr::Named(n, _)) if n == "Text" => Val::Text(Val::Data(j.clone(), OWN).to_string(), OWN),
        Some(TypeExpr::Named(n, _)) if n == "Nothing" => Val::Nothing,
        _ => Val::Data(j.clone(), OWN),
    }
}

/// Reading changes nothing, so it can also happen while working out what a yes would do.
pub fn only_reads(cap: &str, op: &str) -> bool {
    matches!((cap, op), ("files", "list" | "read" | "exists") | ("mail", "inbox") | ("web", "read") | ("calendar", "events") | ("clock", _)
        | ("memory", "read" | "names") | ("workshop", "guide" | "check" | "test" | "agents" | "program" | "past" | "dropped" | "fooled"))
}

/// Whether the outside does this one. The rest is worked out right here.
pub fn outside(cap: &str) -> bool {
    matches!(cap, "files" | "mail" | "pay" | "web" | "calendar" | "code" | "model" | "helper" | "notify")
}

/// How looking ahead stops where it can't see further.
pub const AHEAD: &str = "\u{0}ahead";

const CHANGED: &str = "This program isn't doing what it did before it stopped to wait, so Astac won't carry on. Start it again.";

/// What a person said with their no, when they said something.
fn reason(j: &Json) -> String {
    if *j.get("yes") == Json::Bool(true) { String::new() } else { super::cut(j.get("why").str().unwrap_or(""), 500) }
}

/// The parts of a kept run one by one, however they were asked.
pub fn one_by_one(journal: &[Json]) -> Vec<Json> {
    journal.iter().flat_map(|j| if let Json::List(l) = j.get("asks") { l.clone() } else { vec![j.clone()] }).collect()
}

/// Where one part of an act came from.
pub struct Came {
    /// "Who gets it"
    pub what: String,
    /// "an email from ana@a.com"
    pub words: String,
    /// It decides who or how much, and isn't only something that's said.
    pub decides: bool,
}

impl Act {
    /// The parts of it the program didn't write itself.
    pub fn came(&self) -> Vec<Came> {
        let own: &[(&str, &[usize], bool)] = match self.what.as_str() {
            "mail.send" => &[("Who it goes to", &[0], true), ("What it says", &[1, 2], false)],
            "pay.send" => &[("Who gets it", &[0], true), ("How much", &[1], true), ("The note", &[2], false)],
            "web.send" => &[("The address", &[0], true), ("What is sent", &[1], false)],
            "web.read" => &[("The address", &[0], true)],
            "calendar.invite" => &[("Who is invited", &[0], true), ("The event", &[1, 2, 3], false)],
            "calendar.remove" => &[("The event", &[0, 1], true)],
            "files.write" => &[("Which file", &[0], true), ("What goes in it", &[1], false)],
            "files.delete" => &[("Which file", &[0], true)],
            "code.push" => &[("The message", &[0], false)],
            _ => &[],
        };
        let from = |at: &[usize]| at.iter().filter_map(|i| self.args.get(*i)).fold(crate::origin::OWN, |f, v| f.and(&v.from()));
        let app = self.names.iter().enumerate().map(|(i, n)| (explain::first_up(&n.replace('_', " ")), from(&[i]), self.args.get(i).is_some_and(|v| v.to_string().chars().count() <= 80)));
        own.iter().map(|(n, at, d)| (n.to_string(), from(at), *d)).chain(app).filter(|x| !x.1.own()).map(|(what, f, decides)| Came { what, words: f.words(), decides }).collect()
    }
}

impl<'p> Runtime<'p> {
    /// The next answer from the journal, or stop and say what's wanted.
    fn next(&mut self, want: Want, span: Span) -> R<Json> {
        // What a yes would do is worked out before anything after it has happened. A journal can
        // hold what came later, so it isn't looked at, or a run started over could decide differently.
        if self.ahead.is_some() {
            return Err(Ctrl::Fail(Diag::new(WAITING, span)));
        }
        let l = self.live.as_mut().expect("live");
        if l.at < l.journal.len() {
            l.at += 1;
            // Used once, so a long run doesn't hold everything it ever read.
            return Ok(if l.host.is_some() { std::mem::replace(&mut l.journal[l.at - 1], Json::Null) } else { l.journal[l.at - 1].clone() });
        }
        let most = if l.host.is_some() { MAX_RUN } else { MAX_JOURNAL };
        if l.at >= most {
            return fail(format!("This run did {} things, so Astac stopped it.", most), span);
        }
        if let Some(host) = l.host {
            l.at += 1;
            l.journal.push(Json::Null);
            return Ok(host(self, &want));
        }
        l.want = Some(want);
        Err(Ctrl::Fail(Diag::new(WAITING, span)))
    }

    pub(super) fn ask_live(&mut self, q: &str, span: Span) -> R<Said> {
        let j = self.next(Want::Ask, span)?;
        match (j.get("ask").str(), j.get("yes")) {
            (Some(a), Json::Bool(yes)) if a == q => {
                let rule = j.get("rule").str().map(|s| s.to_string());
                self.by_rule = rule.filter(|_| !*yes);
                Ok((*yes, reason(&j)))
            }
            _ => fail(CHANGED, span),
        }
    }

    /// `{ "asks": [{ "ask": "…", "yes": true }, …] }`: an answer for each, in the same order.
    /// None: whoever is there would rather have them one at a time.
    pub(super) fn ask_live_list(&mut self, qs: &[Question], span: Span) -> R<Option<Vec<Said>>> {
        let j = self.next(Want::AskList, span)?;
        if *j.get("each") == Json::Bool(true) {
            return Ok(None);
        }
        let said = j.get("asks").list();
        if said.len() != qs.len() {
            return fail(CHANGED, span);
        }
        said.iter().zip(qs).map(|(j, q)| match (j.get("ask").str(), j.get("yes")) {
            (Some(a), Json::Bool(yes)) if a == q.ask => Ok((*yes, reason(j))),
            _ => fail(CHANGED, span),
        }).collect::<R<Vec<Said>>>().map(Some)
    }

    pub(super) fn do_live(&mut self, act: Act, app: Option<&OpSig>, span: Span) -> R<Val> {
        let j = self.next(Want::Do(act.clone()), span)?;
        let (what, args) = (act.what.as_str(), &act.args[..]);
        if j.get("do").str() != Some(what) || !same(j.get("args"), args) {
            return fail(CHANGED, span);
        }
        if *j.get("denied") == Json::Bool(true) {
            self.receipt(what, args.first().map(|a| short(&a.to_string())).unwrap_or_default(), Status::Declined);
            if what == "workshop.declined" {
                // Looking is a favor. The agent carries on without.
                return Err(Ctrl::Miss(Diag::new("They'd rather not show what they said no to.", span)));
            }
            return fail(format!("You said no to {}, so it stopped there.", what), span);
        }
        if let (Json::Bool(false), Some(rule)) = (j.get("ok"), j.get("rule").str()) {
            // One of the workspace's rules. Whoever does things for real keeps them.
            self.receipt(what, format!("{} (rule: {})", act.detail(), rule), Status::Blocked);
            let d = Diag::new(short(j.get("error").str().unwrap_or("A rule doesn't allow this.")), span);
            let permanent = what.split_once('.').is_some_and(|(c, o)| self.is_permanent(c, o));
            return Err(if permanent { Ctrl::Fail(d) } else { Ctrl::Miss(d) });
        }
        if *j.get("ok") != Json::Bool(true) {
            self.receipt(what, act.detail(), if *j.get("known") == Json::Bool(false) { Status::NotKnown } else { Status::Failed });
            return Err(Ctrl::Miss(Diag::new(short(j.get("error").str().unwrap_or("It didn't work.")), span)));
        }
        if let Some(a) = app {
            let v = app_value(a, j.get("value"));
            self.room(super::weight(&v, 0, MAX_VALUE).unwrap_or(usize::MAX), span)?;
            return Ok(v);
        }
        let v = read_value(what, j.get("value")).ok_or_else(|| Ctrl::Miss(Diag::new(format!("{} sent back something Astac can't read.", what), span)))?;
        self.room(j.get("value").str().map(|s| s.len()).unwrap_or(0), span)?;
        Ok(v)
    }

    /// Runs the block of an ask as if the answer were yes, without doing any of it, to
    /// see exactly which permanent things it would do. False when it can't tell all of
    /// them, because one depends on something that hasn't happened yet. And what would
    /// stop it, when one of its limits would.
    pub(super) fn look_ahead(&mut self, then: &'p Block, env: &Env) -> (Vec<Act>, bool, Option<String>) {
        // Only what a yes could change is put back. The run itself hasn't moved.
        let keep = (self.receipts.len(), self.out.len(), self.spent.clone(), self.asked.clone(), self.live.as_ref().map(|l| l.at), self.echo, self.depth, self.approved);
        self.ahead = Some(vec![]);
        self.echo = false;
        self.approved += 1;
        let r = self.block(then, &mut env.clone());
        self.approved = keep.7;
        self.receipts.truncate(keep.0);
        self.out.truncate(keep.1);
        (self.spent, self.asked, self.echo, self.depth) = (keep.2, keep.3, keep.5, keep.6);
        if let (Some(l), Some(at)) = (self.live.as_mut(), keep.4) {
            l.at = at;
            l.want = None;
        }
        let acts = self.ahead.take().unwrap_or_default();
        // Leaving the block early (return, break) is a normal way for it to end.
        let stops = match &r {
            Err(Ctrl::Fail(d)) if d.msg != AHEAD && d.msg != WAITING => Some(d.msg.clone()),
            _ => None,
        };
        (acts, stops.is_some() || !matches!(r, Err(Ctrl::Fail(_)) | Err(Ctrl::Miss(_))), stops)
    }
}
