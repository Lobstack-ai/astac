// Puts a whole program together: the file, everything it imports, and what
// LobstackOS provides. Then checks it.

use crate::ast::{Expr, Import, Program, TextSeg};
use crate::check::Checker;
use crate::diag::{by_name, Diag, Sources};
use crate::explain;
use crate::packages::{self, Module};
use crate::parser;

pub const PRELUDE: &str = include_str!("prelude.astc");
pub const GUIDE: &str = include_str!("guide.md");
/// The same for a workspace's rules.
pub const RULES_GUIDE: &str = include_str!("rules.md");

/// Parts that come with Astac: import "astac/text".
pub const PARTS: &[(&str, &str)] = &[
    ("astac/text", include_str!("../std/text.astc")),
    ("astac/judge", include_str!("../std/judge.astc")),
    ("astac/build", include_str!("../std/build.astc")),
];

/// What every rules file can use.
const FOR_RULES: &str = include_str!("../std/rules.astc");

pub struct Unit {
    pub sources: Sources,
    pub prog: Program,
}

pub struct Refused {
    pub sources: Sources,
    pub problems: Vec<Diag>,
}

impl Refused {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for d in &self.problems {
            out.push_str(&self.sources.render(d, "error"));
            out.push('\n');
        }
        let n = self.problems.len();
        out.push_str(&format!("{} problem{} found. Nothing ran.\n", n, if n == 1 { "" } else { "s" }));
        out
    }
}

/// Finds an imported file's text by its path.
pub type Finder<'a> = &'a dyn Fn(&str) -> Result<String, String>;

pub fn no_files(_: &str) -> Result<String, String> {
    Err("This program can only import parts that come with Astac, like \"astac/text\".".into())
}

/// Every file of a program, read but not yet put together. The first module is the program itself.
struct Gathered {
    sources: Sources,
    mods: Vec<Module>,
    /// The packages in it, as they're carried.
    packs: Vec<(String, String)>,
}

/// Enough for any agent, and few enough that a hostile one can't fill the memory.
const MAX_MODULES: usize = 60;

fn gather(name: &str, src: &str, find: Finder) -> Result<Gathered, Refused> {
    let (root, carried) = packages::split(src);
    let mut sources = Sources { files: vec![("<LobstackOS>".into(), PRELUDE.into()), (name.into(), root.into())] };
    let prog = match parser::parse_all(root, 1) {
        Ok(p) => p,
        Err(problems) => return Err(Refused { sources, problems }),
    };
    let mut todo: Vec<(usize, Import)> = prog.imports.iter().map(|i| (0, i.clone())).collect();
    let me = prog.package.as_ref().map(|p| p.0.clone());
    let mut mods = vec![Module { name: String::new(), prog, sees: vec![] }];
    let mut packs: Vec<(String, String)> = Vec::new();
    let mut beside: Vec<String> = Vec::new();
    while !todo.is_empty() {
        let (from, i) = todo.remove(0);
        let path = i.path.clone();
        if !beside.contains(&path) {
            if let Some(at) = mods.iter().position(|m| !m.name.is_empty() && m.name == path) {
                mods[from].sees.push((at, i));
                continue;
            }
        } else {
            continue;
        }
        let is_pack = packages::id(&path).is_some();
        let found = if is_pack {
            match carried.iter().filter(|c| c.0 == path).collect::<Vec<_>>().as_slice() {
                _ if me.as_ref() == Some(&path) => Err(Diag::new("This package imports itself.", i.at)),
                [c] => Ok(c.1.to_string()),
                [_, _, ..] => Err(Diag::new(format!("This program carries \"{}\" more than once.", path), i.at)),
                [] => find(&packages::file(&path)).map_err(|m| Diag::new(format!("The package \"{}\" isn't here.", path), i.at).help(m)).and_then(|t| {
                    let is = packages::own_id(&t);
                    match packages::text_of(&t) {
                        Some(t) if is.as_ref() == Some(&path) => Ok(t),
                        _ => Err(Diag::new(format!("The file for \"{}\" doesn't start with package \"{}\".", path, path), i.at)),
                    }
                }),
            }
        } else if let Some((_, t)) = PARTS.iter().find(|(n, _)| *n == path) {
            Ok(t.to_string())
        } else {
            let (first, ver) = path.split_once('@').unwrap_or((&path, ""));
            let d = |m: String| Err(Diag::new(m, i.at));
            if path.starts_with("astac/") {
                d(format!("Astac has no part called \"{}\". It has: {}.", path, PARTS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")))
            } else if packages::name_ok(first) {
                Err(Diag::new(if ver.is_empty() { format!("Which version of {}?", first) } else { format!("\"{}\" isn't an exact version.", ver) }, i.at).help(format!("Write all three numbers, like \"{}@1.0.0\". It stays that version until you change it.", first)))
            } else if from != 0 {
                d("A package can only import parts that come with Astac, and other packages.".into())
            } else if path.split(['/', '\\']).any(|c| c == ".." || c.is_empty()) || !path.ends_with(".astc") {
                d(format!("\"{}\" isn't a file Astac can import. Use a path beside this file, like \"shared/invoices.astc\".", path))
            } else {
                find(&path).or_else(d)
            }
        };
        if mods.len() + beside.len() >= MAX_MODULES {
            return Err(Refused { sources, problems: vec![Diag::new(format!("This program is made of more than {} files.", MAX_MODULES), i.at)] });
        }
        let text = match found {
            Ok(t) => t,
            Err(d) => return Err(Refused { sources, problems: vec![d] }),
        };
        let id = sources.files.len();
        sources.files.push((path.clone(), text.clone()));
        let p = match parser::parse(&text, id) {
            Ok(p) => p,
            Err(d) => return Err(Refused { sources, problems: vec![d] }),
        };
        let own = is_pack || path.starts_with("astac/");
        if let Some((n, s)) = p.package.as_ref().filter(|_| !is_pack) {
            let d = Diag::new(format!("This file is the package \"{}\", so it's imported by its name.", n), *s).help(format!("Put it at {} and write: import \"{}\"", packages::file(n), n));
            return Err(Refused { sources, problems: vec![d] });
        }
        // A file beside the program is part of it. Anything else keeps its names to itself.
        let to = if own { mods.len() } else { 0 };
        todo.extend(p.imports.iter().map(|x| (to, x.clone())));
        if own {
            if is_pack {
                packs.push((path.clone(), text));
            }
            mods.push(Module { name: path, prog: p, sees: vec![] });
            mods[from].sees.push((to, i));
        } else {
            if let Some((n, s)) = i.only.as_ref().and_then(|o| o.first()) {
                return Err(Refused { sources, problems: vec![Diag::new(format!("A file beside this one is part of the program, so all of it comes, not only {}.", n), *s)] });
            }
            let (mut p, r) = (p, &mut mods[0].prog);
            r.types.append(&mut p.types);
            r.enums.append(&mut p.enums);
            r.caps.append(&mut p.caps);
            r.fns.append(&mut p.fns);
            r.agents.append(&mut p.agents);
            r.rules.append(&mut p.rules);
            beside.push(path);
        }
    }
    // Two files of one program can import the same thing. It's still one thing.
    packs.sort();
    Ok(Gathered { sources, mods, packs })
}

fn join(g: Gathered) -> Result<(Sources, Program), Refused> {
    let system = parser::parse(PRELUDE, 0).expect("the prelude is valid");
    match packages::link(g.mods, &system) {
        Ok(p) => Ok((g.sources, p)),
        Err(problems) => Err(Refused { sources: g.sources, problems }),
    }
}

pub fn load(name: &str, src: &str, find: Finder) -> Result<Unit, Refused> {
    let g = gather(name, src, find)?;
    // Whatever comes after a package's first line is that package. Left alone, it would look like part of the program and do nothing.
    let spare = packages::split(src).1.into_iter().find(|(n, _)| !g.packs.iter().any(|p| p.0 == *n));
    if let Some((n, _)) = spare {
        return Err(Refused { sources: g.sources, problems: vec![Diag::new(format!("This program carries the package \"{}\", but nothing imports it.", n), Default::default()).help("Take it out, or import it.")] });
    }
    let (sources, prog) = join(g)?;
    finish(sources, prog)
}

/// The program with every package it uses carried inside it, and nothing it doesn't.
pub fn whole(name: &str, src: &str, find: Finder) -> Result<String, Refused> {
    let g = gather(name, src, find)?;
    Ok(carry(packages::split(src).0, &g.packs))
}

fn carry(root: &str, packs: &[(String, String)]) -> String {
    if packs.is_empty() {
        return root.to_string();
    }
    format!("{}\n\n{}\n", root.trim_end(), packs.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join("\n\n"))
}

/// The packages a program carries: each name, and its text.
pub fn carried(src: &str) -> Vec<(String, String)> {
    packages::split(src).1.into_iter().map(|(n, t)| (n, t.to_string())).collect()
}

/// A program without what it carries: the part somebody wrote.
pub fn written(src: &str) -> String {
    let (root, packs) = packages::split(src);
    if packs.is_empty() { src.to_string() } else { format!("{}\n", root.trim_end()) }
}

/// Runs something on a program nobody trusts yet. If Astac itself trips over it, that's a no, not a crash.
pub fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

/// A workspace's rules. See rules.rs.
pub fn load_rules(src: &str) -> Result<Unit, Refused> {
    let g = gather("rules.astc", src, &no_files)?;
    if g.mods[0].prog.package.is_some() || !packages::split(src).1.is_empty() {
        let d = Diag::new("Rules can't use packages.", Default::default()).help("Everything a rule relies on is in the rules themselves, or comes with Astac.");
        return Err(Refused { sources: g.sources, problems: vec![d] });
    }
    let (mut sources, mut prog) = join(g)?;
    let id = sources.files.len();
    sources.files.push(("astac/rules".into(), FOR_RULES.into()));
    prog.fns.append(&mut parser::parse(FOR_RULES, id).expect("it comes with Astac").fns);
    if prog.rules.is_empty() {
        return Err(Refused { sources, problems: vec![Diag::new("There are no rules here.", crate::diag::Span::default()).help("A rule looks like this: rule \"Nobody pays more than $500\" { on pay.send(to, amount)  refuse when amount > $500 }, with each part on its own line.")] });
    }
    let system = parser::parse(PRELUDE, 0).expect("the prelude is valid");
    let problems = crate::interp::rules::as_functions(&system, &mut prog);
    if !problems.is_empty() {
        return Err(Refused { sources, problems });
    }
    check(sources, prog)
}

fn finish(sources: Sources, prog: Program) -> Result<Unit, Refused> {
    if let Some(r) = prog.rules.first() {
        let d = Diag::new("Rules are for a whole workspace, so they don't go in a program.", r.span).help("A person sets them, apart from any agent. To limit this agent, use its limit and sites lines.");
        return Err(Refused { sources, problems: vec![d] });
    }
    check(sources, prog)
}

fn check(sources: Sources, prog: Program) -> Result<Unit, Refused> {
    let system = parser::parse(PRELUDE, 0).expect("the prelude is valid");
    let problems = guarded(|| Checker::new().check(&system, &prog))
        .unwrap_or_else(|| vec![Diag::new("Astac hit a problem inside itself while checking this program.", crate::diag::Span::default())]);
    if problems.is_empty() { Ok(Unit { sources, prog }) } else { Err(Refused { sources, problems }) }
}

/// The new program, with the tests the old one had to pass. Functions only the
/// tests use come from the old program too, so a new version can't soften them.
/// Also gives the functions both the tests and the agent rely on that changed.
pub fn with_tests_of(new: &str, old: &str) -> Result<(Unit, Vec<String>), Refused> {
    let mut g = gather("new.astc", new, &no_files)?;
    let (new, old) = (packages::split(new).0, packages::split(old).0);
    let (sources, prog) = (&mut g.sources, &mut g.mods[0].prog);
    let mut changed = Vec::new();
    let id = sources.files.len();
    sources.files.push(("the tests it already has".into(), old.into()));
    match parser::parse(old, id) {
        Ok(mut p) => {
            let by_agents = explain::reached_by_agents(&p);
            let by_tests = explain::reached(&p, &p.tests.iter().map(|t| &t.body).collect::<Vec<_>>(), &Default::default());
            let words = |text: &str, f: &crate::ast::FnDecl| text[f.span.start..f.span.end].to_string();
            for f in std::mem::take(&mut p.fns) {
                let now = prog.fns.iter().position(|x| x.name == f.name);
                if by_agents.contains(&f.name) {
                    if let (true, Some(i)) = (by_tests.contains(&f.name), now) {
                        if prog.fns[i].span.file != 1 || words(new, &prog.fns[i]) != words(old, &f) {
                            changed.push(f.name.clone());
                        }
                    }
                } else {
                    match now {
                        Some(i) => prog.fns[i] = f,
                        None => prog.fns.push(f),
                    }
                }
            }
            prog.tests = p.tests;
        }
        Err(d) => return Err(Refused { sources: g.sources, problems: vec![d] }),
    }
    let (sources, prog) = join(g)?;
    finish(sources, prog).map(|u| (u, changed))
}

/// One file with everything the program imports from beside it, ready to install.
pub fn bundle(name: &str, src: &str, find: Finder) -> Result<String, Refused> {
    let g = gather(name, src, find)?;
    let mut heads: Vec<String> = Vec::new();
    let mut body = String::new();
    for (n, text) in g.sources.files.iter().skip(1).filter(|(n, _)| !by_name(n)) {
        let p = parser::parse(text, 1).unwrap_or_default();
        let mut keep = text.clone();
        // Tests of imported files stay behind, and import lines are written once at the top.
        let mut cuts: Vec<(usize, usize)> = p.imports.iter().map(|i| (i.span.start, i.span.end)).collect();
        if n != name {
            cuts.extend(p.tests.iter().map(|t| (t.span.start, t.span.end)));
        }
        cuts.sort();
        for (a, b) in cuts.into_iter().rev() {
            keep.replace_range(a..b, "");
        }
        for i in p.imports.iter().filter(|i| by_name(&i.path)) {
            let line = text[i.span.start..i.span.end].to_string();
            if !heads.contains(&line) {
                heads.push(line);
            }
        }
        body.push_str(keep.trim());
        body.push_str("\n\n");
    }
    let root = format!("{}{}{}\n", heads.iter().map(|h| format!("{}\n", h)).collect::<String>(), if heads.is_empty() { "" } else { "\n" }, body.trim_end());
    Ok(carry(&root, &g.packs))
}

/// The words of a text with nothing filled in.
pub fn plain(e: &Expr) -> String {
    match e {
        Expr::Text(segs, _) => segs.iter().map(|s| if let TextSeg::Lit(l) = s { l.as_str() } else { "" }).collect(),
        _ => String::new(),
    }
}
