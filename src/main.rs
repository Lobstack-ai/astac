// astac: the Astac language for LobstackOS.
//
//   astac run  program.astac   check it, then run it
//   astac check program.astac  only check it

mod ast;
mod check;
mod diag;
mod interp;
mod lexer;
mod parser;
mod vfs;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::process::ExitCode;

use diag::{Diag, Sources};
use interp::{Approver, Receipt, Runtime};

pub const PRELUDE: &str = include_str!("prelude.astac");
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct Loaded {
    pub sources: Sources,
    pub system: ast::Program,
    pub prog: ast::Program,
}

/// Parse and check. On failure, returns the problems already written out.
pub fn load(name: &str, src: &str) -> Result<Loaded, String> {
    let sources = Sources { files: vec![("<LobstackOS>".into(), PRELUDE.into()), (name.into(), src.into())] };
    let system = parser::parse(PRELUDE, 0).map_err(|d| sources.render(&d, "error"))?;
    let prog = parser::parse(src, 1).map_err(|d| sources.render(&d, "error"))?;
    let mut c = check::Checker::new();
    let errs = c.check(&system, &prog);
    if !errs.is_empty() {
        let mut out = String::new();
        for d in &errs {
            out.push_str(&sources.render(d, "error"));
            out.push('\n');
        }
        out.push_str(&format!("{} problem{} found. Nothing ran.\n", errs.len(), if errs.len() == 1 { "" } else { "s" }));
        return Err(out);
    }
    Ok(Loaded { sources, system, prog })
}

pub fn pick_agent<'p>(prog: &'p ast::Program, want: Option<&str>) -> Result<Option<&'p ast::AgentDecl>, String> {
    if let Some(w) = want {
        return prog.agents.iter().find(|a| a.name == w).map(Some).ok_or_else(|| {
            format!("There's no agent called {} in this file. It has: {}.\n", w,
                prog.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))
        });
    }
    match prog.agents.len() {
        0 => {
            if prog.fns.iter().any(|f| f.name == "main") {
                Ok(None)
            } else {
                Err("This file has no agent and no fn main(), so there's nothing to run.\n".into())
            }
        }
        1 => Ok(Some(&prog.agents[0])),
        _ => Err(format!("This file has more than one agent. Pick one with --agent: {}.\n",
            prog.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))),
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
        let mut d: String = r.detail.chars().take(56).collect();
        if r.detail.chars().count() > 56 {
            d.pop();
            d.push('…');
        }
        println!("  {}  {:<10} {:<aw$}  {:<dw$}  {}", r.time, r.who, r.action, d, r.status.label(), aw = aw, dw = dw);
    }
}

fn receipts_json(rs: &[Receipt]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    let items: Vec<String> = rs
        .iter()
        .map(|r| format!("  {{\"time\": \"{}\", \"who\": \"{}\", \"action\": \"{}\", \"detail\": \"{}\", \"status\": \"{}\"}}",
            esc(&r.time), esc(&r.who), esc(&r.action), esc(&r.detail), r.status.label()))
        .collect();
    format!("[\n{}\n]\n", items.join(",\n"))
}

const HELP: &str = "Astac, the language of LobstackOS

Usage:
  astac run <file.astac> [options]   Check the program, then run it
  astac check <file.astac>           Only check it
  astac version

Options for run:
  --agent <Name>      Which agent to start, if the file has more than one
  --folder <dir>      The only folder the program may touch (default: here)
  --yes / --no        Answer every ask with yes or no, for scripted runs
  --receipts <file>   Also save the receipts as JSON
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        print!("{}", HELP);
        return ExitCode::SUCCESS;
    };
    match cmd.as_str() {
        "version" | "--version" | "-V" => {
            println!("astac {}", VERSION);
            return ExitCode::SUCCESS;
        }
        "help" | "--help" | "-h" => {
            print!("{}", HELP);
            return ExitCode::SUCCESS;
        }
        "run" | "check" => {}
        other => {
            eprintln!("astac doesn't know the command '{}'.\n\n{}", other, HELP);
            return ExitCode::from(2);
        }
    }
    let mut file = None;
    let mut agent = None;
    let mut folder = PathBuf::from(".");
    let mut approver = Approver::Person;
    let mut receipts_out = None;
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        let mut val = || {
            i += 1;
            args.get(i).cloned()
        };
        match a {
            "--agent" => agent = val(),
            "--folder" => folder = val().map(PathBuf::from).unwrap_or(folder),
            "--receipts" => receipts_out = val(),
            "--yes" => approver = Approver::All(true),
            "--no" => approver = Approver::All(false),
            _ if a.starts_with("--") => {
                eprintln!("Unknown option {}.\n\n{}", a, HELP);
                return ExitCode::from(2);
            }
            _ => file = Some(a.to_string()),
        }
        i += 1;
    }
    let Some(file) = file else {
        eprintln!("Which file? For example: astac {} hello.astac", cmd);
        return ExitCode::from(2);
    };
    let src = match std::fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Couldn't open {}: {}.", file, e.to_string().to_lowercase());
            return ExitCode::from(2);
        }
    };
    let loaded = match load(&file, &src) {
        Ok(l) => l,
        Err(msg) => {
            eprint!("{}", msg);
            return ExitCode::FAILURE;
        }
    };
    let target = match pick_agent(&loaded.prog, agent.as_deref()) {
        Ok(t) => t,
        Err(m) => {
            eprint!("{}", m);
            return ExitCode::FAILURE;
        }
    };
    if cmd == "check" {
        println!("{} looks good.", file);
        return ExitCode::SUCCESS;
    }
    if !folder.is_dir() {
        eprintln!("The folder {} doesn't exist.", folder.display());
        return ExitCode::from(2);
    }
    if let Some(a) = target {
        let uses = if a.uses.is_empty() { "nothing outside itself".to_string() } else { a.uses.iter().map(|u| u.0.as_str()).collect::<Vec<_>>().join(", ") };
        let limit = a.spend_limit.map(|l| format!(" · limit {} per run", interp::money(l.0))).unwrap_or_default();
        println!("▸ {} · can use {}{} · folder {}\n", a.name, uses, limit, folder.display());
    }
    let mut rt = Runtime::new(&loaded.prog, target, approver, folder);
    let result = rt.run_main();
    print_receipts(&rt.receipts);
    if let Some(p) = receipts_out {
        if let Err(e) = std::fs::write(&p, receipts_json(&rt.receipts)) {
            eprintln!("Couldn't save the receipts to {}: {}.", p, e);
        }
    }
    let _ = &loaded.system;
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(d) => {
            eprint!("\n{}", render_runtime(&loaded.sources, &d));
            ExitCode::FAILURE
        }
    }
}

fn render_runtime(s: &Sources, d: &Diag) -> String {
    if d.span == diag::Span::default() {
        format!("stopped: {}\n", d.msg)
    } else {
        s.render(d, "stopped")
    }
}
