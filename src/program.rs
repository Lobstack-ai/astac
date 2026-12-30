// Puts a whole program together: the file, everything it imports, and what
// LobstackOS provides. Then checks it.

use crate::ast::{Expr, Import, Program, TextSeg};
use crate::check::Checker;
use crate::diag::{by_name, Diag, Sources, Span};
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
const MAX_IMPORTS: usize = 300;

fn gather(name: &str, src: &str, find: Finder) -> Result<Gathered, Refused> {
    let (root, carried) = packages::split(src);
    let sources = Sources { files: vec![("<LobstackOS>".into(), PRELUDE.into()), (name.into(), src.into())] };
    let prog = match parser::parse_all(root, 1) {
        Ok(p) => p,
        Err(problems) => return Err(Refused { sources, problems }),
    };
    let me = prog.package.as_ref().map(|p| p.0.clone());
    let mut g = Gathered { sources, mods: vec![Module { name: String::new(), prog, sees: vec![], shared: Default::default() }], packs: vec![] };
    if let Err(d) = follow(&mut g, 0, &carried, me, find) {
        return Err(Refused { sources: g.sources, problems: vec![d] });
    }
    // Whatever comes after a package's first line is that package. Left alone, it would look like part of the program and do nothing.
    if let Some((n, t)) = carried.iter().find(|(n, _)| !g.packs.iter().any(|p| p.0 == *n)) {
        let start = t.as_ptr() as usize - src.as_ptr() as usize;
        let d = Diag::new(format!("This program carries the package \"{}\", but nothing imports it.", n), Span { file: 1, start, end: start + "package".len() }).help("Take it out, or import it.");
        return Err(Refused { sources: g.sources, problems: vec![d] });
    }
    g.packs.sort();
    Ok(g)
}

/// Finds and reads everything one module imports, and everything those do.
fn follow(g: &mut Gathered, root: usize, carried: &[(String, &str)], me: Option<String>, find: Finder) -> Result<(), Diag> {
    let Gathered { sources, mods, packs } = g;
    let mut todo: std::collections::VecDeque<(usize, Import)> = mods[root].prog.imports.iter().map(|i| (root, i.clone())).collect();
    let mut beside: Vec<String> = Vec::new();
    let mut count = 0;
    while let Some((from, i)) = todo.pop_front() {
        count += 1;
        if count > MAX_IMPORTS {
            return Err(Diag::new(format!("This program has more than {} imports.", MAX_IMPORTS), i.at));
        }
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
            } else if packages::full_name_ok(first) {
                Err(Diag::new(if ver.is_empty() { format!("Which version of {}?", first) } else { format!("\"{}\" isn't an exact version.", ver) }, i.at).help(format!("Write all three numbers, like \"{}@1.0.0\". It stays that version until you change it.", first)))
            } else if from != root {
                d("A package can only import parts that come with Astac, and other packages.".into())
            } else if path.split(['/', '\\']).any(|c| c == ".." || c.is_empty()) || !path.ends_with(".astc") {
                d(format!("\"{}\" isn't a file Astac can import. Use a path beside this file, like \"shared/invoices.astc\".", path))
            } else {
                find(&path).or_else(d)
            }
        };
        if mods.len() + beside.len() >= MAX_MODULES {
            return Err(Diag::new(format!("This program is made of more than {} files.", MAX_MODULES), i.at));
        }
        let text = found?;
        let id = sources.files.len();
        sources.files.push((path.clone(), text.clone()));
        let p = parser::parse(&text, id)?;
        let own = is_pack || path.starts_with("astac/");
        if let Some((n, s)) = p.package.as_ref().filter(|_| !is_pack) {
            return Err(Diag::new(format!("This file is the package \"{}\", so it's imported by its name.", n), *s).help(format!("Put it at {} and write: import \"{}\"", packages::file(n), n)));
        }
        // A file beside the program is part of it. Anything else keeps its names to itself.
        let to = if own { mods.len() } else { root };
        todo.extend(p.imports.iter().map(|x| (to, x.clone())));
        if own {
            if is_pack {
                packs.push((path.clone(), text));
            }
            mods.push(Module { name: path, prog: p, sees: vec![], shared: Default::default() });
            mods[from].sees.push((to, i));
        } else {
            if let Some((n, s)) = i.only.as_ref().and_then(|o| o.first()) {
                return Err(Diag::new(format!("A file beside this one is part of the program, so all of it comes, not only {}.", n), *s));
            }
            let (mut p, r) = (p, &mut mods[root].prog);
            r.types.append(&mut p.types);
            r.enums.append(&mut p.enums);
            r.caps.append(&mut p.caps);
            r.fns.append(&mut p.fns);
            r.agents.append(&mut p.agents);
            r.rules.append(&mut p.rules);
            beside.push(path);
        }
    }
    Ok(())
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

/// The new program, held to the tests the old one had to pass. They come with everything only they
/// use and with what the old program imported, and nothing in the new version stands in for any of it.
/// Also says what a person should look at, because it could make those tests easier to pass.
pub fn with_tests_of(new: &str, old: &str) -> Result<(Unit, Softer), Refused> {
    let mut g = gather("new.astc", new, &no_files)?;
    let was = gather("old.astc", old, &no_files).and_then(join).map(|x| x.1)?;
    let id = g.sources.files.len();
    let (root, carried) = packages::split(old);
    g.sources.files.push((packages::OLD_TESTS.into(), old.into()));
    let mut p = match parser::parse(root, id) {
        Ok(p) => p,
        Err(d) => return Err(Refused { sources: g.sources, problems: vec![d] }),
    };
    if let Some((n, _)) = carried.iter().find(|(n, t)| g.packs.iter().any(|p| p.0 == *n && p.1 != *t)) {
        let d = Diag::new(format!("The {} in this version isn't the one the installed version has.", packages::plain(n)), Default::default());
        return Err(Refused { sources: g.sources, problems: vec![d] });
    }
    let words = |text: &str, s: Span| text[s.start..s.end].to_string();
    let now = &g.mods[0].prog;
    // Whoever the tests ask besides the agent itself: a teammate that says whether the work is good, say.
    let lead = explain::lead(&was).ok().flatten().map(|a| a.name.clone());
    let own = Default::default();
    let mut bodies: Vec<&crate::ast::Block> = p.tests.iter().map(|t| &t.body).collect();
    let said: String = p.tests.iter().map(|t| t.span).chain(p.fns.iter().map(|f| f.span)).map(|s| words(old, s)).collect();
    let judges: Vec<&crate::ast::AgentDecl> = p.agents.iter().filter(|a| Some(&a.name) != lead.as_ref() && said.contains(&format!("{}.run", a.name))).collect();
    bodies.extend(judges.iter().flat_map(|a| a.fns.iter().map(|f| &f.body)));
    let by_agents = explain::reached_by_agents(&p);
    let by_tests = explain::reached(&p, &bodies, &own);
    let mut changed: Vec<String> = judges.iter().filter(|a| !now.agents.iter().any(|x| x.name == a.name && x.span.file == 1 && words(new, x.span) == words(old, a.span))).map(|a| a.name.clone()).collect();
    let both: Vec<(String, bool)> = p.fns.iter().filter(|f| by_agents.contains(&f.name) && by_tests.contains(&f.name))
        .map(|f| (f.name.clone(), now.fns.iter().any(|x| x.name == f.name && x.span.file == 1 && words(new, x.span) == words(old, f.span)))).collect();
    let tests = p.tests.iter().filter(|t| !now.tests.iter().any(|x| words(new, x.span) == words(old, t.span))).map(|t| t.name.clone()).collect();

    // A type the new version has no use for is only the tests' now.
    let has = |n: &str| now.types.iter().any(|t| t.name == n) || now.enums.iter().any(|e| e.name == n)
        || g.mods[0].sees.iter().any(|(at, i)| i.only.as_ref().is_none_or(|o| o.iter().any(|x| x.0 == n)) && (g.mods[*at].prog.types.iter().any(|t| t.name == n) || g.mods[*at].prog.enums.iter().any(|e| e.name == n)));
    let (types, kept): (Vec<_>, Vec<_>) = p.types.into_iter().partition(|t| !has(&t.name));
    let (enums, kept_enums): (Vec<_>, Vec<_>) = p.enums.into_iter().partition(|e| !has(&e.name));
    let shared = kept.into_iter().map(|t| t.name).chain(kept_enums.into_iter().map(|e| e.name)).chain(by_agents.iter().cloned()).collect();
    p.fns.retain(|f| by_tests.contains(&f.name) && !by_agents.contains(&f.name));
    let old_tests = Program { imports: p.imports, types, enums, fns: p.fns, tests: p.tests, ..Default::default() };
    // Its own new tests are run apart from these.
    g.mods[0].prog.tests.clear();
    g.mods.push(Module { name: packages::OLD_TESTS.into(), prog: old_tests, sees: vec![], shared });
    let at = g.mods.len() - 1;
    if let Err(d) = follow(&mut g, at, &carried, None, &no_files) {
        return Err(Refused { sources: g.sources, problems: vec![d] });
    }
    let (sources, prog) = join(g)?;
    // The same words can lean on something else: another version of a package, or a function of its own by that name.
    let leans = |p: &Program, n: &str| p.fns.iter().find(|f| f.name == n).map(|f| explain::reached(p, &[&f.body], &Default::default()));
    changed.extend(both.into_iter().filter(|(n, same)| !same || leans(&was, n) != leans(&prog, n)).map(|x| x.0));
    finish(sources, prog).map(|u| (u, Softer { changed, tests }))
}

/// What in a new version could make the old tests, or the next ones, easier to pass.
pub struct Softer {
    /// Parts the tests rely on that changed.
    pub changed: Vec<String>,
    /// Tests that were there and aren't any more, or say something else.
    pub tests: Vec<String>,
}

/// What a package's importer has to allow, or None when it isn't one.
#[allow(dead_code)]
pub fn needs_of(src: &str) -> Option<Vec<String>> {
    let p = parser::parse(packages::split(src).0, 1).ok()?;
    p.package.as_ref()?;
    let sees = p.imports.iter().map(|i| (0, i.clone())).collect();
    Some(packages::needs(&Module { name: String::new(), prog: p, sees, shared: Default::default() }).into_keys().collect())
}

/// Whether a package can be used as it is: read the way a program that imports it would.
pub fn package_ok(src: &str, find: Finder) -> Result<(), Refused> {
    let g = gather("package.astc", src, find)?;
    let (Some((id, _)), Some(text)) = (g.mods[0].prog.package.clone(), packages::text_of(src)) else {
        return Err(Refused { sources: g.sources, problems: vec![Diag::new("This file isn't a package.", Default::default()).help("One starts with a line like package \"dates@1.0.0\".")] });
    };
    let uses = packages::needs(&g.mods[0]).into_keys().collect::<Vec<_>>().join(", ");
    let program = format!("import \"{}\"{}{}\n", id, if uses.is_empty() { "" } else { " uses " }, uses);
    load("a program that imports it", &program, &|p| if p == packages::file(&id) { Ok(text.clone()) } else { find(p) }).map(|_| ())
}

/// One file with everything the program imports from beside it, ready to install.
pub fn bundle(name: &str, src: &str, find: Finder) -> Result<String, Refused> {
    let g = gather(name, src, find)?;
    let mut heads: Vec<String> = Vec::new();
    let mut body = String::new();
    for (n, text) in g.sources.files.iter().skip(1).filter(|(n, _)| !by_name(n)) {
        let text = packages::split(text).0;
        let p = parser::parse(text, 1).unwrap_or_default();
        let mut keep = text.to_string();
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
