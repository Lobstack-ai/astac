// Where words and numbers came from.
//
// A program reads things strangers wrote, and things that are private. Every
// text, number and amount remembers what it was read from, and keeps it when
// it's joined, cut, saved in a note, or handed to a teammate or a package. So
// the card can say "Mallory: from an email from billing@fly.io", and an address
// that carries something private isn't opened without a yes.
//
// It follows words, not choices. A program that looks at a letter and then
// writes a different one of its own has made its own words. That's enough for a
// program that was fooled, and not for one that was written to get around it.

use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Mail,
    File,
    Web,
    App,
    Calendar,
    Command,
    /// What started the run, when it isn't one of the others.
    Given,
    Helper,
    /// An AI model wrote it. What the model was shown is there beside it.
    Model,
    /// More than anybody would read.
    Many,
}

const KINDS: &[(Kind, &str)] = &[(Kind::Mail, "mail"), (Kind::File, "files"), (Kind::Web, "web"), (Kind::App, "app"), (Kind::Calendar, "calendar"),
    (Kind::Command, "code"), (Kind::Given, "given"), (Kind::Helper, "helper"), (Kind::Model, "model"), (Kind::Many, "many")];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Source {
    pub kind: Kind,
    /// Who sent the email, which file, which website.
    pub name: String,
}

impl Source {
    pub fn words(&self) -> String {
        let n = crate::interp::cut(&self.name, 80);
        match self.kind {
            Kind::Mail if n.is_empty() => "an email".into(),
            Kind::Mail => format!("an email from {}", n),
            Kind::File => format!("the file {}", n),
            Kind::Web => format!("the website {}", n),
            Kind::App => crate::explain::app_name(&n),
            Kind::Calendar => "your calendar".into(),
            Kind::Command => "what a command printed".into(),
            Kind::Given => "what started this run".into(),
            Kind::Helper => format!("{}'s answer", n),
            Kind::Model => "an AI model's answer".into(),
            Kind::Many => "other things it read".into(),
        }
    }
}

/// Nothing in it when the program wrote it itself.
#[derive(Debug, Clone, Default)]
pub struct From(Option<Rc<Vec<Source>>>);

/// The program's own words.
pub const OWN: From = From(None);
const MOST: usize = 12;

impl From {
    pub fn of(kind: Kind, name: impl Into<String>) -> From {
        From(Some(Rc::new(vec![Source { kind, name: name.into().chars().take(200).collect() }])))
    }

    pub fn list(&self) -> &[Source] {
        self.0.as_ref().map(|v| &v[..]).unwrap_or(&[])
    }

    pub fn own(&self) -> bool {
        self.0.is_none()
    }

    pub fn and(&self, o: &From) -> From {
        match (&self.0, &o.0) {
            (_, None) => self.clone(),
            (None, _) => o.clone(),
            (Some(a), Some(b)) if Rc::ptr_eq(a, b) || b.iter().all(|x| a.contains(x)) => self.clone(),
            (Some(a), Some(b)) => {
                let mut v: Vec<Source> = a.iter().chain(b.iter()).cloned().collect();
                v.sort();
                v.dedup();
                if v.len() > MOST {
                    v.truncate(MOST - 1);
                    v.push(Source { kind: Kind::Many, name: String::new() });
                }
                From(Some(Rc::new(v)))
            }
        }
    }

    /// "an email from ana@a.com and the file a.txt"
    pub fn words(&self) -> String {
        let l = self.list();
        // What a model was shown matters more than that a model wrote it, so it comes first. It's sorted that way.
        let mut v: Vec<String> = l.iter().take(3).map(|s| s.words()).collect();
        if l.len() > 3 {
            v.push(format!("{} more", l.len() - 3));
        }
        match v.as_slice() {
            [] => String::new(),
            [a] => a.clone(),
            [rest @ .., last] => format!("{} and {}", rest.join(", "), last),
        }
    }

    /// Kept beside a note: "mail:ana@a.com" on a line each.
    pub fn keep(&self) -> String {
        self.list().iter().map(|s| format!("{}:{}", KINDS.iter().find(|k| k.0 == s.kind).unwrap().1, s.name.replace(['\n', '\r'], " "))).collect::<Vec<_>>().join("\n")
    }

    pub fn kept(s: &str) -> From {
        s.lines().fold(OWN, |f, l| match l.split_once(':').and_then(|(k, n)| Some((KINDS.iter().find(|x| x.1 == k)?.0, n))) {
            Some((k, n)) => f.and(&From::of(k, n)),
            None => f.and(&From::of(Kind::Many, "")),
        })
    }
}
