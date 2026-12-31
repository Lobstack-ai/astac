// What has to be so before a program does something permanent, and which of
// those checks a new version drops.
//
// "It can't do anything it couldn't do before" is true of a version that no
// longer skips the big invoices, and it isn't what a person needs to hear.
//
// Each permanent action is followed back to where the agent starts, and every
// condition on the way is written one way: names are swapped for what they
// stand for, so calling something else by a new name isn't a change, and
// neither is moving it into a function or turning a condition around.

use std::collections::HashMap;

use crate::ast::*;
use crate::diag::Sources;
use crate::explain;
use crate::interp::cut;
use crate::program::Unit;

#[derive(Debug, Clone, PartialEq)]
struct Check {
    /// The condition written the one way.
    key: String,
    /// The same with its numbers and words taken out, to see that only those changed.
    shape: String,
    /// An amount or a number it's held against: what it has to stay under, or over.
    most: Option<i64>,
    least: Option<i64>,
    /// As it's written in the program.
    words: String,
    /// It's what stops it, not what lets it.
    skip: bool,
    /// For a comparison: both sides, and what they are when they're written out.
    sides: Option<(Known, &'static str, Known)>,
}

#[derive(Debug, Clone)]
struct Site {
    act: String,
    /// Who or what it's about, when that's written out in the program.
    who: Option<String>,
    checks: Vec<Check>,
    /// The action's own name, "pay.send", and what each thing it's given stands for.
    op: String,
    given: Vec<String>,
}

/// What's known about a value: what it stands for.
#[derive(Debug, Clone, Default, PartialEq)]
struct Known {
    s: String,
    shape: String,
    /// Written out in the program, as text a person would read.
    fixed: Option<String>,
    num: Option<i64>,
    /// For a list: what each item is, and what was checked before it went in.
    each: Option<Box<Known>>,
    checks: Vec<Check>,
    /// How many checks there already were when it was made.
    base: usize,
}

/// Only what a value stands for, without what a list of them holds.
fn plain(k: Known) -> Known {
    Known { s: k.s, fixed: k.fixed, num: k.num, ..Default::default() }
}

fn known(s: String) -> Known {
    Known { shape: s.clone(), s, ..Default::default() }
}

type Fns<'p> = HashMap<&'p str, &'p FnDecl>;

struct Follow<'p> {
    unit: &'p Unit,
    shared: Fns<'p>,
    own: Vec<Fns<'p>>,
    apps: explain::Apps,
    scopes: Vec<HashMap<String, Known>>,
    checks: Vec<Check>,
    inside: Vec<String>,
    sites: Vec<Site>,
    steps: usize,
}

/// More than this and it isn't worth a person's wait. It says that it couldn't tell.
const STEPS: usize = 60_000;

fn text_of(s: &Sources, at: crate::diag::Span) -> String {
    s.files.get(at.file).and_then(|f| f.1.get(at.start..at.end)).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ")
}

impl<'p> Follow<'p> {
    fn words(&self, e: &Expr) -> String {
        text_of(&self.unit.sources, e.span())
    }

    fn get(&self, n: &str) -> Option<&Known> {
        self.scopes.iter().rev().find_map(|s| s.get(n))
    }

    fn set(&mut self, n: &str, k: Known) {
        self.scopes.last_mut().expect("there is one").insert(n.into(), k);
    }

    fn function(&self, n: &str) -> Option<&'p FnDecl> {
        self.own.last().and_then(|o| o.get(n)).or_else(|| self.shared.get(n)).copied()
    }

    /// Goes through a function with what it's given. Its own names are only its own.
    fn enter(&mut self, name: String, f: &'p FnDecl, args: Vec<Known>) -> Known {
        if self.inside.contains(&name) || self.inside.len() > 12 {
            return known(format!("{}(…)", name));
        }
        let scopes = std::mem::replace(&mut self.scopes, vec![f.params.iter().map(|p| p.name.clone()).zip(args.iter().cloned()).collect()]);
        self.inside.push(name);
        let (k, _) = self.block(&f.body);
        self.inside.pop();
        self.scopes = scopes;
        if matches!(f.body.stmts.as_slice(), [Stmt::Expr(e)] if !matches!(e, Expr::If { .. } | Expr::Match { .. } | Expr::Ask { .. })) {
            return k;
        }
        // More than one step: what it says, and what everything it calls says.
        let own = self.own.last().map(|o| o.iter().map(|(k, v)| (k.to_string(), *v)).collect()).unwrap_or_default();
        let mut also: Vec<String> = explain::reached(&self.unit.prog, &[&f.body], &own).iter().filter_map(|n| self.function(n)).map(|f| text_of(&self.unit.sources, f.body.span)).collect();
        also.sort();
        let given: Vec<&str> = args.iter().map(|a| a.s.as_str()).collect();
        Known { shape: "a function".into(), ..known(format!("({}){{{} {}}}", given.join(","), text_of(&self.unit.sources, f.body.span), also.join(" "))) }
    }

    fn block(&mut self, b: &'p Block) -> (Known, bool) {
        let checks = self.checks.len();
        self.scopes.push(HashMap::new());
        let (mut last, mut leaves) = (Known::default(), false);
        for s in &b.stmts {
            self.steps += 1;
            if self.steps > STEPS {
                break;
            }
            leaves = false;
            match s {
                Stmt::Let { name, value, .. } => {
                    let mut k = self.expr(value).0;
                    k.base = self.checks.len();
                    self.set(name, k);
                }
                Stmt::Assign { target, value, op, .. } => {
                    let v = self.expr(value).0;
                    if let Expr::Ident(n, _) = target {
                        let was = self.get(n).cloned().unwrap_or_default();
                        let k = if *op == AssignOp::Set { Known { base: was.base, ..v } } else { Known { base: was.base, ..known(format!("({} and {})", was.s, v.s)) } };
                        if let Some(s) = self.scopes.iter_mut().rev().find(|s| s.contains_key(n)) {
                            s.insert(n.clone(), k);
                        }
                    }
                }
                Stmt::Return(e, _) => {
                    if let Some(e) = e {
                        last = self.expr(e).0;
                    }
                    leaves = true;
                }
                Stmt::Break(_) | Stmt::Continue(_) => leaves = true,
                Stmt::While { cond, body, .. } => {
                    let c = self.check(cond, true);
                    let n = self.checks.len();
                    self.checks.extend(c);
                    self.block(body);
                    self.checks.truncate(n);
                }
                Stmt::For { var, iter, body, .. } => {
                    let l = self.expr(iter).0;
                    self.each(var, &l, |me| { me.block(body); });
                }
                Stmt::Expect(..) | Stmt::ExpectStop { .. } => {}
                Stmt::Expr(e) => {
                    let (k, out) = self.expr(e);
                    (last, leaves) = (k, out);
                }
            }
        }
        self.scopes.pop();
        self.checks.truncate(checks);
        (last, leaves)
    }

    /// Everything that was so when an item went into a list is still so when it comes out.
    fn each(&mut self, var: &str, l: &Known, f: impl FnOnce(&mut Self)) {
        let n = self.checks.len();
        self.checks.extend(l.checks.iter().cloned());
        let item = l.each.as_ref().map(|e| (**e).clone()).unwrap_or_else(|| Known { shape: format!("each of {}", l.shape), ..known(format!("each of {}", l.s)) });
        self.scopes.push(HashMap::from([(var.to_string(), item)]));
        f(self);
        self.scopes.pop();
        self.checks.truncate(n);
    }

    /// What's so when a condition is, or when it isn't.
    fn check(&mut self, e: &'p Expr, yes: bool) -> Vec<Check> {
        match e {
            Expr::Un(UnOp::Not, x, _) => self.check(x, !yes),
            Expr::Bin(op @ (BinOp::And | BinOp::Or), a, b, _) if (*op == BinOp::And) == yes => {
                let mut v = self.check(a, yes);
                v.extend(self.check(b, yes));
                v
            }
            _ => {
                let mut c = Check { key: String::new(), shape: String::new(), most: None, least: None, words: self.words(e), skip: !yes, sides: None };
                if let Expr::Bin(op, a, b, _) = e {
                    let (a, b) = (self.expr(a).0, self.expr(b).0);
                    use BinOp::*;
                    let turned = match op { Lt => Ge, Le => Gt, Gt => Le, Ge => Lt, Eq => Ne, Ne => Eq, o => *o };
                    // Only ever "less" and "at most", with the smaller side first.
                    let (l, op, r) = match if yes { *op } else { turned } {
                        Gt => (b, "<", a),
                        Ge => (b, "<=", a),
                        Lt => (a, "<", b),
                        Le => (a, "<=", b),
                        o @ (Eq | Ne) => {
                            let w = if o == Eq { "==" } else { "!=" };
                            if a.s <= b.s { (a, w, b) } else { (b, w, a) }
                        }
                        And | Or => (a, "or", b),
                        _ => (a, "?", b),
                    };
                    c.key = format!("{} {} {}", l.s, op, r.s);
                    c.shape = format!("{} {} {}", l.shape, op.trim_end_matches('='), r.shape);
                    if op.starts_with('<') {
                        c.most = r.num;
                        c.least = l.num;
                    }
                    c.sides = Some((plain(l), op, plain(r)));
                    return vec![c];
                }
                // A function that's one condition is that condition.
                if let Expr::Call { callee, args, .. } = e {
                    if let Expr::Ident(n, _) = &**callee {
                        if let Some(f) = self.function(n) {
                            if let ([Stmt::Expr(x)], false) = (f.body.stmts.as_slice(), self.inside.contains(n) || self.inside.len() > 12) {
                                let given: Vec<Known> = args.iter().map(|a| self.expr(a).0).collect();
                                let scopes = std::mem::replace(&mut self.scopes, vec![f.params.iter().map(|p| p.name.clone()).zip(given).collect()]);
                                self.inside.push(n.clone());
                                let mut v = self.check(x, yes);
                                self.inside.pop();
                                self.scopes = scopes;
                                if let [one] = v.as_mut_slice() {
                                    one.words = self.words(e);
                                }
                                return v;
                            }
                        }
                    }
                }
                let k = self.expr(e).0;
                let not = if yes { "" } else { "not " };
                c.key = format!("{}{}", not, k.s);
                c.shape = format!("{}{}", not, k.shape);
                vec![c]
            }
        }
    }

    fn site(&mut self, act: String, op: String, given: &[Known]) {
        self.sites.push(Site { act, who: given.first().and_then(|k| k.fixed.clone()), checks: self.checks.clone(), op, given: given.iter().map(|k| k.s.clone()).collect() });
    }

    /// What it stands for, and whether it always leaves the block it's in.
    fn expr(&mut self, e: &'p Expr) -> (Known, bool) {
        self.steps += 1;
        if self.steps > STEPS {
            return Default::default();
        }
        let fixed = |s: String, n: Option<i64>| Known { shape: "#".into(), fixed: Some(s.clone()), num: n, s, ..Default::default() };
        let of = |parts: Vec<Known>, how: &dyn Fn(Vec<&str>) -> String| Known {
            s: how(parts.iter().map(|k| k.s.as_str()).collect()),
            shape: how(parts.iter().map(|k| k.shape.as_str()).collect()),
            ..Default::default()
        };
        let k = match e {
            Expr::Int(n, _) => fixed(n.to_string(), Some(*n)),
            Expr::Float(x, _) => fixed(x.to_string(), None),
            Expr::Money(n, _) => fixed(crate::interp::money(*n), Some(*n)),
            Expr::Bool(b, _) => fixed(b.to_string(), None),
            Expr::NewMap(..) => known("a new map".into()),
            Expr::Text(segs, _) => match segs.as_slice() {
                [] => fixed("\"\"".into(), None),
                [TextSeg::Lit(t)] => Known { s: format!("\"{}\"", t), ..fixed(t.clone(), None) },
                _ => {
                    let parts: Vec<Known> = segs.iter().map(|s| match s {
                        TextSeg::Lit(t) => Known { shape: "#".into(), ..known(t.clone()) },
                        TextSeg::Expr(x) => self.expr(x).0,
                    }).collect();
                    of(parts, &|p| format!("\"{}\"", p.join("+")))
                }
            },
            Expr::Ident(n, _) => self.get(n).cloned().unwrap_or_else(|| known(n.clone())),
            Expr::List(v, _) => {
                let parts = v.iter().map(|x| self.expr(x).0).collect();
                of(parts, &|p| format!("[{}]", p.join(",")))
            }
            Expr::Record { name, fields, .. } => {
                let parts = fields.iter().map(|f| self.expr(&f.1).0).collect();
                of(parts, &|p| format!("{}{{{}}}", name, p.join(",")))
            }
            Expr::Field(o, f, _) => {
                let o = self.expr(o).0;
                of(vec![o], &|p| format!("{}.{}", p[0], f))
            }
            Expr::Index(a, b, _) => {
                let parts = vec![self.expr(a).0, self.expr(b).0];
                // Which line of the invoice is part of what it is, not a number to compare.
                let s = format!("{}[{}]", parts[0].s, parts[1].s);
                Known { shape: format!("{}[{}]", parts[0].shape, parts[1].s), ..known(s) }
            }
            Expr::Bin(op, a, b, _) => {
                let mut parts = vec![self.expr(a).0, self.expr(b).0];
                if matches!(op, BinOp::Add | BinOp::Mul | BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or) && parts[0].s > parts[1].s && !parts.iter().any(|p| p.s.starts_with('"')) {
                    parts.swap(0, 1);
                }
                of(parts, &|p| format!("({} {:?} {})", p[0], op, p[1]))
            }
            Expr::Un(op, x, _) => {
                let x = self.expr(x).0;
                of(vec![x], &|p| format!("({:?} {})", op, p[0]))
            }
            Expr::Range(a, b, _) => {
                let parts = vec![self.expr(a).0, self.expr(b).0];
                of(parts, &|p| format!("{}..{}", p[0], p[1]))
            }
            Expr::If { cond, then, els, .. } => {
                let (yes, no) = (self.check(cond, true), self.check(cond, false));
                let n = self.checks.len();
                self.checks.extend(yes.iter().cloned());
                let (a, out) = self.block(then);
                self.checks.truncate(n);
                self.checks.extend(no.iter().cloned());
                let (b, other_out) = els.as_ref().map(|e| self.expr(e)).unwrap_or_default();
                self.checks.truncate(n);
                // Whatever comes after only happens if this one didn't leave.
                if out && !other_out {
                    self.checks.extend(no);
                } else if other_out && !out {
                    self.checks.extend(yes.iter().cloned());
                }
                let c = yes.iter().map(|c| c.key.as_str()).collect::<Vec<_>>().join("&");
                return (known(format!("(if {} {} {})", c, a.s, b.s)), out && other_out);
            }
            Expr::Block(b) => return self.block(b),
            Expr::Ask { each, question, then, els, .. } => {
                let go = |me: &mut Self| {
                    me.expr(question);
                    let (a, x) = me.block(then);
                    let (_, y) = els.as_ref().map(|b| me.block(b)).unwrap_or_default();
                    (a, x && y)
                };
                match each {
                    Some((var, iter)) => {
                        let l = self.expr(iter).0;
                        self.each(var, &l, |me| { go(me); });
                        Known::default()
                    }
                    None => return go(self),
                }
            }
            Expr::Or { try_, other, .. } => {
                let parts = vec![self.expr(try_).0, self.expr(other).0];
                of(parts, &|p| format!("{} else {}", p[0], p[1]))
            }
            Expr::Match { subject, arms, els, .. } => {
                let s = self.expr(subject).0;
                let mut out = true;
                let mut nots = vec![];
                for a in arms {
                    let what = match &a.pat {
                        Pat::Variant(v, _) => v.clone(),
                        Pat::Is(p) => self.expr(p).0.s,
                    };
                    let words = self.words(subject);
                    let n = self.checks.len();
                    self.checks.push(Check { key: format!("{} is {}", s.s, what), shape: format!("{} is {}", s.shape, what), most: None, least: None, words: format!("{} is {}", words, what), skip: false, sides: None });
                    nots.push(Check { key: format!("{} isn't {}", s.s, what), shape: format!("{} isn't {}", s.shape, what), most: None, least: None, words: format!("{} is {}", words, what), skip: true, sides: None });
                    if let Pat::Variant(v, names) = &a.pat {
                        self.scopes.push(names.iter().enumerate().map(|(i, x)| (x.clone(), known(format!("{}.{}{}", s.s, v, i)))).collect());
                    } else {
                        self.scopes.push(HashMap::new());
                    }
                    out &= self.block(&a.body).1;
                    self.scopes.pop();
                    self.checks.truncate(n);
                }
                if let Some(b) = els {
                    let n = self.checks.len();
                    self.checks.extend(nots);
                    out &= self.block(b).1;
                    self.checks.truncate(n);
                }
                return (known(text_of(&self.unit.sources, e.span())), out);
            }
            Expr::Call { callee, args, bang, .. } => {
                if let (Expr::Field(o, m, _), [x]) = (&**callee, args.as_slice()) {
                    if let (Expr::Ident(n, _), "push") = (&**o, m.as_str()) {
                        let item = self.expr(x).0;
                        if let Some(was) = self.get(n).cloned() {
                            let now: Vec<Check> = self.checks.get(was.base..).unwrap_or_default().to_vec();
                            let checks = if was.each.is_some() { was.checks.iter().filter(|c| now.contains(c)).cloned().collect() } else { now };
                            if let Some(s) = self.scopes.iter_mut().rev().find(|s| s.contains_key(n)) {
                                s.insert(n.clone(), Known { each: Some(Box::new(item)), checks, ..was });
                            }
                        }
                        return Default::default();
                    }
                }
                let given: Vec<Known> = args.iter().map(|a| self.expr(a).0).collect();
                match &**callee {
                    Expr::Ident(n, _) => match self.function(n) {
                        Some(f) => self.enter(n.clone(), f, given),
                        None => of(given, &|p| format!("{}({})", n, p.join(","))),
                    },
                    Expr::Field(o, m, _) => {
                        if let Expr::Ident(cap, _) = &**o {
                            if self.get(cap).is_none() {
                                if let Some(a) = self.unit.prog.agents.iter().find(|a| a.name == *cap) {
                                    let Some(main) = a.fns.iter().find(|f| f.name == "main") else { return Default::default() };
                                    self.own.push(a.fns.iter().map(|f| (f.name.as_str(), f)).collect());
                                    let k = self.enter(format!("{}.main", a.name), main, given);
                                    self.own.pop();
                                    return (k, false);
                                }
                                if *bang {
                                    let act = self.apps.get(&(cap.clone(), m.clone())).cloned().or_else(|| explain::permanent(cap, m).map(|s| s.to_string()));
                                    if let Some(act) = act {
                                        self.site(act, format!("{}.{}", cap, m), &given);
                                    }
                                }
                                return (of(given, &|p| format!("{}.{}({})", cap, m, p.join(","))), false);
                            }
                        }
                        let o = self.expr(o).0;
                        let list = (o.each.clone(), o.checks.clone(), o.base);
                        let k = of(std::iter::once(o).chain(given).collect(), &|p| format!("{}.{}({})", p[0], m, p[1..].join(",")));
                        // The same items in another order, or fewer of them.
                        if matches!(m.as_str(), "sort" | "sort_by" | "reverse" | "unique" | "take" | "drop") { Known { each: list.0, checks: list.1, base: list.2, ..k } } else { k }
                    }
                    _ => known(self.words(e)),
                }
            }
        };
        (k, false)
    }
}

/// None when it's too much to follow.
fn sites(u: &Unit, name: &str) -> Option<Vec<Site>> {
    let a = u.prog.agents.iter().find(|a| a.name == name)?;
    let main = a.fns.iter().find(|f| f.name == "main")?;
    let mut w = Follow {
        unit: u, shared: u.prog.fns.iter().map(|f| (f.name.as_str(), f)).collect(), own: vec![a.fns.iter().map(|f| (f.name.as_str(), f)).collect()],
        apps: explain::app_acts(&u.prog), scopes: vec![], checks: vec![], inside: vec![], sites: vec![], steps: 0,
    };
    // What it starts with is the same thing whatever it's called.
    let given = main.params.iter().enumerate().map(|(i, _)| known(format!("what it's given {}", i))).collect();
    w.enter("main".into(), main, given);
    (w.steps <= STEPS).then_some(w.sites)
}

/// Whether what's checked now is at least as strict as it was.
fn holds(was: &Check, now: &[Check]) -> bool {
    now.iter().any(|n| n.key == was.key || (n.shape == was.shape && tighter(was, n)))
}

/// The same comparison against a number that lets through no more than before.
fn tighter(was: &Check, now: &Check) -> bool {
    // "At most 5" lets 5 through, and "less than 5" doesn't.
    let wider = !was.key.contains(" <= ") && now.key.contains(" <= ");
    match (was.most, now.most, was.least, now.least) {
        (Some(a), Some(b), None, None) => b < a || (b == a && !wider),
        (None, None, Some(a), Some(b)) => b > a || (b == a && !wider),
        _ => false,
    }
}

/// A rule for the whole workspace that does what a dropped check did.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub name: String,
    pub code: String,
}

/// The check as a rule, when a rule can say exactly the same: what's paid or who gets it, held against something written out.
fn as_rule(c: &Check, s: &Site) -> Option<Kept> {
    let (l, op, r) = c.sides.as_ref()?;
    let names: &[&str] = match s.op.as_str() {
        "pay.send" => &["to", "amount"],
        "mail.send" => &["to"],
        _ => return None,
    };
    let at = |k: &Known| if k.fixed.is_some() { None } else { s.given.iter().take(names.len()).position(|g| *g == k.s) };
    // What it's given goes first, so "500 < amount" is "amount > 500".
    let (i, op, against) = match (at(l), at(r)) {
        (Some(i), None) => (i, *op, r),
        (None, Some(i)) => (i, match *op { "<" => ">", "<=" => ">=", o => o }, l),
        _ => return None,
    };
    let text = against.fixed.as_ref()?;
    let said = if names[i] == "amount" {
        against.num?;
        text.clone()
    } else {
        // Anything that would have to be escaped isn't worth getting wrong.
        if against.num.is_some() || text.is_empty() || text.chars().count() > 60 || text.contains(['"', '\\', '{', '}']) || text.chars().any(|c| c.is_control()) {
            return None;
        }
        format!("\"{}\"", text)
    };
    let verb = if s.op == "pay.send" { "pay" } else { "email" };
    let money = said.trim_end_matches(".00");
    let (not, name) = match (names[i], op) {
        ("amount", "<") => (">=", format!("Never pay {} or more", money)),
        ("amount", "<=") => (">", format!("Never pay more than {}", money)),
        ("amount", ">") => ("<=", format!("Never pay {} or less", money)),
        ("amount", ">=") => ("<", format!("Never pay less than {}", money)),
        ("to", "==") => ("!=", format!("Only {} {}", verb, text)),
        ("to", "!=") => ("==", format!("Never {} {}", verb, text)),
        _ => return None,
    };
    let code = format!("rule \"{}\" {{\n  on {}({})\n  refuse when {} {} {}\n}}", name, s.op, names[..=i].join(", "), names[i], not, said);
    crate::interp::rules::load(&code).ok()?;
    Some(Kept { name, code })
}

/// In plain words: every check a new version no longer makes, or makes looser, before something permanent.
pub fn dropped(old: &Unit, new: &Unit, name: &str) -> Vec<String> {
    compared(old, new, name).into_iter().map(|x| x.0).collect()
}

/// The same, each with the rule that would keep it.
pub fn compared(old: &Unit, new: &Unit, name: &str) -> Vec<(String, Option<Kept>)> {
    let (Some(was), Some(now)) = (sites(old, name), sites(new, name)) else {
        return vec![("Astac couldn't compare what it checks first. This program is too big to follow.".into(), None)];
    };
    let mut v: Vec<(String, Option<Kept>)> = vec![];
    for n in &now {
        let same: Vec<&Site> = was.iter().filter(|s| s.act == n.act).collect();
        // Something it never did before is on the list of what's new.
        // An email to Dana that needed no check says nothing about email to anybody.
        let like: Vec<&&Site> = same.iter().filter(|s| s.who.is_none() || s.who == n.who).collect();
        let near = if like.is_empty() { same.iter().collect() } else { like };
        let Some(near) = near.into_iter().min_by_key(|s| s.checks.iter().filter(|c| !holds(c, &n.checks)).count()) else { continue };
        let fixed: Vec<String> = same.iter().filter_map(|s| s.who.clone()).map(|w| cut(&w, 80)).collect();
        let only = fixed.len() == same.len();
        let other = !same.iter().any(|s| s.who == n.who);
        match &n.who {
            Some(w) if other && (only || near.checks.iter().any(|c| !holds(c, &n.checks))) => {
                let was = if fixed.is_empty() { "without the checks it makes for others".to_string() } else { format!("where it was {} before", fixed.join(" or ")) };
                v.push((format!("Now it can {} for {}, {}.", n.act, cut(w, 80), was), None));
                continue;
            }
            None if only => {
                v.push((format!("Before, it could only {} for {}. Now that isn't written in the program, and depends on what it reads.", n.act, fixed.join(" or ")), None));
                continue;
            }
            _ => {}
        }
        for c in near.checks.iter().filter(|c| !holds(c, &n.checks)) {
            let words = cut(&c.words, 160);
            let before = if c.skip { format!("Before, it didn't {} when: {}", n.act, words) } else { format!("Before, it could only {} when: {}", n.act, words) };
            let after = match n.checks.iter().find(|x| x.shape == c.shape && !near.checks.iter().any(|y| y.key == x.key)) {
                Some(x) if cut(&x.words, 160) == words => "What that means has changed.".to_string(),
                Some(x) if x.skip == c.skip => format!("Now it's: {}", cut(&x.words, 160)),
                Some(x) => format!("Now it {} when: {}", if x.skip { "doesn't" } else { "only does" }, cut(&x.words, 160)),
                None => "That check is gone.".to_string(),
            };
            v.push((format!("{}. {}", before, after), as_rule(c, near)));
        }
    }
    let mut seen = std::collections::HashSet::new();
    v.retain(|x| seen.insert(x.0.clone()));
    if v.len() > 8 {
        let more = v.len() - 8;
        v.truncate(8);
        v.push((format!("And {} more.", more), None));
    }
    v
}
