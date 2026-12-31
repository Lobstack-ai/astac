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
        ("helper", "ask") => "give another agent a job",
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

/// "18:00" the way people say it.
fn clock_words(t: &str) -> Option<String> {
    let (h, m) = t.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok().filter(|h| *h < 24)?, m.parse().ok().filter(|m| *m < 60)?);
    Some(format!("{}:{:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, m, if h < 12 { "am" } else { "pm" }))
}

fn or_list(v: &[String]) -> String {
    match v {
        [] => "nothing".into(),
        [a] => a.clone(),
        [first @ .., last] => format!("{} or {}", first.join(", "), last),
    }
}

/// A condition in plain words, worked out from the code and never from what its author said about it.
/// None as soon as any part of it can't be put exactly, and then a person is shown the code.
struct Words<'a> {
    rule: &'a RuleDecl,
    /// The names the action itself has for what it takes.
    given: Vec<String>,
}

impl Words<'_> {
    fn lit(e: &Expr) -> Option<String> {
        match e {
            Expr::Text(segs, _) => segs.iter().map(|s| if let TextSeg::Lit(l) = s { Some(l.as_str()) } else { None }).collect(),
            Expr::Int(n, _) => Some(n.to_string()),
            Expr::Money(c, _) => Some(money(*c).trim_end_matches(".00").into()),
            _ => None,
        }
    }

    fn list(e: &Expr) -> Option<Vec<String>> {
        if let Expr::List(v, _) = e { v.iter().map(Self::lit).collect() } else { None }
    }

    fn clock(e: &Expr) -> Option<&str> {
        match e {
            Expr::Call { callee, args, .. } if args.is_empty() => match &**callee {
                Expr::Field(o, f, _) if matches!(&**o, Expr::Ident(n, _) if n == "clock") => Some(f),
                _ => None,
            },
            _ => None,
        }
    }

    /// A method called on something: what on, its name, and what with.
    fn method(e: &Expr) -> Option<(&Expr, &str, &[Expr])> {
        match e {
            Expr::Call { callee, args, .. } => match &**callee {
                Expr::Field(o, f, _) => Some((o, f, args)),
                _ => None,
            },
            _ => None,
        }
    }

    /// One of the things the action was given, and whether capitals count in it.
    fn thing(&self, e: &Expr) -> Option<(String, bool)> {
        if let Some((o, "lower" | "trim", [])) = Self::method(e) {
            let lower = Self::method(e)?.1 == "lower";
            return self.thing(o).map(|(w, c)| (w, c && !lower));
        }
        // What an app was given, by the app's own name for it. The rule says what to use when it isn't there.
        if let Expr::Or { try_, other, .. } = e {
            if let (Some((o, "text" | "int" | "float", [name])), true) = (Self::method(try_), Self::lit(other).is_some_and(|x| x.is_empty() || x == "0")) {
                if self.rule.app && matches!(o, Expr::Ident(n, _) if self.rule.with.first().is_some_and(|w| w.0 == *n)) {
                    return Some((format!("its {}", Self::lit(name)?.replace('_', " ")), false));
                }
            }
            return None;
        }
        let Expr::Ident(n, _) = e else { return None };
        let i = self.rule.with.iter().position(|w| w.0 == *n)?;
        let own = self.given.get(i)?.as_str();
        let words = match (self.rule.cap.as_str(), own) {
            ("mail", "to") => "who it’s going to",
            ("mail", "body") => "the message",
            ("pay", "to") => "who’s being paid",
            ("files", "path") => "the file",
            ("files", "folder") => "the folder",
            ("calendar", "who") => "who’s invited",
            ("web", "address") => "the address",
            ("web", "text") => "what’s being sent",
            ("model", "about") => "what it gives the model",
            ("helper", "who") => "who it asks",
            ("helper", "job") => "the job",
            (_, "amount") => "the amount",
            (_, "subject" | "note" | "text" | "title" | "day" | "time" | "command" | "message" | "question") => return Some((format!("the {}", own), true)),
            _ => return None,
        };
        Some((words.into(), own != "amount"))
    }

    fn exactly(capitals: bool, x: &str) -> &'static str {
        if capitals && x.chars().any(|c| c.is_alphabetic()) { ", with exactly these capitals" } else { "" }
    }

    fn say(&self, e: &Expr, not: bool, inside: bool) -> Option<String> {
        match e {
            Expr::Un(UnOp::Not, x, _) => self.say(x, !not, inside),
            Expr::Bin(op @ (BinOp::And | BinOp::Or), a, b, _) => {
                let and = (*op == BinOp::And) != not;
                let mut parts = Vec::new();
                for x in [a, b] {
                    // "a and b and c" is one list, not a list in a list.
                    let same = matches!(&**x, Expr::Bin(o, ..) if o == op);
                    parts.push(self.say(x, not, !same)?);
                }
                let s = parts.join(if and { ", and " } else { ", or " });
                Some(if inside { format!("{} {}", if and { "both" } else { "either" }, s) } else { s })
            }
            Expr::Bin(op, a, b, _) => self.compare(*op, a, b, not),
            Expr::Bool(b, _) => Some(if *b != not { "always".into() } else { "never".into() }),
            _ => self.question(e, not),
        }
    }

    fn compare(&self, op: BinOp, a: &Expr, b: &Expr, not: bool) -> Option<String> {
        use BinOp::*;
        let turned = |op| match op { Lt => Gt, Le => Ge, Gt => Lt, Ge => Le, o => o };
        // The thing first: `$500 < amount` is `amount > $500`.
        let (op, a, b) = if Self::lit(a).is_some() { (turned(op), b, a) } else { (op, a, b) };
        let op = if not { match op { Lt => Ge, Le => Gt, Gt => Le, Ge => Lt, Eq => Ne, Ne => Eq, _ => return None } } else { op };
        let x = Self::lit(b)?;
        if let Some(c) = Self::clock(a) {
            if c == "weekday" {
                return match op { Eq => Some(format!("it’s {}", x)), Ne => Some(format!("it isn’t {}", x)), _ => None };
            }
            let x = if c == "time" { clock_words(&x)? } else { x };
            return Some(match op {
                Lt => format!("it’s before {}", x),
                Le => format!("it’s {} or earlier", x),
                Gt => format!("it’s after {}", x),
                Ge => format!("it’s {} or later", x),
                Eq => format!("it’s exactly {}", x),
                Ne => format!("it isn’t exactly {}", x),
                _ => return None,
            });
        }
        if matches!(a, Expr::Ident(n, _) if n == WHO) {
            return match op { Eq => Some(format!("the agent is {}", x)), Ne => Some(format!("the agent isn’t {}", x)), _ => None };
        }
        let (w, capitals) = self.thing(a)?;
        let number = !matches!(b, Expr::Text(..));
        Some(match op {
            Eq if number => format!("{} is {}", w, x),
            Ne if number => format!("{} isn’t {}", w, x),
            Eq => format!("{} is “{}”{}", w, x, Self::exactly(capitals, &x)),
            Ne => format!("{} isn’t “{}”{}", w, x, Self::exactly(capitals, &x)),
            Gt if number => format!("{} is more than {}", w, x),
            Ge if number => format!("{} is {} or more", w, x),
            Lt if number => format!("{} is less than {}", w, x),
            Le if number => format!("{} is {} or less", w, x),
            _ => return None,
        })
    }

    fn question(&self, e: &Expr, not: bool) -> Option<String> {
        let Expr::Call { callee, args, .. } = e else { return None };
        if let Expr::Ident(f, _) = &**callee {
            let [to, at] = &args[..] else { return None };
            // Only for who an email goes to, which is what these read.
            if self.thing(to)?.0 != "who it’s going to" {
                return None;
            }
            let at = match f.as_str() {
                "all_at" => vec![Self::lit(at)?],
                "all_at_any" => Self::list(at)?,
                _ => return None,
            };
            return Some(if not { format!("anyone it’s going to isn’t at {}", or_list(&at)) } else { format!("everyone it’s going to is at {}", or_list(&at)) });
        }
        let (o, m, with) = Self::method(e)?;
        if let (Some(l), "contains", [x]) = (Self::list(o), m, with) {
            let is = if not { "isn’t" } else { "is" };
            if Self::clock(x) == Some("weekday") {
                return Some(format!("it{} {}", if not { " isn’t" } else { "’s" }, or_list(&l)));
            }
            if matches!(x, Expr::Ident(n, _) if n == WHO) {
                return Some(format!("the agent {} {}", is, or_list(&l)));
            }
            let (w, capitals) = self.thing(x)?;
            return Some(format!("{} {} {}{}", w, is, or_list(&l.iter().map(|x| format!("“{}”", x)).collect::<Vec<_>>()), Self::exactly(capitals, &l.concat())));
        }
        let (w, capitals) = self.thing(o)?;
        let one = with.first().and_then(Self::lit);
        let caps = Self::exactly(capitals, one.as_deref().unwrap_or(""));
        Some(match (m, one) {
            ("is_empty", None) if with.is_empty() => format!("{} is{} empty", w, if not { "n’t" } else { "" }),
            ("starts_with", Some(x)) if w == "the file" && x.ends_with('/') && x.len() > 1 => format!("the file is{} in the folder “{}”{}", if not { "n’t" } else { "" }, x.trim_end_matches('/'), caps),
            ("starts_with", Some(x)) => format!("{} {} “{}”{}", w, if not { "doesn’t start with" } else { "starts with" }, x, caps),
            ("ends_with", Some(x)) => format!("{} {} “{}”{}", w, if not { "doesn’t end with" } else { "ends with" }, x, caps),
            ("contains", Some(x)) => format!("{} {} “{}” in it{}", w, if not { "doesn’t have" } else { "has" }, x, caps),
            _ => return None,
        })
    }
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
        let system = crate::parser::parse(crate::program::PRELUDE, 0).unwrap_or_default();
        let given = system.caps.iter().filter(|c| !r.app && c.name == r.cap).flat_map(|c| &c.ops).find(|o| Some(&o.name) == r.op.as_ref()).map(|o| o.params.iter().map(|p| p.name.clone()).collect()).unwrap_or_default();
        let words = Words { rule: r, given };
        let src = |s: Span| u.sources.files[s.file].1.as_str();
        let lines: Vec<String> = r.lines.iter().map(|l| format!("{{\"refuse\":{},\"words\":{},\"code\":{}}}", l.refuse,
            json::maybe(match &l.when { None => Some("always".into()), Some(e) => words.say(e, false, false) }.as_deref()), json::q(&src(l.span)[l.span.start..l.span.end]))).collect();
        format!("{{\"name\":{},\"code\":{},\"lines\":[{}],\"about\":{},\"cap\":{},\"app\":{},\"action\":{},\"refuse\":{},\"ask\":{}}}", json::q(&r.name), json::q(&src(r.span)[r.span.start..r.span.end]), lines.join(","), json::q(&about(r)), json::q(&r.cap), r.app,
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
    if let ("files", false, Some(Val::Text(p, _))) = (cap.as_str(), app, given.first_mut()) {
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
        let mut args = vec![Val::Text(who.into(), OWN)];
        if app && !r.with.is_empty() {
            args.push(Val::Data(Json::Map(act.names.iter().zip(&act.args).map(|(n, v)| (n.clone(), Json::parse(&live::val_json(v)).unwrap_or(Json::Null))).collect()), OWN));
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
                Ok(Val::Text(t, _)) => Some(t),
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
            TypeExpr::Named(n, _) if n == "Money" => parse_money(v.str()?).map(|n| Val::Money(n, OWN)),
            _ => v.str().map(|s| Val::Text(s.into(), OWN)),
        }).collect::<Option<Vec<_>>>()?;
        return Some((live::Act { what, args, names: vec![] }, false));
    }
    let Json::Map(m) = j.get("with") else { return Some((live::Act { what, args: vec![], names: vec![] }, true)) };
    Some((live::Act { what, names: m.iter().map(|x| x.0.clone()).collect(), args: m.iter().map(|x| Val::Data(x.1.clone(), OWN)).collect() }, true))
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
                if self.put("LobstackOS", &format!("May {} do this? {}\nYour rule \"{}\" asks you first.", self.lead, act.words(), rule), vec![]).0 {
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
