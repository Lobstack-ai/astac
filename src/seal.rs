// Receipts nobody can quietly change.
//
// Each receipt ends with a fingerprint of itself and of the one before it. So
// one that's changed, taken out, put in or moved no longer fits, and neither
// does anything after it.
//
// It shows that something was changed. It can't stop somebody who has the
// whole computer from writing every receipt again from the start. For that, a
// person keeps the last fingerprint somewhere else, and asks later whether
// it's still in there.

/// SHA-256 (FIPS 180-4), written out because Astac depends on nothing.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    // The first 32 bits of the fractions of the cube roots of the first 64 primes, and of the square roots of the first 8.
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut m = data.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend((data.len() as u64 * 8).to_be_bytes());
    for block in m.chunks(64) {
        let mut w = [0u32; 64];
        for (i, b) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let a = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let b = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(a).wrapping_add(w[i - 7]).wrapping_add(b);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let t2 = s0.wrapping_add((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (x, y) in h.iter_mut().zip(v) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0; 32];
    for (o, x) in out.chunks_mut(4).zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// The fingerprint of a line that comes after `before`.
pub fn mark(before: &str, line: &str) -> String {
    hex(&sha256(format!("{}\n{}", before, line).as_bytes()))
}

fn is_mark(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// A line and its fingerprint, if it has one.
pub fn parts(l: &str) -> (&str, Option<&str>) {
    match l.rsplit_once('\t') {
        Some((a, m)) if is_mark(m) => (a, Some(m)),
        _ => (l, None),
    }
}

/// The new lines, each with its fingerprint, to go after what's already there.
pub fn after(kept: &str, lines: &[String]) -> String {
    // The first one with a mark also stands for every line from before there were marks.
    let mut last = match kept.lines().last().map(parts) {
        Some((_, Some(m))) => m.to_string(),
        _ if kept.is_empty() => String::new(),
        _ => hex(&sha256(kept.as_bytes())),
    };
    lines.iter().map(|l| {
        last = mark(&last, l);
        format!("{}\t{}\n", l, last)
    }).collect()
}

#[derive(Debug, PartialEq)]
pub enum Found {
    /// How many there are, how many of them have a mark, and the last mark.
    Whole { all: usize, marked: usize, last: Option<String> },
    /// The first line that doesn't fit, counted from 1.
    Changed(usize),
}

pub fn look(kept: &str) -> Found {
    let lines: Vec<&str> = kept.lines().collect();
    let first = lines.iter().position(|l| parts(l).1.is_some());
    let Some(first) = first else { return Found::Whole { all: lines.len(), marked: 0, last: None } };
    let old: String = lines[..first].iter().map(|l| format!("{}\n", l)).collect();
    let mut last = if old.is_empty() { String::new() } else { hex(&sha256(old.as_bytes())) };
    for (i, l) in lines.iter().enumerate().skip(first) {
        let (line, m) = parts(l);
        let want = mark(&last, line);
        if m != Some(want.as_str()) {
            // What came before the first mark can't say itself which line it was.
            return Found::Changed(if i == first && first > 0 { 1 } else { i + 1 });
        }
        last = want;
    }
    Found::Whole { all: lines.len(), marked: lines.len() - first, last: Some(last) }
}

/// Whether a fingerprint somebody kept is still in there. The first 8 letters or more will do.
pub fn has(kept: &str, mark: &str) -> bool {
    let mark = mark.trim().to_lowercase();
    mark.len() >= 8 && kept.lines().any(|l| parts(l).1.is_some_and(|m| m.starts_with(&mark)))
}
