// `astac server`: the language server protocol over stdin and stdout, so any
// editor that speaks it can check, lay out and explain Astac as it's written.
// It reads files beside the one being edited, for imports, and nothing else.
// It never runs a program.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

use crate::diag::{by_name, Sources, Span};
use crate::json::{q, Json};
use crate::{beside, editor, format, program};

/// Bigger than this isn't a program somebody is writing.
const MOST: usize = 32 << 20;

pub fn serve(input: &mut impl BufRead, out: &mut impl Write) -> std::io::Result<()> {
    let mut open: HashMap<String, String> = HashMap::new();
    while let Some(text) = message(input)? {
        let Some(m) = Json::parse(&text) else { continue };
        let id = m.get("id");
        let what = m.get("method").str().unwrap_or("");
        let p = m.get("params");
        let uri = p.get("textDocument").get("uri").str().unwrap_or("").to_string();
        let src = open.get(&uri).cloned().unwrap_or_default();
        let at = || offset(&src, p.get("position"));
        let result = match what {
            "initialize" => format!("{{\"capabilities\":{{\"textDocumentSync\":1,\"hoverProvider\":true,\"definitionProvider\":true,\"documentFormattingProvider\":true,\"completionProvider\":{{\"triggerCharacters\":[\".\"]}}}},\"serverInfo\":{{\"name\":\"astac\",\"version\":{}}}}}", q(crate::VERSION)),
            "exit" => return Ok(()),
            "textDocument/didOpen" | "textDocument/didChange" => {
                let doc = p.get("textDocument");
                let new = doc.get("text").str().or_else(|| p.get("contentChanges").list().last().and_then(|c| c.get("text").str())).unwrap_or("").to_string();
                send(out, &format!("{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":{},\"diagnostics\":[{}]}}}}", q(&uri), problems(&uri, &new)))?;
                open.insert(uri, new);
                continue;
            }
            "textDocument/didClose" => {
                open.remove(&uri);
                send(out, &format!("{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":{},\"diagnostics\":[]}}}}", q(&uri)))?;
                continue;
            }
            "textDocument/hover" => match editor::hover(&src, at(), &beside(&path(&uri))) {
                Some((s, (a, b))) => format!("{{\"contents\":{{\"kind\":\"markdown\",\"value\":{}}},\"range\":{}}}", q(&s), range(&src, a, b)),
                None => "null".into(),
            },
            "textDocument/definition" => match editor::made_at(&src, at()) {
                Some((a, b)) => format!("{{\"uri\":{},\"range\":{}}}", q(&uri), range(&src, a, b)),
                None => "null".into(),
            },
            "textDocument/completion" => {
                let kind = |k: &str| match k { "fn" => 3, "word" => 14, "agent" => 7, "type" | "enum" => 22, _ => 9 };
                let items: Vec<String> = editor::next(&src, at(), &beside(&path(&uri))).iter().map(|k| format!("{{\"label\":{},\"kind\":{},\"detail\":{},\"documentation\":{}}}", q(&editor::insert(k)), kind(k.kind), q(&k.line), q(&k.about))).collect();
                format!("[{}]", items.join(","))
            }
            "textDocument/formatting" => match format::format(&src) {
                Ok(new) if new != src => format!("[{{\"range\":{},\"newText\":{}}}]", range(&src, 0, src.len()), q(&new)),
                _ => "[]".into(),
            },
            "shutdown" => "null".into(),
            _ if *id != Json::Null => {
                send(out, &format!("{{\"jsonrpc\":\"2.0\",\"id\":{},\"error\":{{\"code\":-32601,\"message\":\"Astac doesn't do that.\"}}}}", id))?;
                continue;
            }
            _ => continue,
        };
        if *id != Json::Null {
            send(out, &format!("{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}", id, result))?;
        }
    }
    Ok(())
}

fn message(input: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut n = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                n = v.trim().parse::<usize>().ok();
            }
        }
    }
    let Some(n) = n.filter(|n| *n <= MOST) else { return Ok(None) };
    let mut b = vec![0; n];
    input.read_exact(&mut b)?;
    Ok(Some(String::from_utf8_lossy(&b).into_owned()))
}

fn send(out: &mut impl Write, s: &str) -> std::io::Result<()> {
    write!(out, "Content-Length: {}\r\n\r\n{}", s.len(), s)?;
    out.flush()
}

fn problems(uri: &str, src: &str) -> String {
    let file = path(uri);
    // A workspace's rules are a different kind of file.
    let r = if Path::new(&file).file_name().is_some_and(|n| n == "rules.astc") { program::load_rules(src) } else { program::load(&file, src, &beside(&file)) };
    let Err(r) = r else { return String::new() };
    r.problems.iter().map(|d| {
        let s: &Sources = &r.sources;
        let mine = d.span.file == 1 && d.span != Span::default();
        // In a file it imports: said at the top, with where it really is.
        let from = s.files.get(d.span.file).map(|f| f.0.as_str()).filter(|f| !mine && d.span.file > 1 && !by_name(f)).map(|f| format!("In {}: ", f)).unwrap_or_default();
        let (a, b) = if mine { (d.span.start.min(src.len()), d.span.end.min(src.len())) } else { (0, 0) };
        let help = d.help.as_ref().map(|h| format!("\n{}", h)).unwrap_or_default();
        format!("{{\"range\":{},\"severity\":1,\"source\":\"astac\",\"message\":{}}}", range(src, a, b.max(a)), q(&format!("{}{}{}", from, d.msg, help)))
    }).collect::<Vec<_>>().join(",")
}

/// The file an address like file:///home/dana/a%20b.astc means. Something else is a file that isn't saved anywhere yet.
fn path(uri: &str) -> String {
    let Some(p) = uri.strip_prefix("file://") else { return "program.astc".into() };
    let (b, mut out, mut i) = (p.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| p.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    // /C:/Users on Windows.
    let s = if s.as_bytes().get(2) == Some(&b':') { s[1..].to_string() } else { s };
    PathBuf::from(s).to_string_lossy().into_owned()
}

/// Editors count lines, and in a line the halves of UTF-16.
fn offset(src: &str, p: &Json) -> usize {
    let n = |k: &str| if let Json::Num(n) = p.get(k) { *n as usize } else { 0 };
    let mut at = 0;
    for _ in 0..n("line") {
        match src[at..].find('\n') {
            Some(i) => at += i + 1,
            None => return src.len(),
        }
    }
    let mut left = n("character");
    for c in src[at..].chars() {
        if left == 0 || c == '\n' {
            break;
        }
        left = left.saturating_sub(c.len_utf16());
        at += c.len_utf8();
    }
    at
}

fn range(src: &str, a: usize, b: usize) -> String {
    let at = |o: usize| {
        let line = src[..o].rfind('\n').map(|p| p + 1).unwrap_or(0);
        format!("{{\"line\":{},\"character\":{}}}", src[..o].matches('\n').count(), src[line..o].encode_utf16().count())
    };
    format!("{{\"start\":{},\"end\":{}}}", at(a), at(b))
}
