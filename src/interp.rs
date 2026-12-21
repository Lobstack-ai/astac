// Runs a checked program. Every capability action leaves a receipt, `ask`
// stops for a person, and the runtime checks the approval and spend rules a
// second time, so a bug in the checker can't let an action through.

use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, Write};
use std::path::{Component, Path, PathBuf};

use crate::ast::*;
use crate::diag::{Diag, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f64),
    Text(String),
    Bool(bool),
    Money(i64),
    Nothing,
    List(Vec<Val>),
    Record(String, Vec<(String, Val)>),
}

pub fn money(c: i64) -> String {
    let neg = c < 0;
    let c = c.abs();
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
            Val::Int(n) => write!(f, "{}", n),
            Val::Float(x) => write!(f, "{}", x),
            Val::Text(s) => write!(f, "{}", s),
            Val::Bool(b) => write!(f, "{}", if *b { "true" } else { "false" }),
            Val::Money(c) => write!(f, "{}", money(*c)),
            Val::Nothing => write!(f, "nothing"),
            Val::List(v) => {
                write!(f, "[")?;
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match x {
                        Val::Text(s) => write!(f, "\"{}\"", s)?,
                        _ => write!(f, "{}", x)?,
                    }
                }
                write!(f, "]")
            }
            Val::Record(n, fs) => {
                write!(f, "{} {{ ", n)?;
                for (i, (k, v)) in fs.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match v {
                        Val::Text(s) => write!(f, "{}: \"{}\"", k, s)?,
                        _ => write!(f, "{}: {}", k, v)?,
                    }
                }
                write!(f, " }}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Allowed,
    YouApproved,
    Declined,
    Blocked,
}

impl Status {
    pub fn label(&self) -> &'static str {
        match self {
            Status::Allowed => "Allowed",
            Status::YouApproved => "You approved",
            Status::Declined => "Declined",
            Status::Blocked => "Blocked",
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
    All(bool),
}

pub struct Runtime<'p> {
    fns: HashMap<String, &'p FnDecl>,
    agent_fns: HashMap<String, &'p FnDecl>,
    pub agent: Option<String>,
    spend_limit: Option<i64>,
    spent: i64,
    approved: usize,
    approver: Approver,
    pub receipts: Vec<Receipt>,
    root: PathBuf,
    pub out: Vec<String>,
    pub echo: bool,
    clock: Box<dyn Fn() -> (String, String)>,
}

pub enum Ctrl {
    Return(Val),
    Fail(Diag),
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
    pub fn new(prog: &'p Program, agent: Option<&'p AgentDecl>, approver: Approver, root: PathBuf) -> Self {
        let fns = prog.fns.iter().map(|f| (f.name.clone(), f)).collect();
        let agent_fns = agent.map(|a| a.fns.iter().map(|f| (f.name.clone(), f)).collect()).unwrap_or_default();
        Runtime {
            fns,
            agent_fns,
            agent: agent.map(|a| a.name.clone()),
            spend_limit: agent.and_then(|a| a.spend_limit.map(|l| l.0)),
            spent: 0,
            approved: 0,
            approver,
            receipts: vec![],
            root,
            out: vec![],
            echo: true,
            clock: Box::new(now_utc),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn fixed_clock(&mut self, day: &str, time: &str) {
        let (d, t) = (day.to_string(), time.to_string());
        self.clock = Box::new(move || (d.clone(), t.clone()));
    }

    fn say(&mut self, s: String) {
        if self.echo {
            println!("{}", s);
        }
        self.out.push(s);
    }

    fn receipt(&mut self, action: &str, detail: String, status: Status) {
        let who = self.agent.clone().unwrap_or_else(|| "program".into());
        let time = (self.clock)().1;
        self.receipts.push(Receipt { time, who, action: action.into(), detail, status });
    }

    pub fn run_main(&mut self) -> Result<(), Diag> {
        let main = self.agent_fns.get("main").or_else(|| self.fns.get("main")).copied();
        let Some(main) = main else {
            return Err(Diag::new("There's no fn main() to start from.", Span::default()));
        };
        match self.call_fn(main, vec![]) {
            Ok(_) | Err(Ctrl::Return(_)) => Ok(()),
            Err(Ctrl::Fail(d)) => Err(d),
        }
    }

    fn call_fn(&mut self, f: &'p FnDecl, args: Vec<Val>) -> R<Val> {
        let mut scope = HashMap::new();
        for (p, a) in f.params.iter().zip(args) {
            scope.insert(p.name.clone(), a);
        }
        let mut env = vec![scope];
        match self.block(&f.body, &mut env) {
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

    fn stmt(&mut self, s: &'p Stmt, env: &mut Env) -> R<Val> {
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
                    self.block(body, env)?;
                    n += 1;
                    if n > 10_000_000 {
                        return fail("This loop ran ten million times, so Lob stopped it.", *span);
                    }
                }
                Ok(Val::Nothing)
            }
            Stmt::For { var, iter, body, .. } => {
                let Val::List(items) = self.expr(iter, env)? else { unreachable!() };
                for it in items {
                    env.push(HashMap::from([(var.clone(), it)]));
                    let r = self.block(body, env);
                    env.pop();
                    r?;
                }
                Ok(Val::Nothing)
            }
            Stmt::Expr(e) => self.expr(e, env),
        }
    }

    fn assign(&mut self, target: &'p Expr, v: Val, env: &mut Env) -> R<()> {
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
                    let Val::Int(i) = self.expr(i, env)? else { unreachable!() };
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
        *cur = v;
        Ok(())
    }

    fn expr(&mut self, e: &'p Expr, env: &mut Env) -> R<Val> {
        Ok(match e {
            Expr::Int(n, _) => Val::Int(*n),
            Expr::Float(x, _) => Val::Float(*x),
            Expr::Money(c, _) => Val::Money(*c),
            Expr::Bool(b, _) => Val::Bool(*b),
            Expr::Text(segs, _) => {
                let mut s = String::new();
                for seg in segs {
                    match seg {
                        TextSeg::Lit(l) => s.push_str(l),
                        TextSeg::Expr(x) => s.push_str(&self.expr(x, env)?.to_string()),
                    }
                }
                Val::Text(s)
            }
            Expr::List(items, _) => {
                let mut v = Vec::with_capacity(items.len());
                for it in items {
                    v.push(self.expr(it, env)?);
                }
                Val::List(v)
            }
            Expr::Ident(n, _) => get(env, n).clone(),
            Expr::Record { name, fields, .. } => {
                let mut fs = Vec::new();
                for (f, v, _) in fields {
                    fs.push((f.clone(), self.expr(v, env)?));
                }
                Val::Record(name.clone(), fs)
            }
            Expr::Field(o, f, _) => match self.expr(o, env)? {
                Val::Record(_, fs) => fs.into_iter().find(|(k, _)| k == f).unwrap().1,
                _ => unreachable!(),
            },
            Expr::Index(o, i, s) => {
                let Val::List(items) = self.expr(o, env)? else { unreachable!() };
                let Val::Int(i) = self.expr(i, env)? else { unreachable!() };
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
                binop(*op, lv, rv, *s)?
            }
            Expr::Un(op, x, _) => match (op, self.expr(x, env)?) {
                (UnOp::Not, Val::Bool(b)) => Val::Bool(!b),
                (UnOp::Neg, Val::Int(n)) => Val::Int(-n),
                (UnOp::Neg, Val::Float(n)) => Val::Float(-n),
                (UnOp::Neg, Val::Money(n)) => Val::Money(-n),
                _ => unreachable!(),
            },
            Expr::Range(a, b, s) => {
                let (Val::Int(a), Val::Int(b)) = (self.expr(a, env)?, self.expr(b, env)?) else { unreachable!() };
                if b - a > 10_000_000 {
                    return fail("This range is too big (more than ten million).", *s);
                }
                Val::List((a..b).map(Val::Int).collect())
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
            Expr::Ask { question, then, els, .. } => {
                let Val::Text(q) = self.expr(question, env)? else { unreachable!() };
                if self.decide(&q) {
                    self.approved += 1;
                    let r = self.block(then, env);
                    self.approved -= 1;
                    r?
                } else {
                    self.receipt("ask", q, Status::Declined);
                    match els {
                        Some(b) => self.block(b, env)?,
                        None => Val::Nothing,
                    }
                }
            }
            Expr::Call { callee, args, span, .. } => {
                let mut av = Vec::with_capacity(args.len());
                for a in args {
                    av.push(self.expr(a, env)?);
                }
                self.call(callee, av, *span, env)?
            }
        })
    }

    fn decide(&mut self, q: &str) -> bool {
        let who = self.agent.clone().unwrap_or_else(|| "This program".into());
        match &mut self.approver {
            Approver::All(b) => {
                let b = *b;
                self.say(format!("  ? {} asks: {}  -> {}", who, q, if b { "yes" } else { "no" }));
                b
            }
            Approver::Answers(v) => {
                let b = if v.is_empty() { false } else { v.remove(0) };
                self.say(format!("  ? {} asks: {}  -> {}", who, q, if b { "yes" } else { "no" }));
                b
            }
            Approver::Person => {
                print!("\n  ┌ {} is waiting for your yes\n  │ {}\n  └ Approve? [y/N] ", who, q);
                let _ = std::io::stdout().flush();
                let mut line = String::new();
                let _ = std::io::stdin().lock().read_line(&mut line);
                let yes = matches!(line.trim().to_lowercase().as_str(), "y" | "yes");
                println!();
                yes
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
                        let Val::Text(t) = &args[0] else { unreachable!() };
                        return parse_money(t).map(Val::Money).ok_or_else(|| {
                            Ctrl::Fail(Diag::new(format!("\"{}\" isn't a money amount. Lob reads amounts like $240 or 1,240.50.", t.trim()), span))
                        });
                    }
                    "float" => {
                        let Val::Int(i) = args[0] else { unreachable!() };
                        return Ok(Val::Float(i as f64));
                    }
                    "round" => {
                        let Val::Float(x) = args[0] else { unreachable!() };
                        return Ok(Val::Int(x.round() as i64));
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
                    if !is_var && matches!(cap.as_str(), "files" | "mail" | "pay" | "clock") {
                        return self.capability(cap, m, args, span);
                    }
                }
                self.method(obj, m, args, span, env)
            }
            _ => unreachable!(),
        }
    }

    fn method(&mut self, obj: &'p Expr, m: &str, mut args: Vec<Val>, span: Span, env: &mut Env) -> R<Val> {
        if m == "push" {
            let item = args.remove(0);
            let mut cur = self.expr(obj, env)?;
            if let Val::List(v) = &mut cur {
                v.push(item);
            }
            self.assign(obj, cur, env)?;
            return Ok(Val::Nothing);
        }
        let o = self.expr(obj, env)?;
        Ok(match (o, m) {
            (Val::List(v), "len") => Val::Int(v.len() as i64),
            (Val::Text(t), "len") => Val::Int(t.chars().count() as i64),
            (Val::List(v), "is_empty") => Val::Bool(v.is_empty()),
            (Val::Text(t), "is_empty") => Val::Bool(t.is_empty()),
            (Val::List(v), "contains") => Val::Bool(v.contains(&args[0])),
            (Val::List(v), "sum") => {
                let mut acc = match v.first() {
                    Some(Val::Float(_)) => Val::Float(0.0),
                    Some(Val::Money(_)) => Val::Money(0),
                    _ => Val::Int(0),
                };
                for x in v {
                    acc = binop(BinOp::Add, acc, x, span)?;
                }
                acc
            }
            (Val::List(v), "join") => {
                let Val::Text(sep) = &args[0] else { unreachable!() };
                Val::Text(v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(sep))
            }
            (Val::Text(t), "contains") => Val::Bool(t.contains(&args[0].to_string())),
            (Val::Text(t), "starts_with") => Val::Bool(t.starts_with(&args[0].to_string())),
            (Val::Text(t), "ends_with") => Val::Bool(t.ends_with(&args[0].to_string())),
            (Val::Text(t), "upper") => Val::Text(t.to_uppercase()),
            (Val::Text(t), "lower") => Val::Text(t.to_lowercase()),
            (Val::Text(t), "trim") => Val::Text(t.trim().to_string()),
            (Val::Text(t), "lines") => Val::List(t.lines().map(|l| Val::Text(l.to_string())).collect()),
            (Val::Text(t), "split") => {
                let sep = args[0].to_string();
                Val::List(t.split(sep.as_str()).map(|l| Val::Text(l.to_string())).collect())
            }
            _ => unreachable!(),
        })
    }

    /// Paths are always inside the folder the program was given.
    fn path(&self, p: &str, span: Span) -> R<PathBuf> {
        let rel = Path::new(p);
        let ok = !p.is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !ok {
            return fail(format!("\"{}\" is outside this program's folder. Lob programs can only reach files inside the folder they were given.", p), span);
        }
        Ok(self.root.join(rel))
    }

    fn capability(&mut self, cap: &str, op: &str, args: Vec<Val>, span: Span) -> R<Val> {
        let action = format!("{}.{}", cap, op);
        let irreversible = matches!((cap, op), ("files", "write") | ("files", "delete") | ("mail", "send") | ("pay", "send"));
        if irreversible && self.approved == 0 {
            self.receipt(&action, "no one approved it".into(), Status::Blocked);
            return fail(format!("{} was stopped because no one approved it.", action), span);
        }
        let status = if irreversible { Status::YouApproved } else { Status::Allowed };
        let text = |i: usize| match &args[i] {
            Val::Text(t) => t.clone(),
            other => other.to_string(),
        };
        let io = |e: std::io::Error, what: String| Ctrl::Fail(Diag::new(format!("Couldn't {}: {}.", what, e.to_string().to_lowercase()), span));
        let result = match (cap, op) {
            ("files", "list") => {
                let dir = self.path(&text(0), span)?;
                let mut names: Vec<String> = std::fs::read_dir(&dir)
                    .map_err(|e| io(e, format!("open the folder \"{}\"", text(0))))?
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .filter(|n| !n.starts_with('.'))
                    .collect();
                names.sort();
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::List(names.into_iter().map(Val::Text).collect())
            }
            ("files", "read") => {
                let p = self.path(&text(0), span)?;
                let s = std::fs::read_to_string(&p).map_err(|e| io(e, format!("read \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Text(s)
            }
            ("files", "exists") => {
                let p = self.path(&text(0), span)?;
                Val::Bool(p.exists())
            }
            ("files", "save") => {
                let p = self.path(&text(0), span)?;
                if p.exists() {
                    return fail(format!("\"{}\" already exists, and save never replaces a file. Use files.write! inside ask to replace it.", text(0)), span);
                }
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d).map_err(|e| io(e, "make the folder".into()))?;
                }
                std::fs::write(&p, text(1)).map_err(|e| io(e, format!("save \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("files", "write") => {
                let p = self.path(&text(0), span)?;
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d).map_err(|e| io(e, "make the folder".into()))?;
                }
                std::fs::write(&p, text(1)).map_err(|e| io(e, format!("write \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("files", "delete") => {
                let p = self.path(&text(0), span)?;
                std::fs::remove_file(&p).map_err(|e| io(e, format!("delete \"{}\"", text(0))))?;
                self.receipt(&action, format!("\"{}\"", text(0)), status);
                Val::Nothing
            }
            ("mail", "inbox") => {
                let dir = self.root.join("mail").join("inbox");
                let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
                    .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().map(|x| x == "txt").unwrap_or(false)).collect())
                    .unwrap_or_default();
                names.sort();
                let mut mails = Vec::new();
                for p in names {
                    let s = std::fs::read_to_string(&p).unwrap_or_default();
                    let (head, body) = s.split_once("\n\n").unwrap_or((&s, ""));
                    let field = |k: &str| head.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string()).unwrap_or_default();
                    mails.push(Val::Record("Email".into(), vec![
                        ("from".into(), Val::Text(field("From:"))),
                        ("subject".into(), Val::Text(field("Subject:"))),
                        ("body".into(), Val::Text(body.trim_end().to_string())),
                    ]));
                }
                self.receipt(&action, format!("{} email{}", mails.len(), if mails.len() == 1 { "" } else { "s" }), status);
                Val::List(mails)
            }
            ("mail", "send") => {
                let dir = self.root.join("mail").join("sent");
                std::fs::create_dir_all(&dir).map_err(|e| io(e, "make the sent folder".into()))?;
                let n = std::fs::read_dir(&dir).map(|r| r.count()).unwrap_or(0) + 1;
                let body = format!("To: {}\nSubject: {}\n\n{}\n", text(0), text(1), text(2));
                std::fs::write(dir.join(format!("{:03}.txt", n)), body).map_err(|e| io(e, "send the email".into()))?;
                self.receipt(&action, format!("to {}: \"{}\"", text(0), text(1)), status);
                Val::Nothing
            }
            ("pay", "send") => {
                let Val::Money(amt) = args[1] else { unreachable!() };
                if amt <= 0 {
                    return fail(format!("A payment has to be more than $0.00, but this is {}.", money(amt)), span);
                }
                if let Some(limit) = self.spend_limit {
                    if self.spent + amt > limit {
                        self.receipt(&action, format!("{} to {} (over the {} limit)", money(amt), text(0), money(limit)), Status::Blocked);
                        return fail(format!("Paying {} to {} would go over this agent's limit of {} per run ({} already sent).",
                            money(amt), text(0), money(limit), money(self.spent)), span);
                    }
                }
                self.spent += amt;
                let line = format!("{}\t{}\t{}\t{}\n", (self.clock)().0, text(0), money(amt), text(2));
                let p = self.root.join("payments.txt");
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).map_err(|e| io(e, "record the payment".into()))?;
                f.write_all(line.as_bytes()).map_err(|e| io(e, "record the payment".into()))?;
                self.receipt(&action, format!("{} to {}", money(amt), text(0)), status);
                Val::Nothing
            }
            ("clock", "today") => Val::Text((self.clock)().0),
            ("clock", "time") => Val::Text((self.clock)().1),
            _ => unreachable!("checked"),
        };
        Ok(result)
    }
}

pub fn parse_money(t: &str) -> Option<i64> {
    let s: String = t.trim().trim_start_matches('$').chars().filter(|c| *c != ',').collect();
    let (w, c) = match s.split_once('.') {
        Some((w, c)) if c.len() == 2 => (w, c),
        Some(_) => return None,
        None => (s.as_str(), "00"),
    };
    if w.is_empty() || !w.chars().all(|c| c.is_ascii_digit()) || !c.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(w.parse::<i64>().ok()? * 100 + c.parse::<i64>().ok()?)
}

fn binop(op: BinOp, l: Val, r: Val, s: Span) -> R<Val> {
    use BinOp::*;
    use Val::*;
    let over = || Ctrl::Fail(Diag::new("This number got too big.", s));
    Ok(match (op, l, r) {
        (Add, Int(a), Int(b)) => Int(a.checked_add(b).ok_or_else(over)?),
        (Sub, Int(a), Int(b)) => Int(a.checked_sub(b).ok_or_else(over)?),
        (Mul, Int(a), Int(b)) => Int(a.checked_mul(b).ok_or_else(over)?),
        (Div, Int(_), Int(0)) | (Rem, Int(_), Int(0)) | (Div, Money(_), Int(0)) => return fail("Can't divide by zero.", s),
        (Div, Int(a), Int(b)) => Int(a / b),
        (Rem, Int(a), Int(b)) => Int(a % b),
        (Add, Float(a), Float(b)) => Float(a + b),
        (Sub, Float(a), Float(b)) => Float(a - b),
        (Mul, Float(a), Float(b)) => Float(a * b),
        (Div, Float(a), Float(b)) => Float(a / b),
        (Add, Money(a), Money(b)) => Money(a.checked_add(b).ok_or_else(over)?),
        (Sub, Money(a), Money(b)) => Money(a.checked_sub(b).ok_or_else(over)?),
        (Mul, Money(a), Int(b)) | (Mul, Int(b), Money(a)) => Money(a.checked_mul(b).ok_or_else(over)?),
        (Div, Money(a), Int(b)) => Money(a / b),
        (Add, Text(a), Text(b)) => Text(a + &b),
        (Eq, a, b) => Bool(a == b),
        (Ne, a, b) => Bool(a != b),
        (op, a, b) => {
            let ord = match (&a, &b) {
                (Int(x), Int(y)) => x.cmp(y),
                (Money(x), Money(y)) => x.cmp(y),
                (Text(x), Text(y)) => x.cmp(y),
                (Float(x), Float(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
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
