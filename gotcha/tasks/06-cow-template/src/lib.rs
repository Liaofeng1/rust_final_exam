#![forbid(unsafe_code)]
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pos {
    part: usize,
    byte: usize,
    total: usize,
}
impl Pos {
    fn normalize(&mut self, parts: &[&str]) {
        while self.part < parts.len() && self.byte == parts[self.part].len() {
            self.part += 1;
            self.byte = 0;
        }
    }
    fn byte(self, parts: &[&str]) -> Option<u8> {
        parts.get(self.part).map(|s| s.as_bytes()[self.byte])
    }
    fn step(&mut self, parts: &[&str]) {
        self.byte += 1;
        self.total += 1;
        self.normalize(parts);
    }
}
fn pieces<'a>(parts: &[&'a str], start: Pos, end: Pos, mut emit: impl FnMut(&'a str)) {
    if start.total == end.total {
        return;
    }
    for i in start.part..parts.len() {
        if i > end.part {
            break;
        }
        let lo = if i == start.part { start.byte } else { 0 };
        let hi = if i == end.part {
            end.byte
        } else {
            parts[i].len()
        };
        if hi > lo {
            emit(&parts[i][lo..hi]);
        }
        if i == end.part {
            break;
        }
    }
}
fn append<'a>(out: &mut Cow<'a, str>, part: &'a str) {
    if part.is_empty() {
        return;
    }
    if out.is_empty() {
        *out = Cow::Borrowed(part)
    } else {
        out.to_mut().push_str(part)
    }
}
pub fn render_parts<'a, F>(parts: &[&'a str], mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut out = Cow::Borrowed("");
    let mut cur = Pos {
        part: 0,
        byte: 0,
        total: 0,
    };
    cur.normalize(parts);
    let mut literal = cur;
    while let Some(ch) = cur.byte(parts) {
        if ch != b'$' {
            cur.step(parts);
            continue;
        }
        let dollar = cur;
        cur.step(parts);
        if !matches!(cur.byte(parts), Some(b'$' | b'{')) {
            continue;
        }
        pieces(parts, literal, dollar, |s| append(&mut out, s));
        if cur.byte(parts) == Some(b'$') {
            append(&mut out, &parts[dollar.part][dollar.byte..dollar.byte + 1]);
            cur.step(parts);
            literal = cur;
            continue;
        }
        cur.step(parts);
        let name = cur;
        let mut valid = true;
        while let Some(b) = cur.byte(parts) {
            if b == b'}' {
                break;
            }
            valid &= b == b'_'
                || b.is_ascii_alphabetic()
                || (cur.total != name.total && b.is_ascii_digit());
            cur.step(parts);
        }
        let error = |kind| RenderError {
            offset: dollar.total,
            kind,
        };
        if cur.byte(parts).is_none() {
            return Err(error(ErrorKind::Unclosed));
        }
        let n = cur.total - name.total;
        if n == 0 || !valid {
            return Err(error(ErrorKind::InvalidName));
        }
        let value = if n <= parts[name.part].len() - name.byte {
            lookup(&parts[name.part][name.byte..name.byte + n])
        } else if n <= 32 {
            let mut buf = [0; 32];
            let mut k = 0;
            pieces(parts, name, cur, |s| {
                buf[k..k + s.len()].copy_from_slice(s.as_bytes());
                k += s.len()
            });
            lookup(std::str::from_utf8(&buf[..n]).unwrap())
        } else {
            let mut text = String::with_capacity(n);
            pieces(parts, name, cur, |s| text.push_str(s));
            lookup(&text)
        };
        append(
            &mut out,
            value.ok_or_else(|| error(ErrorKind::UnknownName))?,
        );
        cur.step(parts);
        literal = cur;
    }
    pieces(parts, literal, cur, |s| append(&mut out, s));
    Ok(out)
}
