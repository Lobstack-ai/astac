// Lays a program out the one way every Astac program is laid out.
//
// It moves spaces and nothing else. Which words are on which line is left to
// whoever wrote it, because in Astac a new line can end a statement. Before
// it hands anything back it reads its own work again: if one word came out
// different, or on another line, it gives an error and not a program.

use crate::diag::Diag;
use crate::lexer::{lex, TextPart, Tok, Token};

const STEP: &str = "  ";

/// A word as it matters: what it is, not where.
fn plain(t: &Token) -> (bool, Tok) {
    let tok = match &t.tok {
        Tok::Text(parts) => Tok::Text(parts.iter().map(|p| match p {
            TextPart::Expr(s, _) => TextPart::Expr(s.clone(), 0),
            p => p.clone(),
        }).collect()),
        t => t.clone(),
    };
    (t.nl_before, tok)
}

/// Something a `-` or a `(` after it belongs to.
fn ends_a_value(t: &Tok) -> bool {
    match t {
        // Words that are followed by a value, and are ordinary names otherwise.
        Tok::Ident(w) => !matches!(w.as_str(), "when" | "expect" | "stop"),
        Tok::Int(_) | Tok::Float(_) | Tok::Money(_) | Tok::Text(_) | Tok::True | Tok::False | Tok::RParen | Tok::RBracket | Tok::RBrace => true,
        _ => false,
    }
}

/// Whether there's a space between two words on one line. `had`: there was one.
fn space(before: Option<&Tok>, a: &Tok, b: &Tok, had: bool) -> bool {
    use Tok::*;
    match (a, b) {
        // `x => …` is read as two.
        (Eq, Gt) => had,
        (LParen | LBracket, _) | (_, RParen | RBracket | Comma | Colon) => false,
        (Comma | Colon, _) => true,
        (Dot, _) | (_, Dot) | (DotDot, _) | (_, DotDot) => false,
        (_, LBrace) | (LBrace, _) | (_, RBrace) | (RBrace, _) => true,
        (_, Arrow | Eq | EqEq | NotEq | Lt | Le | Gt | Ge | PlusEq | MinusEq | Plus | Star | Slash | Percent) => true,
        (Arrow | Eq | EqEq | NotEq | Lt | Le | Gt | Ge | PlusEq | MinusEq | Plus | Star | Slash | Percent, _) => true,
        // `a - b`, and `-b`.
        (_, Minus) => ends_a_value(a) || had,
        (Minus, _) => before.is_some_and(ends_a_value),
        // `f(a) else …`: a closing bracket or a text never runs into the next word.
        (RParen | RBracket | Text(_), b) if !opens(b) && *b != Bang => true,
        // `send!(…)` is one name. `invoices[0]` and `total(…)` are one thing, `if (…)` isn't.
        _ => had,
    }
}

fn opens(t: &Tok) -> bool {
    matches!(t, Tok::LBrace | Tok::LParen | Tok::LBracket)
}
fn closes(t: &Tok) -> bool {
    matches!(t, Tok::RBrace | Tok::RParen | Tok::RBracket)
}

/// The program, laid out. An error when it can't be read as words at all.
pub fn format(src: &str) -> Result<String, Diag> {
    let src = &src.replace("\r\n", "\n");
    let toks = lex(src, 1, 0)?;
    let mut out = String::new();
    // For everything open: whether it is the first left open by its line, which is the one that indents.
    let mut open: Vec<bool> = vec![];
    let mut at = 0;
    for (i, t) in toks.iter().enumerate() {
        let eof = t.tok == Tok::Eof;
        let gap = &src[at..t.span.start];
        at = t.span.end;
        let depth = open.iter().filter(|x| **x).count();
        // What stands between two words is spaces, new lines and comments.
        let parts: Vec<&str> = gap.split('\n').collect();
        for (n, line) in parts.iter().enumerate() {
            let words = line.trim();
            if n == 0 {
                if !words.is_empty() {
                    // After something, on the same line.
                    out.push_str(if out.is_empty() || out.ends_with('\n') { "" } else { "  " });
                    out.push_str(words);
                }
                continue;
            }
            // One empty line says as much as three. None at the start of a block, or of the file.
            let blank = parts[n].trim().is_empty();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            } else if parts[n - 1].trim().is_empty() && n > 1 && !out.is_empty() && !out.ends_with("\n\n") && !starts_block(&out) && !(blank && n + 1 == parts.len() && (eof || closes(&t.tok))) {
                out.push('\n');
            }
            if !blank {
                out.push_str(&STEP.repeat(depth));
                out.push_str(words);
            }
        }
        if eof {
            break;
        }
        if out.is_empty() || out.ends_with('\n') {
            let mut by = depth;
            if closes(&t.tok) {
                // A line that starts by closing goes back to where the line that opened it began.
                let mut left = open.clone();
                for u in toks[i..].iter().take_while(|u| closes(&u.tok) && (u.span == t.span || !u.nl_before)) {
                    let _ = u;
                    left.pop();
                }
                by = left.iter().filter(|x| **x).count();
            } else if i > 0 && carries_on(&toks[i - 1].tok, &t.tok) {
                by += 1;
            }
            out.push_str(&STEP.repeat(by));
        } else if i > 0 && space(i.checked_sub(2).map(|k| &toks[k].tok), &toks[i - 1].tok, &t.tok, !gap.is_empty()) {
            out.push(' ');
        }
        out.push_str(&src[t.span.start..t.span.end]);
        if opens(&t.tok) {
            // Two opened by one line are one step in, so `f([{` doesn't go three.
            let line = toks[..=i].iter().rposition(|u| u.nl_before).unwrap_or(0);
            let already = open_since(&toks[line..i]);
            open.push(!already);
        } else if closes(&t.tok) {
            open.pop();
        }
    }
    let out = format!("{}\n", out.trim_end());
    let again = lex(&out, 1, 0)?;
    if again.len() != toks.len() || again.iter().zip(&toks).any(|(a, b)| plain(a) != plain(b)) || comments(&out, &again) != comments(src, &toks) {
        return Err(Diag::new("Astac couldn't lay this out without changing it, so it left it alone.", toks[0].span));
    }
    Ok(out)
}

/// Whether anything these words opened is still open, and is one that indents.
fn open_since(toks: &[Token]) -> bool {
    let mut n = 0i32;
    for t in toks {
        if opens(&t.tok) {
            n += 1;
        } else if closes(&t.tok) && n > 0 {
            n -= 1;
        }
    }
    n > 0
}

fn starts_block(out: &str) -> bool {
    out.trim_end_matches('\n').ends_with(['{', '(', '['])
}

/// The rest of the line before: `.trim()`, `and …`, `+ …`, or after one of those.
fn carries_on(before: &Tok, t: &Tok) -> bool {
    use Tok::*;
    let joins = |t: &Tok| matches!(t, And | Or | Plus | Minus | Star | Slash | Percent | EqEq | NotEq | Lt | Le | Gt | Ge | Eq | PlusEq | MinusEq | Arrow | Not);
    matches!(t, Dot | And | Or | Plus | Star | Slash | Percent | EqEq | NotEq | Lt | Le | Gt | Ge) || joins(before)
}

fn comments(src: &str, toks: &[Token]) -> Vec<String> {
    let mut at = 0;
    let mut all = vec![];
    for t in toks {
        all.extend(src[at..t.span.start].split('\n').map(str::trim).filter(|l| !l.is_empty()).map(String::from));
        at = t.span.end;
    }
    all
}
