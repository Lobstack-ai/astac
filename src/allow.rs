// Payments a person has allowed ahead of time.
//
// Off until a person turns it on, for one installed agent and one payee, up to
// an amount each time and an amount each day. Someone new always asks, and so
// does anything over either amount. Only payments can be allowed this way:
// sending, deleting and everything else permanent asks every time.
//
// The agent can't see or change these. They're kept in .astac, where no program
// can write, and only the astac command (or the app) adds one.

use super::live::Act;
use super::*;

const FILE: &str = ".astac/allowed.txt";
const PAID: &str = ".astac/paid.txt";

#[derive(Debug, Clone, PartialEq)]
pub struct Allowed {
    pub agent: String,
    pub payee: String,
    pub each: i64,
    pub day: i64,
}

impl Allowed {
    pub fn words(&self) -> String {
        format!("{} may pay {} without asking, up to {} each time and {} a day", self.agent, self.payee, money(self.each), money(self.day))
    }
}

pub fn list(fs: &Fs) -> Vec<Allowed> {
    fs.read(FILE).unwrap_or_default().lines().filter_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        Some(Allowed { agent: f.first()?.to_string(), payee: f.get(1)?.to_string(), each: f.get(2)?.parse().ok()?, day: f.get(3)?.parse().ok()? })
    }).collect()
}

/// Replaces what was there for the same agent and payee. An amount of zero takes it away.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn set(fs: &mut Fs, a: Allowed) -> std::io::Result<()> {
    let mut all = list(fs);
    all.retain(|x| !(x.agent == a.agent && x.payee == a.payee));
    if a.each > 0 {
        all.push(a);
    }
    fs.write(FILE, &all.iter().map(|a| format!("{}\t{}\t{}\t{}\n", a.agent, a.payee, a.each, a.day)).collect::<String>())
}

/// What's inside a value, without the names of the types around it.
fn plainly(v: &Val) -> String {
    match v {
        Val::Record(_, f) if f.len() == 1 => plainly(&f[0].1),
        Val::Record(_, f) => f.iter().map(|(k, v)| format!("{}: {}", k, plainly(v))).collect::<Vec<_>>().join(", "),
        Val::List(l) => l.iter().map(plainly).collect::<Vec<_>>().join("\n"),
        v => v.to_string(),
    }
}

impl Act {
    /// How a receipt puts it.
    pub fn detail(&self) -> String {
        let a = |i: usize| self.args.get(i).map(|v| v.to_string()).unwrap_or_default();
        match self.what.as_str() {
            "mail.send" => format!("to {}: \"{}\"", a(0), a(1)),
            "pay.send" => format!("{} to {}", a(1), a(0)),
            "web.send" => format!("to {}", a(0)),
            "calendar.invite" => format!("{} to \"{}\", {} {}", a(0), a(1), a(2), a(3)),
            "calendar.add" => format!("\"{}\", {} {}", a(0), a(1), a(2)),
            "calendar.remove" => format!("\"{}\", {}", a(0), a(1)),
            "web.read" => a(0),
            "mail.inbox" => String::new(),
            _ if !self.names.is_empty() || self.args.is_empty() => self.names.iter().zip(&self.args).map(|(n, v)| format!("{} \"{}\"", n, short(&v.to_string()))).collect::<Vec<_>>().join(", "),
            _ => format!("\"{}\"", short(&a(0))),
        }
    }

    /// How the approval card puts it: everything, so a yes is to exactly this.
    pub fn words(&self) -> String {
        let a = |i: usize| self.args.get(i).map(|v| v.to_string()).unwrap_or_default();
        match self.what.as_str() {
            "mail.send" => format!("Email {}\nSubject: {}\n{}", a(0), a(1), a(2)),
            "pay.send" => format!("Pay {} {} for {}", a(0), a(1), a(2)),
            "web.read" => format!("Open {}", a(0)),
            "web.send" => format!("Send this to {}: {}", a(0), a(1)),
            "calendar.invite" => format!("Invite {} to \"{}\" on {} at {}", a(0), a(1), a(2), a(3)),
            "calendar.remove" => format!("Remove \"{}\" on {}", a(0), a(1)),
            "files.write" => format!("Replace {} with: {}", a(0), a(1)),
            "files.delete" => format!("Delete {}", a(0)),
            "code.push" => format!("Push the code: {}", a(0)),
            w => match (w.split_once('.'), self.names.is_empty()) {
                (Some((app, op)), false) => format!("{}\n{}", explain::first_up(&explain::app_words(app, op)), self.names.iter().zip(&self.args).map(|(n, v)| format!("{}: {}", n, plainly(v))).collect::<Vec<_>>().join("\n")),
                _ => self.detail(),
            },
        }
    }
}

impl<'p> Runtime<'p> {
    /// Whether everything a yes would do is a payment the person has already allowed.
    pub(super) fn may_pay(&self, acts: &[Act]) -> bool {
        // In the app, its own wallet rules decide.
        if acts.is_empty() || !self.installed || self.live.is_some() || self.trial || self.agent.as_deref() != Some(&self.lead) {
            return false;
        }
        let all = list(&self.fs);
        let today = (self.clock)().0;
        let paid = self.fs.read(PAID).unwrap_or_default();
        let mut new: HashMap<String, i64> = HashMap::new();
        for a in acts {
            let (Some(Val::Text(to, _)), Some(Val::Money(amt, _)), true) = (a.args.first(), a.args.get(1), a.what == "pay.send") else { return false };
            let Some(rule) = all.iter().find(|r| r.agent == self.lead && r.payee == *to) else { return false };
            let before: i64 = paid.lines().filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f.len() == 4 && f[0] == today && f[1] == self.lead && f[2] == to).then(|| f[3].parse::<i64>().unwrap_or(i64::MAX))
            }).fold(0, i64::saturating_add);
            let sum = new.entry(to.clone()).or_insert(before);
            *sum = sum.saturating_add(*amt);
            if *amt > rule.each || *sum > rule.day {
                return false;
            }
        }
        true
    }

    /// Every payment an installed agent makes counts toward the day, whoever said yes.
    pub(super) fn note_paid(&mut self, args: &[Val]) {
        if !self.installed || self.trial {
            return;
        }
        if let (Some(to), Some(Val::Money(amt, _))) = (args.first(), args.get(1)) {
            let to = to.to_string().replace(['\t', '\n', '\r'], " ");
            let line = format!("{}\t{}\t{}\t{}\n", (self.clock)().0, self.lead, to, amt);
            let _ = self.fs.append(PAID, &line);
        }
    }
}
