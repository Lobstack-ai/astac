// Astac for LobstackOS's browser preview: check and run a program and hand back JSON.
// Built with: cargo build --lib --release --target wasm32-unknown-unknown
#![allow(dead_code)]
mod ast;
mod check;
mod diag;
mod interp;
mod lexer;
mod parser;
mod vfs;

use diag::{Diag, Sources};
use interp::{Approver, Runtime};
use std::path::PathBuf;

const PRELUDE: &str = include_str!("prelude.astac");

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn problem(src: &str, d: &Diag, kind: &str) -> String {
    let (line, col, end) = if d.span.file == 1 && d.span != diag::Span::default() {
        let start = d.span.start.min(src.len());
        let ls = src[..start].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let le = src[start..].find('\n').map(|p| p + start).unwrap_or(src.len());
        let e = d.span.end.min(le).max(start + 1).min(src.len());
        let col = src[ls..start].chars().count() + 1;
        (src[..start].matches('\n').count() + 1, col, col + src[start..e].chars().count().max(1))
    } else {
        (0, 0, 0)
    };
    format!("{{\"kind\":{},\"line\":{},\"col\":{},\"end\":{},\"msg\":{},\"help\":{}}}", esc(kind), line, col, end, esc(&d.msg),
        d.help.as_ref().map(|h| esc(h)).unwrap_or("null".into()))
}

/// Check, then (if asked) run. Answers are "y"/"n" characters for the asks so far.
fn go(src: &str, run: bool, answers: &str, day: &str, time: &str, agent: &str, files: &[(String, String)]) -> String {
    let sources = Sources { files: vec![("<LobstackOS>".into(), PRELUDE.into()), ("program.astac".into(), src.into())] };
    let _ = &sources;
    let system = match parser::parse(PRELUDE, 0) { Ok(p) => p, Err(d) => return format!("{{\"ok\":false,\"problems\":[{}]}}", problem(src, &d, "error")) };
    let prog = match parser::parse(src, 1) { Ok(p) => p, Err(d) => return format!("{{\"ok\":false,\"problems\":[{}]}}", problem(src, &d, "error")) };
    let mut c = check::Checker::new();
    let errs = c.check(&system, &prog);
    let agents: Vec<String> = prog.agents.iter().map(|a| {
        let uses: Vec<String> = a.uses.iter().map(|u| esc(&u.0)).collect();
        let sites: Vec<String> = a.sites.iter().map(|s| esc(&s.0)).collect();
        format!("{{\"name\":{},\"uses\":[{}],\"sites\":[{}],\"runs\":{},\"limit\":{}}}", esc(&a.name), uses.join(","), sites.join(","),
            a.runs.as_ref().map(|r| esc(&r.0)).unwrap_or("null".into()),
            a.spend_limit.map(|l| esc(&interp::money(l.0))).unwrap_or("null".into()))
    }).collect();
    if !errs.is_empty() {
        let ps: Vec<String> = errs.iter().map(|d| problem(src, d, "error")).collect();
        return format!("{{\"ok\":false,\"agents\":[{}],\"problems\":[{}]}}", agents.join(","), ps.join(","));
    }
    if !run {
        return format!("{{\"ok\":true,\"agents\":[{}],\"problems\":[]}}", agents.join(","));
    }
    let target = if agent.is_empty() {
        match prog.agents.len() {
            0 if prog.fns.iter().any(|f| f.name == "main") => None,
            0 => return "{\"ok\":false,\"problems\":[{\"kind\":\"error\",\"line\":0,\"col\":0,\"end\":0,\"msg\":\"This file has no agent and no fn main(), so there's nothing to run.\",\"help\":null}]}".into(),
            _ => Some(&prog.agents[0]),
        }
    } else {
        prog.agents.iter().find(|a| a.name == agent)
    };
    vfs::reset();
    for (p, s) in files { let _ = vfs::write(&PathBuf::from(p), s); }
    let ans: Vec<bool> = answers.chars().filter(|c| *c == 'y' || *c == 'n').map(|c| c == 'y').collect();
    let mut rt = Runtime::new(&prog, target, Approver::Pause(ans), PathBuf::new());
    rt.echo = false;
    rt.fixed_clock(day, time);
    let result = rt.run_main();
    let out: Vec<String> = rt.out.iter().map(|s| esc(s)).collect();
    let rs: Vec<String> = rt.receipts.iter().map(|r| format!("{{\"time\":{},\"who\":{},\"action\":{},\"detail\":{},\"status\":{}}}",
        esc(&r.time), esc(&r.who), esc(&r.action), esc(&r.detail), esc(r.status.label()))).collect();
    let fs: Vec<String> = vfs::dump().iter().map(|(p, s)| format!("[{},{}]", esc(&p.to_string_lossy()), esc(s))).collect();
    let (stopped, waiting) = match &result {
        Ok(()) => ("null".to_string(), "null".to_string()),
        Err(d) if d.msg == interp::WAITING => ("null".to_string(), esc(rt.waiting.as_deref().unwrap_or(""))),
        Err(d) => (problem(src, d, "stopped"), "null".to_string()),
    };
    format!("{{\"ok\":true,\"ran\":true,\"agents\":[{}],\"problems\":[],\"who\":{},\"out\":[{}],\"receipts\":[{}],\"waiting\":{},\"stopped\":{},\"files\":[{}]}}",
        agents.join(","), esc(rt.agent.as_deref().unwrap_or("This program")), out.join(","), rs.join(","), waiting, stopped, fs.join(","))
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

/// Input: fields split by \x01 — mode ("check"/"run"), source, answers, day, time, agent, then path\x02content pairs.
#[unsafe(no_mangle)]
pub extern "C" fn lob_call(p: *const u8, n: usize) -> *const u8 {
    let input = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, n)) };
    let f: Vec<&str> = input.split('\x01').collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("");
    let files: Vec<(String, String)> = f.iter().skip(6).filter_map(|x| x.split_once('\x02')).map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let r = std::panic::catch_unwind(|| go(g(1), g(0) == "run", g(2), g(3), g(4), g(5), &files))
        .unwrap_or_else(|_| "{\"ok\":false,\"problems\":[{\"kind\":\"error\",\"line\":0,\"col\":0,\"end\":0,\"msg\":\"Astac hit a problem inside itself. Nothing was changed.\",\"help\":null}]}".into());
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
