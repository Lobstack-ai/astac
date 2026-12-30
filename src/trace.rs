// What a debugger walks through: every line a try-out ran, with the values it
// had there. A try-out is worked out from start to end every time and nothing
// it does is real, so it can be kept whole and stepped through in any
// direction.

use crate::diag::{bare, by_name, Sources, Span};
use crate::json::q;
use std::fmt::Write;

/// All of it together, so a program that loops a million times doesn't fill the screen's memory.
const ROOM: usize = 3_000_000;
const MAX_VARS: usize = 60;
const MAX_TEXT: usize = 200;

pub struct Step {
    span: Span,
    /// The names of the functions it is in, outermost first.
    stack: Vec<String>,
    vars: Vec<(String, String)>,
    out: usize,
    receipts: usize,
}

#[derive(Default)]
pub struct Trace {
    pub stack: Vec<String>,
    steps: Vec<Step>,
    used: usize,
    full: bool,
}

/// Writes a value only as far as anybody will read it.
struct Brief(String, usize);
impl Write for Brief {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for c in s.chars() {
            if self.1 == 0 {
                self.0.push('…');
                return Err(std::fmt::Error);
            }
            self.0.push(c);
            self.1 -= 1;
        }
        Ok(())
    }
}
pub fn brief(v: &dyn std::fmt::Display) -> String {
    let mut b = Brief(String::new(), MAX_TEXT);
    let _ = write!(b, "{}", v);
    b.0
}

impl Trace {
    /// Whether there is room for more.
    pub fn open(&self) -> bool {
        !self.full
    }

    pub fn step(&mut self, span: Span, vars: impl Iterator<Item = (String, String)>, out: usize, receipts: usize) {
        if self.full {
            return;
        }
        let vars: Vec<_> = vars.take(MAX_VARS).collect();
        self.used += 40 + vars.iter().map(|(a, b)| a.len() + b.len() + 8).sum::<usize>() + self.stack.iter().map(|s| s.len() + 3).sum::<usize>();
        if self.used > ROOM {
            self.full = true;
            return;
        }
        self.steps.push(Step { span, stack: self.stack.clone(), vars, out, receipts });
    }

    /// Only the lines of the program itself: what comes with the language isn't in the person's file.
    pub fn json(&self, s: &Sources) -> String {
        let steps: Vec<String> = self.steps.iter().filter_map(|x| {
            let (name, src) = s.files.get(x.span.file).filter(|_| x.span.file >= 1)?;
            if by_name(name) {
                return None;
            }
            let line = src.as_bytes()[..x.span.start.min(src.len())].iter().filter(|b| **b == b'\n').count() + 1;
            Some(format!("{{\"line\":{},\"stack\":[{}],\"vars\":[{}],\"out\":{},\"receipts\":{}}}", line,
                x.stack.iter().map(|n| q(&bare(n))).collect::<Vec<_>>().join(","),
                x.vars.iter().map(|(n, v)| format!("[{},{}]", q(n), q(v))).collect::<Vec<_>>().join(","), x.out, x.receipts))
        }).collect();
        format!("{{\"steps\":[{}],\"full\":{}}}", steps.join(","), self.full)
    }
}
