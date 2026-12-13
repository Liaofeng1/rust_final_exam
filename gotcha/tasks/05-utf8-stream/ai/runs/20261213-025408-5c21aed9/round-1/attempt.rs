//! 增量、严格的 UTF-8 解码器。
//!
//! - 固定大小状态，不分配堆内存。
//! - 整个字节流只做一次线性扫描。
//! - 所有位置均为从流开头算起的零基字节偏移。

use std::convert::Infallible;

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

/// 解码器的全部可变状态（定长、可 Copy）。
#[derive(Clone, Copy)]
struct State {
    /// 流中下一个待处理字节的绝对偏移（即已处理字节数）。
    offset: usize,
    /// 正在拼装的字符已收到的字节。
    partial: [u8; 4],
    /// `partial` 中已填入的字节数。
    len: u8,
    /// 当前字符总长度（2..=4），空闲时为 0。
    need: u8,
}

impl State {
    const fn empty() -> Self {
        State {
            offset: 0,
            partial: [0; 4],
            len: 0,
            need: 0,
        }
    }

    /// 未完成字符前缀的绝对起点。
    fn pending_start(&self) -> usize {
        self.offset - self.len as usize
    }

    /// 处理一个字节。`Ok(Some(c))` 表示一个完整标量值就绪。
    fn step(&mut self, b: u8) -> Result<Option<char>, DecodeError> {
        let at = self.offset;
        let start = at - self.len as usize; // len == 0 时即 start == at
        self.offset = at + 1;

        if self.len == 0 {
            let need = match b {
                0x00..=0x7f => return Ok(Some(b as char)),
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                // 0x80..=0xbf 游离续字节、0xc0/0xc1 过长、0xf5..=0xff 超出 U+10FFFF
                _ => return Err(DecodeError::Invalid { start, at }),
            };
            self.partial[0] = b;
            self.len = 1;
            self.need = need;
            return Ok(None);
        }

        // 续字节：按首字节与位置限定取值范围。
        let pos = self.len as usize;
        let lead = self.partial[0];
        let (lo, hi) = match (lead, pos) {
            (0xe0, 1) => (0xa0, 0xbf), // 禁止过长编码
            (0xed, 1) => (0x80, 0x9f), // 禁止代理项
            (0xf0, 1) => (0x90, 0xbf), // 禁止过长编码
            (0xf4, 1) => (0x80, 0x8f), // 不超过 U+10FFFF
            _ => (0x80, 0xbf),
        };
        if b < lo || b > hi {
            return Err(DecodeError::Invalid { start, at });
        }

        self.partial[pos] = b;
        self.len += 1;
        if self.len < self.need {
            return Ok(None);
        }

        let p = self.partial;
        let n = self.len as usize;
        self.len = 0;
        self.need = 0;

        let cp = match n {
            2 => ((p[0] as u32 & 0x1f) << 6) | (p[1] as u32 & 0x3f),
            3 => {
                ((p[0] as u32 & 0x0f) << 12)
                    | ((p[1] as u32 & 0x3f) << 6)
                    | (p[2] as u32 & 0x3f)
            }
            4 => {
                ((p[0] as u32 & 0x07) << 18)
                    | ((p[1] as u32 & 0x3f) << 12)
                    | ((p[2] as u32 & 0x3f) << 6)
                    | (p[3] as u32 & 0x3f)
            }
            _ => return Err(DecodeError::Invalid { start, at }),
        };

        match char::from_u32(cp) {
            Some(c) => Ok(Some(c)),
            None => Err(DecodeError::Invalid { start, at }),
        }
    }
}

/// 崩溃安全的回滚保护：正常或被拒时恢复到提交点，panic 时同样恢复并继续展开。
struct Rollback<'a> {
    target: &'a mut State,
    commit: State,
    armed: bool,
}

impl<'a> Drop for Rollback<'a> {
    fn drop(&mut self) {
        if self.armed {
            *self.target = self.commit;
        }
    }
}

pub struct Decoder {
    state: State,
    err: Option<DecodeError>,
    closed: bool,
}

impl Decoder {
    pub fn new() -> Self {
        Decoder {
            state: State::empty(),
            err: None,
            closed: false,
        }
    }

    /// 两种 feed 的共同实现。
    fn run<E>(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(char) -> Result<(), E>,
    ) -> Result<(), FeedError<E>> {
        if let Some(e) = self.err {
            return Err(FeedError::Decode(e));
        }
        if self.closed {
            return Err(FeedError::Decode(DecodeError::Closed));
        }

        let mut st = self.state;
        let mut consumed: usize = 0;
        let mut rejected: Option<E> = None;
        let mut bad: Option<DecodeError> = None;

        {
            let mut guard = Rollback {
                target: &mut self.state,
                commit: st,
                armed: true,
            };

            for (i, &b) in bytes.iter().enumerate() {
                match st.step(b) {
                    Ok(None) => {}
                    Ok(Some(c)) => match emit(c) {
                        Ok(()) => {
                            // 仅在成功交付后提交。
                            consumed = i + 1;
                            guard.commit = st;
                        }
                        Err(e) => {
                            rejected = Some(e);
                            break;
                        }
                    },
                    Err(e) => {
                        bad = Some(e);
                        break;
                    }
                }
            }

            if rejected.is_none() && bad.is_none() {
                // 块正常结束：保留末尾合法的半个字符。
                guard.armed = false;
            }
        }
        // guard 在此析构：被拒/出错时状态回到提交点（含上块遗留的字符前缀）。

        if let Some(e) = rejected {
            return Err(FeedError::Rejected {
                consumed,
                error: e,
            });
        }
        if let Some(e) = bad {
            self.err = Some(e);
            return Err(FeedError::Decode(e));
        }

        self.state = st;
        Ok(())
    }

    pub fn feed(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(char),
    ) -> Result<(), DecodeError> {
        match self.run(bytes, |c| {
            emit(c);
            Ok::<(), Infallible>(())
        }) {
            Ok(()) => Ok(()),
            Err(FeedError::Decode(e)) => Err(e),
            Err(FeedError::Rejected { error, .. }) => match error {},
        }
    }

    pub fn feed_retry<E>(
        &mut self,
        bytes: &[u8],
        emit: impl FnMut(char) -> Result<(), E>,
    ) -> Result<(), FeedError<E>> {
        self.run(bytes, emit)
    }

    pub fn finish(&mut self) -> Result<(), DecodeError> {
        if let Some(e) = self.err {
            return Err(e);
        }
        if self.closed {
            return Ok(());
        }
        if self.state.len > 0 {
            let e = DecodeError::Incomplete {
                start: self.state.pending_start(),
            };
            self.err = Some(e);
            return Err(e);
        }
        self.closed = true;
        Ok(())
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Decoder::new()
    }
}
