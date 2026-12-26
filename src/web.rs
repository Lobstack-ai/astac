// Astac for LobstackOS's browser preview: check and run a program and hand back JSON.
// Built with: cargo build --lib --release --target wasm32-unknown-unknown
#![allow(dead_code)]
mod ast;
mod check;
mod diag;
mod explain;
mod interp;
mod json;
mod lexer;
mod parser;
mod program;
mod vfs;

use interp::{run_tests, Approver, Runtime};
use json::q;
use vfs::Fs;

fn oops(msg: &str) -> String {
    format!("{{\"ok\":false,\"problems\":[{{\"kind\":\"error\",\"line\":0,\"col\":0,\"end\":0,\"msg\":{},\"help\":null}}]}}", q(msg))
}

/// mode: "check", "run", "test", "explain" or "guide". Answers are "y"/"n" for the asks so far.
fn go(mode: &str, src: &str, answers: &str, day: &str, time: &str, agent: &str, files: &[(String, String)]) -> String {
    if mode == "guide" {
        return format!("{{\"ok\":true,\"guide\":{}}}", q(program::GUIDE));
    }
    // A name starting with give: is something the agent needs, not a file.
    let (give, files): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|f| f.0.starts_with("give:"));
    let give: Vec<(String, String)> = give.into_iter().map(|(k, v)| (k[5..].to_string(), v)).collect();
    let find = |p: &str| files.iter().find(|f| f.0 == p).map(|f| f.1.clone()).ok_or(format!("Couldn't find \"{}\".", p));
    let u = match program::load("program.astac", src, &find) {
        Ok(u) => u,
        Err(r) => return format!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(",")),
    };
    let prog = &u.prog;
    let agents: Vec<String> = prog.agents.iter().map(|a| explain::powers(prog, a).json()).collect();
    let agents = agents.join(",");
    let target = if agent.is_empty() {
        // Several agents and none is on a team: start the first, as before.
        explain::lead(prog).unwrap_or(prog.agents.first())
    } else {
        prog.agents.iter().find(|a| a.name == agent)
    };
    match mode {
        "test" => {
            let ts: Vec<String> = run_tests(prog, 0).iter().map(|t| format!("{{\"name\":{},\"ok\":{},\"problem\":{}}}", q(&t.name), t.problem.is_none(),
                t.problem.as_ref().map(|d| d.json_as(&u.sources, "failed")).unwrap_or("null".into()))).collect();
            return format!("{{\"ok\":true,\"agents\":[{}],\"problems\":[],\"tests\":[{}]}}", agents, ts.join(","));
        }
        "explain" => {
            let text = target.map(|a| explain::powers(prog, a).text()).unwrap_or_default();
            return format!("{{\"ok\":true,\"agents\":[{}],\"problems\":[],\"text\":{}}}", agents, q(&text));
        }
        "run" => {}
        _ => return format!("{{\"ok\":true,\"agents\":[{}],\"problems\":[]}}", agents),
    }
    if target.is_none() && !prog.fns.iter().any(|f| f.name == "main") {
        return oops("This file has no agent and no fn main(), so there's nothing to run.");
    }
    let ans: Vec<bool> = answers.chars().filter(|c| *c == 'y' || *c == 'n').map(|c| c == 'y').collect();
    let mut rt = Runtime::new(prog, target, Approver::Pause(ans), Fs::Mem(files.iter().cloned().collect()));
    rt.echo = false;
    rt.fixed_clock(day, time);
    let args = match rt.give(&give) {
        Ok(a) => a,
        Err(m) => return oops(&m),
    };
    let result = rt.run_with(args);
    let rs: Vec<String> = rt.receipts.iter().map(|r| format!("{{\"time\":{},\"who\":{},\"action\":{},\"detail\":{},\"status\":{}}}",
        q(&r.time), q(&r.who), q(&r.action), q(&r.detail), q(r.status.label()))).collect();
    let fs: Vec<String> = rt.fs.dump().iter().map(|(p, s)| format!("[{},{}]", q(p), q(s))).collect();
    let (gave, stopped, waiting) = match &result {
        Ok(interp::Val::Nothing) => ("null".to_string(), "null".to_string(), "null".to_string()),
        Ok(v) => (q(&v.to_string()), "null".to_string(), "null".to_string()),
        Err(d) if d.msg == interp::WAITING => ("null".to_string(), "null".to_string(), q(rt.waiting.as_deref().unwrap_or(""))),
        Err(d) => ("null".to_string(), d.json_as(&u.sources, "stopped"), "null".to_string()),
    };
    format!("{{\"ok\":true,\"ran\":true,\"agents\":[{}],\"problems\":[],\"who\":{},\"out\":{},\"receipts\":[{}],\"gave\":{},\"waiting\":{},\"asker\":{},\"allows\":{},\"stopped\":{},\"files\":[{}]}}",
        agents, q(rt.agent.as_deref().unwrap_or("This program")), json::list(&rt.out), rs.join(","), gave, waiting, json::maybe(rt.waiting_who.as_deref()), json::list(&rt.waiting_allows), stopped, fs.join(","))
}

static mut OUT: Vec<u8> = Vec::new();

#[unsafe(no_mangle)]
pub extern "C" fn lob_alloc(n: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(n);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[unsafe(no_mangle)]
pub extern "C" fn lob_free(p: *mut u8, n: usize) {
    unsafe { drop(Vec::from_raw_parts(p, 0, n)); }
}

/// Input: fields split by \x01: mode ("check", "run", "test", "explain", "guide"), source, answers, day, time, agent, then path\x02content pairs.
#[unsafe(no_mangle)]
pub extern "C" fn lob_call(p: *const u8, n: usize) -> *const u8 {
    let input = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, n)) };
    let f: Vec<&str> = input.split('\x01').collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("");
    let files: Vec<(String, String)> = f.iter().skip(6).filter_map(|x| x.split_once('\x02')).map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let r = std::panic::catch_unwind(|| go(g(0), g(1), g(2), g(3), g(4), g(5), &files))
        .unwrap_or_else(|_| oops("Astac hit a problem inside itself. Nothing was changed."));
    unsafe {
        let out = &mut *std::ptr::addr_of_mut!(OUT);
        *out = r.into_bytes();
        out.as_ptr()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lob_out_len() -> usize {
    unsafe { (*std::ptr::addr_of!(OUT)).len() }
}
