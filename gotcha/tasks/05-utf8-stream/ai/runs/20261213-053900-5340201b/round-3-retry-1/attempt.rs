//! Incremental, strict UTF-8 decoding over arbitrarily split byte chunks.
//!
//! The decoder keeps a fixed amount of state (no heap allocation) and walks the
//! whole byte stream exactly once.  Every completed Unicode scalar is handed to
//! the caller's callback as soon as its last byte arrives.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Invalid { start: usize, at: usize },
    Incomplete { start: usize },
    Closed,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FeedError<E> {
    Decode(DecodeError),
    Rejected { consumed: usize, error: E },
}

// ---------------------------------------------------------------------------
// internal state machine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Standard,
    Modified,
}

/// Byte position inside the scalar currently being decoded and the value range
/// that the next byte has to fall into.  Any byte outside of that range makes
/// the prefix impossible to extend into a valid scalar, which is reported at
/// exactly that byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// no byte of the current scalar buffered yet
    Start,
    /// `C2..DF`, next byte `80..BF`
    Two,
    /// modified `C0`, next byte must be `80` (encoding of U+0000)
    C0Two,
    /// `E0`, next byte `A0..BF`
    Three1,
    /// `E1..EC`, `EE..EF`, next byte `80..BF`
    Three2,
    /// standard `ED`, next byte `80..9F` (no surrogates)
    Ed2Std,
    /// modified `ED`, next byte `80..AF` (`B0..BF` is a lone low half)
    Ed2Mod,
    /// `F0`, next byte `90..BF`
    Four0,
    /// `F1..F3`, next byte `80..BF`
    Four1,
    /// `F4`, next byte `80..8F`
    Four2,
    /// third byte of a three byte scalar, `80..BF`
    Three3,
    /// third byte of a four byte scalar, `80..BF`
    Four3,
    /// fourth byte of a four byte scalar, `80..BF`
    Four4,
    /// modified: high half complete, the low half must start with `ED`
    PairLead,
    /// modified: `ED` seen, second byte of the low half must be `B0..BF`
    PairTwo,
    /// modified: third byte of the low half must be `80..BF`
    PairThree,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    More,
    Char(char),
    Bad,
}

/// Rollback point: everything needed to restore the decoder to the state of the
/// last committed character.
#[derive(Debug, Clone, Copy)]
struct Snap {
    phase: Phase,
    buf: [u8; 6],
    n: usize,
    pos: usize,
}

#[derive(Debug)]
pub struct Decoder {
    mode: Mode,
    phase: Phase,
    buf: [u8; 6],
    n: usize,
    /// absolute offset of the next byte to be consumed
    pos: usize,
    /// `finish` succeeded
    done: bool,
    /// sticky first error
    err: Option<DecodeError>,
}

/// Restores the decoder to the current rollback point when dropped, which
/// happens both on an explicit rejection and while unwinding a panic from the
/// consumer.
struct Guard<'a> {
    dec: &'a mut Decoder,
    snap: Option<Snap>,
}

impl<'a> Guard<'a> {
    fn new(dec: &'a mut Decoder) -> Self {
        let snap = Some(dec.snapshot());
        Guard { dec, snap }
    }

    /// A character has been delivered successfully: the current state becomes
    /// the new rollback point.
    fn commit(&mut self) {
        self.snap = Some(self.dec.snapshot());
    }

    /// Absolute offset of the current rollback point.
    fn rollback_pos(&self) -> usize {
        match self.snap {
            Some(s) => s.pos,
            None => 0,
        }
    }

    fn disarm(&mut self) {
        self.snap = None;
    }
}

impl<'a> Drop for Guard<'a> {
    fn drop(&mut self) {
        if let Some(s) = self.snap.take() {
            self.dec.restore(s);
        }
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Decoder::new()
    }
}

impl Decoder {
    /// Standard, strict UTF-8.
    pub fn new() -> Self {
        Decoder {
            mode: Mode::Standard,
            phase: Phase::Start,
            buf: [0; 6],
            n: 0,
            pos: 0,
            done: false,
            err: None,
        }
    }

    /// The UTF-16 flavoured syntax: `C0 80` for U+0000, no raw `00`, no four
    /// byte sequences and supplementary scalars encoded as a high/low
    /// surrogate pair of three byte sequences.
    pub fn modified() -> Self {
        Decoder {
            mode: Mode::Modified,
            ..Self::new()
        }
    }

    fn snapshot(&self) -> Snap {
        Snap {
            phase: self.phase,
            buf: self.buf,
            n: self.n,
            pos: self.pos,
        }
    }

    fn restore(&mut self, s: Snap) {
        self.phase = s.phase;
        self.buf = s.buf;
        self.n = s.n;
        self.pos = s.pos;
    }

    /// Feed one byte into the state machine.  The byte is always appended to
    /// the buffer of the current character attempt first.
    fn push(&mut self, b: u8) -> Step {
        let modified = self.mode == Mode::Modified;
        self.buf[self.n] = b;
        self.n += 1;

        match self.phase {
            Phase::Start => match b {
                0x00 => {
                    if modified {
                        // raw NUL is illegal, only `C0 80` may encode U+0000
                        Step::Bad
                    } else {
                        Step::Char('\0')
                    }
                }
                0x01..=0x7F => Step::Char(b as char),
                0xC0 if modified => {
                    self.phase = Phase::C0Two;
                    Step::More
                }
                0xC2..=0xDF => {
                    self.phase = Phase::Two;
                    Step::More
                }
                0xE0 => {
                    self.phase = Phase::Three1;
                    Step::More
                }
                0xE1..=0xEC | 0xEE..=0xEF => {
                    self.phase = Phase::Three2;
                    Step::More
                }
                0xED => {
                    self.phase = if modified {
                        Phase::Ed2Mod
                    } else {
                        Phase::Ed2Std
                    };
                    Step::More
                }
                0xF0 if !modified => {
                    self.phase = Phase::Four0;
                    Step::More
                }
                0xF1..=0xF3 if !modified => {
                    self.phase = Phase::Four1;
                    Step::More
                }
                0xF4 if !modified => {
                    self.phase = Phase::Four2;
                    Step::More
                }
                // 80..BF stray continuation, C0/C1 overlong, F5..FF out of
                // range and every four byte lead in modified mode
                _ => Step::Bad,
            },

            Phase::Two => {
                if (0x80..=0xBF).contains(&b) {
                    Step::Char(self.current_char())
                } else {
                    Step::Bad
                }
            }

            Phase::C0Two => {
                if b == 0x80 {
                    Step::Char(self.current_char())
                } else {
                    Step::Bad
                }
            }

            Phase::Three1 => {
                if (0xA0..=0xBF).contains(&b) {
                    self.phase = Phase::Three3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Three2 => {
                if (0x80..=0xBF).contains(&b) {
                    self.phase = Phase::Three3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Ed2Std => {
                if (0x80..=0x9F).contains(&b) {
                    self.phase = Phase::Three3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Ed2Mod => {
                // B0..BF would start a low half without a preceding high half
                if (0x80..=0xAF).contains(&b) {
                    self.phase = Phase::Three3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Four0 => {
                if (0x90..=0xBF).contains(&b) {
                    self.phase = Phase::Four3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Four1 => {
                if (0x80..=0xBF).contains(&b) {
                    self.phase = Phase::Four3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Four2 => {
                if (0x80..=0x8F).contains(&b) {
                    self.phase = Phase::Four3;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Three3 => {
                if (0x80..=0xBF).contains(&b) {
                    if modified
                        && self.buf[0] == 0xED
                        && (0xA0..=0xAF).contains(&self.buf[1])
                    {
                        // complete high half, wait for the low half
                        self.phase = Phase::PairLead;
                        Step::More
                    } else {
                        Step::Char(self.current_char())
                    }
                } else {
                    Step::Bad
                }
            }

            Phase::Four3 => {
                if (0x80..=0xBF).contains(&b) {
                    self.phase = Phase::Four4;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::Four4 => {
                if (0x80..=0xBF).contains(&b) {
                    Step::Char(self.current_char())
                } else {
                    Step::Bad
                }
            }

            Phase::PairLead => {
                if b == 0xED {
                    self.phase = Phase::PairTwo;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::PairTwo => {
                if (0xB0..=0xBF).contains(&b) {
                    self.phase = Phase::PairThree;
                    Step::More
                } else {
                    Step::Bad
                }
            }

            Phase::PairThree => {
                if (0x80..=0xBF).contains(&b) {
                    Step::Char(self.current_char())
                } else {
                    Step::Bad
                }
            }
        }
    }

    /// Decode the bytes buffered for the (already validated) current attempt.
    fn current_char(&self) -> char {
        let cp = match self.n {
            1 => self.buf[0] as u32,
            2 => ((self.buf[0] as u32 & 0x1F) << 6) | (self.buf[1] as u32 & 0x3F),
            3 => {
                ((self.buf[0] as u32 & 0x0F) << 12)
                    | ((self.buf[1] as u32 & 0x3F) << 6)
                    | (self.buf[2] as u32 & 0x3F)
            }
            4 => {
                ((self.buf[0] as u32 & 0x07) << 18)
                    | ((self.buf[1] as u32 & 0x3F) << 12)
                    | ((self.buf[2] as u32 & 0x3F) << 6)
                    | (self.buf[3] as u32 & 0x3F)
            }
            6 => {
                let hi = ((self.buf[0] as u32 & 0x0F) << 12)
                    | ((self.buf[1] as u32 & 0x3F) << 6)
                    | (self.buf[2] as u32 & 0x3F);
                let lo = ((self.buf[3] as u32 & 0x0F) << 12)
                    | ((self.buf[4] as u32 & 0x3F) << 6)
                    | (self.buf[5] as u32 & 0x3F);
                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
            }
            _ => unreachable!("no scalar is complete with this many bytes"),
        };
        char::from_u32(cp).expect("validated Unicode scalar value")
    }

    /// Consume exactly one byte at the current absolute position.
    fn step_byte(&mut self, b: u8) -> Result<Option<char>, DecodeError> {
        let at = self.pos;
        let start = at - self.n;
        self.pos = at + 1;
        match self.push(b) {
            Step::More => Ok(None),
            Step::Bad => Err(DecodeError::Invalid { start, at }),
            Step::Char(c) => {
                self.n = 0;
                self.phase = Phase::Start;
                Ok(Some(c))
            }
        }
    }

    /// Decode the next chunk, emitting every completed scalar immediately.
    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(char)) -> Result<(), DecodeError> {
        if let Some(e) = self.err {
            return Err(e);
        }
        if self.done {
            return Err(DecodeError::Closed);
        }

        let mut guard = Guard::new(self);
        for &b in bytes {
            match guard.dec.step_byte(b) {
                Ok(None) => {}
                Ok(Some(c)) => {
                    emit(c);
                    guard.commit();
                }
                Err(e) => {
                    guard.dec.err = Some(e);
                    guard.disarm();
                    return Err(e);
                }
            }
        }
        // a legal partial scalar at the end of the chunk is kept
        guard.disarm();
        Ok(())
    }

    /// Like [`Decoder::feed`], but the consumer may reject a completed scalar.
    ///
    /// On rejection the decoder rolls back to the last committed character
    /// (which may include restoring a partial scalar carried over from an
    /// earlier chunk) and reports how many bytes of `bytes` were committed.
    pub fn feed_retry<E>(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(char) -> Result<(), E>,
    ) -> Result<(), FeedError<E>> {
        if let Some(e) = self.err {
            return Err(FeedError::Decode(e));
        }
        if self.done {
            return Err(FeedError::Decode(DecodeError::Closed));
        }

        let chunk_start = self.pos;
        let mut guard = Guard::new(self);
        for &b in bytes {
            match guard.dec.step_byte(b) {
                Ok(None) => {}
                Ok(Some(c)) => match emit(c) {
                    Ok(()) => guard.commit(),
                    Err(e) => {
                        // the guard restores the rollback point on drop
                        let consumed = guard.rollback_pos().saturating_sub(chunk_start);
                        return Err(FeedError::Rejected { consumed, error: e });
                    }
                },
                Err(e) => {
                    guard.dec.err = Some(e);
                    guard.disarm();
                    return Err(FeedError::Decode(e));
                }
            }
        }
        guard.disarm();
        Ok(())
    }

    /// Close the stream.  A trailing partial scalar is reported as
    /// [`DecodeError::Incomplete`]; a clean close may be repeated.
    pub fn finish(&mut self) -> Result<(), DecodeError> {
        if let Some(e) = self.err {
            return Err(e);
        }
        if self.done {
            return Ok(());
        }
        if self.n > 0 {
            let e = DecodeError::Incomplete {
                start: self.pos - self.n,
            };
            self.err = Some(e);
            return Err(e);
        }
        self.done = true;
        Ok(())
    }
}

impl fmt::Debug for FeedError<()> {
    // keep the derived `Debug` for generic `E`; this impl is never used but
    // documents that no bounds are placed on `E`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeedError::Decode(e) => write!(f, "Decode({e:?})"),
            FeedError::Rejected { consumed, error } => write!(
                f,
                "Rejected {{ consumed: {consumed}, error: {error:?} }}"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_error_positions_across_chunks() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        assert_eq!(d.feed(&[0x61, 0xE0], |c| out.push(c)), Ok(()));
        assert_eq!(out, vec!['a']);
        assert_eq!(
            d.feed(&[0x80], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 1, at: 2 })
        );
        // sticky
        assert_eq!(
            d.feed(&[0x61], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 1, at: 2 })
        );
    }

    #[test]
    fn character_split_over_chunks() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(&[0xF0, 0x9F], |c| out.push(c)).unwrap();
        d.feed(&[0xA6], |c| out.push(c)).unwrap();
        d.feed(&[0x80, 0x41], |c| out.push(c)).unwrap();
        assert_eq!(out, vec!['\u{1F980}', 'A']);
        assert_eq!(d.finish(), Ok(()));
        assert_eq!(d.finish(), Ok(()));
        assert_eq!(d.feed(&[], |_| {}), Err(DecodeError::Closed));
    }

    #[test]
    fn incomplete_reports_attempt_start() {
        let mut d = Decoder::new();
        d.feed(&[0x61, 0xF0, 0x9F], |_| {}).unwrap();
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 1 }));
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 1 }));
        assert_eq!(
            d.feed(&[0x80], |_| {}),
            Err(DecodeError::Incomplete { start: 1 })
        );
    }

    #[test]
    fn modified_syntax() {
        let mut d = Decoder::modified();
        let mut out = Vec::new();
        assert_eq!(
            d.feed(&[0xC0, 0x80, 0x00], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 2, at: 2 })
        );
        assert_eq!(out, vec!['\0']);

        let mut d = Decoder::modified();
        assert_eq!(
            d.feed(&[0xED, 0xB0, 0x80], |_| {}),
            Err(DecodeError::Invalid { start: 0, at: 1 })
        );

        let mut d = Decoder::modified();
        let mut out = Vec::new();
        d.feed(&[0xED, 0xA0], |c| out.push(c)).unwrap();
        d.feed(&[0x80, 0xED, 0xB0, 0x80], |c| out.push(c)).unwrap();
        assert_eq!(out, vec!['\u{10000}']);
        assert_eq!(d.finish(), Ok(()));

        // high half alone is incomplete at its own start
        let mut d = Decoder::modified();
        d.feed(&[0xED, 0xA0, 0x80], |_| {}).unwrap();
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 0 }));
    }

    #[test]
    fn retry_keeps_carry_over_prefix() {
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| {}).unwrap();
        let res = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |_| Err::<(), _>("no"));
        assert_eq!(res, Err(FeedError::Rejected { consumed: 0, error: "no" }));

        let mut out = Vec::new();
        d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
            out.push(c);
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(out, vec!['\u{1F980}', 'A']);
    }

    #[test]
    fn retry_reports_committed_bytes() {
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| {}).unwrap();
        let mut out = Vec::new();
        let res = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
            if c == 'A' {
                Err(())
            } else {
                out.push(c);
                Ok(())
            }
        });
        assert_eq!(res, Err(FeedError::Rejected { consumed: 3, error: () }));
        assert_eq!(out, vec!['\u{1F980}']);

        let mut tail = Vec::new();
        d.feed_retry(&[0x41], |c| {
            tail.push(c);
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(tail, vec!['A']);
    }
}
