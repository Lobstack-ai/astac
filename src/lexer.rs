// Turns source text into tokens. Each token remembers where it started and
// whether a line break came before it, which the parser uses to end
// statements without semicolons.

use crate::diag::{Diag, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Int(i64),
    Float(f64),
    Money(i64), // cents
    Text(Vec<TextPart>),
    Ident(String),
    // keywords
    Fn, Let, Var, If, Else, While, For, In, Return, True, False, And, Or, Not,
    Type, Agent, Capability, Uses, Ask, Limit, Spend, Per, Match,
    // punctuation
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    Comma, Colon, Dot, DotDot, Arrow, Bang,
    Plus, Minus, Star, Slash, Percent,
    Eq, EqEq, NotEq, Lt, Le, Gt, Ge, PlusEq, MinusEq,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TextPart {
    Lit(String),
    // source of an interpolated expression and where it starts
    Expr(String, usize),
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
    pub nl_before: bool,
}

pub fn lex(src: &str, file: usize, base: usize) -> Result<Vec<Token>, Diag> {
    let b: Vec<char> = src.chars().collect();
    // byte offsets for each char index, so spans line up with the source
    let mut offs = Vec::with_capacity(b.len() + 1);
    let mut o = 0;
    for c in &b {
        offs.push(o);
        o += c.len_utf8();
    }
    offs.push(o);
    let sp = |s: usize, e: usize| Span { file, start: base + offs[s.min(b.len())], end: base + offs[e.min(b.len())] };

    let mut out = Vec::new();
    let mut i = 0;
    let mut nl = true;
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            nl = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < b.len() && b[i + 1] == '/' {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        let tok = if c.is_ascii_digit() {
            let mut s = String::new();
            let mut is_float = false;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '_') {
                if b[i] != '_' {
                    s.push(b[i]);
                }
                i += 1;
            }
            if i + 1 < b.len() && b[i] == '.' && b[i + 1].is_ascii_digit() {
                is_float = true;
                s.push('.');
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    s.push(b[i]);
                    i += 1;
                }
            }
            if is_float {
                Tok::Float(s.parse().unwrap())
            } else {
                match s.parse() {
                    Ok(n) => Tok::Int(n),
                    Err(_) => return Err(Diag::new("This number is too big.", sp(start, i))),
                }
            }
        } else if c == '$' {
            i += 1;
            let ds = i;
            let mut whole = String::new();
            while i < b.len() {
                if b[i].is_ascii_digit() {
                    whole.push(b[i]);
                } else if b[i] == ',' && i + 3 < b.len() + 0 && b[i + 1..].iter().take(3).all(|c| c.is_ascii_digit())
                    && !(i + 4 < b.len() && b[i + 4].is_ascii_digit())
                {
                    // a thousands comma, like $4,860
                } else {
                    break;
                }
                i += 1;
            }
            if whole.is_empty() {
                return Err(Diag::new("A money amount needs digits after the $, like $240 or $12.50.", sp(start, i.max(ds))));
            }
            let mut cents: i64 = 0;
            if i < b.len() && b[i] == '.' {
                i += 1;
                let cs = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                let frac: String = b[cs..i].iter().collect();
                if frac.len() != 2 {
                    return Err(Diag::new("Money uses exactly two digits for cents, like $12.50.", sp(start, i)));
                }
                cents = frac.parse().unwrap();
            }
            let w: i64 = whole.parse().map_err(|_| Diag::new("This amount is too big.", sp(start, i)))?;
            let Some(all) = w.checked_mul(100).and_then(|w| w.checked_add(cents)) else {
                return Err(Diag::new("This amount is too big.", sp(start, i)));
            };
            Tok::Money(all)
        } else if c == '"' && b[i..].starts_with(&['"', '"', '"']) {
            // Text exactly as written: no {…} and no escapes. Handy for holding a program.
            i += 3;
            let from = i;
            while i < b.len() && !b[i..].starts_with(&['"', '"', '"']) {
                i += 1;
            }
            if i >= b.len() {
                return Err(Diag::new("This text is missing its closing \"\"\".", sp(start, start + 3)));
            }
            let raw: String = b[from..i].iter().collect();
            i += 3;
            Tok::Text(vec![TextPart::Lit(dedent(&raw))])
        } else if c == '"' {
            i += 1;
            let mut parts = Vec::new();
            let mut cur = String::new();
            loop {
                if i >= b.len() {
                    return Err(Diag::new("This text is missing its closing \".", sp(start, i)));
                }
                let ch = b[i];
                if ch == '"' {
                    i += 1;
                    break;
                }
                if ch == '\\' && i + 1 < b.len() {
                    let e = b[i + 1];
                    cur.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        '"' => '"',
                        '\\' => '\\',
                        '{' => '{',
                        '}' => '}',
                        _ => return Err(Diag::new(format!("\\{} isn't a known escape. Use \\n, \\t, \\\", \\\\, \\{{ or \\}}.", e), sp(i, i + 2))),
                    });
                    i += 2;
                    continue;
                }
                if ch == '{' {
                    if !cur.is_empty() {
                        parts.push(TextPart::Lit(std::mem::take(&mut cur)));
                    }
                    i += 1;
                    let es = i;
                    let mut depth = 1;
                    while i < b.len() && depth > 0 {
                        match b[i] {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            '"' => {
                                // text inside the braces, like {names.join(", ")}
                                i += 1;
                                while i < b.len() && b[i] != '"' {
                                    if b[i] == '\\' {
                                        i += 1;
                                    }
                                    i += 1;
                                }
                                if i >= b.len() {
                                    return Err(Diag::new("This { in the text is never closed.", sp(es - 1, es)).help("Write \\{ for a real brace. For a whole program or JSON as text, put it between \"\"\" and \"\"\", where nothing needs a \\."));
                                }
                            }
                            _ => {}
                        }
                        if depth > 0 {
                            i += 1;
                        }
                    }
                    if i >= b.len() {
                        return Err(Diag::new("This { in the text is never closed.", sp(es - 1, es)).help("Write \\{ for a real brace. For a whole program or JSON as text, put it between \"\"\" and \"\"\", where nothing needs a \\."));
                    }
                    let inner: String = b[es..i].iter().collect();
                    parts.push(TextPart::Expr(inner, base + offs[es]));
                    i += 1;
                    continue;
                }
                cur.push(ch);
                i += 1;
            }
            if !cur.is_empty() || parts.is_empty() {
                parts.push(TextPart::Lit(cur));
            }
            Tok::Text(parts)
        } else if c.is_alphabetic() || c == '_' {
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let w: String = b[start..i].iter().collect();
            match w.as_str() {
                "fn" => Tok::Fn,
                "let" => Tok::Let,
                "var" => Tok::Var,
                "if" => Tok::If,
                "else" => Tok::Else,
                "while" => Tok::While,
                "for" => Tok::For,
                "in" => Tok::In,
                "return" => Tok::Return,
                "true" => Tok::True,
                "false" => Tok::False,
                "and" => Tok::And,
                "or" => Tok::Or,
                "not" => Tok::Not,
                "type" => Tok::Type,
                "agent" => Tok::Agent,
                "capability" => Tok::Capability,
                "uses" => Tok::Uses,
                "ask" => Tok::Ask,
                "limit" => Tok::Limit,
                "spend" => Tok::Spend,
                "per" => Tok::Per,
                "match" => Tok::Match,
                _ => Tok::Ident(w),
            }
        } else {
            let two = if i + 1 < b.len() { Some(b[i + 1]) } else { None };
            let (t, n) = match (c, two) {
                ('-', Some('>')) => (Tok::Arrow, 2),
                ('=', Some('=')) => (Tok::EqEq, 2),
                ('!', Some('=')) => (Tok::NotEq, 2),
                ('<', Some('=')) => (Tok::Le, 2),
                ('>', Some('=')) => (Tok::Ge, 2),
                ('+', Some('=')) => (Tok::PlusEq, 2),
                ('-', Some('=')) => (Tok::MinusEq, 2),
                ('.', Some('.')) => (Tok::DotDot, 2),
                ('(', _) => (Tok::LParen, 1),
                (')', _) => (Tok::RParen, 1),
                ('{', _) => (Tok::LBrace, 1),
                ('}', _) => (Tok::RBrace, 1),
                ('[', _) => (Tok::LBracket, 1),
                (']', _) => (Tok::RBracket, 1),
                (',', _) => (Tok::Comma, 1),
                (':', _) => (Tok::Colon, 1),
                ('.', _) => (Tok::Dot, 1),
                ('!', _) => (Tok::Bang, 1),
                ('+', _) => (Tok::Plus, 1),
                ('-', _) => (Tok::Minus, 1),
                ('*', _) => (Tok::Star, 1),
                ('/', _) => (Tok::Slash, 1),
                ('%', _) => (Tok::Percent, 1),
                ('=', _) => (Tok::Eq, 1),
                ('<', _) => (Tok::Lt, 1),
                ('>', _) => (Tok::Gt, 1),
                _ => {
                    let d = Diag::new(format!("Astac doesn't use the character '{}'.", c), sp(i, i + 1));
                    return Err(match (c, b.get(i + 1).copied().unwrap_or(' ')) {
                        ('&', _) => d.help("Write and between two conditions: a > 1 and b > 2."),
                        ('|', '|') => d.help("Write or between two conditions: a > 1 or b > 2."),
                        ('|', _) => d.help("To keep some of a list, write names.filter(n => n != \"\"). For anything else, go through it with for x in list { … }, and push what you want."),
                        ('?', _) => d.help("To pick one of two values, write if a > 1 { x } else { y }. For a call that might not work out, write else after it. There's no null either: use \"\", [] or a Bool to say there's nothing yet."),
                        ('\'', _) => d.help("Text goes in double quotes: \"like this\"."),
                        (';', _) => d.help("A statement ends at the end of its line."),
                        ('#', _) => d.help("A comment starts with //."),
                        _ => d,
                    });
                }
            };
            i += n;
            t
        };
        out.push(Token { tok, span: sp(start, i), nl_before: nl });
        nl = false;
    }
    out.push(Token { tok: Tok::Eof, span: sp(b.len(), b.len()), nl_before: true });
    Ok(out)
}

/// Drops the first line if it's empty, and the spaces every line starts with.
fn dedent(raw: &str) -> String {
    let raw = raw.strip_prefix('\n').unwrap_or(raw);
    let pad = raw.lines().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min().unwrap_or(0);
    let lines: Vec<&str> = raw.split('\n').map(|l| if l.len() >= pad && l.is_char_boundary(pad) { &l[pad..] } else { l.trim_start() }).collect();
    let mut out = lines.join("\n");
    // The line holding the closing quotes isn't part of the text.
    if let Some(p) = out.rfind('\n') {
        if out[p..].trim().is_empty() {
            out.truncate(p + 1);
        }
    }
    out
}
