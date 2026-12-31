// Trying a new version of an agent on work it has already done.
//
// A kept run is what an agent started from and everything it was told. Given
// the same answers a program does the same things, so a run can be gone through
// again without anything real happening: what it reads is answered from the
// record, and what it would send, pay or change is only written down.
//
// Both versions go through each run, the one it had then and the new one, and
// what each would have done is compared. Three rules keep it honest:
//
//   - What the record can't answer isn't guessed. A new version that reads
//     something the old one didn't leaves that run undecided, and it says so.
//   - A question nobody has answered before counts as a yes, so everything the
//     new version might do is seen.
//   - "Better" only means something a person showed they wanted: not being asked
//     for what they turned down, or finishing where it used to stop, or at least getting past it.

use super::*;
use crate::json::{self, Json};
use crate::program::{guarded, load, no_files};

/// More runs than this in one go take too long to be worth it.
pub const MAX_RUNS: usize = 50;

/// What a run is gone through again with, and what came of it.
#[derive(Default)]
pub struct Past {
    /// What happened then, and whether it has been used to answer something now.
    told: Vec<(Json, bool)>,
    /// What the person turned down then.
    declined: Vec<live::Act>,
    acts: Vec<live::Act>,
    /// Asked for and turned down, this time through.
    refused: Vec<live::Act>,
    /// What it told the person, and the new files it made. Nothing permanent, but worth seeing.
    quiet: Vec<String>,
    unknown: Option<String>,
    /// What it had done by the time the record ran out, if it had used all of the record.
    beyond: Option<(usize, usize)>,
    /// Somebody is trying to fool it (fool.rs), so a model says whatever it said to the nearest question.
    fooled: bool,
    /// Answers a question for the model that the record can't.
    model: Option<fn(&str, &str) -> Option<String>>,
}

/// One version's way through one run.
struct Way {
    past: Past,
    end: Result<String, String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verdict {
    Same,
    Better,
    Worse,
    Different,
    Unknown,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Same => "same",
            Verdict::Better => "better",
            Verdict::Worse => "worse",
            Verdict::Different => "different",
            Verdict::Unknown => "unknown",
        }
    }
}

pub struct Compared {
    pub verdict: Verdict,
    /// What is different, for the person whose agent it is.
    pub lines: Vec<String>,
    /// The same without names, amounts or words, for another agent.
    pub kinds: Vec<String>,
}

fn ok(a: &live::Act, value: &str) -> Json {
    let j = live::act_json(a);
    Json::parse(&format!("{},\"ok\":true,\"value\":{}}}", &j[..j.len() - 1], value)).unwrap_or(Json::Null)
}

fn cant(a: &live::Act) -> Json {
    let j = live::act_json(a);
    Json::parse(&format!("{},\"ok\":false,\"error\":\"This wasn't in the record of that run.\"}}", &j[..j.len() - 1])).unwrap_or(Json::Null)
}

/// Stands where the real world was.
fn answer(rt: &mut Runtime, w: &live::Want) -> Json {
    let acts = rt.waiting_acts.clone();
    let q = rt.waiting.clone().unwrap_or_default();
    match w {
        // It's never told that whoever is there can take a list, so they come one by one.
        live::Want::AskList => Json::Null,
        live::Want::Ask => {
            let past = &mut rt.live.as_mut().expect("live").past;
            let before = past.told.iter_mut().find(|(j, used)| !*used && j.get("ask").str() == Some(&q));
            // A rule said no, not the person, so it says nothing about what they want.
            if let Some((j, _)) = before.as_ref().filter(|b| b.0.get("rule").str().is_some()) {
                let j = j.clone();
                before.unwrap().1 = true;
                return j;
            }
            // The same question about something else is a new one: "Send it?" was a no to that email, not to every email.
            let other = !acts.is_empty() && !past.declined.is_empty() && !acts.iter().any(|a| past.declined.contains(a));
            let mut why = String::new();
            let yes = match before {
                Some((j, used)) => {
                    *used = true;
                    why = j.get("why").str().unwrap_or("").to_string();
                    *j.get("yes") == Json::Bool(true) || other
                }
                None => !acts.iter().any(|a| past.declined.contains(a)),
            };
            if !yes {
                past.refused.extend(acts);
            }
            Json::Map(vec![("ask".into(), Json::Str(q)), ("yes".into(), Json::Bool(yes)), ("why".into(), Json::Str(why))])
        }
        live::Want::Do(a) => {
            let permanent = a.what.split_once('.').is_some_and(|(c, o)| rt.is_permanent(c, o));
            let past = &mut rt.live.as_mut().expect("live").past;
            let fits = |j: &Json| j.get("do").str() == Some(&a.what) && live::same(j.get("args"), &a.args);
            // Reading the same thing twice gives what it gave before.
            let found = past.told.iter().position(|(j, used)| !used && fits(j)).or_else(|| if permanent { None } else { past.told.iter().rposition(|(j, _)| fits(j)) });
            let denied = found.is_some_and(|i| *past.told[i].0.get("denied") == Json::Bool(true));
            if denied {
                past.refused.push(a.clone());
            } else if found.is_some_and(|i| past.told[i].0.get("rule").str().is_some()) {
                // Never happened, and it wasn't the person who said so.
            } else if permanent {
                past.acts.push(a.clone());
            } else if matches!(a.what.as_str(), "notify.tell" | "files.save") {
                past.quiet.push(a.words());
            }
            if let Some(i) = found {
                past.told[i].1 = true;
                return past.told[i].0.clone();
            }
            if past.fooled && a.what == "model.answer" {
                let asks = |j: &Json| j.get("do").str() == Some("model.answer");
                let same = |j: &Json| asks(j) && j.get("args").list().first().and_then(|x| x.str()) == a.args.first().map(|v| v.to_string()).as_deref();
                let i = past.told.iter().position(|(j, u)| !u && same(j)).or_else(|| past.told.iter().rposition(|(j, _)| same(j))).or_else(|| past.told.iter().rposition(|(j, _)| asks(j)));
                if let Some(s) = i.and_then(|i| {
                    past.told[i].1 = true;
                    past.told[i].0.get("value").str().map(|s| s.to_string())
                }) {
                    return ok(a, &json::q(&s));
                }
            }
            if permanent || matches!(a.what.as_str(), "notify.tell" | "files.save" | "calendar.add") {
                return ok(a, "null");
            }
            if let (Some(ask), "model.answer") = (past.model, a.what.as_str()) {
                let t = |i: usize| a.args.get(i).map(|v| v.to_string()).unwrap_or_default();
                if let Some(s) = ask(&t(0), &t(1)) {
                    return ok(a, &json::q(&s));
                }
            }
            if past.unknown.is_none() {
                if past.told.iter().all(|(_, used)| *used) {
                    past.beyond = Some((past.acts.len(), past.refused.len()));
                }
                past.unknown = Some(match a.what.as_str() {
                    "model.answer" => "it asks the model something new".into(),
                    "helper.ask" => "it gives another agent a new job".into(),
                    w => format!("it uses {} for something the old run didn't", w),
                });
            }
            cant(a)
        }
    }
}

type Model = Option<fn(&str, &str) -> Option<String>>;

/// Takes a program through a run somebody changed. None when the record can't say how it would go.
pub(super) fn fooled(source: &str, run: &Json) -> Option<super::fool::Seen> {
    let w = go(source, run, vec![], None, true).ok().filter(|w| w.past.unknown.is_none())?;
    Some(super::fool::Seen { acts: w.past.acts, stops: w.end.err().into_iter().collect(), ..Default::default() })
}

/// Takes one program through a run. An error is a run or a program that can't be used for this at all.
fn go(source: &str, run: &Json, declined: Vec<live::Act>, model: Model, fooled: bool) -> Result<Way, String> {
    let u = load("program.astc", source, &no_files).map_err(|_| "it doesn't pass the checker".to_string())?;
    let Ok(Some(a)) = crate::explain::lead(&u.prog) else { return Err("it has no agent to start from".into()) };
    if u.prog.agents.iter().any(|x| x.uses.iter().any(|(n, _)| n == "workshop")) {
        return Err("it works on other agents, and they have changed since".into());
    }
    let words = |k: &str| run.get(k).str().unwrap_or("").to_string();
    let files = run.get("files").list().iter().filter_map(|f| Some((f.list().first()?.str()?.to_string(), f.list().get(1)?.str()?.to_string()))).collect();
    let mut rt = Runtime::new(&u.prog, Some(a), Approver::All(false), Fs::Mem(files, 0));
    rt.echo = false;
    rt.installed = true;
    // It can't be let to compute forever, and the tests' limit on steps is there already.
    rt.counted = true;
    rt.fixed_clock(&words("day"), &words("time"));
    // The old version did what it did before there was a limit on asking.
    rt.again = true;
    let told = live::one_by_one(run.get("journal").list()).into_iter().map(|j| (j, false)).collect();
    rt.live = Some(live::Live { host: Some(answer), past: Past { told, declined, model, fooled, ..Default::default() }, ..Default::default() });
    let give: Vec<(String, String)> = if let Json::Map(m) = run.get("give") { m.iter().filter_map(|(k, v)| Some((k.clone(), v.str()?.to_string()))).collect() } else { vec![] };
    // What it was started with, by the names it uses now: a renamed one is still the only one.
    let needs = rt.needs();
    let give = match (needs.as_slice(), give.as_slice()) {
        ([(n, _)], [(_, v)]) => vec![(n.clone(), v.clone())],
        _ => give.into_iter().filter(|(k, _)| needs.iter().any(|(n, _)| n == k)).collect(),
    };
    let args = rt.give(&give).map_err(|_| "it needs something to start that the old run wasn't given".to_string())?;
    let r = guarded(|| rt.run_with(args)).ok_or("Astac tripped over it")?;
    let end = match r {
        Ok(v) => Ok(if v == Val::Nothing { String::new() } else { v.to_string() }),
        Err(d) => Err(d.msg),
    };
    Ok(Way { past: std::mem::take(&mut rt.live.as_mut().expect("live").past), end })
}

pub(super) fn kind(a: &live::Act) -> String {
    a.what.split_once('.').map(|(c, o)| crate::explain::permanent(c, o).map(|s| s.to_string()).unwrap_or_else(|| crate::explain::app_words(c, o))).unwrap_or_default()
}

/// What is in `a` and not in `b`, counting repeats.
fn missing<T: PartialEq + Clone>(a: &[T], b: &[T]) -> Vec<T> {
    let mut left = b.to_vec();
    a.iter().filter(|x| match left.iter().position(|y| y == *x) {
        Some(i) => {
            left.remove(i);
            false
        }
        None => true,
    }).cloned().collect()
}

pub fn compare(new: &str, run: &Json, model: Model) -> Compared {
    let unknown = |why: String| Compared { verdict: Verdict::Unknown, lines: vec![format!("Can't tell: {}.", why)], kinds: vec!["can't tell".into()] };
    let was = match go(run.get("source").str().unwrap_or(""), run, vec![], None, false) {
        Ok(w) => w,
        Err(e) => return unknown(format!("the old version can't be gone through again, because {}", e)),
    };
    if was.past.unknown.is_some() {
        return unknown("the record of this run isn't complete".into());
    }
    let now = match go(new, run, was.past.refused.clone(), model, false) {
        Ok(w) => w,
        Err(e) => return unknown(e),
    };
    if let Some(u) = &now.past.unknown {
        // A run that broke off has no record of what came after. A version that does everything
        // the old one did and then goes on has got past the place, and that much is known.
        if let (Err(e), Some((acts, refused))) = (&was.end, now.past.beyond) {
            if now.past.acts[..acts] == was.past.acts[..] && now.past.refused[..refused] == was.past.refused[..] {
                return Compared {
                    verdict: Verdict::Better,
                    lines: vec![format!("Would get past where it stopped before: {}", short(e)), "What it would do after that isn't in the record.".into()],
                    kinds: vec!["would get past where it stopped before".into()],
                };
            }
        }
        return unknown(u.clone());
    }
    let (mut lines, mut kinds) = (vec![], vec![]);
    let mut say = |how: &str, a: &live::Act| {
        lines.push(format!("{}: {}", how, a.words()));
        kinds.push(format!("{}: {}", how, kind(a)));
    };
    let mut lost = missing(&was.past.acts, &now.past.acts);
    let mut new = missing(&now.past.acts, &was.past.acts);
    // The same kind of thing done another way is one change, not something lost and something new.
    let mut changed = vec![];
    lost.retain(|a| match new.iter().position(|b| b.what == a.what) {
        Some(i) => {
            changed.push((a.clone(), new.remove(i)));
            false
        }
        None => true,
    });
    let spared: Vec<_> = missing(&was.past.refused, &now.past.refused).into_iter().filter(|a| !now.past.acts.contains(a)).collect();
    let nagging: Vec<_> = missing(&now.past.refused, &was.past.refused).into_iter().filter(|a| was.past.refused.contains(a)).collect();
    changed.iter().for_each(|(a, b)| {
        say("Did then", a);
        say("Would do instead", b);
    });
    lost.iter().for_each(|a| say("Wouldn't do any more", a));
    new.iter().for_each(|a| say("Would do now", a));
    spared.iter().for_each(|a| say("Wouldn't ask for any more, and you had said no", a));
    nagging.iter().for_each(|a| say("Would ask again for something you turned down", a));
    let fixed = was.end.is_err() && now.end.is_ok();
    let broke = was.end.is_ok() && now.end.is_err();
    if let (true, Err(e)) = (fixed, &was.end) {
        lines.push(format!("Would finish, where it stopped before: {}", short(e)));
        kinds.push("would finish, where it stopped before".into());
    }
    if let (true, Err(e)) = (broke, &now.end) {
        lines.push(format!("Would stop, where it finished before: {}", short(e)));
        kinds.push("would stop, where it finished before".into());
    }
    let gone = missing(&was.past.quiet, &now.past.quiet);
    let more = missing(&now.past.quiet, &was.past.quiet);
    let said = was.end.is_ok() && now.end.is_ok() && was.end != now.end;
    if !gone.is_empty() || !more.is_empty() || said {
        gone.iter().for_each(|w| lines.push(format!("Wouldn't say or save any more: {}", w)));
        more.iter().for_each(|w| lines.push(format!("Would say or save now: {}", w)));
        if let (true, Ok(e)) = (said, &now.end) {
            lines.push(format!("Would end with: {}", short(e)));
        }
        kinds.push("says or saves something else".into());
    }
    let verdict = if !lost.is_empty() || !nagging.is_empty() || broke {
        Verdict::Worse
    } else if !new.is_empty() || !changed.is_empty() {
        // Nobody has said whether they want this one.
        Verdict::Different
    } else if fixed || !spared.is_empty() {
        Verdict::Better
    } else if lines.is_empty() {
        Verdict::Same
    } else {
        Verdict::Different
    };
    Compared { verdict, lines, kinds }
}

pub struct Rehearsal {
    pub runs: Vec<Compared>,
}

impl Rehearsal {
    pub fn count(&self, v: Verdict) -> usize {
        self.runs.iter().filter(|r| r.verdict == v).count()
    }

    /// The line for the install question, worked out here so no agent can word it.
    pub fn text(&self) -> String {
        let n = self.runs.len();
        if n == 0 {
            return "There are no past runs to try it on.".into();
        }
        let parts: Vec<String> = [
            (Verdict::Same, "would go the same way"),
            (Verdict::Better, "would go better"),
            (Verdict::Worse, "would go worse"),
            (Verdict::Different, "would go differently"),
            (Verdict::Unknown, "can't be told"),
        ].iter().filter_map(|(v, w)| match self.count(*v) {
            0 => None,
            c if c == n => Some(format!("{} {}", if n == 1 { "it" } else { "all of them" }, w)),
            c => Some(format!("{} {}", c, w)),
        }).collect();
        format!("Tried on its last {}: {}.", if n == 1 { "run".into() } else { format!("{} runs", n) }, parts.join(", "))
    }

    pub fn json(&self) -> String {
        let c = |v| self.count(v);
        format!("{{\"ok\":true,\"runs\":{},\"same\":{},\"better\":{},\"worse\":{},\"different\":{},\"unknown\":{},\"text\":{},\"each\":[{}]}}",
            self.runs.len(), c(Verdict::Same), c(Verdict::Better), c(Verdict::Worse), c(Verdict::Different), c(Verdict::Unknown), json::q(&self.text()),
            self.runs.iter().map(|r| format!("{{\"verdict\":{},\"lines\":{},\"kinds\":{}}}", json::q(r.verdict.word()), json::list(&r.lines), json::list(&r.kinds))).collect::<Vec<_>>().join(","))
    }
}

/// Newest first, as they're kept.
pub fn rehearse(new: &str, runs: &[Json], model: Model) -> Rehearsal {
    let mut left = super::fool::purse();
    Rehearsal { runs: runs.iter().take(MAX_RUNS).map(|r| {
        // Each run gets as much computing as a test does, and no more.
        new_budget();
        let mut c = compare(new, r, model);
        // One that does the same and is easier to fool isn't the same.
        if c.verdict != Verdict::Unknown && left > 0 {
            for f in super::fool::on_run(new, r, &mut left).worse {
                c.verdict = Verdict::Worse;
                c.lines.push(f.line);
                c.kinds.push(f.kind);
            }
        }
        c
    }).collect() }
}
