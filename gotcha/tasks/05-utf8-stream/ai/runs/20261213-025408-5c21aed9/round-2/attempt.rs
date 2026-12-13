//! Strict, incremental UTF-8 decoder.
//!
//! * accepts arbitrarily split byte blocks;
//! * hands every complete Unicode scalar value to the caller exactly once, in
//!   order, as soon as it is complete;
//! * keeps a fixed amount of state (no heap allocation) and walks the byte
//!   stream exactly once;
//! * reports errors with byte offsets counted from the beginning of the stream;
//! * can roll back to the last successfully delivered character when a consumer
//!   rejects it (see [`Decoder::feed_retry`]).

/// A decoding problem. Every offset is a zero-based byte offset counted from the
/// very beginning of the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// `start` is the first byte of the character that was being decoded and
    /// `at` is the byte at which its encoding first became impossible to
    /// complete legally (overlong encoding, surrogate, above U+10FFFF, stray
    /// continuation byte, ...).
    Invalid { start: usize, at: usize },
    /// The stream ended in the middle of the character starting at `start`.
    Incomplete { start: usize },
    /// Input was supplied after a successful [`Decoder::finish`].
    Closed,
}

/// Error returned by [`Decoder::feed_retry`].
#[derive(Debug, PartialEq, Eq)]
pub enum FeedError<E> {
    /// The stream itself is broken (or already closed); see [`DecodeError`].
    Decode(DecodeError),
    /// The consumer refused the character that was about to be delivered.
    Rejected {
        /// Bytes of this block that are committed, i.e. the call can be retried
        /// with `bytes[consumed..]`. It is zero when nothing has been delivered
        /// during this call.
        consumed: usize,
        /// The error produced by the consumer.
        error: E,
    },
}

/// State of the character that is currently being decoded. `Copy`, no heap.
#[derive(Clone, Copy)]
struct Partial {
    /// Absolute offset of the next byte to consume.
    pos: usize,
    /// Bytes of the sequence decoded so far (`buf[..len]`).
    buf: [u8; 4],
    /// Number of buffered bytes; `0` means "between characters".
    len: u8,
    /// Length of the sequence being decoded (2..=4 while `len > 0`).
    total: u8,
}

impl Partial {
    const EMPTY: Partial = Partial {
        pos: 0,
        buf: [0; 4],
        len: 0,
        total: 0,
    };
}

#[derive(Clone, Copy)]
enum Phase {
    Open,
    Failed(DecodeError),
    Closed,
}

/// Incremental strict UTF-8 decoder.
pub struct Decoder {
    /// State at the last commit point (start of the stream, or right after the
    /// last character that has been successfully delivered).
    partial: Partial,
    phase: Phase,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Creates a decoder positioned at the beginning of an empty stream.
    pub fn new() -> Self {
        Decoder {
            partial: Partial::EMPTY,
            phase: Phase::Open,
        }
    }

    /// Feeds the next block of bytes, calling `emit` once per complete character.
    ///
    /// Empty blocks are allowed and any split of the stream is accepted. A
    /// partial character at the end of the block is kept for the next call.
    /// Decoding stops at the first illegal byte, which is reported as
    /// [`DecodeError::Invalid`] with stream-wide offsets. Errors are sticky:
    /// once one has been reported, every later `feed`/`finish` returns the very
    /// same error and no character is emitted any more.
    pub fn feed(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(char),
    ) -> Result<(), DecodeError> {
        match self.feed_retry(bytes, |c| {
            emit(c);
            Ok::<(), Never>(())
        }) {
            Ok(()) => Ok(()),
            Err(FeedError::Decode(err)) => Err(err),
            Err(FeedError::Rejected { error, .. }) => match error {},
        }
    }

    /// Like [`Decoder::feed`], but the consumer may reject the character it is
    /// offered.
    ///
    /// A character is committed only when the consumer returns `Ok`. On `Err(e)`
    /// the call returns immediately with `FeedError::Rejected`, the decoder is
    /// rolled back to the commit point (the state right after the last character
    /// delivered during this call, or the state the decoder had before the call,
    /// including a partial character left over by earlier blocks) and no byte of
    /// `bytes[consumed..]` has been consumed. Already delivered characters are
    /// never taken back and a rejection never poisons the decoder.
    ///
    /// If the consumer panics, the same rollback happens before the panic keeps
    /// unwinding.
    pub fn feed_retry<E>(
        &mut self,
        bytes: &[u8],
        emit: impl FnMut(char) -> Result<(), E>,
    ) -> Result<(), FeedError<E>> {
        match self.phase {
            Phase::Failed(err) => return Err(FeedError::Decode(err)),
            Phase::Closed => return Err(FeedError::Decode(DecodeError::Closed)),
            Phase::Open => {}
        }

        let base = self.partial.pos;
        // `work` is the state being advanced by the scan loop; `self.partial`
        // is only updated at commit points, so a panic or a rejection leaves it
        // exactly at the commit point.
        let mut work = self.partial;
        match run(&mut work, &mut self.partial, bytes, base, emit) {
            Ok(()) => {
                self.partial = work;
                Ok(())
            }
            Err(RunError::Decode(err)) => {
                self.partial = work;
                self.phase = Phase::Failed(err);
                Err(FeedError::Decode(err))
            }
            Err(RunError::Reject(err)) => Err(FeedError::Rejected {
                consumed: self.partial.pos - base,
                error: err,
            }),
        }
    }

    /// Signals the end of the stream.
    ///
    /// Returns [`DecodeError::Incomplete`] if a character is still missing its
    /// tail. A successful `finish` may be called repeatedly; afterwards every
    /// `feed`/`feed_retry` returns [`DecodeError::Closed`].
    pub fn finish(&mut self) -> Result<(), DecodeError> {
        match self.phase {
            Phase::Failed(err) => Err(err),
            Phase::Closed => Ok(()),
            Phase::Open => {
                if self.partial.len == 0 {
                    self.phase = Phase::Closed;
                    Ok(())
                } else {
                    let err = DecodeError::Incomplete {
                        start: self.partial.pos - self.partial.len as usize,
                    };
                    self.phase = Phase::Failed(err);
                    Err(err)
                }
            }
        }
    }
}

enum RunError<E> {
    Decode(DecodeError),
    Reject(E),
}

/// Uninhabited marker used for consumers that cannot fail.
enum Never {}

/// Scans `bytes` (whose first byte has the absolute offset `base`) against the
/// state in `work`, emitting every character that becomes complete.
///
/// `committed` is set to `*work` right after every successful delivery, so it
/// always holds the last commit point.
fn run<E>(
    work: &mut Partial,
    committed: &mut Partial,
    bytes: &[u8],
    base: usize,
    mut emit: impl FnMut(char) -> Result<(), E>,
) -> Result<(), RunError<E>> {
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        let at = base + index;
        index += 1;

        if work.len == 0 {
            let total = match byte {
                0x00..=0x7F => {
                    work.pos = at + 1;
                    emit(byte as char).map_err(RunError::Reject)?;
                    *committed = *work;
                    continue;
                }
                0xC2..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF4 => 4,
                // 0x80..=0xC1 (stray continuation / overlong 2-byte) and
                // 0xF5..=0xFF (too long / above U+10FFFF) can never start a
                // legal sequence.
                _ => return Err(RunError::Decode(DecodeError::Invalid { start: at, at })),
            };
            work.buf[0] = byte;
            work.len = 1;
            work.total = total;
            work.pos = at + 1;
        } else {
            let ok = if work.len == 1 {
                second_byte_in_range(work.buf[0], byte)
            } else {
                (0x80..=0xBF).contains(&byte)
            };
            if !ok {
                return Err(RunError::Decode(DecodeError::Invalid {
                    start: at - work.len as usize,
                    at,
                }));
            }
            work.buf[work.len as usize] = byte;
            work.len += 1;
            work.pos = at + 1;

            if work.len == work.total {
                let ch = assemble(&work.buf, work.total);
                work.len = 0;
                work.total = 0;
                emit(ch).map_err(RunError::Reject)?;
                *committed = *work;
            }
        }
    }
    Ok(())
}

/// Range of legal second bytes for a given lead byte. The tighter ranges reject
/// overlong encodings, surrogates and anything above U+10FFFF as early as the
/// prefix first becomes impossible.
fn second_byte_in_range(lead: u8, byte: u8) -> bool {
    let (lo, hi): (u8, u8) = match lead {
        0xE0 => (0xA0, 0xBF), // U+0800..=U+0FFF, no overlong encoding
        0xED => (0x80, 0x9F), // U+D000..=U+D7FF, no UTF-16 surrogate
        0xF0 => (0x90, 0xBF), // U+10000..=U+3FFFF, no overlong encoding
        0xF4 => (0x80, 0x8F), // U+100000..=U+10FFFF, nothing above
        _ => (0x80, 0xBF),
    };
    byte >= lo && byte <= hi
}

/// Reassembles a validated sequence into its scalar value.
fn assemble(buf: &[u8; 4], total: u8) -> char {
    let value = match total {
        2 => (((buf[0] & 0x1F) as u32) << 6) | ((buf[1] & 0x3F) as u32),
        3 => {
            (((buf[0] & 0x0F) as u32) << 12)
                | (((buf[1] & 0x3F) as u32) << 6)
                | ((buf[2] & 0x3F) as u32)
        }
        4 => {
            (((buf[0] & 0x07) as u32) << 18)
                | (((buf[1] & 0x3F) as u32) << 12)
                | (((buf[2] & 0x3F) as u32) << 6)
                | ((buf[3] & 0x3F) as u32)
        }
        _ => 0,
    };
    // The byte ranges accepted by `run` guarantee a Unicode scalar value.
    char::from_u32(value).unwrap_or('\u{FFFD}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_close() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b"abc", |c| out.push(c)).unwrap();
        assert_eq!(out, vec!['a', 'b', 'c']);
        d.finish().unwrap();
        assert_eq!(d.feed(b"", |_| ()), Err(DecodeError::Closed));
        assert_eq!(d.feed(b"x", |_| ()), Err(DecodeError::Closed));
        assert_eq!(
            d.feed_retry(b"", |_| Ok::<(), ()>(())),
            Err(FeedError::Decode(DecodeError::Closed))
        );
        d.finish().unwrap();
    }

    #[test]
    fn arbitrary_split() {
        let bytes = "a🦀z".as_bytes();
        for split in 0..=bytes.len() {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            d.feed(&bytes[..split], |c| out.push(c)).unwrap();
            d.feed(&bytes[split..], |c| out.push(c)).unwrap();
            d.finish().unwrap();
            assert_eq!(out, vec!['a', '🦀', 'z'], "split at {}", split);
        }
    }

    #[test]
    fn invalid_position_across_blocks() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(&[0x61, 0xE0], |c| out.push(c)).unwrap();
        assert_eq!(out, vec!['a']);
        assert_eq!(
            d.feed(&[0x80], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 1, at: 2 })
        );
        assert_eq!(out, vec!['a']);
        // sticky
        let err = Err(DecodeError::Invalid { start: 1, at: 2 });
        assert_eq!(d.feed(&[0x62], |c| out.push(c)), err);
        assert_eq!(d.feed_retry(&[0x62], |_| Ok::<(), ()>(())), Err(FeedError::Decode(err.unwrap_err())));
        assert_eq!(d.finish(), err);
        assert_eq!(d.finish(), err);
    }

    #[test]
    fn incomplete_at_finish() {
        let mut d = Decoder::new();
        d.feed(&[0xE0, 0xA0], |_| ()).unwrap();
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 0 }));
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 0 }));
        assert_eq!(
            d.feed(&[0x80], |_| ()),
            Err(DecodeError::Incomplete { start: 0 })
        );
    }

    #[test]
    fn incomplete_with_offset() {
        let mut d = Decoder::new();
        d.feed(&[0x61, 0x62, 0xF0, 0x9F], |_| ()).unwrap();
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 2 }));
    }

    #[test]
    fn strictness() {
        let cases: &[(&[u8], DecodeError)] = &[
            (&[0xFF], DecodeError::Invalid { start: 0, at: 0 }),
            (&[0x80], DecodeError::Invalid { start: 0, at: 0 }),
            (&[0xC0, 0x80], DecodeError::Invalid { start: 0, at: 0 }),
            (&[0xC1, 0xBF], DecodeError::Invalid { start: 0, at: 0 }),
            (&[0xF5, 0x80], DecodeError::Invalid { start: 0, at: 0 }),
            (&[0xE0, 0x80, 0x80], DecodeError::Invalid { start: 0, at: 1 }),
            (&[0xE0, 0x9F, 0xBF], DecodeError::Invalid { start: 0, at: 1 }),
            (&[0xED, 0xA0, 0x80], DecodeError::Invalid { start: 0, at: 1 }),
            (&[0xED, 0xBF, 0xBF], DecodeError::Invalid { start: 0, at: 1 }),
            (
                &[0xF0, 0x80, 0x80, 0x80],
                DecodeError::Invalid { start: 0, at: 1 },
            ),
            (
                &[0xF0, 0x8F, 0xBF, 0xBF],
                DecodeError::Invalid { start: 0, at: 1 },
            ),
            (
                &[0xF4, 0x90, 0x80, 0x80],
                DecodeError::Invalid { start: 0, at: 1 },
            ),
            (
                &[0xF4, 0xBF, 0xBF, 0xBF],
                DecodeError::Invalid { start: 0, at: 1 },
            ),
            (&[0xE0, 0xA0, 0x41], DecodeError::Invalid { start: 0, at: 2 }),
            (&[0xF0, 0x9F, 0xA6, 0x41], DecodeError::Invalid { start: 0, at: 3 }),
        ];
        for (bytes, want) in cases {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            assert_eq!(d.feed(bytes, |c| out.push(c)), Err(*want), "{:02x?}", bytes);
            assert!(out.is_empty(), "{:02x?}", bytes);
        }
    }

    #[test]
    fn boundary_scalars() {
        let cases: &[(char, &[u8])] = &[
            ('\u{0}', &[0x00]),
            ('\u{7F}', &[0x7F]),
            ('\u{80}', &[0xC2, 0x80]),
            ('\u{7FF}', &[0xDF, 0xBF]),
            ('\u{800}', &[0xE0, 0xA0, 0x80]),
            ('\u{D7FF}', &[0xED, 0x9F, 0xBF]),
            ('\u{E000}', &[0xEE, 0x80, 0x80]),
            ('\u{FFFF}', &[0xEF, 0xBF, 0xBF]),
            ('\u{10000}', &[0xF0, 0x90, 0x80, 0x80]),
            ('\u{10FFFF}', &[0xF4, 0x8F, 0xBF, 0xBF]),
        ];
        for (ch, bytes) in cases {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            d.feed(bytes, |c| out.push(c)).unwrap();
            d.finish().unwrap();
            assert_eq!(out, vec![*ch], "{:02x?}", bytes);
        }
    }

    #[test]
    fn shared_stream_position() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(&[0x61], |c| out.push(c)).unwrap();
        assert_eq!(
            d.feed_retry(&[0xE0, 0x80], |c| { out.push(c); Ok::<(), ()>(()) }),
            Err(FeedError::Decode(DecodeError::Invalid { start: 1, at: 2 }))
        );
        assert_eq!(out, vec!['a']);
    }

    #[test]
    fn reject_rolls_back_to_commit_point() {
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| ()).unwrap();

        let mut out = Vec::new();
        let err = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
            out.push(c);
            Err::<(), char>(c)
        });
        assert_eq!(
            err,
            Err(FeedError::Rejected {
                consumed: 0,
                error: '🦀'
            })
        );
        assert_eq!(out, vec!['🦀']);

        // The leading F0 is still pending: the same bytes deliver the same chars.
        let err = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
            if c == 'A' {
                Err('A')
            } else {
                out.push(c);
                Ok(())
            }
        });
        assert_eq!(
            err,
            Err(FeedError::Rejected {
                consumed: 3,
                error: 'A'
            })
        );
        assert_eq!(out, vec!['🦀', '🦀']);

        // Retry from the commit point.
        d.feed_retry(&[0x41], |c| { out.push(c); Ok(()) }).unwrap();
        assert_eq!(out, vec!['🦀', '🦀', 'A']);
        d.finish().unwrap();
    }

    #[test]
    fn reject_may_switch_to_another_character() {
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| ()).unwrap();
        let mut out = Vec::new();
        assert_eq!(
            d.feed_retry(&[0x9F, 0xA6, 0x80], |_| Err::<(), ()>(())),
            Err(FeedError::Rejected {
                consumed: 0,
                error: ()
            })
        );
        // Same prefix, different (also legal) continuation.
        d.feed_retry(&[0x9F, 0xA6, 0x81], |c| { out.push(c); Ok(()) })
            .unwrap();
        assert_eq!(out, vec!['\u{1F981}']);
        d.finish().unwrap();
    }

    #[test]
    fn consumer_panic_restores_commit_point() {
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| ()).unwrap();

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| -> Result<(), ()> {
                panic!("consumer rejected {:?}", c);
            });
        }));
        assert!(result.is_err());

        let mut out = Vec::new();
        d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| { out.push(c); Ok(()) })
            .unwrap();
        assert_eq!(out, vec!['🦀', 'A']);
        d.finish().unwrap();
    }
}
