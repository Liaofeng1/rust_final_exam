//! 可借用输出的模板展开。
//!
//! * `render`：单层替换，回调返回值原样插入，不递归解析。
//! * `expand`：递归解释查到的值，深度优先、从左到右，迭代实现（栈空间不随深度增长）。
//!
//! 两者都按片段计数决定所有权：零个非空片段借用空串，恰好一个借用产生它的源切片，
//! 多个才拼接成 `String`。小模板（活动变量名 ≤ 8 且非空片段 ≤ 1）零堆分配。

use std::borrow::Cow;
use std::collections::HashSet;

/// `${...}` 解析错误的类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// `${` 之后找不到 `}`。
    Unclosed,
    /// 名字不符合 `[A-Za-z_][A-Za-z0-9_]*`。
    InvalidName,
    /// 名字合法但回调返回 `None`。
    UnknownName,
}

/// `render` 的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderError {
    /// 开头 `$` 在原模板中的零基字节位置。
    pub offset: usize,
    pub kind: ErrorKind,
}

/// `expand` 的错误类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpansionKind {
    /// 与 `render` 相同的语法错误。
    Syntax(ErrorKind),
    /// 同名变量已在当前展开路径上。
    Cycle,
}

/// `expand` 的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionError<'a> {
    /// 出错文本所属变量的名字；根模板为 `None`。
    pub source: Option<&'a str>,
    /// 出错文本内的字节偏移，指向出错标记的第一个 `$`。
    pub offset: usize,
    pub kind: ExpansionKind,
}

/// 名字是否符合 `[A-Za-z_][A-Za-z0-9_]*`。
fn is_valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if !(bytes[0] == b'_' || bytes[0].is_ascii_alphabetic()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&c| c == b'_' || c.is_ascii_alphanumeric())
}

/// 从 `from` 开始找第一个 `}`。
fn find_close(bytes: &[u8], from: usize) -> Option<usize> {
    if from > bytes.len() {
        return None;
    }
    bytes[from..]
        .iter()
        .position(|&b| b == b'}')
        .map(|p| from + p)
}

/// 片段累积器：零片段、单片段都不碰堆，第二个片段出现时才拼 `String`。
struct Out<'a> {
    single: Option<&'a str>,
    owned: Option<String>,
}

impl<'a> Out<'a> {
    fn new() -> Self {
        Out {
            single: None,
            owned: None,
        }
    }

    fn push(&mut self, s: &'a str) {
        if s.is_empty() {
            return;
        }
        if let Some(buf) = self.owned.as_mut() {
            buf.push_str(s);
            return;
        }
        match self.single {
            Some(first) => {
                let mut buf = String::with_capacity(first.len() + s.len());
                buf.push_str(first);
                buf.push_str(s);
                self.owned = Some(buf);
            }
            None => self.single = Some(s),
        }
    }

    fn finish(self) -> Cow<'a, str> {
        if let Some(buf) = self.owned {
            Cow::Owned(buf)
        } else if let Some(s) = self.single {
            Cow::Borrowed(s)
        } else {
            Cow::Borrowed("")
        }
    }
}

/// 单层替换。
pub fn render<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let bytes = template.as_bytes();
    let mut out = Out::new();
    let mut i = 0usize;
    // 当前待发普通文本的起点（普通文本是标记之间的最大连续切片）
    let mut lit = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next == b'$' {
                out.push(&template[lit..i]);
                // 片段取原模板中第一个 `$` 的切片
                out.push(&template[i..i + 1]);
                i += 2;
                lit = i;
                continue;
            }
            if next == b'{' {
                let close = match find_close(bytes, i + 2) {
                    Some(c) => c,
                    None => {
                        return Err(RenderError {
                            offset: i,
                            kind: ErrorKind::Unclosed,
                        })
                    }
                };
                let name = &template[i + 2..close];
                if !is_valid_name(name) {
                    return Err(RenderError {
                        offset: i,
                        kind: ErrorKind::InvalidName,
                    });
                }
                let value = match lookup(name) {
                    Some(v) => v,
                    None => {
                        return Err(RenderError {
                            offset: i,
                            kind: ErrorKind::UnknownName,
                        })
                    }
                };
                out.push(&template[lit..i]);
                out.push(value);
                i = close + 1;
                lit = i;
                continue;
            }
        }
        // 普通文本，包括落单的 `$`
        i += 1;
    }

    out.push(&template[lit..bytes.len()]);
    Ok(out.finish())
}

/// 显式栈里的一层解析状态。
#[derive(Clone, Copy)]
struct Frame<'a> {
    text: &'a str,
    pos: usize,
    lit: usize,
    /// 该文本所属变量的名字；根模板为 `None`。
    name: Option<&'a str>,
}

/// 深度 ≤ 8（根模板不计）时完全驻留在栈上的帧栈，更深才落到 `Vec`/`HashSet`。
const FRAME_BASE: usize = 9; // 根模板 + 8 个活动变量名

struct Frames<'a> {
    base: [Option<Frame<'a>>; FRAME_BASE],
    extra: Vec<Frame<'a>>,
    len: usize,
    names: Option<HashSet<&'a str>>,
}

impl<'a> Frames<'a> {
    fn new() -> Self {
        Frames {
            base: [None; FRAME_BASE],
            extra: Vec::new(),
            len: 0,
            names: None,
        }
    }

    fn top(&self) -> Option<Frame<'a>> {
        if self.len == 0 {
            return None;
        }
        let idx = self.len - 1;
        if idx < FRAME_BASE {
            self.base[idx]
        } else {
            Some(self.extra[idx - FRAME_BASE])
        }
    }

    fn set_top(&mut self, f: Frame<'a>) {
        let idx = self.len - 1;
        if idx < FRAME_BASE {
            self.base[idx] = Some(f);
        } else {
            self.extra[idx - FRAME_BASE] = f;
        }
    }

    fn push(&mut self, f: Frame<'a>) {
        // 第 10 帧（第 9 个活动变量名）出现时才允许分配
        if self.len == FRAME_BASE {
            let mut set = HashSet::with_capacity(FRAME_BASE * 2);
            for idx in 0..self.len {
                if let Some(n) = self.base[idx].and_then(|fr| fr.name) {
                    set.insert(n);
                }
            }
            self.names = Some(set);
        }
        if self.len < FRAME_BASE {
            self.base[self.len] = Some(f);
        } else {
            self.extra.push(f);
        }
        self.len += 1;
        if let Some(n) = f.name {
            if let Some(set) = self.names.as_mut() {
                set.insert(n);
            }
        }
    }

    fn pop(&mut self) {
        self.len -= 1;
        let f = if self.len < FRAME_BASE {
            self.base[self.len].take().expect("frame stack underflow")
        } else {
            self.extra.pop().expect("frame stack underflow")
        };
        if let Some(n) = f.name {
            if let Some(set) = self.names.as_mut() {
                set.remove(n);
            }
        }
    }

    /// 当前展开路径上是否已有同名变量（根模板不算变量）。
    fn contains(&self, name: &str) -> bool {
        match &self.names {
            Some(set) => set.contains(name),
            None => {
                for idx in 0..self.len {
                    if let Some(f) = self.base[idx] {
                        if let Some(n) = f.name {
                            if n == name {
                                return true;
                            }
                        }
                    }
                }
                false
            }
        }
    }
}

/// 递归解释查到的值。
pub fn expand<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, ExpansionError<'a>>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut out = Out::new();
    let mut frames = Frames::new();
    frames.push(Frame {
        text: template,
        pos: 0,
        lit: 0,
        name: None,
    });

    loop {
        let frame = match frames.top() {
            Some(f) => f,
            None => break,
        };
        let text = frame.text;
        let bytes = text.as_bytes();
        let mut i = frame.pos;
        let mut lit = frame.lit;
        let mut descended = false;

        while i < bytes.len() {
            if bytes[i] == b'$' && i + 1 < bytes.len() {
                let next = bytes[i + 1];
                if next == b'$' {
                    out.push(&text[lit..i]);
                    out.push(&text[i..i + 1]);
                    i += 2;
                    lit = i;
                    continue;
                }
                if next == b'{' {
                    let close = match find_close(bytes, i + 2) {
                        Some(c) => c,
                        None => {
                            return Err(ExpansionError {
                                source: frame.name,
                                offset: i,
                                kind: ExpansionKind::Syntax(ErrorKind::Unclosed),
                            })
                        }
                    };
                    let name = &text[i + 2..close];
                    if !is_valid_name(name) {
                        return Err(ExpansionError {
                            source: frame.name,
                            offset: i,
                            kind: ExpansionKind::Syntax(ErrorKind::InvalidName),
                        });
                    }
                    // 先查环，再查询；环上出现不调用回调
                    if frames.contains(name) {
                        return Err(ExpansionError {
                            source: frame.name,
                            offset: i,
                            kind: ExpansionKind::Cycle,
                        });
                    }
                    let value = match lookup(name) {
                        Some(v) => v,
                        None => {
                            return Err(ExpansionError {
                                source: frame.name,
                                offset: i,
                                kind: ExpansionKind::Syntax(ErrorKind::UnknownName),
                            })
                        }
                    };
                    out.push(&text[lit..i]);
                    frames.set_top(Frame {
                        text,
                        pos: close + 1,
                        lit: close + 1,
                        name: frame.name,
                    });
                    frames.push(Frame {
                        text: value,
                        pos: 0,
                        lit: 0,
                        name: Some(name),
                    });
                    descended = true;
                    break;
                }
            }
            // 普通文本，包括落单的 `$`
            i += 1;
        }

        if !descended {
            out.push(&text[lit..bytes.len()]);
            frames.pop();
        }
    }

    Ok(out.finish())
}
