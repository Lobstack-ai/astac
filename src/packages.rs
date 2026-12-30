// Shared parts, by name and exact version: import "dates@1.0.0".
//
// A package is one file that starts with its name and version. A program that
// uses one carries it: its text goes after the program's own, word for word,
// so what a person said yes to is all there is, and a later version changes
// nothing until somebody asks for it. Three things keep a package in its place:
//
//   1. It can touch nothing unless the import says so: uses files, mail.
//      What it needs is worked out from its code, with everything it imports.
//      The agent that calls it still needs the same on its own uses line.
//   2. Its names are its own. It can't call into the program that imports it,
//      and two packages can use the same name for different things.
//   3. It holds functions, types and enums. No agents, apps or rules.
//
// `link` gives every name that isn't the program's own a hidden mark in front,
// saying where it's from. After that, the checker and the runtime see one
// program and look names up the one way they always have.

use std::collections::{BTreeMap, HashSet};

use crate::ast::*;
use crate::check::BUILTINS;
use crate::diag::{mark, Diag, Span};
use crate::lexer::{lex, TextPart, Tok};

/// "dates@1.0.0" → its name and its version.
pub fn id(s: &str) -> Option<(&str, &str)> {
    let (name, v) = s.split_once('@')?;
    let n: Vec<&str> = v.split('.').collect();
    let number = |x: &&str| !x.is_empty() && x.len() <= 6 && x.bytes().all(|c| c.is_ascii_digit()) && (*x == "0" || !x.starts_with('0'));
    (name_ok(name) && n.len() == 3 && n.iter().all(number)).then_some((name, v))
}

pub fn name_ok(n: &str) -> bool {
    n.len() <= 40 && n.starts_with(|c: char| c.is_ascii_lowercase()) && !n.ends_with('-') && n != "astac" && n != "lobstack" && n.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// "dates 1.0.0", for a person.
pub fn plain(id: &str) -> String {
    id.replacen('@', " ", 1)
}

/// Where a package is kept, beside a program or among what LobstackOS keeps.
pub fn file(id: &str) -> String {
    format!("packages/{}.astc", id)
}

/// A program's text, and each package it carries after that: `package "…"` at the start of a line begins one.
pub fn split(src: &str) -> (&str, Vec<(String, &str)>) {
    let marks: Vec<(String, usize)> = match src.contains("package").then(|| lex(src, 1, 0)) {
        Some(Ok(toks)) => toks.windows(2).filter_map(|w| match (&w[0].tok, &w[1].tok) {
            (Tok::Ident(p), Tok::Text(t)) if p == "package" => {
                let at = w[0].span.start;
                let own = at == 0 || src.as_bytes()[at - 1] == b'\n';
                let name = match t.as_slice() { [TextPart::Lit(n)] => n.clone(), _ => String::new() };
                own.then_some((name, at))
            }
            _ => None,
        }).collect(),
        // It can't be read anyway, and reading it as one piece says where.
        _ => vec![],
    };
    // With nothing before the first one, the file is that package itself.
    let itself = marks.first().is_some_and(|m| lex(&src[..m.1], 1, 0).is_ok_and(|t| t.len() <= 1));
    let rest = &marks[itself as usize..];
    let end = |i: usize| rest.get(i).map(|m| m.1).unwrap_or(src.len());
    (&src[..end(0)], rest.iter().enumerate().map(|(i, m)| (m.0.clone(), src[m.1..end(i + 1)].trim_end())).collect())
}

/// The package a file is, when it is one.
pub fn own_id(src: &str) -> Option<String> {
    let p = crate::parser::parse(split(src).0, 1).ok()?;
    p.package.map(|p| p.0)
}

/// The text of a package's file, as it's carried and compared: from its first word on.
pub fn text_of(src: &str) -> Option<String> {
    let root = split(src).0;
    let at = crate::parser::parse(root, 1).ok()?.package?.1.start;
    let at = root[..at].rfind('\n').map(|n| n + 1).unwrap_or(0);
    Some(root[at..].trim_end().to_string())
}

/// One place names live: the program with the files beside it, a part that comes with Astac, or a package.
pub struct Module {
    /// Empty for the program itself.
    pub name: String,
    pub prog: Program,
    /// What it imports: the module, and the import that says so.
    pub sees: Vec<(usize, Import)>,
}

impl Module {
    pub fn is_package(&self) -> bool {
        id(&self.name).is_some()
    }
}

/// What a package can end up touching: its own functions' `uses`, and what it lets its own packages use.
fn needs(m: &Module) -> BTreeMap<String, String> {
    let mut v = BTreeMap::new();
    for f in &m.prog.fns {
        for (u, _) in f.uses.iter().flatten() {
            v.entry(u.clone()).or_insert_with(|| format!("its function {} uses it", f.name));
        }
    }
    for (_, i) in &m.sees {
        for (u, _) in &i.uses {
            v.entry(u.clone()).or_insert_with(|| format!("it gets it for {}", plain(&i.path)));
        }
    }
    v
}

const TYPES: &[&str] = &["Int", "Float", "Text", "Bool", "Money", "Nothing", "Data", "String", "List", "Map"];

#[derive(Default)]
struct Names {
    fns: HashSet<String>,
    types: HashSet<String>,
    enums: HashSet<String>,
}

struct Link<'a> {
    mods: &'a [(String, Names)],
    /// What this module imports: which, and the only names it asked for.
    sees: &'a [(usize, Option<Vec<String>>)],
    me: usize,
    system: &'a HashSet<String>,
    /// Names this function gave to its own values, and the functions of the agent it's in.
    locals: HashSet<String>,
    agent: HashSet<String>,
    problems: Vec<Diag>,
}

enum What {
    Fn,
    Type,
    Enum,
}

impl Link<'_> {
    /// Marks a name with the module it's from. The program's own names, and the system's, stay as they are.
    fn name(&mut self, n: &mut String, what: What, at: Span) {
        let has = |m: &Names, n: &str| match what {
            What::Fn => m.fns.contains(n),
            What::Type => m.types.contains(n) || m.enums.contains(n),
            What::Enum => m.enums.contains(n),
        };
        if matches!(what, What::Fn) && self.agent.contains(n) {
            return;
        }
        if has(&self.mods[self.me].1, n) {
            if self.me != 0 {
                *n = mark(&self.mods[self.me].0, n);
            }
            return;
        }
        // Imported twice is still one thing.
        let from: Vec<usize> = self.sees.iter().filter(|(m, only)| has(&self.mods[*m].1, n) && only.as_ref().is_none_or(|o| o.contains(n))).map(|s| s.0).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        match from.as_slice() {
            [] => {
                let system = match what {
                    What::Fn => BUILTINS.contains(&n.as_str()),
                    _ => self.system.contains(n),
                };
                // Not the program's by accident: a package never reaches back into whoever imports it.
                if self.me != 0 && !system {
                    *n = mark(&self.mods[self.me].0, n);
                }
            }
            [m] => *n = mark(&self.mods[*m].0, n),
            [a, b, ..] => {
                let (a, b) = (self.mods[*a].0.clone(), self.mods[*b].0.clone());
                self.problems.push(Diag::new(format!("Both \"{}\" and \"{}\" have something called {}.", a, b, n), at)
                    .help(format!("Take only what you need from one of them, like: import \"{}\" only {}", a, n)));
            }
        }
    }

    fn ty(&mut self, t: &mut TypeExpr) {
        match t {
            TypeExpr::Named(n, s) => {
                let s = *s;
                self.name(n, What::Type, s)
            }
            TypeExpr::List(a, _) => self.ty(a),
            TypeExpr::Map(a, b, _) => {
                self.ty(a);
                self.ty(b);
            }
        }
    }

    fn func(&mut self, f: &mut FnDecl) {
        self.locals.clear();
        self.locals.extend(f.params.iter().map(|p| p.name.clone()));
        f.params.iter_mut().for_each(|p| self.ty(&mut p.ty));
        if let Some(t) = &mut f.ret {
            self.ty(t);
        }
        self.block(&mut f.body);
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            match s {
                Stmt::Let { name, ty, value, .. } => {
                    if let Some(t) = ty {
                        self.ty(t);
                    }
                    self.expr(value);
                    self.locals.insert(name.clone());
                }
                Stmt::Assign { target, value, .. } => {
                    self.expr(target);
                    self.expr(value);
                }
                Stmt::Return(Some(e), _) | Stmt::Expect(e, _) | Stmt::Expr(e) => self.expr(e),
                Stmt::Return(None, _) | Stmt::Break(_) | Stmt::Continue(_) => {}
                Stmt::While { cond, body, .. } => {
                    self.expr(cond);
                    self.block(body);
                }
                Stmt::For { var, iter, body, .. } => {
                    self.expr(iter);
                    self.locals.insert(var.clone());
                    self.block(body);
                }
                Stmt::ExpectStop { words, body, .. } => {
                    self.expr(words);
                    self.block(body);
                }
            }
        }
    }

    /// `Kind` in `Kind.Paid`, or `Ledger` in `Ledger.run()`.
    fn owner(&mut self, e: &mut Expr) {
        match e {
            Expr::Ident(n, s) if n.starts_with(|c: char| c.is_uppercase()) && !self.locals.contains(n) => {
                let s = *s;
                self.name(n, What::Enum, s)
            }
            e => self.expr(e),
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match e {
            Expr::Int(..) | Expr::Float(..) | Expr::Money(..) | Expr::Bool(..) | Expr::Ident(..) => {}
            Expr::Text(segs, _) => segs.iter_mut().for_each(|s| if let TextSeg::Expr(x) = s { self.expr(x) }),
            Expr::List(v, _) => v.iter_mut().for_each(|x| self.expr(x)),
            Expr::Record { name, fields, span } => {
                self.name(name, What::Type, *span);
                fields.iter_mut().for_each(|f| self.expr(&mut f.1));
            }
            Expr::Field(o, _, _) => self.owner(o),
            Expr::Un(_, o, _) => self.expr(o),
            Expr::Index(a, b, _) | Expr::Bin(_, a, b, _) | Expr::Range(a, b, _) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Call { callee, args, .. } => {
                match &mut **callee {
                    Expr::Ident(n, s) => {
                        let s = *s;
                        self.name(n, What::Fn, s)
                    }
                    Expr::Field(o, _, _) => self.owner(o),
                    c => self.expr(c),
                }
                args.iter_mut().for_each(|a| self.expr(a));
            }
            Expr::If { cond, then, els, .. } => {
                self.expr(cond);
                self.block(then);
                if let Some(e) = els {
                    self.expr(e);
                }
            }
            Expr::Block(b) => self.block(b),
            Expr::Ask { question, then, els, .. } => {
                self.expr(question);
                self.block(then);
                if let Some(b) = els {
                    self.block(b);
                }
            }
            Expr::Or { try_, other, .. } => {
                self.expr(try_);
                self.expr(other);
            }
            Expr::Match { subject, arms, els, .. } => {
                self.expr(subject);
                for a in arms {
                    match &mut a.pat {
                        Pat::Variant(_, holds) => self.locals.extend(holds.iter().cloned()),
                        Pat::Is(e) => self.expr(e),
                    }
                    self.block(&mut a.body);
                }
                if let Some(b) = els {
                    self.block(b);
                }
            }
            Expr::NewMap(k, v, _) => {
                self.ty(k);
                self.ty(v);
            }
        }
    }
}

/// Makes one program of all of them. `system` is what LobstackOS provides.
pub fn link(mut mods: Vec<Module>, system: &Program) -> Result<Program, Vec<Diag>> {
    let mut problems = Vec::new();
    let known: HashSet<String> = system.types.iter().map(|t| t.name.clone()).chain(TYPES.iter().map(|t| t.to_string())).collect();
    let all: Vec<BTreeMap<String, String>> = mods.iter().map(needs).collect();
    for m in &mods {
        for (at, i) in m.sees.iter().filter(|(at, _)| mods[*at].is_package()) {
            let missing: Vec<&String> = all[*at].keys().filter(|u| !i.uses.iter().any(|x| x.0 == **u)).collect();
            if let Some(first) = missing.first() {
                let list = i.uses.iter().map(|u| &u.0).chain(missing.iter().copied()).cloned().collect::<Vec<_>>().join(", ");
                let mut line = format!("import \"{}\"", i.path);
                if let Some(o) = &i.only {
                    line.push_str(&format!(" only {}", o.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(", ")));
                }
                problems.push(Diag::new(format!("\"{}\" uses {}, and this import doesn't say it may: {}.", i.path, first, all[*at][*first]), i.at)
                    .help(format!("If that's all right, write: {} uses {}", line, list)));
            }
            if let Some((u, s)) = i.uses.iter().find(|u| !all[*at].contains_key(&u.0)) {
                problems.push(Diag::new(format!("\"{}\" doesn't use {}.", i.path, u), *s).help("Take it off this line, so the line says what's true."));
            }
        }
        for (at, i) in &m.sees {
            for (n, s) in i.only.iter().flatten() {
                let p = &mods[*at].prog;
                if !(p.fns.iter().any(|f| f.name == *n) || p.types.iter().any(|t| t.name == *n) || p.enums.iter().any(|e| e.name == *n)) {
                    problems.push(Diag::new(format!("\"{}\" has nothing called {}.", i.path, n), *s));
                }
            }
        }
        if m.is_package() {
            let p = &m.prog;
            let bad = p.agents.first().map(|a| ("agents", a.span)).or(p.caps.first().map(|c| ("apps", c.span))).or(p.rules.first().map(|r| ("rules", r.span)));
            if let Some((what, s)) = bad {
                problems.push(Diag::new(format!("A package can't have {}. It holds functions, types and enums.", what), s).help("Put it in the program that imports the package."));
            }
        }
        // The program's own names are looked at by the checker. These would be hidden from it by their marks.
        if !m.name.is_empty() {
            let mut seen: HashSet<&str> = HashSet::new();
            for f in &m.prog.fns {
                if !seen.insert(&f.name) || BUILTINS.contains(&f.name.as_str()) {
                    problems.push(Diag::new(format!("There's already a function called {}.", f.name), f.span));
                }
            }
            for (n, s) in m.prog.types.iter().map(|t| (&t.name, t.span)).chain(m.prog.enums.iter().map(|e| (&e.name, e.span))) {
                if !seen.insert(n) || known.contains(n) {
                    problems.push(Diag::new(format!("The type {} is already declared.", n), s));
                }
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let names: Vec<(String, Names)> = mods.iter().map(|m| (m.name.clone(), Names {
        fns: m.prog.fns.iter().map(|f| f.name.clone()).collect(),
        types: m.prog.types.iter().map(|t| t.name.clone()).collect(),
        enums: m.prog.enums.iter().map(|e| e.name.clone()).collect(),
    })).collect();
    let packages: Vec<(String, Vec<String>)> = mods.iter().zip(&all).filter(|(m, _)| m.is_package()).map(|(m, n)| (m.name.clone(), n.keys().cloned().collect())).collect();
    let mut out = Program::default();
    for (me, m) in mods.iter_mut().enumerate() {
        let sees: Vec<(usize, Option<Vec<String>>)> = m.sees.iter().map(|(at, i)| (*at, i.only.as_ref().map(|o| o.iter().map(|x| x.0.clone()).collect()))).collect();
        let mut l = Link { mods: &names, sees: &sees, me, system: &known, locals: HashSet::new(), agent: HashSet::new(), problems: vec![] };
        let p = &mut m.prog;
        p.fns.iter_mut().for_each(|f| l.func(f));
        p.types.iter_mut().flat_map(|t| &mut t.fields).for_each(|f| l.ty(&mut f.ty));
        p.enums.iter_mut().flat_map(|e| &mut e.variants).flat_map(|v| &mut v.1).for_each(|t| l.ty(t));
        for c in p.caps.iter_mut().flat_map(|c| &mut c.ops) {
            c.params.iter_mut().for_each(|x| l.ty(&mut x.ty));
            c.ret.iter_mut().for_each(|t| l.ty(t));
        }
        for t in &mut p.tests {
            l.locals.clear();
            l.block(&mut t.body);
        }
        for r in &mut p.rules {
            l.locals.clear();
            r.lines.iter_mut().filter_map(|x| x.when.as_mut()).for_each(|e| l.expr(e));
        }
        for a in &mut p.agents {
            l.agent = a.fns.iter().map(|f| f.name.clone()).collect();
            a.fns.iter_mut().for_each(|f| l.func(f));
            l.agent.clear();
        }
        problems.append(&mut l.problems);
        if me != 0 {
            let own = |n: &mut String| *n = mark(&names[me].0, n);
            p.fns.iter_mut().for_each(|f| own(&mut f.name));
            p.types.iter_mut().for_each(|t| own(&mut t.name));
            p.enums.iter_mut().for_each(|e| own(&mut e.name));
        }
        out.fns.append(&mut p.fns);
        out.types.append(&mut p.types);
        out.enums.append(&mut p.enums);
        out.caps.append(&mut p.caps);
        out.agents.append(&mut p.agents);
        out.rules.append(&mut p.rules);
        if me == 0 {
            // Everybody else's tests stay with their own file.
            out.tests.append(&mut p.tests);
            out.package = p.package.take();
        }
    }
    out.packages = packages;
    out.packages.sort();
    if problems.is_empty() { Ok(out) } else { Err(problems) }
}

/// What a package gives, for whoever writes a program: each function as written, and the words above it.
pub fn page(src: &str) -> Option<String> {
    let p = crate::parser::parse(split(src).0, 1).ok()?;
    let (id, at) = p.package.clone()?;
    let need: Vec<String> = needs(&Module { name: id.clone(), prog: p.clone(), sees: p.imports.iter().map(|i| (0, i.clone())).collect() }).into_keys().collect();
    let above = |start: usize| {
        let lines: Vec<&str> = src[..start].trim_end_matches([' ', '\n']).lines().rev().take_while(|l| l.starts_with("//")).collect();
        lines.into_iter().rev().map(|l| l.trim_start_matches('/').trim()).collect::<Vec<_>>().join(" ")
    };
    let after: Vec<&str> = src[at.end..].lines().skip(1).skip_while(|l| l.trim().is_empty()).take_while(|l| l.starts_with("//")).map(|l| l.trim_start_matches('/').trim()).collect();
    let mut s = format!("- `import \"{}\"{}`: {}\n", id, if need.is_empty() { String::new() } else { format!(" uses {}", need.join(", ")) }, after.join(" "));
    let whole = |a: usize, b: usize| src[a..b].split_whitespace().collect::<Vec<_>>().join(" ");
    for (start, end) in p.types.iter().map(|t| (t.span.start, t.span.end)).chain(p.enums.iter().map(|e| (e.span.start, e.span.end))) {
        s.push_str(&format!("  - `{}` {}\n", whole(start, end), above(start)));
    }
    // One nobody wrote a word about is the package's own business.
    for f in p.fns.iter().filter(|f| !above(f.span.start).is_empty()) {
        s.push_str(&format!("  - `{}` {}\n", whole(f.span.start, f.body.span.start), above(f.span.start)));
    }
    Some(s)
}

/// Everything packages need, one line each, for the page a model reads.
pub fn shelf<'a>(files: impl Iterator<Item = &'a str>) -> String {
    let all: BTreeMap<String, String> = files.filter_map(|t| Some((own_id(t)?, page(t)?))).collect();
    if all.is_empty() {
        return String::new();
    }
    format!("\n## Packages here\nImport one by its name and exact version, and call its functions by name. Use one instead of writing the same thing again.\n{}", all.into_values().collect::<String>())
}

/// Newest last.
pub fn versions_of<'a>(ids: impl Iterator<Item = &'a str>, name: &str) -> Vec<String> {
    let key = |s: &str| id(s).map(|(_, v)| v.split('.').map(|n| n.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>());
    let mut v: Vec<String> = ids.filter(|i| id(i).is_some_and(|x| x.0 == name)).map(|s| s.to_string()).collect();
    v.sort_by_key(|s| key(s));
    v.dedup();
    v
}

