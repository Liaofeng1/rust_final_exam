```rust
use std::borrow::Cow;

/// Placeholder names that span several input slices and are at most this many
/// bytes long are materialised on the stack, never on the heap.
const STACK_NAME: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// `${` was opened but no `}` exists in the concatenated byte stream.
    Unclosed,
    /// The name does not match `[A-Za-z_][A-Za-z0-9_]*`.
    InvalidName,
    /// The name is well formed but `lookup` returned `None`.
    UnknownName,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenderError {
    /// Byte offset of the opening `$` inside the concatenated byte stream.
    pub offset: usize,
    pub kind: ErrorKind,
}

impl std::fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErrorKind::Unclosed => "unclosed placeholder",
            ErrorKind::InvalidName => "invalid placeholder name",
            ErrorKind::UnknownName => "unknown placeholder name",
        })
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at byte offset {}", self.kind, self.offset)
    }
}

impl std::error::Error for RenderError {}

/// Collects output fragments.
///
/// While at most one non-empty fragment has been produced nothing is allocated:
/// the single fragment is kept as a borrowed slice.  The `String` is only
/// created when a second non-empty fragment shows up.
struct Sink<'a> {
    first: Option<&'a str>,
    owned: Option<String>,
}

impl<'a> Sink<'a> {
    #[inline]
    fn new() -> Self {
        Sink { first: None, owned: None }
    }

    #[inline]
    fn push(&mut self, s: &'a str) {
        if s.is_empty() {
            return;
        }
        if let Some(buf) = self.owned.as_mut() {
            buf.push_str(s);
            return;
        }
        match self.first.take() {
            None => self.first = Some(s),
            Some(prev) => {
                let mut buf = String::with_capacity(prev.len() + s.len());
                buf.push_str(prev);
                buf.push_str(s);
                self.owned = Some(buf);
            }
        }
    }

    fn finish(self) -> Cow<'a, str> {
        match self.owned {
            Some(buf) => Cow::Owned(buf),
            None => Cow::Borrowed(self.first.unwrap_or("")),
        }
    }
}

/// First byte strictly after `(pi, j)` in the concatenated stream.
fn byte_after(parts: &[&str], pi: usize, j: usize) -> Option<(usize, usize, u8)> {
    let mut i = pi;
    let mut c = j + 1;
    loop {
        if i >= parts.len() {
            return None;
        }
        let p = parts[i];
        let pb = p.as_bytes();
        if c < pb.len() {
            return Some((i, c, pb[c]));
        }
        i += 1;
        c = 0;
    }
}

/// Move a position that sits at the end of a slice to the next real byte.
fn normalize(parts: &[&str], mut pi: usize, mut j: usize) -> (usize, usize) {
    while pi < parts.len() && j >= parts[pi].len() {
        pi += 1;
        j = 0;
    }
    (pi, j)
}

/// Number of bytes between the start of slice `from` and the start of slice `to`.
fn delta(parts: &[&str], from: usize, to: usize) -> usize {
    let mut d = 0usize;
    let mut i = from;
    while i < to {
        d += parts[i].len();
        i += 1;
    }
    d
}

/// Copy `len` name bytes starting at `(npi, nj)` into `buf`.
fn copy_name(parts: &[&str], npi: usize, nj: usize, len: usize, buf: &mut [u8]) {
    let mut t = 0usize;
    let mut a = npi;
    let mut c = nj;
    while t < len {
        let p = parts[a];
        let pb = p.as_bytes();
        let take = std::cmp::min(pb.len().saturating_sub(c), len - t);
        buf[t..t + take].copy_from_slice(&pb[c..c + take]);
        t += take;
        c += take;
        if t < len {
            a += 1;
            c = 0;
        }
    }
}

/// Handle a `${name}` whose name starts at `(npi, nj)`; the opening `$` sits at
/// byte `offset` of the concatenated stream.  Returns the position just past
/// the closing `}`.
fn subst<'a, F>(
    parts: &[&'a str],
    npi: usize,
    nj: usize,
    offset: usize,
    lookup: &mut F,
    sink: &mut Sink<'a>,
) -> Result<(usize, usize), RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    // Locate the first `}` and validate the name in one pass.
    let mut cpi = npi;
    let mut cj = nj;
    let mut len = 0usize;
    let mut valid = true;
    let mut at_start = true;
    let mut found = false;

    'find: while cpi < parts.len() {
        let p: &'a str = parts[cpi];
        let pb = p.as_bytes();
        while cj < pb.len() {
            let c = pb[cj];
            if c == b'}' {
                found = true;
                break 'find;
            }
            let ok = if at_start {
                c == b'_' || c.is_ascii_alphabetic()
            } else {
                c == b'_' || c.is_ascii_alphanumeric()
            };
            if !ok {
                valid = false;
            }
            at_start = false;
            len += 1;
            cj += 1;
        }
        cpi += 1;
        cj = 0;
    }

    if !found {
        return Err(RenderError { offset, kind: ErrorKind::Unclosed });
    }
    if at_start || !valid {
        return Err(RenderError { offset, kind: ErrorKind::InvalidName });
    }

    let value: Option<&'a str> = if cpi == npi {
        // Name lives inside one slice: hand out a direct reference.
        let p: &'a str = parts[npi];
        lookup(&p[nj..cj])
    } else if len <= STACK_NAME {
        let mut buf = [0u8; STACK_NAME];
        copy_name(parts, npi, nj, len, &mut buf);
        let s = std::str::from_utf8(&buf[..len]).expect("name is valid UTF-8");
        lookup(s)
    } else {
        let mut s = String::with_capacity(len);
        let mut t = 0usize;
        let mut a = npi;
        let mut c = nj;
        while t < len {
            let p: &'a str = parts[a];
            let pb = p.as_bytes();
            let take = std::cmp::min(pb.len().saturating_sub(c), len - t);
            s.push_str(&p[c..c + take]);
            t += take;
            c += take;
            if t < len {
                a += 1;
                c = 0;
            }
        }
        lookup(&s)
    };

    match value {
        Some(v) => sink.push(v),
        None => {
            return Err(RenderError { offset, kind: ErrorKind::UnknownName });
        }
    }

    Ok(normalize(parts, cpi, cj + 1))
}

/// Render `parts` as one UTF-8 byte stream.
///
/// `$$` emits the source slice holding the first `$`, `${name}` emits the value
/// returned by `lookup`, everything else is plain text.  Plain text fragments
/// never cross a slice boundary.
pub fn render_parts<'a, F>(
    parts: &[&'a str],
    mut lookup: F,
) -> Result<std::borrow::Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut sink = Sink::new();
    let mut pi = 0usize;   // current slice
    let mut base = 0usize; // byte offset of parts[pi][0] in the stream
    let mut run = 0usize;  // start of the pending plain run inside parts[pi]

    'outer: while pi < parts.len() {
        let p: &'a str = parts[pi];
        let b = p.as_bytes();
        let mut k = run;

        while k < b.len() {
            if b[k] != b'$' {
                k += 1;
                continue;
            }
            let (npi, nk, nbyte) = match byte_after(parts, pi, k) {
                Some(t) => t,
                None => {
                    // Lone `$` at the very end of the stream: plain text.
                    k += 1;
                    continue;
                }
            };
            match nbyte {
                b'$' => {
                    if k > run {
                        sink.push(&p[run..k]);
                    }
                    sink.push(&p[k..k + 1]);
                    let (rpi, rj) = normalize(parts, npi, nk + 1);
                    base += delta(parts, pi, rpi);
                    pi = rpi;
                    run = rj;
                    continue 'outer;
                }
                b'{' => {
                    if k > run {
                        sink.push(&p[run..k]);
                    }
                    let (rpi, rj) =
                        subst(parts, npi, nk + 1, base + k, &mut lookup, &mut sink)?;
                    base += delta(parts, pi, rpi);
                    pi = rpi;
                    run = rj;
                    continue 'outer;
                }
                _ => {
                    k += 1;
                }
            }
        }

        if b.len() > run {
            sink.push(&p[run..b.len()]);
        }
        base += b.len();
        pi += 1;
        run = 0;
    }

    Ok(sink.finish())
}
```