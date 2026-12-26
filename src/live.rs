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
}

pub enum Want {
    Do(Act),
    Ask,
}

#[derive(Default)]
pub struct Live {
    pub journal: Vec<Json>,
    pub at: usize,
    pub want: Option<Want>,
}

/// More than this and starting over each time gets slow. It also stops a runaway program.
pub const MAX_JOURNAL: usize = 2000;

pub fn val_json(v: &Val) -> String {
    match v {
        Val::Int(n) => n.to_string(),
        Val::Float(x) => if x.is_finite() { x.to_string() } else { "null".into() },
        // An amount travels as words, so nobody downstream rounds it.
        Val::Money(c) => json::q(&money(*c)),
        Val::Text(t) => json::q(t),
        Val::Bool(b) => b.to_string(),
        Val::Nothing => "null".into(),
        Val::List(l) => format!("[{}]", l.iter().map(val_json).collect::<Vec<_>>().join(",")),
        Val::Record(_, f) => format!("{{{}}}", f.iter().map(|(k, v)| format!("{}:{}", json::q(k), val_json(v))).collect::<Vec<_>>().join(",")),
        other => json::q(&other.to_string()),
    }
}

pub fn act_json(a: &Act) -> String {
    format!("{{\"do\":{},\"args\":[{}]}}", json::q(&a.what), a.args.iter().map(val_json).collect::<Vec<_>>().join(","))
}

fn same(a: &Json, v: &[Val]) -> bool {
    a.list().len() == v.len() && a.list().iter().zip(v).all(|(j, v)| Json::parse(&val_json(v)).as_ref() == Some(j))
}

/// What came back, as the type the action gives. None if it isn't that.
fn read_value(what: &str, j: &Json) -> Option<Val> {
    let texts = |name: &str, keys: &[&str], j: &Json| -> Option<Val> {
        Some(Val::Record(name.into(), keys.iter().map(|k| Some((k.to_string(), Val::Text(j.get(k).str()?.to_string())))).collect::<Option<_>>()?))
    };
    let list = |f: &dyn Fn(&Json) -> Option<Val>| -> Option<Val> {
        if let Json::List(l) = j { l.iter().map(f).collect::<Option<Vec<_>>>().map(Val::List) } else { None }
    };
    match what {
        "mail.inbox" => list(&|x| texts("Email", &["from", "subject", "body"], x)),
        "calendar.events" => list(&|x| texts("Event", &["title", "day", "time"], x)),
        "files.list" => list(&|x| Some(Val::Text(x.str()?.to_string()))),
        "files.read" | "web.read" | "model.answer" => Some(Val::Text(j.str()?.to_string())),
        "files.exists" => if let Json::Bool(b) = j { Some(Val::Bool(*b)) } else { None },
        "code.run" => match j.get("ok") {
            Json::Bool(b) => Some(Val::Record("Outcome".into(), vec![("ok".into(), Val::Bool(*b)), ("text".into(), Val::Text(j.get("text").str()?.to_string()))])),
            _ => None,
        },
        _ => Some(Val::Nothing),
    }
}

/// Reading changes nothing, so it can also happen while working out what a yes would do.
pub fn only_reads(cap: &str, op: &str) -> bool {
    matches!((cap, op), ("files", "list" | "read" | "exists") | ("mail", "inbox") | ("web", "read") | ("calendar", "events") | ("clock", _)
        | ("memory", "read" | "names") | ("workshop", "guide" | "check" | "test" | "agents" | "program" | "past"))
}

/// Whether the outside does this one. The rest is worked out right here.
pub fn outside(cap: &str) -> bool {
    matches!(cap, "files" | "mail" | "pay" | "web" | "calendar" | "code" | "model" | "notify")
}

/// How looking ahead stops where it can't see further.
pub const AHEAD: &str = "\u{0}ahead";

const CHANGED: &str = "This program isn't doing what it did before it stopped to wait, so Astac won't carry on. Start it again.";

impl<'p> Runtime<'p> {
    /// The next answer from the journal, or stop and say what's wanted.
    fn next(&mut self, want: Want, span: Span) -> R<Json> {
        let l = self.live.as_mut().expect("live");
        if l.at < l.journal.len() {
            l.at += 1;
            return Ok(l.journal[l.at - 1].clone());
        }
        if l.at >= MAX_JOURNAL {
            return fail(format!("This run did {} things, so Astac stopped it.", MAX_JOURNAL), span);
        }
        l.want = Some(want);
        Err(Ctrl::Fail(Diag::new(WAITING, span)))
    }

    pub(super) fn ask_live(&mut self, q: &str, span: Span) -> R<bool> {
        let j = self.next(Want::Ask, span)?;
        match (j.get("ask").str(), j.get("yes")) {
            (Some(a), Json::Bool(yes)) if a == q => Ok(*yes),
            _ => fail(CHANGED, span),
        }
    }

    pub(super) fn do_live(&mut self, what: &str, args: &[Val], span: Span) -> R<Val> {
        let j = self.next(Want::Do(Act { what: what.into(), args: args.to_vec() }), span)?;
        if j.get("do").str() != Some(what) || !same(j.get("args"), args) {
            return fail(CHANGED, span);
        }
        if *j.get("denied") == Json::Bool(true) {
            self.receipt(what, args.first().map(|a| short(&a.to_string())).unwrap_or_default(), Status::Declined);
            return fail(format!("You said no to {}, so it stopped there.", what), span);
        }
        if *j.get("ok") != Json::Bool(true) {
            return Err(Ctrl::Miss(Diag::new(short(j.get("error").str().unwrap_or("It didn't work.")), span)));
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
