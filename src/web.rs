// Astac for LobstackOS's browser preview: check and run a program and hand back JSON.
// Built with: cargo build --lib --release --target wasm32-unknown-unknown
#![allow(dead_code)]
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
mod trace;
mod seal;
mod vfs;

use interp::{run_tests, Approver, Runtime};
use json::q;
use vfs::Fs;

fn oops(msg: &str) -> String {
    format!("{{\"ok\":false,\"problems\":[{{\"kind\":\"error\",\"line\":0,\"col\":0,\"end\":0,\"msg\":{},\"help\":null}}]}}", q(msg))
}

/// mode: "check", "run", "debug", "test", "explain" or "guide". "debug" is "run" that also says every line it went through. Answers are "y"/"n" for the asks so far.
fn go(mode: &str, src: &str, answers: &str, day: &str, time: &str, agent: &str, files: &[(String, String)]) -> String {
    if mode == "guide" {
        // With the packages in `files`, how to use those too.
        return format!("{{\"ok\":true,\"guide\":{}}}", q(&if src == "rules" { program::RULES_GUIDE.to_string() } else { interp::workshop::guide(&Fs::Mem(files.iter().cloned().collect(), 0)) }));
    }
    // A name starting with give: is something the agent needs, not a file.
    let (give, files): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|f| f.0.starts_with("give:"));
    let give: Vec<(String, String)> = give.into_iter().map(|(k, v)| (k[5..].to_string(), v)).collect();
    let find = |p: &str| files.iter().find(|f| f.0 == p || (p.starts_with("packages/") && f.0.strip_prefix(".astac/") == Some(p))).map(|f| f.1.clone()).ok_or(format!("Couldn't find \"{}\".", p));
    let u = match program::load("program.astc", src, &find) {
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
        "run" | "debug" => {}
        _ => return format!("{{\"ok\":true,\"agents\":[{}],\"problems\":[]}}", agents),
    }
    if target.is_none() && !prog.fns.iter().any(|f| f.name == "main") {
        return oops("This file has no agent and no fn main(), so there's nothing to run.");
    }
    let ans: Vec<bool> = answers.chars().filter(|c| *c == 'y' || *c == 'n').map(|c| c == 'y').collect();
    let mut rt = Runtime::new(prog, target, Approver::Pause(ans), Fs::Mem(files.iter().cloned().collect(), 0));
    rt.echo = false;
    rt.trace = (mode == "debug").then(trace::Trace::default);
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
    format!("{{\"ok\":true,\"ran\":true,\"agents\":[{}],\"problems\":[],\"who\":{},\"out\":{},\"receipts\":[{}],\"gave\":{},\"waiting\":{},\"asker\":{},\"acts\":{},\"allActs\":{},\"stops\":{},\"allows\":{},\"stopped\":{},\"files\":[{}]{}}}",
        agents, q(rt.agent.as_deref().unwrap_or("This program")), json::list(&rt.out), rs.join(","), gave, waiting, json::maybe(rt.waiting_who.as_deref()), json::list(&rt.waiting_acts.iter().map(|a| a.words()).collect::<Vec<_>>()), rt.waiting_all, json::maybe(rt.waiting_stops.as_deref()), json::list(&rt.waiting_allows), stopped, fs.join(","),
        rt.trace.as_ref().map(|t| format!(",\"trace\":{}", t.json(&u.sources))).unwrap_or_default())
}

/// Which parts of an act the program didn't write itself, and where they came from.
fn came(a: &interp::live::Act) -> String {
    let from = a.came().iter().map(|c| format!("{{\"what\":{},\"words\":{},\"decides\":{}}}", q(&c.what), q(&c.words), c.decides)).collect::<Vec<_>>().join(",");
    format!("[{}]", from)
}

fn act_said(a: &interp::live::Act) -> String {
    format!("{{\"act\":{},\"words\":{},\"from\":{}}}", interp::live::act_json(a), q(&a.words()), came(a))
}

/// What a paused run is waiting for, as the outside reads it.
fn wanted(rt: &Runtime, w: &interp::live::Want) -> String {
    match w {
        interp::live::Want::Do(a) => format!("\"state\":\"do\",\"want\":{},\"words\":{},\"permanent\":{},\"agent\":{},\"from\":{}", interp::live::act_json(a), q(&a.words()),
            a.what.split_once('.').is_some_and(|(c, o)| rt.is_permanent(c, o)), json::maybe(rt.agent.as_deref()), came(a)),
        interp::live::Want::Ask => format!("\"state\":\"ask\",\"ask\":{},\"own\":{},\"agent\":{},\"allows\":{},\"acts\":[{}],\"all\":{},\"stops\":{}", q(rt.waiting.as_deref().unwrap_or("")), rt.waiting_own,
            json::maybe(rt.waiting_who.as_deref()), json::list(&rt.waiting_allows),
            rt.waiting_acts.iter().map(act_said).collect::<Vec<_>>().join(","), rt.waiting_all, json::maybe(rt.waiting_stops.as_deref())),
        interp::live::Want::AskList => format!("\"state\":\"asks\",\"agent\":{},\"asks\":[{}]", json::maybe(rt.waiting_who.as_deref()),
            rt.waiting_list.iter().map(|x| format!("{{\"ask\":{},\"allows\":{},\"acts\":[{}],\"all\":{},\"stops\":{}}}", q(&x.ask), json::list(&x.allows), x.acts.iter().map(act_said).collect::<Vec<_>>().join(","), x.all, json::maybe(x.stops.as_deref()))).collect::<Vec<_>>().join(",")),
    }
}

/// What a run has printed and done since the outside was last told, and its files when they changed.
fn news(rt: &mut Runtime) -> String {
    let (out, rec, files) = rt.live.as_ref().map(|l| l.told).unwrap_or_default();
    let rs: Vec<String> = rt.receipts[rec..].iter().map(|r| format!("{{\"who\":{},\"action\":{},\"detail\":{},\"status\":{}}}", q(&r.who), q(&r.action), q(&r.detail), q(r.status.label()))).collect();
    let mut s = format!("\"out\":{},\"receipts\":[{}]", json::list(&rt.out[out..]), rs.join(","));
    let now = rt.fs.changes();
    if files != Some(now) {
        let fs: Vec<String> = rt.fs.dump().iter().map(|(p, s)| format!("[{},{}]", q(p), q(s))).collect();
        s.push_str(&format!(",\"files\":[{}]", fs.join(",")));
    }
    let told = (rt.out.len(), rt.receipts.len(), Some(now));
    if let Some(l) = rt.live.as_mut().filter(|l| l.host.is_some()) {
        l.told = told;
    }
    s
}

#[cfg(feature = "host")]
#[link(wasm_import_module = "astac")]
unsafe extern "C" {
    /// Given what's wanted, waits, and gives back where the answer is: its address and its length.
    fn outside(p: *const u8, n: usize) -> u64;
}

#[cfg(feature = "host")]
fn ask_outside(rt: &mut Runtime, w: &interp::live::Want) -> json::Json {
    let s = format!("{{\"ok\":true,{},{}}}", wanted(rt, w), news(rt));
    to_outside(&s)
}

#[cfg(feature = "host")]
fn to_outside(s: &str) -> json::Json {
    // The outside puts the answer in memory it got from lob_alloc, so it's ours to give back.
    let text = unsafe {
        let r = outside(s.as_ptr(), s.len());
        let (p, n) = ((r >> 32) as usize as *mut u8, (r & 0xffff_ffff) as usize);
        let t = String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned();
        lob_free(p, n);
        t
    };
    json::Json::parse(&text).unwrap_or(json::Json::Null)
}

/// A run whose outside is real. Takes JSON, because what comes back from the outside can hold any character at all.
///   { source, day, time, give: {name: words}, journal: […], files: [[path, text], …], lists: true }
/// `lists`: the outside can show several questions on one card.
/// `files` is only what LobstackOS keeps for agents (.astac/…).
/// As "step", it stops at the first thing it wants and has to be started over with the answer.
/// As "live", it asks through `outside`, waits, and comes back only when it's finished.
fn step(input: &str, host: Option<interp::live::Host>) -> String {
    let Some(i) = json::Json::parse(input) else { return oops("That isn't JSON.") };
    let s = |k: &str| i.get(k).str().unwrap_or("").to_string();
    let src = s("source");
    let u = match program::load("program.astc", &src, &program::no_files) {
        Ok(u) => u,
        Err(r) => return format!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(",")),
    };
    let target = match explain::lead(&u.prog) {
        Ok(Some(a)) => a,
        _ => return oops("Only a program with one agent to start from can run for real."),
    };
    let files = i.get("files").list().iter().filter_map(|f| Some((f.list().first()?.str()?.to_string(), f.list().get(1)?.str()?.to_string()))).collect();
    let mut rt = Runtime::new(&u.prog, Some(target), Approver::All(false), Fs::Mem(files, 0));
    rt.echo = false;
    rt.installed = true;
    rt.fixed_clock(&s("day"), &s("time"));
    rt.live = Some(interp::live::Live { journal: i.get("journal").list().to_vec(), host, lists: *i.get("lists") == json::Json::Bool(true), ..Default::default() });
    let give: Vec<(String, String)> = if let json::Json::Map(m) = i.get("give") { m.iter().filter_map(|(k, v)| Some((k.clone(), v.str()?.to_string()))).collect() } else { vec![] };
    let args = match rt.give(&give) {
        Ok(a) => a,
        Err(m) => return oops(&m),
    };
    let result = rt.run_with(args);
    let want = rt.live.as_mut().and_then(|l| l.want.take());
    let state = match (&result, want) {
        (Err(d), Some(w)) if d.msg == interp::WAITING => wanted(&rt, &w),
        (Ok(interp::Val::Nothing), _) => "\"state\":\"done\",\"gave\":null".into(),
        (Ok(v), _) => format!("\"state\":\"done\",\"gave\":{}", q(&v.to_string())),
        (Err(d), _) => format!("\"state\":\"stopped\",\"problem\":{}", d.json_as(&u.sources, "stopped")),
    };
    format!("{{\"ok\":true,{},{}}}", state, news(&mut rt))
}

/// Looks at a program somebody wants to install, by the same rules as `astac install`.
/// `read`: how many things the person said no to `by` looked at first.
///   { source, files, by, why }  →  the question to ask, and with `install: true` the files after.
/// `kept`: it's the program of an installed agent, looked at again, so the packages in it were let in already.
fn install(input: &str) -> String {
    let Some(i) = json::Json::parse(input) else { return oops("That isn't JSON.") };
    let s = |k: &str| i.get(k).str().unwrap_or("").to_string();
    let mut fs = Fs::Mem(i.get("files").list().iter().filter_map(|f| Some((f.list().first()?.str()?.to_string(), f.list().get(1)?.str()?.to_string()))).collect(), 0);
    let c = match interp::workshop::consider(&fs, &s("source"), 0, *i.get("kept") == json::Json::Bool(true)) {
        Ok(c) => c,
        Err(m) => return oops(&m),
    };
    let tried = interp::fool::in_tests(&c.source, c.old.as_ref().map(|o| o.2.as_str()), false);
    let ask = interp::workshop::question(&c, &c.source, &s("by"), &s("why"), if let json::Json::Num(n) = i.get("read") { *n as usize } else { 0 }, &tried);
    if *i.get("install") == json::Json::Bool(true) {
        if let Err(m) = interp::workshop::keep(&mut fs, &c.now.name, &c.source, &s("day"), &s("by"), &s("why")) {
            return oops(&m.to_string());
        }
    }
    let files: Vec<String> = fs.dump().iter().map(|(p, s)| format!("[{},{}]", q(p), q(s))).collect();
    format!("{{\"ok\":true,\"agent\":{},\"more\":{},\"dropped\":{},\"keep\":[{}],\"fooled\":{},\"new\":{},\"question\":{},\"source\":{},\"files\":[{}]}}", c.now.json(), json::list(&c.more), json::list(&c.dropped), c.keep.iter().map(|(w, k)| format!("{{\"check\":{},\"name\":{},\"code\":{}}}", q(w), q(&k.name), q(&k.code))).collect::<Vec<_>>().join(","), interp::fool::json(&tried), c.old.is_none(), q(&ask), q(&c.source), files.join(","))
}

/// Tries a program on kept runs, newest first, and says how it would have gone.
///   { source, runs: [{ source, day, time, give, files, journal }, …], ask }
/// With `ask`, a question for the model that the record can't answer goes to the outside.
fn rehearse(input: &str) -> String {
    let Some(i) = json::Json::parse(input) else { return oops("That isn't JSON.") };
    let src = i.get("source").str().unwrap_or("");
    if let Err(r) = program::load("program.astc", src, &program::no_files) {
        return format!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(","));
    }
    #[cfg(feature = "host")]
    let model = (*i.get("ask") == json::Json::Bool(true)).then_some(ask_model as fn(&str, &str) -> Option<String>);
    #[cfg(not(feature = "host"))]
    let model = None;
    interp::rehearse::rehearse(src, i.get("runs").list(), model).json()
}

#[cfg(feature = "host")]
fn ask_model(question: &str, about: &str) -> Option<String> {
    let j = to_outside(&format!("{{\"ok\":true,\"state\":\"model\",\"question\":{},\"about\":{}}}", q(question), q(about)));
    j.str().map(|s| s.to_string())
}

/// The program laid out the usual way: { ok, source }.
fn laid_out(src: &str) -> String {
    match format::format(src) {
        Ok(s) => format!("{{\"ok\":true,\"source\":{}}}", q(&s)),
        Err(d) => format!("{{\"ok\":false,\"problems\":[{}]}}", d.json(&diag::Sources { files: vec![(String::new(), String::new()), ("program.astc".into(), src.replace("\r\n", "\n"))] })),
    }
}

/// A workspace's rules.
///   { source }                                        what each one says, or what's wrong with them
///   { source, acts: [{ do, args, with, who, day, time }, …] }   what they say about each of these
fn rules(input: &str) -> String {
    use interp::rules::{act_of, json as words, judge, load, Say};
    let Some(i) = json::Json::parse(input) else { return oops("That isn't JSON.") };
    let u = match load(i.get("source").str().unwrap_or("")) {
        Ok(u) => u,
        Err(r) => return format!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(",")),
    };
    let said: Vec<String> = i.get("acts").list().iter().map(|j| {
        let s = |k: &str| j.get(k).str().unwrap_or("");
        let say = match act_of(j) {
            Some((a, app)) => judge(&u, &a, app, s("who"), s("day"), s("time")),
            // It isn't anything the rules can read, so nobody can say they allow it.
            None => Say::Refuse(u.prog.rules[0].name.clone(), true),
        };
        match say {
            Say::Fine => "{\"say\":\"fine\"}".into(),
            Say::Ask(r) => format!("{{\"say\":\"ask\",\"rule\":{}}}", q(&r)),
            Say::Refuse(r, broken) => format!("{{\"say\":\"refuse\",\"rule\":{},\"broken\":{},\"why\":{}}}", q(&r), broken, q(&interp::rules::why(&r, broken))),
        }
    }).collect();
    format!("{{\"ok\":true,\"rules\":{},\"said\":[{}]}}", words(&u), said.join(","))
}

/// What the Store says about something somebody wants to publish: all of it read from the code.
///   { source, files, old }   `files` are the packages there are, `old` the version that's in the Store now
fn listing(input: &str) -> String {
    let Some(i) = json::Json::parse(input) else { return oops("That isn't JSON.") };
    let s = |k: &str| i.get(k).str().unwrap_or("");
    let shelf: std::collections::BTreeMap<String, String> = i.get("files").list().iter().filter_map(|p| Some((p.list().first()?.str()?.to_string(), p.list().get(1)?.str()?.to_string())))
        .filter(|(p, _)| p.starts_with(".astac/packages/")).collect();
    let mut fs = Fs::Mem(shelf, 0);
    let (src, old) = (s("source"), s("old"));
    // Its own mistakes first, whatever it turns out to be.
    if let Err(r) = program::load("program.astc", src, &interp::workshop::finder(&fs)) {
        return format!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(","));
    }
    if let Some(id) = packages::own_id(src) {
        return package_listing(&fs, &id, src, old);
    }
    if !old.is_empty() {
        // Set down as it was put there, so the new one is held to it the way an installed agent's is.
        let name = match program::load("old.astc", old, &program::no_files).map(|u| explain::lead(&u.prog).ok().flatten().map(|a| a.name.clone())) {
            Ok(Some(n)) => n,
            _ => return oops("The version in the Store can't be read."),
        };
        if interp::workshop::keep(&mut fs, &name, old, "", "", "").is_err() {
            return oops("The version in the Store can't be read.");
        }
    }
    let c = match interp::workshop::consider(&fs, src, 0, false) {
        Ok(c) => c,
        Err(m) => return oops(&m),
    };
    if !old.is_empty() && c.old.is_none() {
        return oops(&format!("The version in the Store has another agent in it. This one is called {}.", c.now.name));
    }
    let new: Vec<String> = c.old.as_ref().map(|_| c.more.clone()).unwrap_or_default();
    let held = c.held.as_ref().map(|h| format!("{{\"fails\":{},\"changed\":{},\"tests\":{}}}", json::maybe(h.fails.as_deref()), json::list(&h.softer.changed), json::list(&h.softer.tests))).unwrap_or("null".into());
    format!("{{\"ok\":true,\"kind\":\"agent\",\"id\":{},\"source\":{},\"agent\":{},\"tests\":{},\"more\":{},\"dropped\":{},\"held\":{}}}", q(&c.now.name), q(&c.source), c.now.json(), c.now.tests, json::list(&new), json::list(&c.dropped), held)
}

fn package_listing(fs: &Fs, id: &str, src: &str, old: &str) -> String {
    use interp::workshop::finder;
    let refused = |r: program::Refused| format!("{{\"ok\":false,\"problems\":[{}]}}", r.problems.iter().map(|d| d.json(&r.sources)).collect::<Vec<_>>().join(","));
    let u = match program::package_ok(src, &finder(fs)).and_then(|_| program::load("package.astc", src, &finder(fs))) {
        Ok(u) => u,
        Err(r) => return refused(r),
    };
    let ts = run_tests(&u.prog, 0);
    if let Some((n, d)) = ts.iter().find_map(|t| t.problem.as_ref().map(|d| (&t.name, d))) {
        return oops(&format!("A test failed. \"{}\": {}", n, d.msg));
    }
    let (Some(text), Some(now)) = (packages::text_of(src), explain::package(src, &finder(fs))) else { return oops("This package can't be read.") };
    let was = explain::package(old, &finder(fs));
    if !old.is_empty() && was.is_none() {
        return oops("The version in the Store can't be read.");
    }
    let words = |p: &explain::Pack| -> Vec<String> { p.words() };
    let more: Vec<String> = was.map(|w| { let had = words(&w); words(&now).into_iter().filter(|x| !had.contains(x)).collect() }).unwrap_or_default();
    format!("{{\"ok\":true,\"kind\":\"package\",\"id\":{},\"source\":{},\"uses\":{},\"asksFirst\":{},\"can\":{},\"tests\":{},\"more\":{},\"imports\":{},\"held\":null}}", q(id), q(&text), json::list(&now.uses), json::list(&now.asks), json::list(&words(&now)), ts.len(), json::list(&more),
        json::list(&u.prog.packages.iter().map(|p| p.0.clone()).collect::<Vec<_>>()))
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

/// Input: fields split by \x01: mode ("check", "run", "debug", "test", "explain", "guide", "step"), source, answers, day, time, agent, then path\x02content pairs.
#[unsafe(no_mangle)]
pub extern "C" fn lob_call(p: *const u8, n: usize) -> *const u8 {
    let input = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, n)) };
    let f: Vec<&str> = input.split('\x01').collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("");
    let files: Vec<(String, String)> = f.iter().skip(6).filter_map(|x| x.split_once('\x02')).map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let r = std::panic::catch_unwind(|| match g(0) {
        "step" => step(&input[5..], None),
        #[cfg(feature = "host")]
        "live" => step(&input[5..], Some(ask_outside)),
        "install" => install(&input[8..]),
        "rehearse" => rehearse(&input[9..]),
        "rules" => rules(&input[6..]),
        "listing" => listing(&input[8..]),
        "editor" => match json::Json::parse(&input[7..]) {
            Some(j) => editor::answer(&j, &program::no_files),
            None => oops("That isn't JSON."),
        },
        "format" => laid_out(&input[7..]),
        _ => go(g(0), g(1), g(2), g(3), g(4), g(5), &files),
    })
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
