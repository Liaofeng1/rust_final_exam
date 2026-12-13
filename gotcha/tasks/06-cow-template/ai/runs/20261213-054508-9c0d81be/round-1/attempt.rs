//! Borrow-friendly scanning of UTF-8 templates.
//!
//! * [`render`] substitutes `$`-references exactly one level deep.
//! * [`expand`] recursively interprets every value returned by the lookup
//!   callback and detects reference cycles.
//!
//! Both functions return a [`Cow`] that borrows from the template or from a
//! looked-up value whenever the whole result consists of a single non-empty
//! output fragment.

use std::borrow::Cow;
use std::collections::HashSet;

/// Why a template could not be processed.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ErrorKind {
    /// `${` was never closed by a `}`.
    Unclosed,
    /// The text between `${` and `}` is not a valid variable name.
    InvalidName,
    /// The name is well-formed but the callback returned `None`.
    UnknownName,
}

/// A syntax error found while rendering.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct RenderError {
    /// Byte offset of the opening `$` in the original template.
    pub offset: usize,
    pub kind: ErrorKind,
}

/// The reason an expansion failed.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ExpansionKind {
    /// A plain syntax error of the original grammar.
    Syntax(ErrorKind),
    /// The variable is already being expanded on the current path.
    Cycle,
}

/// An error found while expanding nested values.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct ExpansionError<'a> {
    /// Name of the variable owning the offending text, `None` for the root.
    pub source: Option<&'a str>,
    /// Byte offset of the offending `$` inside that text.
    pub offset: usize,
    pub kind: ExpansionKind,
}

/// `[A-Za-z_][A-Za-z0-9_]*`
fn is_valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let first = match bytes.first() {
        Some(&c) => c,
        None => return false,
    };
    if first != b'_' && !first.is_ascii_alphabetic() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&c| c == b'_' || c.is_ascii_alphanumeric())
}

// ---------------------------------------------------------------------------
// Output fragments
// ---------------------------------------------------------------------------

/// Collects the emitted fragments.
///
/// Nothing is allocated until a *second* non-empty fragment shows up, so a run
/// that produces at most one non-empty fragment always stays on the stack.
struct Out<'a> {
    single: Option<&'a str>,
    buffer: Option<String>,
}

impl<'a> Out<'a> {
    fn new() -> Self {
        Out {
            single: None,
            buffer: None,
        }
    }

    fn push(&mut self, fragment: &'a str) {
        if fragment.is_empty() {
            return;
        }
        if let Some(buffer) = self.buffer.as_mut() {
            buffer.push_str(fragment);
            return;
        }
        match self.single.take() {
            None => self.single = Some(fragment),
            Some(first) => {
                let mut buffer = String::with_capacity(first.len() + fragment.len());
                buffer.push_str(first);
                buffer.push_str(fragment);
                self.buffer = Some(buffer);
            }
        }
    }

    fn finish(self) -> Cow<'a, str> {
        match (self.single, self.buffer) {
            (Some(fragment), None) => Cow::Borrowed(fragment),
            (_, Some(buffer)) => Cow::Owned(buffer),
            (None, None) => Cow::Borrowed(""),
        }
    }
}

// ---------------------------------------------------------------------------
// Expansion stack
// ---------------------------------------------------------------------------

/// Number of suspended texts that live on the stack without any allocation.
const INLINE_FRAMES: usize = 9;
/// Number of active variable names that live on the stack without any allocation.
const INLINE_NAMES: usize = 8;

#[derive(Clone, Copy)]
struct Frame<'a> {
    /// The text being scanned.
    text: &'a str,
    /// Name of the variable this text came from, `None` for the root template.
    source: Option<&'a str>,
    /// Byte offset of the next character to look at.
    pos: usize,
    /// Byte offset where the current literal run starts.
    run: usize,
}

impl<'a> Frame<'a> {
    fn empty() -> Self {
        Frame {
            text: "",
            source: None,
            pos: 0,
            run: 0,
        }
    }
}

/// Stack of suspended texts; spills to the heap only beyond `INLINE_FRAMES`.
struct Frames<'a> {
    inline: [Frame<'a>; INLINE_FRAMES],
    len: usize,
    heap: Option<Vec<Frame<'a>>>,
}

impl<'a> Frames<'a> {
    fn new() -> Self {
        Frames {
            inline: [Frame::empty(); INLINE_FRAMES],
            len: 0,
            heap: None,
        }
    }

    fn push(&mut self, frame: Frame<'a>) {
        if let Some(heap) = self.heap.as_mut() {
            heap.push(frame);
            self.len += 1;
            return;
        }
        if self.len < INLINE_FRAMES {
            self.inline[self.len] = frame;
            self.len += 1;
            return;
        }
        let inline: &[Frame<'a>] = &self.inline;
        let mut heap = Vec::with_capacity(INLINE_FRAMES * 2);
        heap.extend_from_slice(&inline[..self.len]);
        heap.push(frame);
        self.heap = Some(heap);
        self.len += 1;
    }

    fn pop(&mut self) -> Option<Frame<'a>> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        match self.heap.as_mut() {
            Some(heap) => heap.pop(),
            None => Some(self.inline[self.len]),
        }
    }

    fn top(&self) -> Option<Frame<'a>> {
        if self.len == 0 {
            return None;
        }
        match self.heap.as_ref() {
            Some(heap) => Some(heap[self.len - 1]),
            None => Some(self.inline[self.len - 1]),
        }
    }

    fn set_top(&mut self, frame: Frame<'a>) {
        match self.heap.as_mut() {
            Some(heap) => heap[self.len - 1] = frame,
            None => self.inline[self.len - 1] = frame,
        }
    }
}

/// The set of variable names currently being expanded.
///
/// Up to `INLINE_NAMES` names are kept inline; a hash set takes over once the
/// path grows deeper, which keeps cycle detection cheap for very deep chains.
struct Path<'a> {
    inline: [&'a str; INLINE_NAMES],
    len: usize,
    set: Option<HashSet<&'a str>>,
}

impl<'a> Path<'a> {
    fn new() -> Self {
        Path {
            inline: [""; INLINE_NAMES],
            len: 0,
            set: None,
        }
    }

    fn contains(&self, name: &str) -> bool {
        match self.set.as_ref() {
            Some(set) => set.contains(name),
            None => {
                let inline: &[&'a str] = &self.inline;
                inline[..self.len].iter().any(|&n| n == name)
            }
        }
    }

    fn push(&mut self, name: &'a str) {
        if let Some(set) = self.set.as_mut() {
            set.insert(name);
            self.len += 1;
            return;
        }
        if self.len < INLINE_NAMES {
            self.inline[self.len] = name;
            self.len += 1;
            return;
        }
        let inline: &[&'a str] = &self.inline;
        let mut set = HashSet::with_capacity(INLINE_NAMES * 2);
        set.extend(inline[..self.len].iter().copied());
        set.insert(name);
        self.set = Some(set);
        self.len += 1;
    }

    fn pop(&mut self, name: &'a str) {
        self.len -= 1;
        if let Some(set) = self.set.as_mut() {
            set.remove(name);
        }
    }
}

fn expansion_error<'a>(
    source: Option<&'a str>,
    offset: usize,
    kind: ExpansionKind,
) -> ExpansionError<'a> {
    ExpansionError {
        source,
        offset,
        kind,
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Scans `template` from left to right and substitutes variables.
///
/// * `$$` emits a literal `$` taken from the first `$` of the pair.
/// * `${name}` is replaced by `lookup("name")`, inserted verbatim without any
///   further interpretation.
/// * Every other character, including a lone `$`, is ordinary text.  A maximal
///   run of ordinary text is one fragment; every substitution and every `$$`
///   is a fragment of its own.  Empty fragments are dropped.
///
/// The lookup callback is called exactly once per syntactically valid
/// occurrence that is reached, in input order, with no caching.  The first
/// error stops processing and is reported with the byte offset of the opening
/// `$`.
///
/// The result borrows when at most one non-empty fragment was produced.
pub fn render<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let bytes = template.as_bytes();
    let end = bytes.len();
    let mut out = Out::new();
    let mut pos = 0usize;
    let mut run = 0usize;

    while pos < end {
        if bytes[pos] != b'$' {
            pos += 1;
            continue;
        }

        // `$$` -> literal `$`
        if pos + 1 < end && bytes[pos + 1] == b'$' {
            out.push(&template[run..pos]);
            out.push(&template[pos..pos + 1]);
            pos += 2;
            run = pos;
            continue;
        }

        // `${name}`
        if pos + 1 < end && bytes[pos + 1] == b'{' {
            let mut close = pos + 2;
            while close < end && bytes[close] != b'}' {
                close += 1;
            }
            if close == end {
                return Err(RenderError {
                    offset: pos,
                    kind: ErrorKind::Unclosed,
                });
            }
            let name = &template[pos + 2..close];
            if !is_valid_name(name) {
                return Err(RenderError {
                    offset: pos,
                    kind: ErrorKind::InvalidName,
                });
            }
            out.push(&template[run..pos]);
            match lookup(name) {
                Some(value) => out.push(value),
                None => {
                    return Err(RenderError {
                        offset: pos,
                        kind: ErrorKind::UnknownName,
                    })
                }
            }
            pos = close + 1;
            run = pos;
            continue;
        }

        // A lone `$` is ordinary text.
        pos += 1;
    }

    out.push(&template[run..end]);
    Ok(out.finish())
}

/// Like [`render`], but every value handed back by `lookup` is itself scanned
/// with the same syntax, depth first and strictly left to right.
///
/// Fragments are counted per text: a literal run and every `$$` of one text
/// contribute one fragment each and fragments of different texts are never
/// merged.  Exactly one fragment is borrowed from the slice that produced it.
///
/// A variable whose name already occurs on the current expansion path fails
/// with `ExpansionKind::Cycle` without calling `lookup`.  Names are removed
/// from the path again when their value is finished, and nothing is cached, so
/// the same name may be looked up again later.
///
/// Errors carry the name of the variable owning the failing text (`None` for
/// the root template) plus the byte offset of the opening `$` inside that text.
/// The explicit frame stack keeps stack usage independent of the nesting depth.
pub fn expand<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, ExpansionError<'a>>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut out = Out::new();
    let mut path = Path::new();
    let mut frames = Frames::new();
    frames.push(Frame {
        text: template,
        source: None,
        pos: 0,
        run: 0,
    });

    while let Some(frame) = frames.top() {
        let text = frame.text;
        let bytes = text.as_bytes();
        let end = bytes.len();

        // The text is exhausted: flush the trailing literal run and return to
        // the caller of this variable.
        if frame.pos >= end {
            out.push(&text[frame.run..end]);
            frames.pop();
            if let Some(name) = frame.source {
                path.pop(name);
            }
            continue;
        }

        let pos = frame.pos;

        if bytes[pos] != b'$' {
            frames.set_top(Frame {
                pos: pos + 1,
                ..frame
            });
            continue;
        }

        // `$$` -> literal `$`
        if pos + 1 < end && bytes[pos + 1] == b'$' {
            out.push(&text[frame.run..pos]);
            out.push(&text[pos..pos + 1]);
            frames.set_top(Frame {
                pos: pos + 2,
                run: pos + 2,
                ..frame
            });
            continue;
        }

        // `${name}`
        if pos + 1 < end && bytes[pos + 1] == b'{' {
            let mut close = pos + 2;
            while close < end && bytes[close] != b'}' {
                close += 1;
            }
            if close == end {
                return Err(expansion_error(
                    frame.source,
                    pos,
                    ExpansionKind::Syntax(ErrorKind::Unclosed),
                ));
            }
            let name = &text[pos + 2..close];
            if !is_valid_name(name) {
                return Err(expansion_error(
                    frame.source,
                    pos,
                    ExpansionKind::Syntax(ErrorKind::InvalidName),
                ));
            }
            if path.contains(name) {
                return Err(expansion_error(frame.source, pos, ExpansionKind::Cycle));
            }
            let value = match lookup(name) {
                Some(value) => value,
                None => {
                    return Err(expansion_error(
                        frame.source,
                        pos,
                        ExpansionKind::Syntax(ErrorKind::UnknownName),
                    ))
                }
            };

            out.push(&text[frame.run..pos]);
            frames.set_top(Frame {
                pos: close + 1,
                run: close + 1,
                ..frame
            });
            path.push(name);
            frames.push(Frame {
                text: value,
                source: Some(name),
                pos: 0,
                run: 0,
            });
            continue;
        }

        // A lone `$` is ordinary text.
        frames.set_top(Frame {
            pos: pos + 1,
            ..frame
        });
    }

    Ok(out.finish())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn borrowed(c: &Cow<'_, str>) -> bool {
        matches!(c, Cow::Borrowed(_))
    }

    #[test]
    fn render_borrows_the_only_fragment() {
        let empty = String::new();
        let out = render("前缀${empty}", |_| Some(empty.as_str())).unwrap();
        assert_eq!(out, "前缀");
        assert!(borrowed(&out));
    }

    #[test]
    fn render_escapes_and_text() {
        let out = render("$$", |_| None).unwrap();
        assert_eq!(out, "$");
        assert!(borrowed(&out));

        let out = render("ab$$cd", |_| None).unwrap();
        assert_eq!(out, "ab$cd");
        assert!(!borrowed(&out));

        let out = render("前缀$", |_| None).unwrap();
        assert_eq!(out, "前缀$");
        assert!(borrowed(&out));

        let out = render("$$$${x}", |_| Some("v")).unwrap();
        assert_eq!(out, "$$v");
    }

    #[test]
    fn render_errors() {
        let e = render("x${abc", |_| None).unwrap_err();
        assert_eq!(
            e,
            RenderError {
                offset: 1,
                kind: ErrorKind::Unclosed
            }
        );

        let e = render("${a b}", |_| None).unwrap_err();
        assert_eq!(
            e,
            RenderError {
                offset: 0,
                kind: ErrorKind::InvalidName
            }
        );

        let e = render("ab${zz}", |_| None).unwrap_err();
        assert_eq!(
            e,
            RenderError {
                offset: 2,
                kind: ErrorKind::UnknownName
            }
        );
    }

    #[test]
    fn expand_keeps_fragments_apart_per_text() {
        let value = String::from("c");
        let out = expand("a${x}b", |_| Some(value.as_str())).unwrap();
        assert_eq!(out, "acb");
        assert!(!borrowed(&out));

        let out = expand("${x}", |_| Some(value.as_str())).unwrap();
        assert_eq!(out, "c");
        assert!(borrowed(&out));
    }

    #[test]
    fn expand_detects_cycles() {
        let value = String::from("${a}");
        let e = expand("x${a}", |_| Some(value.as_str())).unwrap_err();
        assert_eq!(
            e,
            ExpansionError {
                source: Some("a"),
                offset: 0,
                kind: ExpansionKind::Cycle
            }
        );
    }

    #[test]
    fn expand_deep_chain() {
        let vals: Vec<String> = (1..20000).map(|i| format!("${{n{i}}}")).collect();
        let out = expand("${n0}", |name| {
            match name.strip_prefix('n').and_then(|r| r.parse::<usize>().ok()) {
                Some(i) if i < vals.len() => Some(vals[i].as_str()),
                Some(_) => Some("end"),
                None => None,
            }
        })
        .unwrap();
        assert_eq!(out, "end");
        assert!(borrowed(&out));
    }
}
