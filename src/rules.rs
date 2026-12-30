// Rules for a whole workspace.
//
//   rule "No email outside the company after 6 pm" {
//     on mail.send(to)
//     refuse when not all_at(to, "northwind.co") and clock.time() >= "18:00"
//   }
//
// A person sets them, and every agent in the workspace is held to them. All a
// rule can say is "refuse" or "ask". There is no word for "allow", so nothing
// written here can let an agent do more than it could without it.
//
// Each rule is read as a function of who is acting and what with, and checked
// by the same checker as everything else. It can see the clock and nothing
// more. One that can't be worked out counts as a refusal.

use super::*;
use crate::json;
use crate::program::{guarded, Refused, Unit};

/// Where a folder keeps its rules. No program can write here.
pub const FILE: &str = ".astac/rules.astc";
/// The agent acting, in every rule.
const WHO: &str = "who";
const MOST: usize = 50;
const RULE_STEPS: u64 = 200_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    Fine,
    /// A person has to say yes to it, every time.
    Ask(String),
    /// `true` when the rule itself couldn't be worked out.
    Refuse(String, bool),
}

/// What something is, for a person reading a rule.
fn about(r: &RuleDecl) -> String {
    let Some(op) = &r.op else {
        return format!("do anything with {}", if r.app { explain::app_name(&r.cap) } else { r.cap.clone() });
    };
    if r.app {
        return explain::app_words(&r.cap, op);
    }
    match (r.cap.as_str(), op.as_str()) {
        ("files", "list") => "look in a folder",
        ("files", "read") => "read a file",
        ("files", "exists") => "see whether a file is there",
        ("files", "save") => "save a new file",
        ("mail", "inbox") => "read email",
        ("web", "read") => "open a website",
        ("calendar", "events") => "read the calendar",
        ("calendar", "add") => "add an event",
        ("code", "run") => "run code",
        ("model", "answer") => "ask an AI model",
        ("notify", "tell") => "send you a notification",
        (c, o) => explain::permanent(c, o).unwrap_or("do this"),
    }.into()
}

fn name_of(i: usize) -> String {
    // The space means no program can have a function called this.
    format!("rule {}", i)
}

/// Turns each rule into the function it stands for. What is wrong with them comes back instead.
pub fn as_functions(system: &Program, prog: &mut Program) -> Vec<Diag> {
    let mut bad = Vec::new();
    for (span, what) in prog.agents.iter().map(|a| (a.span, "An agent")).chain(prog.caps.iter().map(|c| (c.span, "An app"))).chain(prog.tests.iter().map(|t| (t.span, "A test"))) {
        bad.push(Diag::new(format!("{} doesn't go with the rules.", what), span).help("Only rules, and functions they use, go in this file."));
    }
    if prog.rules.len() > MOST {
        bad.push(Diag::new(format!("There can be {} rules at most.", MOST), prog.rules[MOST].span));
    }
    let mut names: Vec<String> = Vec::new();
    for (i, r) in prog.rules.iter().enumerate() {
        if r.name.trim().is_empty() || r.name.chars().count() > 100 || r.name.chars().any(|c| c.is_control()) {
            bad.push(Diag::new("A rule's name is one line of up to 100 letters.", r.name_span).help("Say what it's for, like rule \"Nobody emails after 6 pm\"."));
        }
        if names.contains(&r.name.trim().to_lowercase()) {
            bad.push(Diag::new(format!("There's already a rule called \"{}\".", r.name), r.name_span));
        }
        names.push(r.name.trim().to_lowercase());
        let text = |s: Span| TypeExpr::Named("Text".into(), s);
        let mut params = vec![Param { name: WHO.into(), ty: text(r.name_span), span: r.name_span }];
        for (j, (n, s)) in r.with.iter().enumerate() {
            if n == WHO || r.with[..j].iter().any(|(m, _)| m == n) {
                bad.push(Diag::new(if n == WHO { "who is the agent that's acting, so call this something else.".to_string() } else { format!("There are two things called {} here.", n) }, *s));
            }
        }
        if r.app {
            if let Some((_, s)) = r.with.get(1) {
                bad.push(Diag::new("What goes to an app comes as one thing.", *s).help("Write on app slack.post_message(with), and then look inside it: with.text(\"channel_id\") else \"\"."));
            }
            params.extend(r.with.iter().take(1).map(|(n, s)| Param { name: n.clone(), ty: TypeExpr::Named("Data".into(), *s), span: *s }));
        } else {
            let known: Vec<&str> = system.caps.iter().map(|c| c.name.as_str()).filter(|c| live::outside(c)).collect();
            let cap = system.caps.iter().find(|c| c.name == r.cap && live::outside(&c.name));
            let Some(cap) = cap else {
                bad.push(Diag::new(format!("A rule can't be about {}.", r.cap), r.on).help(format!("It can be about {}. For a connected app, write on app {}.", known.join(", "), r.cap)));
                continue;
            };
            if let Some(op) = &r.op {
                let Some(sig) = cap.ops.iter().find(|o| o.name == *op) else {
                    bad.push(Diag::new(format!("{} has no action called {}.", r.cap, op), r.on)
                        .help(format!("It has: {}.", cap.ops.iter().map(|o| format!("{}{}", o.name, if o.irreversible { "!" } else { "" })).collect::<Vec<_>>().join(", "))));
                    continue;
                };
                if let Some((_, s)) = r.with.get(sig.params.len()) {
                    bad.push(Diag::new(format!("{}.{} takes only {}.", r.cap, op, if sig.params.is_empty() { "nothing".into() } else { sig.params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ") }), *s));
                }
                params.extend(r.with.iter().zip(&sig.params).map(|((n, s), p)| Param { name: n.clone(), ty: p.ty.clone(), span: *s }));
            }
        }
        // Refusals first: when one line says ask and another says refuse, it's refused.
        let mut stmts = Vec::new();
        for stop in [true, false] {
            for l in r.lines.iter().filter(|l| l.refuse == stop) {
                let word = Expr::Text(vec![TextSeg::Lit(if stop { "refuse" } else { "ask" }.into())], l.span);
                let out = Stmt::Return(Some(word), l.span);
                stmts.push(match &l.when {
                    None => out,
                    Some(c) => Stmt::Expr(Expr::If { cond: Box::new(c.clone()), then: Block { stmts: vec![out], span: l.span }, els: None, span: l.span }),
                });
            }
        }
        stmts.push(Stmt::Return(Some(Expr::Text(vec![TextSeg::Lit(String::new())], r.span)), r.span));
        prog.fns.push(FnDecl {
            name: name_of(i),
            irreversible: false,
            params,
            ret: Some(text(r.span)),
            uses: Some(vec![("clock".into(), r.on)]),
            body: Block { stmts, span: r.span },
            span: r.span,
        });
    }
    bad
}

pub fn load(src: &str) -> Result<Unit, Refused> {
    crate::program::load_rules(src)
}

/// What each rule says, for a person: its name, what it's about, and when.
pub fn json(u: &Unit) -> String {
    let all: Vec<String> = u.prog.rules.iter().map(|r| {
        let when = |refuse: bool| -> Vec<String> {
            r.lines.iter().filter(|l| l.refuse == refuse).map(|l| match &l.when {
                None => "always".to_string(),
                Some(_) => u.sources.files[l.span.file].1[l.words.0..l.words.1].split_whitespace().collect::<Vec<_>>().join(" "),
            }).collect()
        };
        format!("{{\"name\":{},\"about\":{},\"cap\":{},\"app\":{},\"action\":{},\"refuse\":{},\"ask\":{}}}", json::q(&r.name), json::q(&about(r)), json::q(&r.cap), r.app,
            json::maybe(r.op.as_deref()), json::list(&when(true)), json::list(&when(false)))
    }).collect();
    format!("[{}]", all.join(","))
}

/// The same in words.
pub fn text(u: &Unit) -> String {
    u.prog.rules.iter().map(|r| format!("{}\n  {}\n", r.name, r.lines.iter().map(|l| {
        format!("{} {} {}", if l.refuse { "Refuses to" } else { "Asks before it may" }, about(r), match &l.when {
            None => "at all".into(),
            Some(_) => format!("when {}", u.sources.files[l.span.file].1[l.words.0..l.words.1].split_whitespace().collect::<Vec<_>>().join(" ")),
        })
    }).collect::<Vec<_>>().join("\n  "))).collect()
}

/// An app and its action the way a rule means them, however they were spelled:
/// `Slack.slack_post_message` is `slack.post_message`.
fn plain_name(app: &str, op: &str) -> (String, String) {
    let app = app.to_lowercase();
    let op = op.to_lowercase().replace('-', "_");
    let op = op.strip_prefix(&format!("{}_", app)).unwrap_or(&op).to_string();
    (app, op)
}

/// "./pay//a.txt" is pay/a.txt, and a rule should see it that way.
fn plain_path(p: &str) -> String {
    p.split(['/', '\\']).map(|x| x.trim()).filter(|x| !x.is_empty() && *x != ".").collect::<Vec<_>>().join("/")
}

/// What the rules say about one thing an agent is about to do. The strictest one wins.
pub fn judge(u: &Unit, act: &live::Act, app: bool, who: &str, day: &str, time: &str) -> Say {
    let (cap, op) = act.what.split_once('.').unwrap_or((&act.what, ""));
    let (cap, op) = if app { plain_name(cap, op) } else { (cap.to_string(), op.to_string()) };
    let mut given = act.args.clone();
    if let ("files", false, Some(Val::Text(p))) = (cap.as_str(), app, given.first_mut()) {
        *p = plain_path(p);
    }
    let mut said = Say::Fine;
    for (i, r) in u.prog.rules.iter().enumerate() {
        let (about, only) = if r.app { let (c, o) = plain_name(&r.cap, r.op.as_deref().unwrap_or("")); (c, r.op.as_ref().map(|_| o)) } else { (r.cap.clone(), r.op.clone()) };
        if r.app != app || about != cap || only.is_some_and(|o| o != op) {
            continue;
        }
        let name = name_of(i);
        let Some(f) = u.prog.fns.iter().find(|f| f.name == name) else { return Say::Refuse(r.name.clone(), true) };
        let mut args = vec![Val::Text(who.into())];
        if app && !r.with.is_empty() {
            args.push(Val::Data(Json::Map(act.names.iter().zip(&act.args).map(|(n, v)| (n.clone(), Json::parse(&live::val_json(v)).unwrap_or(Json::Null))).collect())));
        } else {
            args.extend(given.iter().take(r.with.len()).cloned());
        }
        if args.len() != f.params.len() {
            return Say::Refuse(r.name.clone(), true);
        }
        // Enough for any honest condition, and little enough that nobody waits for the other kind.
        BURNT.with(|b| b.set(TEST_STEPS - RULE_STEPS));
        let v = guarded(|| {
            let mut rt = Runtime::new(&u.prog, None, Approver::All(false), Fs::mem());
            rt.echo = false;
            rt.counted = true;
            rt.fixed_clock(day, time);
            rt.frames[0].uses = vec!["clock".into()];
            match rt.call_fn(f, args) {
                Ok(Val::Text(t)) => Some(t),
                _ => None,
            }
        });
        match v.flatten().as_deref() {
            Some("") => {}
            Some("ask") => {
                if said == Say::Fine {
                    said = Say::Ask(r.name.clone());
                }
            }
            Some("refuse") => return Say::Refuse(r.name.clone(), false),
            _ => return Say::Refuse(r.name.clone(), true),
        }
    }
    said
}

/// One thing as the app writes it down: { do, args, with }. None when it doesn't fit what the action takes.
#[allow(dead_code)] // Used by the browser build, not by the command.
pub fn act_of(j: &Json) -> Option<(live::Act, bool)> {
    let what = j.get("do").str()?.to_string();
    let (cap, op) = what.split_once('.')?;
    if live::outside(cap) {
        let system = crate::parser::parse(crate::program::PRELUDE, 0).ok()?;
        let sig = system.caps.iter().find(|c| c.name == cap)?.ops.iter().find(|o| o.name == op)?;
        let given = j.get("args").list();
        if given.len() != sig.params.len() {
            return None;
        }
        let args = sig.params.iter().zip(given).map(|(p, v)| match &p.ty {
            TypeExpr::Named(n, _) if n == "Money" => parse_money(v.str()?).map(Val::Money),
            _ => v.str().map(|s| Val::Text(s.into())),
        }).collect::<Option<Vec<_>>>()?;
        return Some((live::Act { what, args, names: vec![] }, false));
    }
    let Json::Map(m) = j.get("with") else { return Some((live::Act { what, args: vec![], names: vec![] }, true)) };
    Some((live::Act { what, names: m.iter().map(|x| x.0.clone()).collect(), args: m.iter().map(|x| Val::Data(x.1.clone())).collect() }, true))
}

/// "Your rule “…” doesn't allow this."
pub fn why(rule: &str, broken: bool) -> String {
    if broken { format!("Your rule \"{}\" couldn't be worked out for this, so it wasn't done.", rule) } else { format!("Your rule \"{}\" doesn't allow this.", rule) }
}

impl<'p> Runtime<'p> {
    fn ruled(&self, act: &live::Act) -> Say {
        let Some(u) = self.rules.clone() else { return Say::Fine };
        let cap = act.what.split_once('.').map(|x| x.0).unwrap_or("");
        let app = self.apps.contains_key(cap);
        if self.trial || self.live.is_some() || !(app || live::outside(cap)) {
            return Say::Fine;
        }
        let (day, time) = (self.clock)();
        judge(&u, act, app, &self.lead, &day, &time)
    }

    /// The first rule that would refuse one of these, so nobody is asked about something that can't happen.
    pub(super) fn rule_against(&self, acts: &[live::Act]) -> Option<(String, bool)> {
        acts.iter().find_map(|a| if let Say::Refuse(r, b) = self.ruled(a) { Some((r, b)) } else { None })
    }

    pub(super) fn rule_asks(&self, acts: &[live::Act]) -> bool {
        self.rules.is_some() && acts.iter().any(|a| self.ruled(a) != Say::Fine)
    }

    /// Right before something is done. What can be undone or only looks is an ordinary miss, and `else` covers it.
    pub(super) fn keep_rules(&mut self, act: &live::Act, permanent: bool, span: Span) -> R<()> {
        match self.ruled(act) {
            Say::Fine => Ok(()),
            Say::Ask(rule) => {
                if self.ahead.is_some() {
                    return fail(live::AHEAD, span);
                }
                // A person has already said yes to exactly this. A yes to a question that couldn't name it doesn't count.
                if permanent {
                    if let Some(i) = self.shown.iter().position(|a| a == act) {
                        self.shown.remove(i);
                        return Ok(());
                    }
                }
                if self.put("LobstackOS", &format!("May {} do this? {}\nYour rule \"{}\" asks you first.", self.lead, act.words(), rule), vec![]) {
                    // The clock may have moved while it waited.
                    return match self.ruled(act) {
                        Say::Refuse(rule, broken) => self.against(act, &rule, broken, permanent, span),
                        _ => Ok(()),
                    };
                }
                self.receipt(&act.what, act.detail(), Status::Declined);
                let d = Diag::new("You said no.", span);
                Err(if permanent { Ctrl::Fail(d) } else { Ctrl::Miss(d) })
            }
            Say::Refuse(rule, broken) => self.against(act, &rule, broken, permanent, span),
        }
    }

    fn against(&mut self, act: &live::Act, rule: &str, broken: bool, permanent: bool, span: Span) -> R<()> {
        if self.ahead.is_none() {
            self.receipt(&act.what, format!("{} (rule: {})", act.detail(), rule), Status::Blocked);
        }
        let d = Diag::new(why(rule, broken), span);
        Err(if permanent { Ctrl::Fail(d) } else { Ctrl::Miss(d) })
    }
}
