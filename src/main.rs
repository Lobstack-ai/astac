// astac: the Astac language for LobstackOS.
//
//   astac run  program.astc   check it, then run it
//   astac check program.astc  only check it

mod ast;
mod check;
mod diag;
mod editor;
mod explain;
mod format;
mod guards;
mod interp;
mod json;
mod lexer;
mod origin;
mod packages;
mod parser;
mod program;
mod server;
mod trace;
mod seal;
mod vfs;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use diag::{Diag, Sources};
use interp::{allow, rules, run_tests, workshop, Approver, Receipt, Runtime};
use program::Unit;
use vfs::Fs;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Imports are read from beside the file, and never from outside that folder.
fn beside(file: &str) -> impl Fn(&str) -> Result<String, String> {
    let dir = Path::new(file).parent().map(|p| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() }).unwrap_or(PathBuf::from("."));
    move |p: &str| {
        let fs = Fs::Disk(dir.clone());
        fs.real(p).ok_or(format!("\"{}\" leads outside this folder.", p))?;
        // Packages can also be where `astac add` puts them.
        if p.starts_with("packages/") && !fs.exists(p) {
            if let Ok(t) = fs.read(&format!(".astac/{}", p)) {
                return Ok(t);
            }
        }
        fs.read(p).map_err(|e| format!("Couldn't open \"{}\": {}.", p, e.to_string().to_lowercase()))
    }
}

/// Parse and check. On failure, returns the problems already written out.
pub fn load(name: &str, src: &str) -> Result<Unit, String> {
    program::load(name, src, &beside(name)).map_err(|r| r.text())
}

pub fn pick_agent<'p>(prog: &'p ast::Program, want: Option<&str>) -> Result<Option<&'p ast::AgentDecl>, String> {
    if let Some(w) = want {
        return prog.agents.iter().find(|a| a.name == w).map(Some).ok_or_else(|| {
            format!("There's no agent called {} in this file. It has: {}.\n", w,
                prog.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))
        });
    }
    match explain::lead(prog) {
        Ok(None) => {
            if prog.fns.iter().any(|f| f.name == "main") {
                Ok(None)
            } else {
                Err("This file has no agent and no fn main(), so there's nothing to run.\n".into())
            }
        }
        Ok(Some(a)) => Ok(Some(a)),
        Err(names) => Err(format!("This file has more than one agent. Pick one with --agent: {}.\n", names)),
    }
}

fn print_receipts(rs: &[Receipt]) {
    if rs.is_empty() {
        return;
    }
    println!("\nReceipts (times in UTC)");
    let aw = rs.iter().map(|r| r.action.len()).max().unwrap_or(0);
    let dw = rs.iter().map(|r| r.detail.chars().count()).max().unwrap_or(0).min(56);
    for r in rs {
        let detail = interp::calm(&r.detail).replace(['\n', '\t'], " ");
        let mut d: String = detail.chars().take(56).collect();
        if r.detail.chars().count() > 56 {
            d.pop();
            d.push('…');
        }
        println!("  {}  {:<10} {:<aw$}  {:<dw$}  {}", r.time, r.who, r.action, d, r.status.label(), aw = aw, dw = dw);
    }
}

fn receipts_json(rs: &[Receipt]) -> String {
    let items: Vec<String> = rs
        .iter()
        .map(|r| format!("  {{\"time\": {}, \"who\": {}, \"action\": {}, \"detail\": {}, \"status\": {}}}",
            json::q(&r.time), json::q(&r.who), json::q(&r.action), json::q(&r.detail), json::q(r.status.label())))
        .collect();
    format!("[\n{}\n]\n", items.join(",\n"))
}

const HELP: &str = "Astac, the language of LobstackOS

Write
  astac new <Name>               Start a new agent, with a test
  astac check <file>             Check it without running it
  astac format <file> …          Lay it out the usual way (--check only says what it would change)
  astac test <file>…             Run its tests, on made-up files
  astac rehearse <file> <runs>   Try it on kept runs: a file with one run as JSON on
                                 each line, newest first. Nothing real happens
  astac fool <file> [<old file>] Change what its tests hand it the way a stranger would, and
                                 say how far that gets. With an old version, only what's worse
  astac explain <file>           Say in plain words what it can do
  astac server                   Talk to an editor (the language server protocol)
  astac guide                    The whole language on one page, for a person or a model
  astac guide rules              The same for the rules of a workspace

Run
  astac run <file>               Check it, then run it
  astac start <Name>             Run an installed agent

Install
  astac install <file>           Install an agent in this folder, or change it
  astac agents                   What's installed
  astac history <Name>           Every version, who made it and why
  astac restore <Name> <n>       Go back to version n
  astac receipts <Name>          What it did, and whether every receipt is as it was written.
                                 It ends with a fingerprint. Keep that somewhere else, and
                                 --since <fingerprint> says later whether it's still in there

Packages: shared parts, by name and exact version
  astac add <file>               Put a package where the agents in this folder can use it.
                                 It's checked, and its tests have to pass
  astac packages                 What's here, and what each one gives

Payments without asking
  astac allow                    What you've allowed
  astac allow <Name> <payee> --each $50 --day $100
                                 Let an installed agent pay someone you know, up
                                 to an amount each time and each day. Someone new,
                                 or anything over, still asks
  astac disallow <Name> <payee>  Take it back

Rules for every agent in this folder
  astac rules                    What they are
  astac rules <file>             Set them. A rule can only refuse something, or have
                                 you asked first. Times are in UTC
  astac rules off                Take them all away

Options
  --folder <dir>        The only folder the program may touch (default: here)
  --agent <Name>        Which agent to start, if the file has more than one
  --give name=value     Something the agent needs to start. Repeat it for more
  --model <command>     A command that answers for the model: the question goes
                        in on standard input, the answer comes out
  --yes / --no          Answer every ask with yes or no, for scripted runs
  --receipts <file>     Also save the receipts as JSON
  --why <text>          Why you're installing this version
  --json                Print check, test and explain as JSON, for other tools
";

struct Opts {
    words: Vec<String>,
    agent: Option<String>,
    folder: PathBuf,
    give: Vec<(String, String)>,
    model: Option<String>,
    answer: Option<bool>,
    receipts: Option<String>,
    why: Option<String>,
    since: Option<String>,
    json: bool,
    /// Look and say, change nothing.
    look: bool,
    each: Option<String>,
    day: Option<String>,
}

fn options(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts { since: None, words: vec![], agent: None, folder: PathBuf::from("."), give: vec![], model: None, answer: None, receipts: None, why: None, json: false, look: false, each: None, day: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{} needs something after it.", a));
        match a.as_str() {
            "--agent" => o.agent = Some(val()?),
            "--folder" => o.folder = PathBuf::from(val()?),
            "--receipts" => o.receipts = Some(val()?),
            "--model" => o.model = Some(val()?),
            "--why" => o.why = Some(val()?),
            "--since" => o.since = Some(val()?),
            "--each" => o.each = Some(val()?),
            "--day" => o.day = Some(val()?),
            "--give" => {
                let v = val()?;
                let (k, x) = v.split_once('=').ok_or("--give looks like this: --give question=\"What changed?\"")?;
                o.give.push((k.into(), x.into()));
            }
            "--yes" => o.answer = Some(true),
            "--no" => o.answer = Some(false),
            "--json" => o.json = true,
            "--check" => o.look = true,
            _ if a.starts_with("--") => return Err(format!("Unknown option {}.", a)),
            _ => o.words.push(a.clone()),
        }
    }
    Ok(o)
}

fn main() -> ExitCode {
    // A program is walked as a tree, so deep ones need a deep stack. Limits
    // inside Astac stop a program well before this runs out.
    std::thread::Builder::new().stack_size(512 << 20).spawn(go).expect("a thread").join().unwrap_or(ExitCode::FAILURE)
}

fn go() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    let o = match options(args.get(1..).unwrap_or(&[])) {
        Ok(o) => o,
        Err(m) => {
            eprintln!("{}\n\n{}", m, HELP);
            return ExitCode::from(2);
        }
    };
    let r = match cmd {
        "version" | "--version" | "-V" => {
            println!("astac {}", VERSION);
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print!("{}", HELP);
            Ok(())
        }
        "guide" => {
            print!("{}", if o.words.first().is_some_and(|w| w == "rules") { program::RULES_GUIDE } else { program::GUIDE });
            Ok(())
        }
        "server" => server::serve(&mut std::io::stdin().lock(), &mut std::io::stdout().lock()).map_err(|e| (1, e.to_string())),
        "new" => new(&o),
        "check" => check_cmd(&o),
        "format" | "fmt" => format_cmd(&o),
        "test" => test(&o),
        "explain" => explain_cmd(&o),
        "rehearse" => rehearse_cmd(&o),
        "fool" => fool_cmd(&o),
        "run" => run(&o),
        "start" => start(&o),
        "install" => install(&o),
        "agents" => {
            let fs = Fs::Disk(o.folder.clone());
            let all = workshop::installed(&fs);
            if all.is_empty() {
                println!("No agents are installed in {}.", o.folder.display());
            }
            for n in all {
                println!("{}  version {}", n, workshop::version(&fs, &n));
            }
            Ok(())
        }
        "history" => history(&o),
        "receipts" => receipts_cmd(&o),
        "restore" => restore(&o),
        "add" => add(&o),
        "packages" => {
            let all = workshop::shelf(&Fs::Disk(o.folder.clone()));
            match packages::shelf(all.iter().map(|p| p.1.as_str())) {
                s if s.is_empty() => println!("There are no packages in {}.", o.folder.display()),
                s => print!("{}", interp::calm(&s).trim_start()),
            }
            Ok(())
        }
        "allow" => allow_cmd(&o),
        "rules" => rules_cmd(&o),
        "disallow" => disallow(&o),
        other => Err((2, format!("astac doesn't know the command '{}'.\n\n{}", other, HELP))),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, m)) => {
            eprint!("{}{}", m, if m.is_empty() || m.ends_with('\n') { "" } else { "\n" });
            ExitCode::from(code)
        }
    }
}

type Out = Result<(), (u8, String)>;

fn read(file: &str) -> Result<String, (u8, String)> {
    std::fs::read_to_string(file).map_err(|e| (2, format!("Couldn't open {}: {}.", file, e.to_string().to_lowercase())))
}

fn the_file(o: &Opts, cmd: &str) -> Result<(String, String), (u8, String)> {
    let f = o.words.first().ok_or((2, format!("Which file? For example: astac {} hello.astc", cmd)))?;
    Ok((f.clone(), read(f)?))
}

fn the_name(o: &Opts, cmd: &str) -> Result<String, (u8, String)> {
    let n = o.words.first().ok_or((2, format!("Which agent? For example: astac {} Ledger", cmd)))?;
    let all = workshop::installed(&Fs::Disk(o.folder.clone()));
    if all.contains(n) { Ok(n.clone()) } else { Err((1, format!("There's no agent called {} in {}.", n, o.folder.display()))) }
}

/// Lays programs out. With --check it changes nothing, and says which ones it would.
fn format_cmd(o: &Opts) -> Out {
    if o.words.is_empty() {
        return Err((2, "Which file? For example: astac format ledger.astc".into()));
    }
    let mut off = vec![];
    for file in &o.words {
        let src = read(file)?;
        let new = format::format(&src).map_err(|d| (1, Sources { files: vec![(String::new(), String::new()), (file.clone(), src.clone())] }.render(&d, "error")))?;
        if new == src {
            continue;
        }
        if !o.look {
            std::fs::write(file, &new).map_err(|e| (1, format!("Couldn't write {}: {}.", file, e)))?;
        }
        off.push(file.as_str());
    }
    match (off.is_empty(), o.look) {
        (true, _) => println!("Nothing to change."),
        (false, true) => return Err((1, format!("These aren't laid out yet:\n{}\nRun astac format to do it.", off.join("\n")))),
        (false, false) => println!("Laid out {}.", off.join(", ")),
    }
    Ok(())
}

fn check_cmd(o: &Opts) -> Out {
    let (file, src) = the_file(o, "check")?;
    match program::load(&file, &src, &beside(&file)) {
        Ok(_) => {
            println!("{}", if o.json { "{\"ok\":true,\"problems\":[]}".into() } else { format!("{} looks good.", file) });
            Ok(())
        }
        Err(r) if o.json => {
            println!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(","));
            Err((1, String::new()))
        }
        Err(r) => Err((1, r.text())),
    }
}

fn test(o: &Opts) -> Out {
    if o.words.is_empty() {
        return Err((2, "Which file? For example: astac test ledger.astc".into()));
    }
    let (mut passed, mut failed, mut items) = (0, 0, vec![]);
    for file in &o.words {
        let src = read(file)?;
        let u = load(file, &src).map_err(|m| (1, m))?;
        if !o.json {
            println!("{}", file);
        }
        for r in run_tests(&u.prog, 0) {
            let ok = r.problem.is_none();
            if ok { passed += 1 } else { failed += 1 }
            if o.json {
                items.push(format!("{{\"file\":{},\"name\":{},\"ok\":{},\"problem\":{}}}", json::q(file), json::q(&r.name), ok, r.problem.map(|d| d.json(&u.sources)).unwrap_or("null".into())));
            } else {
                println!("  {} {}", if ok { "ok    " } else { "FAILED" }, r.name);
                if let Some(d) = r.problem {
                    println!("\n{}", render_runtime(&u.sources, &d));
                }
            }
        }
    }
    if o.json {
        println!("{{\"passed\":{},\"failed\":{},\"tests\":[{}]}}", passed, failed, items.join(","));
    } else {
        println!("\n{} passed, {} failed.", passed, failed);
    }
    if failed > 0 { Err((1, String::new())) } else { Ok(()) }
}

fn explain_cmd(o: &Opts) -> Out {
    let (file, src) = the_file(o, "explain")?;
    let u = load(&file, &src).map_err(|m| (1, m))?;
    let Some(a) = pick_agent(&u.prog, o.agent.as_deref()).map_err(|m| (1, m))? else {
        return Err((1, "This file has no agent. A plain program can only do what its main says it uses.".into()));
    };
    let p = explain::powers(&u.prog, a);
    print!("{}", if o.json { p.json() + "\n" } else { p.text() });
    Ok(())
}

fn new(o: &Opts) -> Out {
    let name = o.words.first().ok_or((2, "What's it called? For example: astac new Digest".to_string()))?;
    if !name.starts_with(|c: char| c.is_uppercase()) || !name.chars().all(|c| c.is_alphanumeric()) {
        return Err((2, "An agent's name is one word that starts with a capital letter, like Digest.".into()));
    }
    let file = format!("{}.astc", name.to_lowercase());
    if Path::new(&file).exists() {
        return Err((1, format!("{} already exists, so nothing was changed.", file)));
    }
    std::fs::write(&file, include_str!("new.astc").replace("NewAgent", name)).map_err(|e| (1, format!("Couldn't make {}: {}.", file, e)))?;
    println!("Made {}. Try: astac test {}", file, file);
    Ok(())
}

fn run(o: &Opts) -> Out {
    let (file, src) = the_file(o, "run")?;
    let u = load(&file, &src).map_err(|m| (1, m))?;
    go_run(o, &u, false)
}

fn start(o: &Opts) -> Out {
    let name = the_name(o, "start")?;
    let fs = Fs::Disk(o.folder.clone());
    let src = workshop::program_of(&fs, &name, workshop::version(&fs, &name)).ok_or((1, "That program can't be read.".to_string()))?;
    let u = program::load(&name, &src, &program::no_files).map_err(|r| (1, r.text()))?;
    go_run(o, &u, true)
}

fn go_run(o: &Opts, u: &Unit, installed: bool) -> Out {
    let target = pick_agent(&u.prog, o.agent.as_deref()).map_err(|m| (1, m))?;
    if !o.folder.is_dir() {
        return Err((2, format!("The folder {} doesn't exist.", o.folder.display())));
    }
    if let Some(a) = target {
        let uses = if a.uses.is_empty() { "nothing outside itself".to_string() } else { a.uses.iter().map(|u| u.0.as_str()).collect::<Vec<_>>().join(", ") };
        let limit = a.spend_limit.map(|l| format!(" · limit {} per run", interp::money(l.0))).unwrap_or_default();
        println!("▸ {} · can use {}{} · folder {}\n", a.name, uses, limit, o.folder.display());
    }
    let approver = o.answer.map(Approver::All).unwrap_or(Approver::Person);
    let mut rt = Runtime::new(&u.prog, target, approver, o.folder.clone());
    rt.installed = installed;
    rt.model_command = o.model.clone();
    rt.rules = kept_rules(&o.folder)?.map(std::rc::Rc::new);
    let args = rt.give(&o.give).map_err(|m| (2, m))?;
    let result = rt.run_with(args);
    if let Ok(v) = &result {
        if *v != interp::Val::Nothing {
            println!("{}", interp::calm(&v.to_string()));
        }
    }
    print_receipts(&rt.receipts);
    if let Some(p) = &o.receipts {
        if let Err(e) = std::fs::write(p, receipts_json(&rt.receipts)) {
            eprintln!("Couldn't save the receipts to {}: {}.", p, e);
        }
    }
    if let (true, Some(a)) = (installed, target) {
        let rs = std::mem::take(&mut rt.receipts);
        if let Err(e) = workshop::remember_run(&mut rt.fs, &a.name, &interp::now_utc().0, &rs) {
            eprintln!("Couldn't keep the receipts: {}.", e);
        }
        if let Err(d) = &result {
            let (day, time) = interp::now_utc();
            let _ = workshop::remember_stop(&mut rt.fs, &a.name, &day, &time, d.line(&u.sources));
        }
    }
    result.map(|_| ()).map_err(|d| (1, format!("\n{}", render_runtime(&u.sources, &d))))
}

fn yes(o: &Opts, q: &str) -> bool {
    o.answer.unwrap_or_else(|| {
        use std::io::{BufRead, Write};
        print!("{} [y/N] ", q);
        let _ = std::io::stdout().flush();
        let mut l = String::new();
        let _ = std::io::stdin().lock().read_line(&mut l);
        matches!(l.trim().to_lowercase().as_str(), "y" | "yes")
    })
}

fn install(o: &Opts) -> Out {
    let (file, src) = the_file(o, "install")?;
    let whole = program::bundle(&file, &src, &beside(&file)).map_err(|r| (1, r.text()))?;
    put_in(o, &whole, o.why.as_deref().unwrap_or("Installed by hand"))
}

fn add(o: &Opts) -> Out {
    let (file, src) = the_file(o, "add")?;
    let u = load(&file, &src).map_err(|m| (1, m))?;
    let bad = run_tests(&u.prog, 0).into_iter().filter(|t| t.problem.is_some()).count();
    if bad > 0 {
        return Err((1, format!("{} of its tests failed, so nothing was added. See: astac test {}", bad, file)));
    }
    // What it imports goes first, so whoever writes an agent here finds that too.
    let mut left = program::carried(&program::whole(&file, &src, &beside(&file)).map_err(|r| (1, r.text()))?);
    let mut fs = Fs::Disk(o.folder.clone());
    while !left.is_empty() {
        let n = left.len();
        let mut why = String::new();
        left.retain(|(n, t)| workshop::add_package(&mut fs, t).map_err(|m| why = format!("It needs {}. {}", n, m)).is_err());
        if left.len() == n {
            return Err((1, why));
        }
    }
    let id = workshop::add_package(&mut fs, &src).map_err(|m| (1, m))?;
    println!("Added {}. Use it with: import \"{}\"", id, id);
    Ok(())
}

fn put_in(o: &Opts, src: &str, why: &str) -> Out {
    if !o.folder.is_dir() {
        return Err((2, format!("The folder {} doesn't exist.", o.folder.display())));
    }
    let mut fs = Fs::Disk(o.folder.clone());
    let c = workshop::consider(&fs, src, 0, true).map_err(|m| (1, format!("This can't be installed. {}", m)))?;
    print!("{}", c.now.text());
    if c.old.is_some() {
        println!("  New since the installed version: {}.", if c.more.is_empty() { "nothing it can do".into() } else { c.more.join("; ") });
        for d in &c.dropped {
            println!("  Checks less than before: {}", d);
        }
    }
    if !yes(o, &format!("\nInstall {}?", c.now.name)) {
        println!("Nothing was installed.");
        return Ok(());
    }
    let (n, v) = workshop::install_by_person(&mut fs, src, &interp::now_utc().0, why).map_err(|m| (1, m))?;
    println!("Installed {} version {}. Start it with: astac start {}", n, v, n);
    Ok(())
}

fn history(o: &Opts) -> Out {
    let name = the_name(o, "history")?;
    let fs = Fs::Disk(o.folder.clone());
    let now = format!("v{}", workshop::version(&fs, &name));
    for h in workshop::history(&fs, &name) {
        let g = |i: usize| h.get(i).cloned().unwrap_or_default();
        println!("{:<4} {}  {:<10} {}{}", g(0), g(1), g(2), g(3), if g(0) == now { "  (now)" } else { "" });
    }
    Ok(())
}

fn receipts_cmd(o: &Opts) -> Out {
    let name = the_name(o, "receipts")?;
    let kept = workshop::receipts(&Fs::Disk(o.folder.clone()), &name);
    for l in kept.lines() {
        let f: Vec<&str> = seal::parts(l).0.split('\t').collect();
        let g = |i: usize| interp::calm(f.get(i).copied().unwrap_or(""));
        println!("{} {}  {:<10} {:<16} {}  {}", g(0), g(1), g(2), g(3), g(4), g(5));
    }
    match seal::look(&kept) {
        seal::Found::Changed(1) if seal::parts(kept.lines().next().unwrap_or("")).1.is_none() => return Err((1, "One of the oldest receipts was changed, added or taken out, or the first one after them.".into())),
        seal::Found::Changed(n) => return Err((1, format!("Receipt {} isn't as it was written, or one before it is missing. Nothing from there on can be relied on.", n))),
        seal::Found::Whole { all: 0, .. } => println!("It hasn't done anything yet."),
        seal::Found::Whole { last: None, .. } => println!("\nThese were written before receipts had fingerprints, so a change to them can't be seen. The next run starts them."),
        seal::Found::Whole { all, last: Some(m), .. } => println!("\nAll {} fit together. The last fingerprint is {}", all, m),
    }
    if let Some(m) = &o.since {
        if !seal::has(&kept, m) {
            return Err((1, "That fingerprint isn't in there. These receipts were changed since you kept it, or it's from another agent.".into()));
        }
        println!("The fingerprint you kept is in there, so everything up to it is as it was.");
    }
    Ok(())
}

fn restore(o: &Opts) -> Out {
    let name = the_name(o, "restore")?;
    let v: usize = o.words.get(1).and_then(|s| s.trim_start_matches('v').parse().ok()).ok_or((2, format!("Which version? See: astac history {}", name)))?;
    let src = workshop::program_of(&Fs::Disk(o.folder.clone()), &name, v).ok_or((1, format!("{} has no version {}.", name, v)))?;
    put_in(o, &src, &format!("Went back to version {}", v))
}

fn allow_cmd(o: &Opts) -> Out {
    let mut fs = Fs::Disk(o.folder.clone());
    if o.words.is_empty() {
        let all = allow::list(&fs);
        if all.is_empty() {
            println!("Nothing. Every payment asks you first.");
        }
        all.iter().for_each(|a| println!("{}.", a.words()));
        return Ok(());
    }
    let agent = the_name(o, "allow")?;
    let payee = o.words.get(1).ok_or((2, "Who may it pay? For example: astac allow Ledger Fly.io --each $50 --day $100".to_string()))?;
    let amount = |v: &Option<String>, what: &str| v.as_deref().and_then(interp::parse_money).filter(|c| *c > 0).ok_or((2, format!("{} needs an amount, like {} $50. In a shell, put it in single quotes: '$50'.", what, what)));
    let (each, day) = (amount(&o.each, "--each")?, amount(&o.day, "--day")?);
    if day < each {
        return Err((2, "The amount for a day can't be less than the amount each time.".into()));
    }
    if payee.trim() != payee || payee.is_empty() || payee.chars().any(|c| c.is_control()) {
        return Err((2, "Write the payee exactly as the agent's payments name them.".into()));
    }
    let a = allow::Allowed { agent, payee: payee.clone(), each, day };
    if !yes(o, &format!("{}. Is that right?", a.words())) {
        println!("Nothing changed.");
        return Ok(());
    }
    println!("Done. Take it back with: astac disallow {} {}", a.agent, a.payee);
    allow::set(&mut fs, a).map_err(|e| (1, format!("Couldn't save it: {}.", e)))
}

/// The folder's rules. If they're there and can't be read, nothing runs: it can't be known what they said.
fn kept_rules(folder: &Path) -> Result<Option<Unit>, (u8, String)> {
    let at = folder.join(rules::FILE);
    // Only "there is no such file" means there are no rules. Not being allowed to look doesn't.
    if std::fs::symlink_metadata(&at).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return Ok(None);
    }
    let src = std::fs::read_to_string(&at).map_err(|e| (1, format!("This folder's rules can't be read, so nothing ran: {}.", e.to_string().to_lowercase())))?;
    rules::load(&src).map(Some).map_err(|r| (1, format!("This folder's rules can't be read, so nothing ran.\n\n{}", r.text())))
}

fn rules_cmd(o: &Opts) -> Out {
    let mut fs = Fs::Disk(o.folder.clone());
    let Some(what) = o.words.first() else {
        match kept_rules(&o.folder)? {
            Some(u) if o.json => println!("{}", rules::json(&u)),
            Some(u) => print!("{}", rules::text(&u)),
            None => println!("{}", if o.json { "[]" } else { "There are no rules here." }),
        }
        return Ok(());
    };
    if what == "off" {
        if yes(o, "Take every rule away?") {
            if fs.exists(rules::FILE) {
                fs.remove(rules::FILE).map_err(|e| (1, format!("Couldn't take them away: {}.", e)))?;
            }
            println!("There are no rules here now.");
        }
        return Ok(());
    }
    let src = read(what)?;
    let u = rules::load(&src).map_err(|r| (1, r.text()))?;
    print!("{}", rules::text(&u));
    if !yes(o, "\nHold every agent in this folder to these?") {
        println!("Nothing changed.");
        return Ok(());
    }
    fs.write(rules::FILE, &src).map_err(|e| (1, format!("Couldn't save them: {}.", e)))?;
    println!("Done. See them with: astac rules");
    Ok(())
}

fn disallow(o: &Opts) -> Out {
    let (Some(agent), Some(payee)) = (o.words.first(), o.words.get(1)) else {
        return Err((2, "Which agent and who? For example: astac disallow Ledger Fly.io".into()));
    };
    let mut fs = Fs::Disk(o.folder.clone());
    if !allow::list(&fs).iter().any(|a| a.agent == *agent && a.payee == *payee) {
        return Err((1, format!("{} wasn't allowed to pay {} without asking.", agent, payee)));
    }
    allow::set(&mut fs, allow::Allowed { agent: agent.clone(), payee: payee.clone(), each: 0, day: 0 }).map_err(|e| (1, format!("Couldn't save it: {}.", e)))?;
    println!("{} asks before paying {} again.", agent, payee);
    Ok(())
}

fn render_runtime(s: &Sources, d: &Diag) -> String {
    if d.span == diag::Span::default() {
        format!("stopped: {}\n", d.msg)
    } else {
        s.render(d, "stopped")
    }
}

fn fool_cmd(o: &Opts) -> Out {
    let whole = |f: &String| -> Result<String, (u8, String)> {
        let src = read(f)?;
        load(f, &src).map_err(|m| (1, m))?;
        program::whole(f, &src, &beside(f)).map_err(|r| (1, r.text()))
    };
    let (new, old) = (whole(&the_file(o, "fool")?.0)?, o.words.get(1).map(whole).transpose()?);
    let t = interp::fool::in_tests(&new, old.as_deref(), false);
    if o.json {
        println!("{}", interp::fool::json(&t));
    } else if t.times == 0 {
        println!("Its tests hand it nothing a stranger could have written, so there was nothing to change.");
    } else {
        println!("{}", interp::calm(interp::fool::words(&t, old.as_ref().map(|_| None)).trim()));
    }
    if t.worse.is_empty() { Ok(()) } else { Err((1, String::new())) }
}

fn rehearse_cmd(o: &Opts) -> Result<(), (u8, String)> {
    let (Some(file), Some(runs)) = (o.words.first(), o.words.get(1)) else {
        return Err((2, "Say which program, and the file its runs are in: astac rehearse agent.astc runs.jsonl".into()));
    };
    let read = |p: &String| std::fs::read_to_string(p).map_err(|e| (2, format!("Couldn't read {}: {}.", p, e)));
    let src = read(file)?;
    program::load(file, &src, &program::no_files).map_err(|r| (1, r.text()))?;
    let runs: Vec<json::Json> = read(runs)?.lines().filter(|l| !l.trim().is_empty()).enumerate()
        .map(|(i, l)| json::Json::parse(l).ok_or((2, format!("Line {} of the runs isn't JSON.", i + 1)))).collect::<Result<_, _>>()?;
    let r = interp::rehearse::rehearse(&src, &runs, None);
    if o.json {
        println!("{}", r.json());
        return Ok(());
    }
    println!("{}", r.text());
    for (i, x) in r.runs.iter().enumerate().filter(|x| x.1.verdict != interp::rehearse::Verdict::Same) {
        println!("\nRun {}: {}", i + 1, x.verdict.word());
        x.lines.iter().for_each(|l| println!("  {}", l.replace('\n', "\n    ")));
    }
    Ok(())
}
