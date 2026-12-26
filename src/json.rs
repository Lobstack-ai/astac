// The little JSON that Astac writes. It never needs to read any.
pub fn q(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn list<S: AsRef<str>>(v: &[S]) -> String {
    format!("[{}]", v.iter().map(|s| q(s.as_ref())).collect::<Vec<_>>().join(","))
}

pub fn maybe(s: Option<&str>) -> String {
    s.map(q).unwrap_or("null".into())
}
