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

impl std::fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErrorKind::Unclosed => "unclosed ${...}",
            ErrorKind::InvalidName => "invalid name",
            ErrorKind::UnknownName => "unknown name",
        })
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "render error at offset {}: {}", self.offset, self.kind)
    }
}

impl std::error::Error for RenderError {}

/// Byte immediately following the byte at `(pi, off)` in the concatenated stream.
fn peek_after(parts: &[&str], pi: usize, off: usize) -> Option<u8> {
    let s = parts[pi].as_bytes();
    if off + 1 < s.len() {
        Some(s[off + 1])
    } else {
        let mut i = pi + 1;
        while i < parts.len() {
            let t = parts[i].as_bytes();
            if !t.is_empty() {
                return Some(t[0]);
            }
            i += 1;
        }
        None
    }
}

/// Cursor over the concatenation of all parts (empty parts are transparent).
struct Cursor<'p, 'a> {
    parts: &'p [&'a str],
    pi: usize,
    oi: usize,
    pos: usize,
}

impl<'p, 'a> Cursor<'p, 'a> {
    fn new(parts: &'p [&'a str]) -> Self {
        Cursor {
            parts,
            pi: 0,
            oi: 0,
            pos: 0,
        }
    }

    fn settle(&mut self) {
        while self.pi < self.parts.len() && self.oi >= self.parts[self.pi].as_bytes().len() {
            self.pi += 1;
            self.oi = 0;
        }
    }

    fn peek_next(&mut self) -> Option<u8> {
        self.settle();
        if self.pi >= self.parts.len() {
            None
        } else {
            peek_after(self.parts, self.pi, self.oi)
        }
    }

    fn step(&mut self) -> Option<u8> {
        self.settle();
        if self.pi >= self.parts.len() {
            return None;
        }
        let b = self.parts[self.pi].as_bytes()[self.oi];
        self.oi += 1;
        self.pos += 1;
        Some(b)
    }
}

/// Append one (already materialised) fragment.  Empty fragments are ignored.
/// Allocation only happens when the second non-empty fragment shows up.
fn push_frag<'a>(first: &mut Option<&'a str>, owned: &mut Option<String>, frag: &'a str) {
    if frag.is_empty() {
        return;
    }
    if let Some(s) = owned.as_mut() {
        s.push_str(frag);
        return;
    }
    match first.take() {
        None => *first = Some(frag),
        Some(prev) => {
            let mut s = String::with_capacity(prev.len() + frag.len());
            s.push_str(prev);
            s.push_str(frag);
            *owned = Some(s);
        }
    }
}

/// Copy the name (from `parts[si][so]` up to `parts[ei][eo]`) into `dst`.
fn copy_name(parts: &[&str], si: usize, so: usize, ei: usize, eo: usize, dst: &mut [u8]) {
    let mut k = 0;
    let mut i = si;
    while i <= ei {
        let s = parts[i].as_bytes();
        let lo = if i == si { so } else { 0 };
        let hi = if i == ei { eo } else { s.len() };
        let n = hi - lo;
        dst[k..k + n].copy_from_slice(&s[lo..hi]);
        k += n;
        i += 1;
    }
}

/// Handle `${name}`: find the closing brace, validate, query.
/// On entry the cursor points at the opening `$` of `${`; on success it sits
/// just behind the closing `}` and the looked-up value is returned.
fn take_name<'p, 'a, F>(
    parts: &'p [&'a str],
    cur: &mut Cursor<'p, 'a>,
    dpos: usize,
    lookup: &mut F,
) -> Result<&'a str, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut name_len: usize = 0;
    let mut name_start: Option<(usize, usize)> = None;
    let mut name_last_pi: usize = 0;
    let mut close: Option<(usize, usize)> = None;

    // 1. first `}` in the remaining stream
    loop {
        cur.settle();
        if cur.pi >= parts.len() {
            return Err(RenderError {
                offset: dpos,
                kind: ErrorKind::Unclosed,
            });
        }
        let s = parts[cur.pi].as_bytes();
        match s[cur.oi..].iter().position(|&b| b == b'}') {
            Some(rel) => {
                let o = cur.oi + rel;
                if rel > 0 {
                    if name_start.is_none() {
                        name_start = Some((cur.pi, cur.oi));
                    }
                    name_last_pi = cur.pi;
                    name_len += rel;
                }
                close = Some((cur.pi, o));
                cur.pos += rel + 1;
                cur.oi = o + 1;
                break;
            }
            None => {
                let take = s.len() - cur.oi;
                if take > 0 {
                    if name_start.is_none() {
                        name_start = Some((cur.pi, cur.oi));
                    }
                    name_last_pi = cur.pi;
                    name_len += take;
                }
                cur.pos += take;
                cur.oi += take;
            }
        }
    }

    let (si, so) = match name_start {
        Some(v) => v,
        None => {
            return Err(RenderError {
                offset: dpos,
                kind: ErrorKind::InvalidName,
            })
        }
    };
    let (ei, eo) = match close {
        Some(v) => v,
        None => {
            return Err(RenderError {
                offset: dpos,
                kind: ErrorKind::InvalidName,
            })
        }
    };

    // 2. [A-Za-z_][A-Za-z0-9_]*
    let mut invalid = false;
    {
        let mut first_char = true;
        let mut i = si;
        'outer: while i <= ei {
            let s = parts[i].as_bytes();
            let lo = if i == si { so } else { 0 };
            let hi = if i == ei { eo } else { s.len() };
            for &b in &s[lo..hi] {
                let good = if first_char {
                    b.is_ascii_alphabetic() || b == b'_'
                } else {
                    b.is_ascii_alphanumeric() || b == b'_'
                };
                if !good {
                    invalid = true;
                    break 'outer;
                }
                first_char = false;
            }
            i += 1;
        }
    }
    if invalid {
        return Err(RenderError {
            offset: dpos,
            kind: ErrorKind::InvalidName,
        });
    }

    // 3. hand the name to the lookup
    if si == name_last_pi {
        // the name lives inside one single slice: borrow it in place
        let s: &'a str = parts[si];
        let nm = match std::str::from_utf8(&s.as_bytes()[so..so + name_len]) {
            Ok(v) => v,
            Err(_) => {
                return Err(RenderError {
                    offset: dpos,
                    kind: ErrorKind::InvalidName,
                })
            }
        };
        match lookup(nm) {
            Some(v) => Ok(v),
            None => Err(RenderError {
                offset: dpos,
                kind: ErrorKind::UnknownName,
            }),
        }
    } else if name_len <= 32 {
        // short cross-slice name: stack buffer only
        let mut buf = [0u8; 32];
        copy_name(parts, si, so, ei, eo, &mut buf[..name_len]);
        let nm = match std::str::from_utf8(&buf[..name_len]) {
            Ok(v) => v,
            Err(_) => {
                return Err(RenderError {
                    offset: dpos,
                    kind: ErrorKind::InvalidName,
                })
            }
        };
        match lookup(nm) {
            Some(v) => Ok(v),
            None => Err(RenderError {
                offset: dpos,
                kind: ErrorKind::UnknownName,
            }),
        }
    } else {
        // long cross-slice name: a temporary buffer is allowed here
        let mut buf = vec![0u8; name_len];
        copy_name(parts, si, so, ei, eo, &mut buf);
        let s = match String::from_utf8(buf) {
            Ok(v) => v,
            Err(_) => {
                return Err(RenderError {
                    offset: dpos,
                    kind: ErrorKind::InvalidName,
                })
            }
        };
        match lookup(&s) {
            Some(v) => Ok(v),
            None => Err(RenderError {
                offset: dpos,
                kind: ErrorKind::UnknownName,
            }),
        }
    }
}

pub fn render_parts<'a, F>(
    parts: &[&'a str],
    mut lookup: F,
) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut cur = Cursor::new(parts);
    let mut first: Option<&'a str> = None;
    let mut owned: Option<String> = None;

    loop {
        cur.settle();
        if cur.pi >= parts.len() {
            break;
        }
        let p: &'a str = parts[cur.pi];
        let pb: &[u8] = p.as_bytes();
        let oi = cur.oi;

        if pb[oi] == b'$' {
            match cur.peek_next() {
                Some(b'$') => {
                    // `$$` -> the source slice of the first `$`
                    let src: &'a str = &p[oi..oi + 1];
                    cur.step();
                    cur.step();
                    push_frag(&mut first, &mut owned, src);
                    continue;
                }
                Some(b'{') => {
                    let dpos = cur.pos;
                    cur.step();
                    cur.step();
                    let val = take_name(parts, &mut cur, dpos, &mut lookup)?;
                    push_frag(&mut first, &mut owned, val);
                    continue;
                }
                _ => {}
            }
        }

        // plain text: maximal run inside this one slice
        let start = oi;
        let mut end = oi;
        while end < pb.len() {
            if pb[end] == b'$' {
                match peek_after(parts, cur.pi, end) {
                    Some(b'$') | Some(b'{') => break,
                    _ => {}
                }
            }
            end += 1;
        }
        let frag: &'a str = &p[start..end];
        cur.oi = end;
        cur.pos += end - start;
        push_frag(&mut first, &mut owned, frag);
    }

    let out: Cow<'a, str> = match (owned, first) {
        (Some(s), _) => Cow::Owned(s),
        (None, Some(f)) => Cow::Borrowed(f),
        (None, None) => Cow::Borrowed(""),
    };
    Ok(out)
}
```