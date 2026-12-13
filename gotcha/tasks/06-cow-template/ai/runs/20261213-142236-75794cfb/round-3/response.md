```rust
use std::borrow::Cow;

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Unclosed,
    InvalidName,
    UnknownName,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenderError {
    pub offset: usize,
    pub kind: ErrorKind,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self.kind {
            ErrorKind::Unclosed => "unclosed substitution",
            ErrorKind::InvalidName => "invalid substitution name",
            ErrorKind::UnknownName => "unknown substitution name",
        };
        write!(f, "{} at byte offset {}", what, self.offset)
    }
}

impl std::error::Error for RenderError {}

/// Cross-slice names up to this size are assembled on the stack.
const NAME_INLINE: usize = 32;

/* ------------------------------------------------------------------ */
/* fragment accumulator                                                */
/* ------------------------------------------------------------------ */

/// Collects output fragments without allocating until it is known that
/// more than one non-empty fragment exists.
struct Emit<'a> {
    first: Option<&'a str>,
    buf: Option<String>,
}

impl<'a> Emit<'a> {
    fn new() -> Self {
        Emit { first: None, buf: None }
    }

    fn push(&mut self, frag: &'a str) {
        if frag.is_empty() {
            return;
        }
        if let Some(buf) = self.buf.as_mut() {
            buf.push_str(frag);
            return;
        }
        match self.first.take() {
            Some(f) => {
                let mut s = String::with_capacity(f.len() + frag.len());
                s.push_str(f);
                s.push_str(frag);
                self.buf = Some(s);
            }
            None => self.first = Some(frag),
        }
    }

    fn finish(self) -> Cow<'a, str> {
        match (self.first, self.buf) {
            (None, None) => Cow::Borrowed(""),
            (Some(f), None) => Cow::Borrowed(f),
            (_, Some(s)) => Cow::Owned(s),
        }
    }
}

/* ------------------------------------------------------------------ */
/* cursor over the concatenated UTF-8 byte stream                      */
/* ------------------------------------------------------------------ */

struct Cursor<'p, 'a> {
    parts: &'p [&'a str],
    i: usize,   // current slice
    o: usize,   // offset inside current slice
    pos: usize, // offset inside the concatenated stream
    fwd: usize, // monotone cache for "next non-empty slice"
}

impl<'p, 'a> Cursor<'p, 'a> {
    fn new(parts: &'p [&'a str]) -> Self {
        let mut c = Cursor {
            parts,
            i: 0,
            o: 0,
            pos: 0,
            fwd: 0,
        };
        c.norm();
        c
    }

    /// Skip empty slices / exhausted slices. Amortised O(1).
    fn norm(&mut self) {
        while self.i < self.parts.len() && self.o >= self.parts[self.i].len() {
            self.i += 1;
            self.o = 0;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.norm();
        if self.i < self.parts.len() {
            Some(self.parts[self.i].as_bytes()[self.o])
        } else {
            None
        }
    }

    fn bump(&mut self) {
        self.norm();
        self.o += 1;
        self.pos += 1;
    }

    /// Byte right after the position `(i, o)` in the concatenated stream.
    fn byte_after(&mut self, i: usize, o: usize) -> Option<u8> {
        let len = self.parts[i].len();
        if o + 1 < len {
            Some(self.parts[i].as_bytes()[o + 1])
        } else {
            self.first_byte_after(i)
        }
    }

    fn first_byte_after(&mut self, i: usize) -> Option<u8> {
        let mut j = if self.fwd > i + 1 { self.fwd } else { i + 1 };
        while j < self.parts.len() && self.parts[j].is_empty() {
            j += 1;
        }
        self.fwd = j;
        if j < self.parts.len() {
            Some(self.parts[j].as_bytes()[0])
        } else {
            None
        }
    }
}

/* ------------------------------------------------------------------ */
/* helpers                                                             */
/* ------------------------------------------------------------------ */

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Validates `[A-Za-z_][A-Za-z0-9_]*` across slice boundaries without allocating.
fn is_valid_name(parts: &[&str], mut si: usize, mut so: usize, len: usize) -> bool {
    if len == 0 {
        return false;
    }
    let mut rem = len;
    let mut first = true;
    while rem > 0 {
        if si >= parts.len() || so >= parts[si].len() {
            return false;
        }
        let bs = parts[si].as_bytes();
        let take = std::cmp::min(rem, bs.len() - so);
        for &c in &bs[so..so + take] {
            let ok = if first {
                is_name_start(c)
            } else {
                is_name_char(c)
            };
            if !ok {
                return false;
            }
            first = false;
        }
        rem -= take;
        si += 1;
        so = 0;
    }
    true
}

/// Copies a possibly cross-slice name into `dst` (must hold `len` bytes).
fn copy_name(parts: &[&str], mut si: usize, mut so: usize, len: usize, dst: &mut [u8]) {
    let mut rem = len;
    let mut d = 0;
    while rem > 0 {
        let bs = parts[si].as_bytes();
        let take = std::cmp::min(rem, bs.len() - so);
        dst[d..d + take].copy_from_slice(&bs[so..so + take]);
        d += take;
        rem -= take;
        si += 1;
        so = 0;
    }
}

/* ------------------------------------------------------------------ */
/* renderer                                                            */
/* ------------------------------------------------------------------ */

pub fn render_parts<'a, F>(
    parts: &[&'a str],
    mut lookup: F,
) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut cur = Cursor::new(parts);
    let mut out = Emit::new();

    loop {
        let b = match cur.peek() {
            None => break,
            Some(b) => b,
        };

        if b == b'$' {
            let after = {
                let (i, o) = (cur.i, cur.o);
                cur.byte_after(i, o)
            };
            match after {
                // escape: emits the source fragment holding the first '$'
                Some(b'$') => {
                    let si = cur.i;
                    let so = cur.o;
                    let src: &'a str = parts[si];
                    let frag: &'a str = &src[so..so + 1];
                    cur.bump();
                    cur.bump();
                    out.push(frag);
                    continue;
                }
                // substitution
                Some(b'{') => {
                    let dollar_pos = cur.pos;
                    cur.bump(); // '$'
                    cur.bump(); // '{'
                    cur.norm();

                    let n_i = cur.i;
                    let n_o = cur.o;
                    let n_pos = cur.pos;

                    // locate the first '}' anywhere after '${'
                    let mut close: Option<(usize, usize, usize)> = None;
                    if n_i < parts.len() {
                        let mut si = n_i;
                        let mut so = n_o;
                        let mut acc = 0usize;
                        'search: while si < parts.len() {
                            let bs = parts[si].as_bytes();
                            let mut k = so;
                            while k < bs.len() {
                                if bs[k] == b'}' {
                                    close = Some((si, k, acc + (k - so)));
                                    break 'search;
                                }
                                k += 1;
                            }
                            acc += bs.len() - so;
                            si += 1;
                            so = 0;
                        }
                    }

                    let (c_i, c_o, name_len) = match close {
                        Some(t) => t,
                        None => {
                            return Err(RenderError {
                                offset: dollar_pos,
                                kind: ErrorKind::Unclosed,
                            })
                        }
                    };

                    if !is_valid_name(parts, n_i, n_o, name_len) {
                        return Err(RenderError {
                            offset: dollar_pos,
                            kind: ErrorKind::InvalidName,
                        });
                    }

                    let value: Option<&'a str> = if n_i == c_i {
                        // name lives inside one slice: hand out a direct view
                        let src: &'a str = parts[n_i];
                        lookup(&src[n_o..c_o])
                    } else if name_len <= NAME_INLINE {
                        let mut buf = [0u8; NAME_INLINE];
                        copy_name(parts, n_i, n_o, name_len, &mut buf[..name_len]);
                        let s = std::str::from_utf8(&buf[..name_len]).unwrap();
                        lookup(s)
                    } else {
                        let mut v = vec![0u8; name_len];
                        copy_name(parts, n_i, n_o, name_len, &mut v);
                        let s = String::from_utf8(v).unwrap();
                        lookup(&s)
                    };

                    match value {
                        Some(v) => out.push(v),
                        None => {
                            return Err(RenderError {
                                offset: dollar_pos,
                                kind: ErrorKind::UnknownName,
                            })
                        }
                    }

                    // continue right behind the closing brace
                    cur.i = c_i;
                    cur.o = c_o + 1;
                    cur.pos = n_pos + name_len + 1;
                    continue;
                }
                // lone '$' => plain text
                _ => {}
            }
        }

        // maximal plain text inside the current slice
        let t_i = cur.i;
        let t_o = cur.o;
        let src: &'a str = parts[t_i];
        let bs = src.as_bytes();
        let mut end = bs.len();
        let mut k = t_o + 1;
        while k < bs.len() {
            if bs[k] == b'$' {
                let nb = cur.byte_after(t_i, k);
                if matches!(nb, Some(b'$') | Some(b'{')) {
                    end = k;
                    break;
                }
            }
            k += 1;
        }
        out.push(&src[t_o..end]);
        cur.o = end;
        cur.pos += end - t_o;
    }

    Ok(out.finish())
}
```