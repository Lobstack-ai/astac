// Puts a whole program together: the file, everything it imports, and what
// LobstackOS provides. Then checks it.

use crate::ast::{Expr, Program, TextSeg};
use crate::check::Checker;
use crate::diag::{Diag, Sources};
use crate::explain;
use crate::parser;

pub const PRELUDE: &str = include_str!("prelude.astac");
pub const GUIDE: &str = include_str!("guide.md");

/// Parts that come with Astac: import "astac/text".
pub const PARTS: &[(&str, &str)] = &[
    ("astac/text", include_str!("../std/text.astac")),
    ("astac/judge", include_str!("../std/judge.astac")),
    ("astac/build", include_str!("../std/build.astac")),
];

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

fn read_all(name: &str, src: &str, find: Finder) -> Result<(Sources, Program), Refused> {
    let mut sources = Sources { files: vec![("<LobstackOS>".into(), PRELUDE.into()), (name.into(), src.into())] };
    let mut prog = match parser::parse(src, 1) {
        Ok(p) => p,
        Err(d) => return Err(Refused { sources, problems: vec![d] }),
    };
    let mut todo = std::mem::take(&mut prog.imports);
    let mut have: Vec<String> = Vec::new();
    while !todo.is_empty() {
        let (path, at) = todo.remove(0);
        if have.contains(&path) {
            continue;
        }
        let part = PARTS.iter().find(|(n, _)| *n == path).map(|(_, t)| t.to_string());
        let found = match part {
            Some(t) => Ok(t),
            None if path.starts_with("astac/") => Err(format!("Astac has no part called \"{}\". It has: {}.", path, PARTS.iter().map(|p| p.0).collect::<Vec<_>>().join(", "))),
            None if path.split(['/', '\\']).any(|c| c == ".." || c.is_empty()) || !path.ends_with(".astac") => {
                Err(format!("\"{}\" isn't a file Astac can import. Use a path beside this file, like \"shared/invoices.astac\".", path))
            }
            None => find(&path),
        };
        let text = match found {
            Ok(t) => t,
            Err(m) => return Err(Refused { sources, problems: vec![Diag::new(m, at)] }),
        };
        let id = sources.files.len();
        sources.files.push((path.clone(), text.clone()));
        have.push(path);
        match parser::parse(&text, id) {
            Ok(mut p) => {
                prog.types.append(&mut p.types);
                prog.enums.append(&mut p.enums);
                prog.caps.append(&mut p.caps);
                prog.fns.append(&mut p.fns);
                prog.agents.append(&mut p.agents);
                // An imported file's tests stay with that file.
                todo.append(&mut p.imports);
            }
            Err(d) => return Err(Refused { sources, problems: vec![d] }),
        }
    }
    Ok((sources, prog))
}

pub fn load(name: &str, src: &str, find: Finder) -> Result<Unit, Refused> {
    let (sources, prog) = read_all(name, src, find)?;
    finish(sources, prog)
}

/// Runs something on a program nobody trusts yet. If Astac itself trips over it, that's a no, not a crash.
pub fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

fn finish(sources: Sources, prog: Program) -> Result<Unit, Refused> {
    let system = parser::parse(PRELUDE, 0).expect("the prelude is valid");
    let problems = guarded(|| Checker::new().check(&system, &prog))
        .unwrap_or_else(|| vec![Diag::new("Astac hit a problem inside itself while checking this program.", crate::diag::Span::default())]);
    if problems.is_empty() { Ok(Unit { sources, prog }) } else { Err(Refused { sources, problems }) }
}

/// The new program, with the tests the old one had to pass. Functions only the
/// tests use come from the old program too, so a new version can't soften them.
/// Also gives the functions both the tests and the agent rely on that changed.
pub fn with_tests_of(new: &str, old: &str) -> Result<(Unit, Vec<String>), Refused> {
    let (mut sources, mut prog) = read_all("new.astac", new, &no_files)?;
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
        Err(d) => return Err(Refused { sources, problems: vec![d] }),
    }
    finish(sources, prog).map(|u| (u, changed))
}

/// One file with everything the program imports from beside it, ready to install.
pub fn bundle(name: &str, src: &str, find: Finder) -> Result<String, Refused> {
    let (sources, _) = read_all(name, src, find)?;
    let mut parts: Vec<String> = Vec::new();
    let mut body = String::new();
    for (n, text) in sources.files.iter().skip(1).filter(|(n, _)| !n.starts_with("astac/")) {
        let p = parser::parse(text, 1).unwrap_or_default();
        let mut keep = text.clone();
        // Tests of imported files stay behind, and import lines are written once at the top.
        let mut cuts: Vec<(usize, usize)> = p.imports.iter().map(|(_, s)| (text[..s.start].rfind("import").unwrap_or(s.start), s.end)).collect();
        if n != name {
            cuts.extend(p.tests.iter().map(|t| (t.span.start, t.span.end)));
        }
        cuts.sort();
        for (a, b) in cuts.into_iter().rev() {
            keep.replace_range(a..b, "");
        }
        for (i, _) in &p.imports {
            if i.starts_with("astac/") && !parts.contains(i) {
                parts.push(i.clone());
            }
        }
        body.push_str(keep.trim());
        body.push_str("\n\n");
    }
    let head: String = parts.iter().map(|p| format!("import \"{}\"\n", p)).collect();
    Ok(format!("{}{}{}\n", head, if head.is_empty() { "" } else { "\n" }, body.trim_end()))
}

/// The words of a text with nothing filled in.
pub fn plain(e: &Expr) -> String {
    match e {
        Expr::Text(segs, _) => segs.iter().map(|s| if let TextSeg::Lit(l) = s { l.as_str() } else { "" }).collect(),
        _ => String::new(),
    }
}
