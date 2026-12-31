// What an editor asks while somebody is writing: what is this, what could
// come next, and where was it made. It reads words, not a finished program,
// so it still answers when the line being written is half done.

use crate::json::{self, q, Json};
use crate::lexer::{lex, Tok, Token};
use crate::program;

/// Something with a name.
#[derive(Debug, Clone)]
pub struct Known {
    pub name: String,
    /// The capability, app or agent it's in.
    pub of: Option<String>,
    pub kind: &'static str,
    /// Its first line, as it was written.
    pub line: String,
    pub about: String,
    /// Where, when it's in this program.
    pub at: Option<(usize, usize)>,
}

const WORDS: &[(&str, &str)] = &[
    ("agent", "A program with a name. `uses` says everything it can touch."),
    ("uses", "Everything this can touch. Anything that isn't here is refused before it runs."),
    ("ask", "Asks a person. What can't be undone goes inside: `ask \"Send it?\" { mail.send!(…) } else { … }`. An `else` runs on a no, and `else why { … }` gets what they said with it. `ask each x in list \"…?\" { … }` puts a whole list on one card."),
    ("limit", "The most it may do in one run: `limit spend $100 per run`, `limit model 10 per run`, or `limit asks 40 per run`, which is 20 without this line."),
    ("sites", "The only websites it may open or send to. `with` says what it read may go in the address without asking: `sites \"wttr.in\" with \"cities.txt\"`."),
    ("runs", "When it starts by itself: `runs \"every weekday at 9:00\"`, or `runs \"when mail arrives\"`."),
    ("team", "Agents it can hand work to. None of them can touch more than it can."),
    ("helpers", "Agents outside this program it may give a job to, by name."),
    ("builds", "What it may give to agents it makes."),
    ("test", "Runs on made-up files and mail, never the real ones."),
    ("expect", "In a test: what has to be true."),
    ("let", "A name for a value. It doesn't change."),
    ("var", "A name for a value that can change."),
    ("fn", "A function. A `!` after its name says that it does something that can't be undone."),
    ("match", "Picks what to do by which one of its kinds a value is."),
    ("else", "What to do instead: after an `if`, a no, or a call that didn't work out."),
    ("for", "Goes through a list: `for name in names { … }`."),
    ("while", "Goes on as long as something is true."),
    ("if", "`if a > 1 { … } else { … }`. It can give back a value."),
    ("return", "Ends the function, with a value if it gives one."),
    ("import", "Brings in another file, a part of Astac, or a package: `import \"astac/text\"`."),
    ("type", "A record: a value with named parts."),
    ("enum", "A value that is exactly one of these."),
    ("app", "A connected app, and the actions of it this program uses."),
];

fn words_of(src: &str) -> Vec<Token> {
    // A word the lexer can't read, such as a text that isn't closed yet, ends what can be known. What's before it still counts.
    let mut cut = src.len();
    loop {
        match lex(&src[..cut], 1, 0) {
            Ok(t) => return t,
            Err(d) if d.span.start < cut && d.span.start > 0 => cut = d.span.start,
            Err(_) => return vec![],
        }
    }
}

fn name_of(t: &Token) -> Option<&str> {
    if let Tok::Ident(n) = &t.tok { Some(n) } else { None }
}

/// Everything a piece of source gives a name to at the top, or in an agent, an app or a capability.
pub fn known(src: &str, here: bool) -> Vec<Known> {
    let toks = words_of(src);
    let mut out: Vec<Known> = vec![];
    let (mut depth, mut of): (usize, Option<(String, usize)>) = (0, None);
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                depth = depth.saturating_sub(1);
                if of.as_ref().is_some_and(|o| o.1 == depth) {
                    of = None;
                }
            }
            _ => {}
        }
        let kind = match &t.tok {
            Tok::Fn => "fn",
            Tok::Agent => "agent",
            Tok::Capability => "capability",
            Tok::Type => "type",
            Tok::Ident(w) if (w == "app" || w == "enum") && t.nl_before => if w == "app" { "app" } else { "enum" },
            _ => continue,
        };
        let Some(n) = toks.get(i + 1).filter(|n| !n.nl_before) else { continue };
        let Some(name) = name_of(n) else { continue };
        if !t.nl_before || depth != of.as_ref().map(|o| o.1 + 1).unwrap_or(0) {
            continue;
        }
        // Up to its body, or the end of its line.
        let mut end = n.span.end;
        for u in &toks[i + 2..] {
            if u.nl_before || matches!(u.tok, Tok::LBrace | Tok::Eof) {
                break;
            }
            end = u.span.end;
        }
        out.push(Known { name: name.into(), of: of.as_ref().map(|o| o.0.clone()), kind, line: src[t.span.start..end].into(), about: above(src, t.span.start), at: here.then_some((n.span.start, n.span.end)) });
        if matches!(kind, "agent" | "capability" | "app") {
            of = Some((name.into(), depth));
        }
    }
    out
}

/// The comment right above a line.
fn above(src: &str, at: usize) -> String {
    let mut said: Vec<&str> = src[..at].lines().rev().skip(if src[..at].ends_with('\n') || at == 0 { 0 } else { 1 })
        .map_while(|l| l.trim().strip_prefix("//")).map(str::trim).collect();
    said.reverse();
    said.join(" ")
}

/// What can be named in this program: what it makes itself, what it brings in, and what LobstackOS gives.
fn all(src: &str, find: program::Finder) -> Vec<Known> {
    let mut out = known(src, true);
    let toks = words_of(src);
    for w in toks.windows(2) {
        if name_of(&w[0]) == Some("import") && w[0].nl_before {
            if let Tok::Text(p) = &w[1].tok {
                if let [crate::lexer::TextPart::Lit(path)] = &p[..] {
                    let part = program::PARTS.iter().find(|x| x.0 == path).map(|x| x.1.to_string());
                    if let Some(s) = part.or_else(|| find(path).ok()) {
                        out.extend(known(&s, false).into_iter().filter(|k| k.of.is_none()));
                    }
                }
            }
        }
    }
    out.extend(known(program::PRELUDE, false));
    out
}

struct Place<'a> {
    toks: &'a [Token],
    /// The word the cursor is in or right after.
    i: Option<usize>,
}

fn place(toks: &[Token], at: usize) -> Place<'_> {
    Place { toks, i: toks.iter().position(|t| t.span.start <= at && at <= t.span.end && name_like(&t.tok)) }
}
fn name_like(t: &Tok) -> bool {
    !matches!(t, Tok::Eof | Tok::Text(_) | Tok::Int(_) | Tok::Float(_) | Tok::Money(_)) && !matches!(t, Tok::LParen | Tok::RParen | Tok::LBrace | Tok::RBrace | Tok::LBracket | Tok::RBracket | Tok::Comma | Tok::Colon | Tok::Dot | Tok::DotDot | Tok::Bang)
}

impl Place<'_> {
    /// `mail` in `mail.send`.
    fn owner(&self, i: usize) -> Option<&str> {
        (i >= 2 && self.toks[i - 1].tok == Tok::Dot).then(|| name_of(&self.toks[i - 2])).flatten()
    }
}

fn find_known<'k>(src: &str, at: usize, all: &'k [Known]) -> Option<(&'k Known, (usize, usize))> {
    let toks = words_of(src);
    let p = place(&toks, at);
    let i = p.i?;
    let n = name_of(&toks[i])?;
    let dotted = i >= 1 && toks[i - 1].tok == Tok::Dot;
    let owner = p.owner(i);
    // `x.len()` is about whatever x is, and that isn't known here.
    let k = all.iter().find(|k| k.name == n && if dotted { k.of.is_some() && k.of.as_deref() == owner } else { k.of.is_none() || k.at.is_some_and(|a| a.0 == toks[i].span.start) || (k.at.is_some() && !matches!(k.kind, "agent" | "app")) })?;
    Some((k, (toks[i].span.start, toks[i].span.end)))
}

pub fn hover(src: &str, at: usize, find: program::Finder) -> Option<(String, (usize, usize))> {
    if let Some((k, span)) = find_known(src, at, &all(src, find)) {
        let line = match &k.of {
            Some(o) => format!("{}  // {}", k.line, o),
            None => k.line.clone(),
        };
        let last = if k.line.starts_with("fn ") && k.line.contains(&format!("{}!", k.name)) { "It can't be undone, so a person has to say yes first." } else { "" };
        let about = [k.about.as_str(), last].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join("\n\n");
        return Some((format!("```astac\n{}\n```{}{}", line, if about.is_empty() { "" } else { "\n\n" }, about), span));
    }
    let toks = words_of(src);
    let p = place(&toks, at);
    let i = p.i?;
    let (a, b) = (toks[i].span.start, toks[i].span.end);
    if i > 0 && toks[i - 1].tok == Tok::Dot {
        return None;
    }
    WORDS.iter().find(|w| w.0 == &src[a..b]).map(|w| (w.1.to_string(), (a, b)))
}

pub fn made_at(src: &str, at: usize) -> Option<(usize, usize)> {
    let mine = known(src, true);
    find_known(src, at, &mine).and_then(|(k, _)| k.at)
}

pub fn next(src: &str, at: usize, find: program::Finder) -> Vec<Known> {
    let at = at.min(src.len());
    // Nothing to offer inside a comment.
    let line = src[..at].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let toks = words_of(&src[..at]);
    let last = toks.iter().rev().find(|t| t.tok != Tok::Eof);
    if src[line..at].contains("//") && last.is_none_or(|t| t.span.end <= line + src[line..at].find("//").unwrap_or(0)) {
        return vec![];
    }
    // Or inside a text that isn't closed yet.
    if lex(&src[..at], 1, 0).is_err() {
        return vec![];
    }
    let all = all(src, find);
    let real: Vec<&Token> = toks.iter().filter(|t| t.tok != Tok::Eof).collect();
    let writing = real.last().is_some_and(|t| name_like(&t.tok) && t.span.end == at);
    let before = &real[..real.len() - writing as usize];
    if let [.., o, dot] = before {
        if dot.tok == Tok::Dot {
            let Some(owner) = name_of(o) else { return vec![] };
            return all.into_iter().filter(|k| k.of.as_deref() == Some(owner)).collect();
        }
    }
    let mut out: Vec<Known> = all.into_iter().filter(|k| k.of.is_none()).collect();
    out.extend(WORDS.iter().map(|w| Known { name: w.0.into(), of: None, kind: "word", line: String::new(), about: w.1.into(), at: None }));
    let mut seen = std::collections::HashSet::new();
    out.retain(|k| seen.insert(k.name.clone()));
    out
}

/// One question, for the browser build and the language server alike:
///   { ask: "hover" | "next" | "where", source, at }, where `at` counts bytes.
pub fn answer(j: &Json, find: program::Finder) -> String {
    let src = j.get("source").str().unwrap_or("");
    let mut at = if let Json::Num(n) = j.get("at") { (*n as usize).min(src.len()) } else { 0 };
    while !src.is_char_boundary(at) {
        at -= 1;
    }
    match j.get("ask").str() {
        Some("hover") => match hover(src, at, find) {
            Some((s, (a, b))) => format!("{{\"ok\":true,\"text\":{},\"from\":{},\"to\":{}}}", q(&s), a, b),
            None => "{\"ok\":true,\"text\":null}".into(),
        },
        Some("where") => match made_at(src, at) {
            Some((a, b)) => format!("{{\"ok\":true,\"from\":{},\"to\":{}}}", a, b),
            None => "{\"ok\":true,\"from\":null}".into(),
        },
        Some("next") => format!("{{\"ok\":true,\"next\":[{}]}}", next(src, at, find).iter()
            .map(|k| format!("{{\"name\":{},\"kind\":{},\"line\":{},\"about\":{}}}", q(&insert(k)), q(k.kind), json::maybe((!k.line.is_empty()).then_some(k.line.as_str())), q(&k.about))).collect::<Vec<_>>().join(",")),
        _ => "{\"ok\":false}".into(),
    }
}

/// What gets written when it's picked: an action that can't be undone comes with its `!`.
pub fn insert(k: &Known) -> String {
    if k.line.starts_with(&format!("fn {}!", k.name)) { format!("{}!", k.name) } else { k.name.clone() }
}
