// Error messages that point at the exact place in the source, in plain words.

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
        let line = &text[line_start..line_end];
        let end = d.span.end.min(line_end).max(start + 1);
        let width = text[start..end.min(text.len())].chars().count().max(1);
        let gutter = line_no.to_string().len();
        let pad = " ".repeat(gutter);
        let mut s = format!("{}: {}\n{} --> {}:{}:{}\n{} |\n{} | {}\n{} | {}{}\n",
            kind, d.msg, pad, name, line_no, col, pad, line_no, line, pad,
            " ".repeat(col - 1), "^".repeat(width));
        if let Some(h) = &d.help {
            s.push_str(&format!("{} = help: {}\n", pad, h));
        }
        s
    }
}
