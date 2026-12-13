//! 增量式严格 UTF-8 解码器（标准 UTF-8 与 modified UTF-8）。
//!
//! 解码器状态固定大小、不分配堆内存，整个字节流线性处理一次。

const MAX_SEQ: usize = 6;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Utf8,
    Modified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Open,
    Failed(DecodeError),
    Closed,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Char(char),
    Partial,
    Bad,
}

/// 位置相关的状态快照（用于回滚）。
#[derive(Debug, Clone, Copy)]
struct Snapshot {
    buf: [u8; MAX_SEQ],
    len: usize,
    start: usize,
    pos: usize,
}

/// 作用域退出（正常返回或 panic 展开）时恢复到最近提交点。
struct Guard<'a> {
    dec: &'a mut Decoder,
    snap: Snapshot,
    active: bool,
}

impl<'a> Drop for Guard<'a> {
    fn drop(&mut self) {
        if self.active {
            self.dec.buf = self.snap.buf;
            self.dec.len = self.snap.len;
            self.dec.start = self.snap.start;
            self.dec.pos = self.snap.pos;
        }
    }
}

pub struct Decoder {
    mode: Mode,
    phase: Phase,
    buf: [u8; MAX_SEQ],
    len: usize,
    start: usize,
    pos: usize,
}

fn is_cont(b: u8) -> bool {
    (0x80..=0xBF).contains(&b)
}

fn in_range(b: u8, lo: u8, hi: u8) -> bool {
    b >= lo && b <= hi
}

fn two(b: &[u8]) -> Step {
    let cp = (((b[0] as u32) & 0x1F) << 6) | ((b[1] as u32) & 0x3F);
    match char::from_u32(cp) {
        Some(c) => Step::Char(c),
        None => Step::Bad,
    }
}

fn three(b: &[u8]) -> Step {
    let cp = (((b[0] as u32) & 0x0F) << 12)
        | (((b[1] as u32) & 0x3F) << 6)
        | ((b[2] as u32) & 0x3F);
    match char::from_u32(cp) {
        Some(c) => Step::Char(c),
        None => Step::Bad,
    }
}

fn four(b: &[u8]) -> Step {
    let cp = (((b[0] as u32) & 0x07) << 18)
        | (((b[1] as u32) & 0x3F) << 12)
        | (((b[2] as u32) & 0x3F) << 6)
        | ((b[3] as u32) & 0x3F);
    match char::from_u32(cp) {
        Some(c) => Step::Char(c),
        None => Step::Bad,
    }
}

/// 六字节代理对（modified 模式）：ED A0..AF 80..BF ED B0..BF 80..BF。
fn pair(b: &[u8]) -> Step {
    let hi = (((b[0] as u32) & 0x0F) << 12)
        | (((b[1] as u32) & 0x3F) << 6)
        | ((b[2] as u32) & 0x3F);
    let lo = (((b[3] as u32) & 0x0F) << 12)
        | (((b[4] as u32) & 0x3F) << 6)
        | ((b[5] as u32) & 0x3F);
    if !(0xD800..=0xDBFF).contains(&hi) || !(0xDC00..=0xDFFF).contains(&lo) {
        return Step::Bad;
    }
    let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
    match char::from_u32(cp) {
        Some(c) => Step::Char(c),
        None => Step::Bad,
    }
}

/// 判定当前前缀：`Char` 完整、`Partial` 仍可延长、`Bad` 已不可能合法。
fn eval(mode: Mode, b: &[u8]) -> Step {
    debug_assert!(!b.is_empty() && b.len() <= MAX_SEQ);
    let n = b.len();
    let modified = mode == Mode::Modified;
    match b[0] {
        // 单字节（modified 中原始 00 非法）
        0x00..=0x7F => {
            if modified && b[0] == 0 {
                Step::Bad
            } else if n == 1 {
                Step::Char(b[0] as char)
            } else {
                Step::Bad
            }
        }
        // modified：U+0000 只能写作 C0 80
        0xC0 if modified => match n {
            1 => Step::Partial,
            2 => {
                if b[1] == 0x80 {
                    Step::Char('\0')
                } else {
                    Step::Bad
                }
            }
            _ => Step::Bad,
        },
        // 二字节
        0xC2..=0xDF => match n {
            1 => Step::Partial,
            2 => {
                if is_cont(b[1]) {
                    two(b)
                } else {
                    Step::Bad
                }
            }
            _ => Step::Bad,
        },
        // 三字节，E0 要求第二字节 A0..BF（禁止 overlong）
        0xE0 => match n {
            1 => Step::Partial,
            2 => {
                if in_range(b[1], 0xA0, 0xBF) {
                    Step::Partial
                } else {
                    Step::Bad
                }
            }
            3 => {
                if is_cont(b[2]) {
                    three(b)
                } else {
                    Step::Bad
                }
            }
            _ => Step::Bad,
        },
        0xE1..=0xEC | 0xEE..=0xEF => match n {
            1 => Step::Partial,
            2 => {
                if is_cont(b[1]) {
                    Step::Partial
                } else {
                    Step::Bad
                }
            }
            3 => {
                if is_cont(b[2]) {
                    three(b)
                } else {
                    Step::Bad
                }
            }
            _ => Step::Bad,
        },
        0xED => {
            if modified {
                match n {
                    1 => Step::Partial,
                    2 => {
                        if in_range(b[1], 0x80, 0xAF) {
                            Step::Partial
                        } else {
                            Step::Bad
                        }
                    }
                    3 => match b[1] {
                        0x80..=0x9F => {
                            if is_cont(b[2]) {
                                three(b)
                            } else {
                                Step::Bad
                            }
                        }
                        // 高半：还需低半才构成标量
                        0xA0..=0xAF => {
                            if is_cont(b[2]) {
                                Step::Partial
                            } else {
                                Step::Bad
                            }
                        }
                        _ => Step::Bad,
                    },
                    4 => {
                        if in_range(b[1], 0xA0, 0xAF) && is_cont(b[2]) && b[3] == 0xED {
                            Step::Partial
                        } else {
                            Step::Bad
                        }
                    }
                    5 => {
                        if in_range(b[1], 0xA0, 0xAF)
                            && is_cont(b[2])
                            && b[3] == 0xED
                            && in_range(b[4], 0xB0, 0xBF)
                        {
                            Step::Partial
                        } else {
                            Step::Bad
                        }
                    }
                    6 => {
                        if in_range(b[1], 0xA0, 0xAF)
                            && is_cont(b[2])
                            && b[3] == 0xED
                            && in_range(b[4], 0xB0, 0xBF)
                            && is_cont(b[5])
                        {
                            pair(b)
                        } else {
                            Step::Bad
                        }
                    }
                    _ => Step::Bad,
                }
            } else {
                // 标准：ED 第二字节 80..9F，排除代理项
                match n {
                    1 => Step::Partial,
                    2 => {
                        if in_range(b[1], 0x80, 0x9F) {
                            Step::Partial
                        } else {
                            Step::Bad
                        }
                    }
                    3 => {
                        if is_cont(b[2]) {
                            three(b)
                        } else {
                            Step::Bad
                        }
                    }
                    _ => Step::Bad,
                }
            }
        }
        // 四字节（modified 中一律非法）
        0xF0..=0xF4 if !modified => match n {
            1 => Step::Partial,
            2 => {
                let lo = if b[0] == 0xF0 { 0x90 } else { 0x80 };
                let hi = if b[0] == 0xF4 { 0x8F } else { 0xBF };
                if in_range(b[1], lo, hi) {
                    Step::Partial
                } else {
                    Step::Bad
                }
            }
            3 => {
                if is_cont(b[2]) {
                    Step::Partial
                } else {
                    Step::Bad
                }
            }
            4 => {
                if is_cont(b[3]) {
                    four(b)
                } else {
                    Step::Bad
                }
            }
            _ => Step::Bad,
        },
        // 其余首字节（80..BF、C0、C1、F5..FF 等）一律非法
        _ => Step::Bad,
    }
}

impl Decoder {
    /// 标准严格 UTF-8。
    pub fn new() -> Self {
        Decoder {
            mode: Mode::Utf8,
            phase: Phase::Open,
            buf: [0; MAX_SEQ],
            len: 0,
            start: 0,
            pos: 0,
        }
    }

    /// modified UTF-8（C0 80 表示 NUL、禁用四字节、补充平面用代理对）。
    pub fn modified() -> Self {
        Decoder {
            mode: Mode::Modified,
            ..Self::new()
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            buf: self.buf,
            len: self.len,
            start: self.start,
            pos: self.pos,
        }
    }

    /// 推进一个字节：返回完整字符、仍需字节，或出错字节的绝对位置。
    fn advance(&mut self, b: u8) -> Result<Option<char>, usize> {
        debug_assert!(self.len < MAX_SEQ);
        if self.len == 0 {
            self.start = self.pos;
        }
        self.buf[self.len] = b;
        self.len += 1;
        self.pos += 1;
        let at = self.pos - 1;
        match eval(self.mode, &self.buf[..self.len]) {
            Step::Char(c) => {
                self.len = 0;
                self.start = self.pos;
                Ok(Some(c))
            }
            Step::Partial => Ok(None),
            Step::Bad => Err(at),
        }
    }

    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(char)) -> Result<(), DecodeError> {
        match self.phase {
            Phase::Failed(e) => return Err(e),
            Phase::Closed => return Err(DecodeError::Closed),
            Phase::Open => {}
        }
        for &b in bytes {
            match self.advance(b) {
                Ok(Some(c)) => emit(c),
                Ok(None) => {}
                Err(at) => {
                    let err = DecodeError::Invalid {
                        start: self.start,
                        at,
                    };
                    self.phase = Phase::Failed(err);
                    return Err(err);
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
        match self.phase {
            Phase::Failed(e) => return Err(FeedError::Decode(e)),
            Phase::Closed => return Err(FeedError::Decode(DecodeError::Closed)),
            Phase::Open => {}
        }
        let base = self.pos;
        let snap = self.snapshot();
        let mut guard = Guard {
            dec: self,
            snap,
            active: true,
        };

        for &b in bytes {
            let stepped = guard.dec.advance(b);
            match stepped {
                Ok(Some(c)) => match emit(c) {
                    Ok(()) => {
                        // 只有成功交付才提交
                        let s = guard.dec.snapshot();
                        guard.snap = s;
                    }
                    Err(error) => {
                        // 回滚到最近提交点（guard drop 时完成）
                        let consumed = guard.snap.pos - base;
                        return Err(FeedError::Rejected { consumed, error });
                    }
                },
                Ok(None) => {}
                Err(at) => {
                    let err = DecodeError::Invalid {
                        start: guard.dec.start,
                        at,
                    };
                    guard.dec.phase = Phase::Failed(err);
                    guard.active = false;
                    return Err(FeedError::Decode(err));
                }
            }
        }
        guard.active = false;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), DecodeError> {
        match self.phase {
            Phase::Failed(e) => Err(e),
            Phase::Closed => Ok(()),
            Phase::Open => {
                if self.len > 0 {
                    let err = DecodeError::Incomplete { start: self.start };
                    self.phase = Phase::Failed(err);
                    Err(err)
                } else {
                    self.phase = Phase::Closed;
                    Ok(())
                }
            }
        }
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_finish() {
        let mut d = Decoder::new();
        let mut out = String::new();
        d.feed(&[], |c| out.push(c)).unwrap();
        d.feed(&[0x61], |c| out.push(c)).unwrap();
        d.feed(&[0xE2, 0x82], |c| out.push(c)).unwrap();
        assert_eq!(out, "a");
        d.feed(&[0xAC], |c| out.push(c)).unwrap();
        assert_eq!(out, "a\u{20AC}");
        d.finish().unwrap();
        d.finish().unwrap();
        assert_eq!(d.feed(&[], |_| {}), Err(DecodeError::Closed));
        assert_eq!(d.feed(&[0x62], |_| {}), Err(DecodeError::Closed));
    }

    #[test]
    fn invalid_across_blocks() {
        let mut d = Decoder::new();
        let mut out = String::new();
        d.feed(&[0x61, 0xE0], |c| out.push(c)).unwrap();
        assert_eq!(out, "a");
        assert_eq!(
            d.feed(&[0x80, 0x41], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 1, at: 2 })
        );
        assert_eq!(out, "a");
    }

    #[test]
    fn sticky_errors() {
        let mut d = Decoder::new();
        let mut out = String::new();
        assert_eq!(
            d.feed(&[0xFF, 0x41], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 0, at: 0 })
        );
        assert_eq!(out, "");
        assert_eq!(
            d.feed(&[0x42], |c| out.push(c)),
            Err(DecodeError::Invalid { start: 0, at: 0 })
        );
        assert_eq!(out, "");
        assert_eq!(d.finish(), Err(DecodeError::Invalid { start: 0, at: 0 }));
    }

    #[test]
    fn incomplete_tail() {
        let mut d = Decoder::new();
        let mut out = String::new();
        d.feed(&[0x41, 0xE0, 0xA0], |c| out.push(c)).unwrap();
        assert_eq!(out, "A");
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 1 }));
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 1 }));
        assert_eq!(d.feed(&[], |_| {}), Err(DecodeError::Incomplete { start: 1 }));
    }

    #[test]
    fn retry_rejection() {
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| {}).unwrap();

        // 拒收螃蟹：consumed = 0，F0 前缀保留
        let mut out = String::new();
        let r = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
            if c == '\u{1F980}' {
                Err(1u8)
            } else {
                out.push(c);
                Ok(())
            }
        });
        assert_eq!(r, Err(FeedError::Rejected { consumed: 0, error: 1 }));
        assert_eq!(out, "");

        // 整体重试
        assert!(d
            .feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
                out.push(c);
                Ok::<(), u8>(())
            })
            .is_ok());
        assert_eq!(out, "\u{1F980}A");
        d.finish().unwrap();

        // 接受螃蟹后拒收 'A'
        let mut d = Decoder::new();
        d.feed(&[0xF0], |_| {}).unwrap();
        let mut out = String::new();
        let r = d.feed_retry(&[0x9F, 0xA6, 0x80, 0x41], |c| {
            if c == 'A' {
                Err(2u8)
            } else {
                out.push(c);
                Ok(())
            }
        });
        assert_eq!(r, Err(FeedError::Rejected { consumed: 3, error: 2 }));
        assert_eq!(out, "\u{1F980}");
        assert!(d
            .feed_retry(&[0x41], |c| {
                out.push(c);
                Ok::<(), u8>(())
            })
            .is_ok());
        assert_eq!(out, "\u{1F980}A");
        d.finish().unwrap();
    }

    #[test]
    fn modified_basic() {
        let mut d = Decoder::modified();
        let mut out = String::new();
        d.feed(&[0xC0, 0x80, 0x41], |c| out.push(c)).unwrap();
        assert_eq!(out, "\0A");
        d.feed(&[0xED, 0xA0, 0xBE], |c| out.push(c)).unwrap();
        assert_eq!(out, "\0A");
        d.feed(&[0xED, 0xB6, 0x80], |c| out.push(c)).unwrap();
        assert_eq!(out, "\0A\u{1F980}");
        d.finish().unwrap();
    }

    #[test]
    fn modified_errors() {
        let mut d = Decoder::modified();
        assert_eq!(
            d.feed(&[0x00], |_| {}),
            Err(DecodeError::Invalid { start: 0, at: 0 })
        );

        let mut d = Decoder::modified();
        assert_eq!(
            d.feed(&[0xF0, 0x9F, 0x9F, 0x80], |_| {}),
            Err(DecodeError::Invalid { start: 0, at: 0 })
        );

        let mut d = Decoder::modified();
        assert_eq!(
            d.feed(&[0xED, 0xA0, 0xBE, 0x41], |_| {}),
            Err(DecodeError::Invalid { start: 0, at: 3 })
        );

        let mut d = Decoder::modified();
        assert_eq!(
            d.feed(&[0xED, 0xB0, 0x80], |_| {}),
            Err(DecodeError::Invalid { start: 0, at: 1 })
        );

        let mut d = Decoder::modified();
        d.feed(&[0xED, 0xA0], |_| {}).unwrap();
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 0 }));

        let mut d = Decoder::modified();
        d.feed(&[0xED, 0xA0, 0xBE, 0xED, 0xB0], |_| {}).unwrap();
        assert_eq!(d.finish(), Err(DecodeError::Incomplete { start: 0 }));
    }
}
