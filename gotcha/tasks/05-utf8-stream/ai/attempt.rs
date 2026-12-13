//! 增量式严格 UTF-8 解码器（含 modified UTF-8 / UTF-16 代理对模式）。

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Utf8,
    Modified,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Open,
    Closed,
    Failed(DecodeError),
}

/// 当前字符尝试已收到的字节：`buf[..len]`。
/// `low == true` 表示 modified 模式下高半代理已完整，正在收集低半代理。
#[derive(Clone, Copy)]
struct Pend {
    buf: [u8; 6],
    len: u8,
    low: bool,
}

impl Pend {
    const EMPTY: Pend = Pend { buf: [0; 6], len: 0, low: false };
}

pub struct Decoder {
    mode: Mode,
    status: Status,
    /// 下一个待处理字节的绝对偏移
    pos: usize,
    pend: Pend,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Decoder {
            mode: Mode::Utf8,
            status: Status::Open,
            pos: 0,
            pend: Pend::EMPTY,
        }
    }

    pub fn modified() -> Self {
        Decoder {
            mode: Mode::Modified,
            status: Status::Open,
            pos: 0,
            pend: Pend::EMPTY,
        }
    }

    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(char)) -> Result<(), DecodeError> {
        match self.status {
            Status::Failed(e) => return Err(e),
            Status::Closed => return Err(DecodeError::Closed),
            Status::Open => {}
        }
        for &b in bytes {
            match self.step(b) {
                Ok(Some(c)) => emit(c),
                Ok(None) => {}
                Err(e) => {
                    self.status = Status::Failed(e);
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub fn feed_retry<E>(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(char) -> Result<(), E>,
    ) -> Result<(), FeedError<E>> {
        match self.status {
            Status::Failed(e) => return Err(FeedError::Decode(e)),
            Status::Closed => return Err(FeedError::Decode(DecodeError::Closed)),
            Status::Open => {}
        }

        let entry = self.pos;
        // 最近一次成功交付字符之后的状态（提交点）
        let mut commit = (self.pos, self.pend);

        for &b in bytes {
            match self.step(b) {
                Ok(None) => {}
                Ok(Some(c)) => {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| emit(c)));
                    match r {
                        Ok(Ok(())) => commit = (self.pos, self.pend),
                        Ok(Err(e)) => {
                            self.pos = commit.0;
                            self.pend = commit.1;
                            return Err(FeedError::Rejected {
                                consumed: commit.0 - entry,
                                error: e,
                            });
                        }
                        Err(payload) => {
                            self.pos = commit.0;
                            self.pend = commit.1;
                            std::panic::resume_unwind(payload);
                        }
                    }
                }
                Err(e) => {
                    self.status = Status::Failed(e);
                    return Err(FeedError::Decode(e));
                }
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), DecodeError> {
        match self.status {
            Status::Failed(e) => Err(e),
            Status::Closed => Ok(()),
            Status::Open => {
                if self.pend.len == 0 {
                    self.status = Status::Closed;
                    Ok(())
                } else {
                    let e = DecodeError::Incomplete {
                        start: self.pos - self.pend.len as usize,
                    };
                    self.status = Status::Failed(e);
                    Err(e)
                }
            }
        }
    }

    /// 处理一个字节；成功时推进 `pos`。
    fn step(&mut self, b: u8) -> Result<Option<char>, DecodeError> {
        let at = self.pos;
        let start = at - self.pend.len as usize;
        match self.advance(b) {
            Ok(c) => {
                self.pos += 1;
                Ok(c)
            }
            Err(()) => Err(DecodeError::Invalid { start, at }),
        }
    }

    fn push(&mut self, b: u8) {
        self.pend.buf[self.pend.len as usize] = b;
        self.pend.len += 1;
    }

    /// 校验并累积一个字节；`Err(())` 表示当前前缀已不可能成为合法标量。
    fn advance(&mut self, b: u8) -> Result<Option<char>, ()> {
        let len = self.pend.len;

        // ---- 首字节 ----
        if len == 0 {
            if b < 0x80 {
                if self.mode == Mode::Modified && b == 0 {
                    return Err(()); // 原始 00 非法，只能用 C0 80
                }
                return Ok(Some(b as char));
            }
            let lead_ok = match self.mode {
                Mode::Utf8 => matches!(b, 0xC2..=0xDF | 0xE0..=0xEF | 0xF0..=0xF4),
                // modified：C0 只作为 C0 80 的开头；四字节首字节一律非法
                Mode::Modified => matches!(b, 0xC0 | 0xC2..=0xEF),
            };
            if !lead_ok {
                return Err(());
            }
            self.push(b);
            return Ok(None);
        }

        // ---- 后续字节 ----
        let low = self.pend.low;
        let unit_len = len - if low { 3 } else { 0 };
        let lead = if low { 0xED } else { self.pend.buf[0] };

        match unit_len {
            // 低半代理单元的首字节
            0 => {
                if b != 0xED {
                    return Err(());
                }
                self.push(b);
                Ok(None)
            }
            // 单元的第二个字节
            1 => {
                let ok = match lead {
                    0xC0 => b == 0x80,
                    0xC2..=0xDF | 0xE1..=0xEC | 0xEE..=0xEF | 0xF1..=0xBF => {
                        (0x80..=0xBF).contains(&b)
                    }
                    0xE0 => (0xA0..=0xBF).contains(&b),
                    0xED => {
                        if low {
                            (0xB0..=0xBF).contains(&b) // 低半代理
                        } else if self.mode == Mode::Modified {
                            (0x80..=0xAF).contains(&b) // BMP 或高半代理
                        } else {
                            (0x80..=0x9F).contains(&b) // 排除代理项
                        }
                    }
                    0xF0 => (0x90..=0xBF).contains(&b),
                    0xF4 => (0x80..=0x8F).contains(&b),
                    _ => false,
                };
                if !ok {
                    return Err(());
                }
                self.push(b);
                if lead < 0xE0 {
                    // 二字节序列完成（含 modified 的 C0 80）
                    let cp = ((lead as u32 & 0x1F) << 6) | (b as u32 & 0x3F);
                    self.pend = Pend::EMPTY;
                    return char::from_u32(cp).map(Some).ok_or(());
                }
                Ok(None)
            }
            // 单元的第三个字节
            2 => {
                if !(0x80..=0xBF).contains(&b) {
                    return Err(());
                }
                self.push(b);
                if low {
                    // 低半代理完成 → 六字节代理对
                    let cp = pair_cp(&self.pend.buf);
                    self.pend = Pend::EMPTY;
                    return char::from_u32(cp).map(Some).ok_or(());
                }
                if lead >= 0xF0 {
                    return Ok(None); // 四字节序列还差第四个字节
                }
                if self.mode == Mode::Modified
                    && lead == 0xED
                    && (0xA0..=0xBF).contains(&self.pend.buf[1])
                {
                    // 高半代理完成，等待低半代理（同一字符起点、同一提交点）
                    self.pend.low = true;
                    return Ok(None);
                }
                let cp = three_cp(&self.pend.buf);
                self.pend = Pend::EMPTY;
                char::from_u32(cp).map(Some).ok_or(())
            }
            // 四字节序列的第四个字节（仅标准模式）
            _ => {
                if !(0x80..=0xBF).contains(&b) {
                    return Err(());
                }
                self.push(b);
                let cp = four_cp(&self.pend.buf);
                self.pend = Pend::EMPTY;
                char::from_u32(cp).map(Some).ok_or(())
            }
        }
    }
}

fn three_cp(buf: &[u8; 6]) -> u32 {
    ((buf[0] as u32 & 0x0F) << 12) | ((buf[1] as u32 & 0x3F) << 6) | (buf[2] as u32 & 0x3F)
}

fn four_cp(buf: &[u8; 6]) -> u32 {
    ((buf[0] as u32 & 0x07) << 18)
        | ((buf[1] as u32 & 0x3F) << 12)
        | ((buf[2] as u32 & 0x3F) << 6)
        | (buf[3] as u32 & 0x3F)
}

fn pair_cp(buf: &[u8; 6]) -> u32 {
    let hi = three_cp(buf);
    let lo =
        ((buf[3] as u32 & 0x0F) << 12) | ((buf[4] as u32 & 0x3F) << 6) | (buf[5] as u32 & 0x3F);
    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
}
