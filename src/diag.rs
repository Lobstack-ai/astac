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

#[derive(Debug, Clone)]
pub struct Diag {
    pub msg: String,
    pub span: Span,
    pub help: Option<String>,
}

impl Diag {
    pub fn new(msg: impl Into<String>, span: Span) -> Self {
        Diag { msg: msg.into(), span, help: None }
    }
    pub fn help(mut self, h: impl Into<String>) -> Self {
        self.help = Some(h.into());
        self
    }
}

impl Diag {
    /// Line and column in the program itself; zeros when it's somewhere else.
    pub fn json(&self, s: &Sources) -> String {
        self.json_as(s, "error")
    }
    /// The line of the program this is about, unless it's in something that comes with Astac.
    pub fn line(&self, s: &Sources) -> Option<usize> {
        let (name, src) = s.files.get(self.span.file).filter(|_| self.span.file >= 1 && self.span != Span::default())?;
        (!name.starts_with("astac/")).then(|| src[..self.span.start.min(src.len())].matches('\n').count() + 1)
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
