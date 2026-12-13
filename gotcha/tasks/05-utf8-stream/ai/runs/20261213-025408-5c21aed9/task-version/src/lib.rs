#![forbid(unsafe_code)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Invalid { start: usize, at: usize },
    Incomplete { start: usize },
    Closed,
}

#[derive(Default)]
pub struct Decoder {
    bytes: [u8; 4],
    len: usize,
    next_offset: usize,
    error: Option<DecodeError>,
    closed: bool,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(char)) -> Result<(), DecodeError> {
        match self.feed_retry(bytes, |c| {
            emit(c);
            Ok::<_, std::convert::Infallible>(())
        }) {
            Ok(()) => Ok(()),
            Err(FeedError::Decode(error)) => Err(error),
            Err(FeedError::Rejected { error, .. }) => match error {},
        }
    }

    pub fn feed_retry<E>(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(char) -> Result<(), E>,
    ) -> Result<(), FeedError<E>> {
        if let Some(error) = self.error {
            return Err(FeedError::Decode(error));
        }
        if self.closed {
            return Err(FeedError::Decode(DecodeError::Closed));
        }

        let entry = self.next_offset;
        let mut committed = 0;
        let mut prefix_len = self.len;
        for (local, &byte) in bytes.iter().enumerate() {
            let start = self.next_offset - self.len;
            let at = self.next_offset;
            self.next_offset += 1;
            self.bytes[self.len] = byte;
            self.len += 1;
            match std::str::from_utf8(&self.bytes[..self.len]) {
                Ok(text) => {
                    let c = text.chars().next().expect("one complete character");
                    // Only the appended suffix changed. Expose the last committed state
                    // before the callback so both rejection and unwinding leave it intact.
                    self.len = prefix_len;
                    self.next_offset = entry + committed;
                    emit(c).map_err(|error| FeedError::Rejected {
                        consumed: committed,
                        error,
                    })?;
                    committed = local + 1;
                    prefix_len = 0;
                    self.len = 0;
                    self.next_offset = entry + committed;
                }
                Err(error) if error.error_len().is_none() => {}
                Err(_) => {
                    let error = DecodeError::Invalid { start, at };
                    self.error = Some(error);
                    return Err(FeedError::Decode(error));
                }
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), DecodeError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.len != 0 {
            let error = DecodeError::Incomplete {
                start: self.next_offset - self.len,
            };
            self.error = Some(error);
            return Err(error);
        }
        self.closed = true;
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FeedError<E> {
    Decode(DecodeError),
    Rejected { consumed: usize, error: E },
}
