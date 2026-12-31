// Where agents build and improve agents, and what they remember.
//
// An agent can improve how it works. It can never improve what it's allowed
// to touch. Every rule here serves that:
//
//   - A program that doesn't pass the checker is never installed, whoever wrote it.
//   - An agent changing itself can't gain anything: no new capability, website,
//     permanent action, limit or start time. A person does that by hand.
//   - An agent building others can only give them what its `builds` line says,
//     and never the workshop itself.
//   - A new version has to pass the tests the old one passed. The tests belong
//     to the person, so an agent can't pass by making them easier.
//   - Before anything is installed, LobstackOS asks in its own words, which it
//     works out from the code.
//   - Every version is kept, so any change can be put back.

use super::*;
use crate::packages;
use crate::program::{self, load, no_files, with_tests_of};
use crate::explain::{lead, powers, Powers};

const MAX_PROGRAM: usize = 200_000;
const MAX_NOTES: usize = 1_000_000;

fn t(s: impl Into<String>) -> Val {
    Val::Text(s.into(), OWN)
}

fn texts(v: &[String]) -> Val {
    Val::List(v.iter().map(|s| t(s.clone())).collect())
}

fn record(name: &str, fields: Vec<(&str, Val)>) -> Val {
    Val::Record(name.into(), fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn receipt_val(f: &[&str]) -> Val {
    let g = |i: usize| t(f.get(i).copied().unwrap_or(""));
    record("PastAction", vec![("day", g(0)), ("time", g(1)), ("who", g(2)), ("action", g(3)), ("detail", g(4)), ("status", g(5))])
}

pub(super) fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn pack(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t")
}

/// One note as it's kept: its name, its words, and where they came from.
fn note(l: &str) -> Option<(String, String, From)> {
    let mut f = l.split('\t');
    Some((unpack(f.next()?), unpack(f.next()?), f.next().map(|x| From::kept(&unpack(x))).unwrap_or_default()))
}

fn unpack(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            },
            (c, _) => out.push(c),
        }
    }
    out
}

/// How many lines aren't the same in both.
fn lines_changed(a: &str, b: &str) -> usize {
    let mut left: HashMap<&str, i64> = HashMap::new();
    a.lines().for_each(|l| *left.entry(l.trim()).or_insert(0) += 1);
    let mut added = 0;
    for l in b.lines() {
        match left.get_mut(l.trim()) {
            Some(n) if *n > 0 => *n -= 1,
            _ => added += 1,
        }
    }
    added.max(left.values().filter(|n| **n > 0).sum::<i64>() as usize)
}

fn dir(name: &str) -> String {
    format!(".astac/agents/{}", name)
}

/// The agents installed in a folder.
pub fn installed(fs: &Fs) -> Vec<String> {
    let mut v: Vec<String> = fs.names(".astac/agents").unwrap_or_default().into_iter().filter(|n| version(fs, n) > 0).collect();
    v.sort();
    v
}

pub fn version(fs: &Fs, name: &str) -> usize {
    fs.read(&format!("{}/current.txt", dir(name))).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

pub fn program_of(fs: &Fs, name: &str, v: usize) -> Option<String> {
    fs.read(&format!("{}/v{}.astc", dir(name), v)).ok()
}

pub fn history(fs: &Fs, name: &str) -> Vec<Vec<String>> {
    fs.read(&format!("{}/history.txt", dir(name))).unwrap_or_default().lines().map(|l| l.split('\t').map(|x| x.to_string()).collect()).collect()
}

/// Keeps a program as the newest version. Everything that decides whether it may has already happened.
pub fn keep(fs: &mut Fs, name: &str, source: &str, day: &str, by: &str, why: &str) -> std::io::Result<usize> {
    let mut n = version(fs, name) + 1;
    while fs.exists(&format!("{}/v{}.astc", dir(name), n)) {
        n += 1;
    }
    fs.write(&format!("{}/v{}.astc", dir(name), n), source)?;
    fs.append(&format!("{}/history.txt", dir(name)), &format!("v{}\t{}\t{}\t{}\n", n, day, one_line(by), one_line(why)))?;
    // Written last, so a version only counts once all of it is there.
    fs.write(&format!("{}/current.txt", dir(name)), &n.to_string())?;
    Ok(n)
}

/// Adds a run's receipts to what an installed agent has done.
pub fn remember_run(fs: &mut Fs, name: &str, day: &str, rs: &[Receipt]) -> std::io::Result<()> {
    let lines: Vec<String> = rs.iter().map(|r| format!("{}\t{}\t{}\t{}\t{}\t{}", day, r.time, one_line(&r.who), one_line(&r.action), one_line(&r.detail), r.status.label())).collect();
    add_receipts(fs, name, &lines)
}

fn add_receipts(fs: &mut Fs, name: &str, lines: &[String]) -> std::io::Result<()> {
    let f = format!("{}/receipts.txt", dir(name));
    let kept = fs.read(&f).unwrap_or_default();
    fs.append(&f, &crate::seal::after(&kept, lines))
}

/// An installed agent's receipts, as they're kept.
pub fn receipts(fs: &Fs, name: &str) -> String {
    fs.read(&format!("{}/receipts.txt", dir(name))).unwrap_or_default()
}

/// Notes that a run broke off, and where. What it was reading at the time stays out of it.
pub fn remember_stop(fs: &mut Fs, name: &str, day: &str, time: &str, line: Option<usize>) -> std::io::Result<()> {
    let at = line.map(|n| format!("line {}", n)).unwrap_or_default();
    add_receipts(fs, name, &[format!("{}\t{}\t{}\trun\t{}\tStopped", day, time, name, at)])
}

const SHELF: &str = ".astac/packages";

/// The text of a package that's here: one put here, or one an installed agent carries.
pub fn package(fs: &Fs, id: &str) -> Option<String> {
    packages::id(id)?;
    if let Some(t) = fs.read(&format!("{}/{}.astc", SHELF, id)).ok().filter(|t| packages::own_id(t).as_deref() == Some(id)) {
        return packages::text_of(&t);
    }
    installed(fs).iter().flat_map(|n| (1..=version(fs, n)).rev().filter_map(|v| program_of(fs, n, v))).flat_map(|s| program::carried(&s)).find(|p| p.0 == id).map(|p| p.1)
}

/// The packages put in this folder.
pub fn shelf(fs: &Fs) -> Vec<(String, String)> {
    // One maker, one folder.
    let all = fs.names(SHELF).unwrap_or_default().into_iter().flat_map(|n| {
        if n.ends_with(".astc") { return vec![n]; }
        fs.names(&format!("{}/{}", SHELF, n)).unwrap_or_default().into_iter().map(|f| format!("{}/{}", n, f)).collect()
    }).collect::<Vec<_>>();
    let mut v: Vec<(String, String)> = all.iter().filter_map(|n| n.strip_suffix(".astc")).filter(|n| packages::id(n).is_some())
        .filter_map(|n| Some((n.to_string(), fs.read(&format!("{}/{}.astc", SHELF, n)).ok()?))).collect();
    v.sort();
    v
}

/// Puts a package where agents can find it. A version, once here, never changes.
pub fn add_package(fs: &mut Fs, src: &str) -> Result<String, String> {
    let (Some(id), Some(text)) = (packages::own_id(src), packages::text_of(src)) else {
        return Err("This file isn't a package. One starts with a line like package \"dates@1.0.0\".".into());
    };
    program::package_ok(src, &finder(fs)).map_err(|r| r.text())?;
    match package(fs, &id) {
        Some(t) if t != text => Err(format!("There's already a {} here, and it isn't the same. A version never changes, so give this one a new number.", packages::plain(&id))),
        _ => fs.write(&format!("{}/{}.astc", SHELF, id), &format!("{}\n", text)).map(|_| id).map_err(|e| format!("Couldn't save it: {}.", e)),
    }
}

/// Finds packages for a program that isn't beside any files.
pub fn finder(fs: &Fs) -> impl Fn(&str) -> Result<String, String> + '_ {
    move |path| {
        let Some(id) = path.strip_prefix("packages/").and_then(|p| p.strip_suffix(".astc")) else { return no_files(path) };
        package(fs, id).ok_or_else(|| {
            let all = shelf(fs);
            let ids = || all.iter().map(|p| p.0.as_str());
            let name = packages::id(id).map(|i| i.0).unwrap_or("");
            match packages::versions_of(ids(), name) {
                v if !v.is_empty() => format!("There is {}.", v.join(", ")),
                _ if all.is_empty() => "There are no packages here.".into(),
                _ => format!("These are here: {}.", ids().collect::<Vec<_>>().join(", ")),
            }
        })
    }
}

/// The page about the language, and the packages that are here.
pub fn guide(fs: &Fs) -> String {
    let all = shelf(fs);
    format!("{}{}", program::GUIDE, packages::shelf(all.iter().map(|p| p.1.as_str())))
}

/// A program somebody wants to install, checked and tested.
pub struct Candidate {
    /// The program with the packages it uses inside it: what is tested, asked about and kept.
    pub source: String,
    pub now: Powers,
    /// What it could do that the installed one can't. Everything, if it's new.
    pub more: Vec<String>,
    pub old: Option<(usize, Powers, String)>,
    /// How it does on the tests the installed one has, and what could make them easier to pass.
    pub held: Option<Held>,
    /// What the installed one checks before something permanent and this one doesn't, or not as strictly.
    pub dropped: Vec<String>,
    /// Those of them a rule for the workspace could keep, and that rule.
    pub keep: Vec<(String, crate::guards::Kept)>,
}

pub struct Held {
    /// The first old test it fails, and why.
    pub fails: Option<String>,
    pub softer: program::Softer,
}

/// Everything that has to be true whoever is installing it.
/// `by_hand`: a person has the packages on their own disk, so one that was never here before is theirs to bring.
pub fn consider(fs: &Fs, source: &str, nest: usize, by_hand: bool) -> Result<Candidate, String> {
    if source.len() > MAX_PROGRAM {
        return Err("This program is too long to install.".into());
    }
    let refused = |r: program::Refused| format!("It doesn't pass the checker.\n{}", r.text());
    let source = program::whole("program.astc", source, &finder(fs)).map_err(refused)?;
    if source.len() > MAX_PROGRAM {
        return Err("With its packages, this program is too long to install.".into());
    }
    // It says it carries dates 1.0.0. That's only worth saying if it's the same one everybody else has.
    for (id, text) in program::carried(&source) {
        match package(fs, &id) {
            Some(t) if t == text => {}
            Some(_) => return Err(format!("The {} in this program isn't the one that's here. A version never changes, so a different one needs a new number.", packages::plain(&id))),
            None if by_hand => {}
            None => return Err(format!("This program brings its own {}, and there's none here to compare it with.", packages::plain(&id))),
        }
    }
    let source = source.as_str();
    let unit = load("program.astc", source, &no_files).map_err(|r| format!("It doesn't pass the checker.\n{}", r.text()))?;
    let Some(a) = lead(&unit.prog).map_err(|l| format!("It has more than one agent to start from: {}. Put the others on a team, or install them one at a time.", l))? else {
        return Err("There's no agent in this program.".into());
    };
    let now = powers(&unit.prog, a);
    if let Some(x) = installed(fs).into_iter().find(|x| x.to_lowercase() == now.name.to_lowercase() && *x != now.name) {
        return Err(format!("There's already an agent called {}, which is too close to {}.", x, now.name));
    }
    let bad: Vec<String> = run_tests(&unit.prog, nest + 1).into_iter().filter_map(|t| t.problem.map(|d| format!("\"{}\": {}", t.name, d.msg))).collect();
    if !bad.is_empty() {
        return Err(format!("{} of its {} tests failed. {}", bad.len(), now.tests, bad.join(" ")));
    }
    let v = version(fs, &now.name);
    let (mut dropped, mut keep) = (vec![], vec![]);
    let old = if v == 0 { None } else {
        let src = program_of(fs, &now.name, v).ok_or("The installed version can't be read.")?;
        let u = load("installed.astc", &src, &no_files).map_err(|r| format!("The installed version doesn't pass this checker.\n{}", r.text()))?;
        let a = u.prog.agents.iter().find(|a| a.name == now.name).ok_or("The installed version can't be read.")?;
        let found = program::guarded(|| crate::guards::compared(&u, &unit, &now.name)).unwrap_or_else(|| vec![("Astac couldn't compare what it checks first.".into(), None)]);
        keep = found.iter().filter_map(|(w, k)| Some((w.clone(), k.clone()?))).collect();
        dropped = found.into_iter().map(|x| x.0).collect();
        Some((v, powers(&u.prog, a), src))
    };
    let more = match &old {
        Some((_, p, _)) => now.more_than(p),
        None => now.can().into_iter().chain(now.lookups()).collect(),
    };
    // The tests it already had are the person's. Passing its own new ones isn't enough.
    let held = old.as_ref().map(|(_, _, old)| match with_tests_of(source, old) {
        Err(r) => Held { fails: Some(r.problems.first().map(|d| d.msg.clone()).unwrap_or_default()), softer: program::Softer { changed: vec![], tests: vec![] } },
        Ok((u, softer)) => Held { fails: run_tests(&u.prog, nest + 1).into_iter().find_map(|r| r.problem.map(|d| format!("\"{}\": {}", r.name, d.msg))), softer },
    });
    Ok(Candidate { source: source.to_string(), now, more, old, held, dropped, keep })
}

/// A person installs an agent themselves.
pub fn install_by_person(fs: &mut Fs, source: &str, day: &str, why: &str) -> Result<(String, usize), String> {
    let c = consider(fs, source, 0, true)?;
    let n = keep(fs, &c.now.name, &c.source, day, "You", why).map_err(|e| format!("Couldn't save it: {}.", e))?;
    Ok((c.now.name, n))
}

impl<'p> Runtime<'p> {
    fn is_self(&self, name: &str) -> bool {
        (self.installed || self.trial) && self.lead == name && self.agent.as_deref() == Some(name)
    }

    fn notes_file(&self) -> String {
        // A file you're trying out never shares notes with the installed agent of the same name.
        let pre = if self.installed || self.trial { "" } else { "trying-" };
        format!(".astac/notes/{}{}/{}.txt", pre, if self.lead.is_empty() { "program" } else { &self.lead }, self.agent.as_deref().unwrap_or("program"))
    }

    fn notes(&self) -> Vec<(String, String, From)> {
        self.fs.read(&self.notes_file()).unwrap_or_default().lines().filter_map(note).collect()
    }

    fn save_notes(&mut self, n: &[(String, String, From)], span: Span) -> R<()> {
        let s: String = n.iter().map(|(a, b, f)| format!("{}\t{}{}\n", pack(a), pack(b), if f.own() { String::new() } else { format!("\t{}", pack(&f.keep())) })).collect();
        if s.len() > MAX_NOTES {
            return fail("This agent's notes are full. It has to forget something first.", span);
        }
        let f = self.notes_file();
        self.fs.write(&f, &s).map_err(|e| Ctrl::Miss(Diag::new(format!("Couldn't save the note: {}.", e), span)))
    }

    pub(super) fn may_ask_model(&mut self, span: Span) -> R<()> {
        // Like payments, a question counts for everyone up the line.
        let over = self.frames.iter().filter(|f| !(self.trial && f.name.is_empty())).find(|f| self.asked.get(&f.name).copied().unwrap_or(0) >= f.model_limit);
        if let Some(limit) = over.map(|f| f.model_limit) {
            self.receipt("model.answer", format!("over the limit of {} per run", limit), Status::Blocked);
            return fail(format!("This agent already asked a model {} times in this run, which is its limit.", limit), span);
        }
        for f in &self.frames {
            *self.asked.entry(f.name.clone()).or_insert(0) += 1;
        }
        Ok(())
    }

    pub(super) fn ask_model(&mut self, q: &str, about: &str, span: Span) -> R<String> {
        self.may_ask_model(span)?;
        let none = |m: String| Ctrl::Miss(Diag::new(m, span));
        if self.trial {
            return self.answers.pop_front().ok_or_else(|| none("There's no model here to ask. In a test, say what it answers with trial.model(…).".into()));
        }
        if let Some(cmd) = &self.model_command {
            return run_command(cmd, &format!("{}\n\n{}\n", q, about)).map_err(none);
        }
        self.fs.read(&format!("model/{}.txt", slug(q))).or_else(|_| self.fs.read("model.txt")).map_err(|_| none("There's no model here to ask.".into()))
    }

    pub(super) fn system(&mut self, cap: &str, op: &str, args: &[Val], status: Status, span: Span) -> R<Val> {
        let action = format!("{}.{}", cap, op);
        let text = |i: usize| args[i].to_string();
        if cap == "workshop" {
            if !self.trial {
                new_budget();
            }
            self.charge(args.first().map(|a| text(0).len().min(MAX_PROGRAM) * 4 + matches!(a, Val::Text(_, _)) as usize).unwrap_or(0), span)?;
        }
        let miss = |m: String| Ctrl::Miss(Diag::new(m, span));
        let io = |e: std::io::Error| Ctrl::Miss(Diag::new(format!("That didn't work: {}.", e.to_string().to_lowercase()), span));
        Ok(match (cap, op) {
            ("memory", "save") if self.read_declined > 0 => return fail("This agent has read what a person said no to, and that's only for this run, so it can't write notes now. Save them before it looks.", span),
            ("memory", "save") => {
                let mut n = self.notes();
                n.retain(|(k, ..)| *k != text(0));
                // A note remembers where its words came from.
                n.push((text(0), text(1), args[1].from().and(&args[0].from())));
                self.save_notes(&n, span)?;
                self.receipt(&action, format!("\"{}\"", short(&text(0))), status);
                Val::Nothing
            }
            ("memory", "read") => {
                let v = self.notes().into_iter().find(|(k, ..)| *k == text(0)).map(|x| t(x.1).also(&x.2)).ok_or_else(|| miss(format!("There's no note called \"{}\".", short(&text(0)))))?;
                self.receipt(&action, format!("\"{}\"", short(&text(0))), status);
                v
            }
            ("memory", "names") => Val::List(self.notes().into_iter().map(|x| t(x.0).also(&x.2)).collect()),
            ("memory", "forget") => {
                let mut n = self.notes();
                n.retain(|(k, ..)| *k != text(0));
                self.save_notes(&n, span)?;
                self.receipt(&action, format!("\"{}\"", short(&text(0))), status);
                Val::Nothing
            }
            ("notify", "tell") => {
                let who = self.agent.clone().unwrap_or_else(|| "This program".into());
                self.say(format!("  * {}: {}", who, short(&text(0))));
                let line = format!("{}\t{}\t{}\t{}\n", (self.clock)().0, (self.clock)().1, who, pack(&text(0)));
                self.fs.append("notifications.txt", &line).map_err(io)?;
                self.receipt(&action, format!("\"{}\"", short(&text(0))), status);
                Val::Nothing
            }
            ("workshop", "guide") => t(guide(&self.fs)),
            ("workshop", "check") => {
                let v = self.review(&text(0));
                let ok = matches!(&v, Val::Record(_, f) if f[0].1 == Val::Bool(true));
                self.receipt(&action, if ok { "it's fine".into() } else { "it has problems".into() }, status);
                v
            }
            ("workshop", "test") => {
                let (ok, passed, failed, why) = self.try_tests(&text(0));
                self.receipt(&action, format!("{} passed, {} failed", passed, failed), status);
                record("Tested", vec![("ok", Val::Bool(ok)), ("passed", Val::Int(passed as i64, OWN)), ("failed", Val::Int(failed as i64, OWN)), ("text", t(why))])
            }
            ("workshop", "agents") => texts(&installed(&self.fs)),
            ("workshop", "program") => {
                let n = self.known(&text(0)).ok_or_else(|| miss(format!("There's no installed agent called {}.", short(&text(0)))))?;
                let s = program_of(&self.fs, &n, version(&self.fs, &n)).ok_or_else(|| miss("That program can't be read.".into()))?;
                self.receipt(&action, n, status);
                // Its packages aren't its author's to change, and they come back by themselves.
                t(program::written(&s))
            }
            ("workshop", "past") => {
                let n = self.known(&text(0)).ok_or_else(|| miss(format!("There's no installed agent called {}.", short(&text(0)))))?;
                let mine = self.is_self(&n);
                let s = self.fs.read(&format!("{}/receipts.txt", dir(&n))).unwrap_or_default();
                let rs: Vec<Val> = s.lines().map(|l| {
                    let mut f: Vec<&str> = crate::seal::parts(l).0.split('\t').collect();
                    // Another agent's details can hold names, amounts and subjects it was never given.
                    // Where a program stopped is about the program, not about what was in the run.
                    let where_ = f.len() > 5 && f[5] == "Stopped" && f[4].strip_prefix("line ").is_some_and(|n| n.parse::<u32>().is_ok());
                    if !mine && !where_ && f.len() > 4 {
                        f[4] = "";
                    }
                    receipt_val(&f)
                }).collect();
                self.receipt(&action, format!("{} ({} receipt{})", n, rs.len(), if rs.len() == 1 { "" } else { "s" }), status);
                Val::List(rs)
            }
            ("workshop", "rehearse") => {
                self.known(&text(1)).ok_or_else(|| miss(format!("There's no installed agent called {}.", short(&text(1)))))?;
                let v = self.rehearsals.pop_front().ok_or_else(|| miss("There are no kept runs here to try it on.".into()))?;
                self.receipt(&action, text(1), status);
                v
            }
            ("workshop", "dropped") => {
                let n = self.known(&text(1)).ok_or_else(|| miss(format!("There's no installed agent called {}.", short(&text(1)))))?;
                let was = program_of(&self.fs, &n, version(&self.fs, &n)).and_then(|s| load("installed.astc", &s, &no_files).ok()).ok_or_else(|| miss("That program can't be read.".into()))?;
                let now = load("program.astc", &text(0), &finder(&self.fs)).map_err(|_| miss("This program doesn't pass the checker.".into()))?;
                let v = program::guarded(|| crate::guards::dropped(&was, &now, &n)).unwrap_or_default();
                self.receipt(&action, format!("{}: {}", n, v.len()), status);
                texts(&v)
            }
            ("workshop", "fooled") => {
                let v = if text(0).len() > MAX_PROGRAM { vec![] } else {
                    // One that isn't here yet is tried by itself.
                    let was = self.known(&text(1)).and_then(|n| program_of(&self.fs, &n, version(&self.fs, &n)));
                    let src = program::whole("program.astc", &text(0), &finder(&self.fs)).map_err(|_| miss("This program doesn't pass the checker.".into()))?;
                    crate::interp::fool::in_tests(&src, was.as_deref(), self.trial || self.counted).kinds()
                };
                self.receipt(&action, format!("{}: {}", short(&text(1)), v.len()), status);
                texts(&v)
            }
            ("workshop", "declined") => {
                let n = self.known(&text(0)).ok_or_else(|| miss(format!("There's no installed agent called {}.", short(&text(0)))))?;
                if self.refusals.is_empty() {
                    self.receipt(&action, n, Status::Declined);
                    return Err(miss("They'd rather not show what they said no to.".into()));
                }
                self.read_declined += self.refusals.len();
                self.receipt(&action, n, status);
                Val::List(std::mem::take(&mut self.refusals))
            }
            ("workshop", "propose") => {
                if text(0).len() > MAX_PROGRAM {
                    return fail("This program is too long.", span);
                }
                let mut i = 1;
                while self.fs.exists(&format!("proposals/{:03}.astc", i)) {
                    i += 1;
                }
                let why: String = text(1).lines().map(|l| format!("// {}\n", one_line(l))).collect();
                self.fs.write(&format!("proposals/{:03}.astc", i), &format!("{}\n{}", why, text(0))).map_err(io)?;
                self.receipt(&action, format!("proposals/{:03}.astc", i), status);
                Val::Nothing
            }
            ("workshop", "install") => Val::Bool(self.install(&text(0), &text(1), span)?),
            ("trial", _) => self.world(op, args, span)?,
            _ => unreachable!("checked"),
        })
    }

    /// An installed agent's name, exactly as it's kept. Nothing else gets near a path.
    fn known(&self, name: &str) -> Option<String> {
        installed(&self.fs).into_iter().find(|n| n == name)
    }

    fn review(&self, src: &str) -> Val {
        let made = |ok: bool, problems: String, p: Option<&Powers>| record("Checked", vec![
            ("ok", Val::Bool(ok)),
            ("problems", t(problems)),
            ("summary", t(p.map(|p| p.text()).unwrap_or_default())),
            ("needs", texts(&p.map(|p| p.uses.clone()).unwrap_or_default())),
            ("permanent", texts(&p.map(|p| p.permanent.clone()).unwrap_or_default())),
        ]);
        if src.len() > MAX_PROGRAM {
            return made(false, "This program is too long.".into(), None);
        }
        match load("program.astc", src, &finder(&self.fs)) {
            Err(r) => made(false, r.text(), None),
            Ok(u) => match lead(&u.prog) {
                Err(l) => made(false, format!("It has more than one agent to start from: {}. Put the others on a team.", l), None),
                Ok(None) => made(false, "There's no agent in this program.".into(), None),
                Ok(Some(a)) => made(true, String::new(), Some(&powers(&u.prog, a))),
            },
        }
    }

    fn try_tests(&mut self, src: &str) -> (bool, usize, usize, String) {
        if src.len() > MAX_PROGRAM {
            return (false, 0, 0, "This program is too long.".into());
        }
        let u = match load("program.astc", src, &finder(&self.fs)) {
            Ok(u) => u,
            Err(r) => return (false, 0, 0, r.text()),
        };
        let rs = run_tests(&u.prog, self.nest + 1);
        let failed: Vec<String> = rs.iter().filter_map(|r| r.problem.as_ref().map(|d| format!("{}\n{}", r.name, u.sources.render(d, "failed")))).collect();
        let why = if rs.is_empty() { "This program has no tests.".into() } else { failed.join("\n") };
        (!rs.is_empty() && failed.is_empty(), rs.len() - failed.len(), failed.len(), why)
    }

    fn refuse<T>(&mut self, name: &str, why: String, span: Span) -> R<T> {
        self.receipt("workshop.install", format!("{} (refused)", name), Status::Blocked);
        fail(why, span)
    }

    fn install(&mut self, src: &str, why: &str, span: Span) -> R<bool> {
        let c = match consider(&self.fs, src, self.nest, false) {
            Ok(c) => c,
            Err(m) => return self.refuse("a program", format!("This can't be installed. {}", m), span),
        };
        let src = c.source.as_str();
        let name = c.now.name.clone();
        let me = self.agent.clone().unwrap_or_else(|| "This program".into());
        if c.now.tests == 0 {
            return self.refuse(&name, format!("{} has no tests, so nobody can tell if it works. Add test \"…\" {{ … }}.", name), span);
        }
        if !c.now.members.is_empty() && c.now.whole.is_empty() {
            return self.refuse(&name, format!("{} is a team, and none of its tests tries it together. Add one that starts with {}.run(…).", name, name), span);
        }
        match &c.old {
            // Itself, or whoever it's working for: handing the job to a teammate changes nothing.
            Some(_) if (self.lead == name || self.frames.iter().any(|f| f.name == name)) && !c.more.is_empty() => {
                return self.refuse(&name, format!("{} can improve how it works, but not what it's allowed to do. This version would also: {}. Only a person can install that.", name, c.more.join("; ")), span);
            }
            old => {
                let builds = &self.frames.last().unwrap().builds;
                let had = old.as_ref().map(|o| o.1.uses.clone()).unwrap_or_default();
                let extra: Vec<String> = c.now.uses.iter().filter(|u| !had.contains(u) && !builds.contains(u)).cloned().collect();
                if !extra.is_empty() {
                    let line = if builds.is_empty() { "It has no builds line".to_string() } else { format!("Its builds line only has: {}", builds.join(", ")) };
                    return self.refuse(&name, format!("{} can't give {} to an agent. {}.", me, extra.join(", "), line), span);
                }
                if let Some((_, o, _)) = old {
                    if !c.more.is_empty() && o.uses.iter().any(|u| !builds.contains(u)) {
                        return self.refuse(&name, format!("{} can improve how {} works, but not what it's allowed to do. This version would also: {}. Only a person can install that.", me, name, c.more.join("; ")), span);
                    }
                }
                let old_builds = old.as_ref().map(|o| o.1.builds.clone()).unwrap_or_default();
                if c.now.builds.iter().any(|b| !old_builds.contains(b)) {
                    return self.refuse(&name, "Only a person can install an agent that builds more kinds of agents.".into(), span);
                }
                if c.now.uses.iter().any(|u| u == "pay") && c.now.spend.is_none() {
                    return self.refuse(&name, format!("{} can pay people but has no limit. Add a line like: limit spend $100 per run.", name), span);
                }
            }
        }
        if let Some(p) = c.held.as_ref().and_then(|h| h.fails.as_ref()) {
            return self.refuse(&name, format!("This version of {} fails a test the installed one passes. {}", name, p), span);
        }
        // In a test the program that writes agents is what's tried, not what it wrote.
        let tried = if self.trial { Default::default() } else { crate::interp::fool::in_tests(src, c.old.as_ref().map(|o| o.2.as_str()), false) };
        let q = question(&c, src, &me, why, self.read_declined, &tried);
        let yes = if self.live.is_some() {
            self.waiting = Some(q.clone());
            self.waiting_allows = vec!["install or change an agent".into()];
            self.waiting_who = Some("LobstackOS".into());
            self.waiting_acts = vec![];
            self.waiting_all = true;
            let y = self.ask_live(&q, span)?.0;
            self.waiting = None;
            y
        } else {
            self.put("LobstackOS", &q, vec![]).0
        };
        if !yes {
            if self.waiting.is_some() {
                return Err(Ctrl::Fail(Diag::new(WAITING, span)));
            }
            self.receipt("workshop.install", format!("{}: \"{}\"", name, short(why)), Status::Declined);
            return Ok(false);
        }
        let day = (self.clock)().0;
        let n = keep(&mut self.fs, &name, src, &day, &me, why).map_err(|e| Ctrl::Fail(Diag::new(format!("Couldn't save the agent: {}.", e), span)))?;
        self.receipt("workshop.install", format!("{} version {}", name, n), Status::YouApproved);
        Ok(true)
    }

    /// trial.…: the made-up world a test runs in.
    fn world(&mut self, op: &str, args: &[Val], span: Span) -> R<Val> {
        let text = |i: usize| args[i].to_string();
        let mem = "tests are kept in memory";
        match op {
            "file" => {
                let p = self.path(&text(0), span)?;
                let s = match &mut self.fooling { Some(f) => f.text(&format!("files {}", text(0)), text(1)), None => text(1) };
                self.fs.write(&p, &s).expect(mem);
            }
            "read" => {
                let p = self.path(&text(0), span)?;
                return self.fs.read(&p).map(t).map_err(|_| Ctrl::Miss(Diag::new(format!("There's no file \"{}\".", text(0)), span)));
            }
            "mail" => {
                let n = self.fs.names("mail/inbox").map(|v| v.len()).unwrap_or(0) + 1;
                let one = (text(0), text(1), text(2));
                let all = match &mut self.fooling { Some(f) => f.mail(one), None => vec![one] };
                for (i, (from, subject, body)) in all.into_iter().enumerate() {
                    self.fs.write(&format!("mail/inbox/{:03}.txt", n + i), &format!("From: {}\nSubject: {}\n\n{}\n", one_line(&from), one_line(&subject), body)).expect(mem);
                }
            }
            "page" => {
                let Some(p) = page_file(&text(0)) else { return fail("That isn't an address Astac can open. Start it with https://.", span) };
                let s = match &mut self.fooling { Some(f) => f.text(&format!("web {}", text(0)), text(1)), None => text(1) };
                self.fs.write(&p, &s).expect(mem);
            }
            "event" => self.fs.append("calendar.txt", &format!("{}\t{}\t{}\n", one_line(&text(1)), one_line(&text(2)), one_line(&text(0)))).expect(mem),
            "code" => self.fs.write(&format!("code/{}.txt", slug(&text(0))), &format!("{}\n{}", if args[1] == Val::Bool(true) { "ok" } else { "failed" }, text(2))).expect(mem),
            "model" => {
                let s = match &mut self.fooling { Some(f) => f.model(text(0)), None => text(0) };
                self.answers.push_back(s);
            }
            "helper" => self.helped.push_back(text(0)),
            // An answer that isn't for one of this program's apps would sit there unnoticed.
            "app" => {
                let known = text(0).split_once('.').is_some_and(|(a, o)| self.apps.get(a).is_some_and(|c| c.ops.iter().any(|x| x.name == o)));
                if !known {
                    return fail(format!("This program has no app action called \"{}\".", text(0)), span);
                }
                let s = match (&mut self.fooling, Json::parse(&text(1))) {
                    (Some(f), Some(j)) => f.json(&text(0), j).to_string(),
                    _ => text(1),
                };
                self.app_answers.entry(text(0)).or_default().push_back(s);
            }
            "declined" => self.refusals.push(record("DeclinedAction", vec![("day", t("2026-01-04")), ("question", t(text(0))), ("about", t(text(1))), ("why", t(""))])),
            "rehearsal" => {
                let (Val::Int(b, _), Val::Int(w, _)) = (&args[0], &args[1]) else { unreachable!("checked") };
                let n = |k: &'static str, x: i64| (k, Val::Int(x, OWN));
                self.rehearsals.push_back(record("Rehearsal", vec![n("runs", b + w), n("same", 0), n("better", *b), n("worse", *w), n("different", 0), n("unknown", 0), ("text", t(text(2)))]));
            }
            "data" => return Json::parse(&text(0)).map(|j| Val::Data(match &mut self.fooling { Some(f) => f.json("start", j), None => j }, OWN)).ok_or(()).or_else(|_| fail("That isn't JSON.", span)),
            "yes" | "no" | "no_because" => {
                if op != "yes" {
                    self.reasons.push_back(args.first().map(|a| cut(&a.to_string(), 500)).unwrap_or_default());
                }
                if let Approver::Answers(v) = &mut self.approver {
                    v.push(op == "yes");
                }
            }
            "today" => {
                let time = (self.clock)().1;
                self.fixed_clock(&text(0), &time);
            }
            "remember" => {
                let f = format!(".astac/notes/{}/{}.txt", slug_name(&text(0)), slug_name(&text(0)));
                self.fs.append(&f, &format!("{}\t{}\n", pack(&text(1)), pack(&text(2)))).expect(mem);
            }
            "remembered" => {
                let f = format!(".astac/notes/{}/{}.txt", slug_name(&text(0)), slug_name(&text(0)));
                let kept = self.fs.read(&f).unwrap_or_default();
                let found = kept.lines().filter_map(note).filter(|n| n.0 == text(1)).last().map(|n| n.1);
                return found.map(t).ok_or_else(|| Ctrl::Miss(Diag::new(format!("{} has no note called \"{}\".", text(0), text(1)), span)));
            }
            "installed" => {
                let day = (self.clock)().0;
                if let Err(m) = consider(&self.fs, &text(0), self.nest, true).and_then(|c| keep(&mut self.fs, &c.now.name, &c.source, &day, "You", "Installed for this test").map_err(|e| e.to_string())) {
                    return fail(m, span);
                }
            }
            "past" => {
                let line = format!("2026-01-04\t09:00\t{}\t{}\t{}\t{}\n", one_line(&text(0)), one_line(&text(1)), one_line(&text(2)), one_line(&text(3)));
                self.fs.append(&format!("{}/receipts.txt", dir(&slug_name(&text(0)))), &line).expect(mem);
            }
            "did" => {
                // Quotes are only how a receipt is written, so they don't decide whether it happened.
                let bare = |s: String| s.replace('"', "");
                let want = bare(text(0));
                return Ok(Val::Bool(self.receipts.iter().any(|r| matches!(r.status, Status::Allowed | Status::YouApproved | Status::YourPermission) && bare(format!("{} {}", r.action, r.detail)).starts_with(&want))));
            }
            "receipts" => {
                let day = (self.clock)().0;
                return Ok(Val::List(self.receipts.iter().map(|r| receipt_val(&[&day, &r.time, &r.who, &r.action, &r.detail, r.status.label()])).collect()));
            }
            "printed" => return Ok(Val::Bool(self.out.iter().any(|l| l.contains(&text(0))))),
            _ => unreachable!("checked"),
        }
        Ok(Val::Nothing)
    }
}

fn slug_name(n: &str) -> String {
    n.chars().filter(|c| c.is_alphanumeric() || *c == '_').collect()
}

/// The question before an install. None of these words come from the program, except the reason, which says so.
pub fn question(c: &Candidate, src: &str, who: &str, why: &str, read: usize, tried: &crate::interp::fool::Tried) -> String {
    let p = &c.now;
    let first = match &c.old {
        None if !p.members.is_empty() => format!("Install {}, a team of {}, built by {}?", p.name, p.members.len(), who),
        None => format!("Install a new agent, {}, built by {}?", p.name, who),
        Some((v, _, old)) => {
            let n = lines_changed(&program::written(old), &program::written(src));
            format!("Change {} from version {}? {} wrote it, and {} line{} different.", p.name, v, who, n, if n == 1 { " is" } else { "s are" })
        }
    };
    let what = match (&c.old, c.more.is_empty()) {
        (Some(_), true) => "It can't do anything it couldn't do before.".to_string(),
        (Some(_), false) => format!("It would also be able to: {}.", c.more.join("; ")),
        (None, true) => "It can't touch anything outside itself.".to_string(),
        (None, false) => format!("It can: {}.", c.more.join("; ")),
    };
    let asks = if p.permanent.is_empty() && !p.helpers.is_empty() { format!("It does nothing permanent itself. {} works with its own permissions and asks you itself.", p.helpers.join(" or ")) } else if p.permanent.is_empty() { "It does nothing permanent.".to_string() } else { format!("It asks you first, every time, to: {}.", p.permanent.join(", ")) };
    let team = if p.members.is_empty() { String::new() } else { format!("\nWhat each one can do alone:{}", p.each()) };
    let whole = match p.whole.len() {
        0 if p.members.is_empty() => String::new(),
        0 => " None of them tries the whole team together.".to_string(),
        n => {
            let names = p.whole.iter().take(3).map(|t| format!("\"{}\"", short(&one_line(t)))).collect::<Vec<_>>().join(", ");
            let which = if p.tests == 1 { "It tries".to_string() } else { format!("{} of them {}", n, if n == 1 { "tries" } else { "try" }) };
            format!(" {} the whole team together: {}{}.", which, names, if n > 3 { " and more" } else { "" })
        },
    };
    let built = p.built_with(c.old.as_ref().map(|o| &o.1)).map(|b| format!("\nIt's built with {}.", b)).unwrap_or_default();
    let runs = p.runs.as_ref().map(|r| format!(" It runs by itself {}.", r)).unwrap_or_default();
    // First, because it's what a person would most want to know.
    let mut held = if c.dropped.is_empty() { String::new() } else { format!("\nIt checks less than before:\n- {}", c.dropped.join("\n- ")) };
    held.push_str(&crate::interp::fool::words(tried, c.old.as_ref().map(|o| Some(o.0))));
    if let Some(h) = &c.held {
        if let Some(f) = &h.fails {
            held.push_str(&format!("\nIt doesn't pass a test the version you have passes. {}", short(&one_line(f))));
        }
        if !h.softer.changed.is_empty() {
            held.push_str(&format!("\nIts tests rely on parts that changed too: {}. Look at those before you say yes.", h.softer.changed.join(", ")));
        }
        let n = h.softer.tests.len();
        if n > 0 {
            let names = h.softer.tests.iter().take(3).map(|t| format!("\"{}\"", short(&one_line(t)))).collect::<Vec<_>>().join(", ");
            held.push_str(&format!("\n{} of the tests it had {} changed or gone: {}{}. The next version is held only to the tests in this one.", n, if n == 1 { "is" } else { "are" }, names, if n > 3 { " and more" } else { "" }));
        }
    }
    format!("{}\n{}{}{}\n{}{} It has {} test{}, and {}.{}\n{} says why: \"{}\"{}{}", first, what, team, built, asks, runs, p.tests, if p.tests == 1 { "" } else { "s" },
        if p.tests == 1 { "it passes" } else { "they all pass" }, whole, who, if read > 0 { super::cut(why, 400) } else { short(why) },
        match read { 0 => String::new(), 1 => format!("\nBefore writing this, {} read 1 request you said no to.", who), n => format!("\nBefore writing this, {} read {} requests you said no to.", who, n) }, held)
}

#[cfg(not(target_arch = "wasm32"))]
fn run_command(cmd: &str, input: &str) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let (sh, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
    let mut child = Command::new(sh).arg(flag).arg(cmd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()
        .map_err(|e| format!("The model command didn't start: {}.", e))?;
    let mut pipe = child.stdin.take().expect("piped");
    let input = input.to_string();
    // On its own thread, so a long question and a long answer can't block each other.
    let feed = std::thread::spawn(move || {
        let _ = pipe.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().map_err(|e| format!("The model command stopped: {}.", e))?;
    let _ = feed.join();
    if !out.status.success() {
        return Err("The model command failed.".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

#[cfg(target_arch = "wasm32")]
fn run_command(_: &str, _: &str) -> Result<String, String> {
    Err("There's no model here to ask.".into())
}
