// Error messages that point at the exact place in the source, in plain words.

use crate::json;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Span {
    pub file: usize,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn to(self, other: Span) -> Span {
        Span { file: self.file, start: self.start, end: other.end.max(self.end) }
    }
}

/// A name with a hidden mark saying which package it's from. No program can write these two letters in a name.
const FROM: char = '\u{E000}';
const TO: char = '\u{E001}';

pub fn mark(from: &str, name: &str) -> String {
    format!("{}{}{}{}", FROM, from, TO, name)
}

/// The same words with every mark taken out, as a person wrote them.
pub fn bare(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find(FROM) {
        let Some(b) = rest[a..].find(TO) else { break };
        // Only a mark of ours. Somebody's text can hold these two letters, and none of it may go missing.
        let ours = by_name(&rest[a + FROM.len_utf8()..a + b]) || &rest[a + FROM.len_utf8()..a + b] == crate::packages::OLD_TESTS;
        out.push_str(if ours { &rest[..a] } else { &rest[..a + b + TO.len_utf8()] });
        rest = &rest[a + b + TO.len_utf8()..];
    }
    out + rest
}

/// The same, but when two things from different places have one name, it says which is which.
fn apart(s: &str) -> String {
    if !s.contains(FROM) {
        return s.to_string();
    }
    let marks: Vec<(&str, &str)> = s.split(FROM).skip(1).filter_map(|p| p.split_once(TO)).map(|(from, r)| (from, &r[..r.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(r.len())])).collect();
    let mut s = s.to_string();
    for (from, name) in &marks {
        if marks.iter().any(|m| m.1 == *name && m.0 != *from) && by_name(from) {
            s = s.replace(&mark(from, name), &format!("the {} of {}", name, crate::packages::plain(from)));
        }
    }
    bare(&s)
}

#[derive(Debug, Clone)]
pub struct Diag {
    pub msg: String,
    pub span: Span,
    pub help: Option<String>,
}

impl Diag {
    pub fn new(msg: impl Into<String>, span: Span) -> Self {
        Diag { msg: apart(&msg.into()), span, help: None }
    }
    pub fn help(mut self, h: impl Into<String>) -> Self {
        self.help = Some(bare(&h.into()));
        self
    }
}

impl Diag {
    /// Line and column in the program itself; zeros when it's somewhere else.
    pub fn json(&self, s: &Sources) -> String {
        self.json_as(s, "error")
    }
    /// The line of the program this is about, unless it's in something it imports by name.
    pub fn line(&self, s: &Sources) -> Option<usize> {
        let (name, src) = s.files.get(self.span.file).filter(|_| self.span.file >= 1 && self.span != Span::default())?;
        (!by_name(name)).then(|| src[..self.span.start.min(src.len())].matches('\n').count() + 1)
    }
    pub fn json_as(&self, s: &Sources, kind: &str) -> String {
        let (name, src) = &s.files[self.span.file.min(s.files.len() - 1)];
        let (line, col, end) = if self.span.file >= 1 && self.span != Span::default() {
            let start = self.span.start.min(src.len());
            let ls = src[..start].rfind('\n').map(|p| p + 1).unwrap_or(0);
            let le = src[start..].find('\n').map(|p| p + start).unwrap_or(src.len());
            let col = src[ls..start].chars().count() + 1;
            let e = self.span.end.min(le).max(start);
            (src[..start].matches('\n').count() + 1, col, col + src[start..e].chars().count().max(1))
        } else {
            (0, 0, 0)
        };
        format!("{{\"kind\":{},\"file\":{},\"line\":{},\"col\":{},\"end\":{},\"msg\":{},\"help\":{}}}",
            json::q(kind), json::q(name), line, col, end, json::q(&self.msg), json::maybe(self.help.as_deref()))
    }
}

/// Whether a file is a part that comes with Astac, or a package.
pub fn by_name(file: &str) -> bool {
    file.starts_with("astac/") || crate::packages::id(file).is_some()
}

pub struct Sources {
    pub files: Vec<(String, String)>,
}

impl Sources {
    pub fn render(&self, d: &Diag, kind: &str) -> String {
        let (name, text) = &self.files[d.span.file];
        let start = d.span.start.min(text.len());
        let line_start = text[..start].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end = text[start..].find('\n').map(|p| p + start).unwrap_or(text.len());
        let line_no = text[..start].matches('\n').count() + 1;
        let col = text[line_start..start].chars().count() + 1;
        let end = d.span.end.min(line_end).max(start);
        let width = text[start..end].chars().count().max(1);
        // A very long line shows only the part around the problem.
        let cut = if line_end - line_start > 200 { col.saturating_sub(41) } else { 0 };
        let line: String = text[line_start..line_end].chars().skip(cut).take(200).collect();
        let (shown, width) = (col - cut, width.min(200 - (col - cut - 1).min(199)));
        let gutter = line_no.to_string().len();
        let pad = " ".repeat(gutter);
        let mut s = format!("{}: {}\n{} --> {}:{}:{}\n{} |\n{} | {}\n{} | {}{}\n",
            kind, d.msg, pad, name, line_no, col, pad, line_no, line, pad,
            " ".repeat(shown - 1), "^".repeat(width));
        if let Some(h) = &d.help {
            s.push_str(&format!("{} = help: {}\n", pad, h));
        }
        s
    }
}
