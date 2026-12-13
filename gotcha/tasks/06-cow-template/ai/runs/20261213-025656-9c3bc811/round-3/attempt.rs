//! 可以借用输出的模板展开。
//!
//! `render` 只做一层替换；`expand` 会递归解释查到的值。
//! 两者都尽量避免复制：输出只有一个片段时直接借用它在源文本中的切片。

use std::borrow::Cow;
use std::collections::HashMap;

// ---------------------------------------------------------------- 公共类型

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ErrorKind {
    Unclosed,
    InvalidName,
    UnknownName,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct RenderError {
    pub offset: usize,
    pub kind: ErrorKind,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ExpansionKind {
    Syntax(ErrorKind),
    Cycle,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct ExpansionError<'a> {
    pub source: Option<&'a str>,
    pub offset: usize,
    pub kind: ExpansionKind,
}

// ------------------------------------------------------------ 解析辅助函数

fn is_name_start(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphabetic()
}

fn is_name_char(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

/// 变量名必须匹配 `[A-Za-z_][A-Za-z0-9_]*`（仅 ASCII）。
fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    match bytes.split_first() {
        Some((&first, rest)) => is_name_start(first) && rest.iter().copied().all(is_name_char),
        None => false,
    }
}

/// 返回 `from` 起第一个语法标记（`$$` 或 `${`）开头 `$` 的字节位置。
/// 落单的 `$` 属于普通文本，不构成标记。
fn next_marker(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'$'
            && i + 1 < bytes.len()
            && (bytes[i + 1] == b'$' || bytes[i + 1] == b'{')
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// 空片段一律忽略。
fn push_fragment<'a>(frags: &mut Vec<&'a str>, s: &'a str) {
    if !s.is_empty() {
        frags.push(s);
    }
}

/// 零片段借用空串，单片段借用源切片，多片段拼接成 Owned。
fn finish<'a>(frags: &[&'a str]) -> Cow<'a, str> {
    match frags.len() {
        0 => Cow::Borrowed(""),
        1 => Cow::Borrowed(frags[0]),
        _ => Cow::Owned(frags.concat()),
    }
}

// ------------------------------------------------------------------- render

pub fn render<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut frags: Vec<&'a str> = Vec::new();
    let mut pos = 0usize;

    loop {
        let m = match next_marker(template, pos) {
            None => {
                // 到文本末尾：剩余部分是一个片段。
                push_fragment(&mut frags, &template[pos..]);
                break;
            }
            Some(m) => m,
        };

        // 标记之前的普通文本是最大连续切片，算作一个片段。
        push_fragment(&mut frags, &template[pos..m]);

        if template.as_bytes()[m + 1] == b'$' {
            // `$$`：片段取模板中第一个 `$` 的切片。
            frags.push(&template[m..m + 1]);
            pos = m + 2;
            continue;
        }

        // `${name}`：先找第一个 `}`，再校验名字，最后才查询。
        let body = &template[m + 2..];
        let close = match body.find('}') {
            Some(k) => m + 2 + k,
            None => {
                return Err(RenderError {
                    offset: m,
                    kind: ErrorKind::Unclosed,
                })
            }
        };

        let name = &template[m + 2..close];
        if !valid_name(name) {
            return Err(RenderError {
                offset: m,
                kind: ErrorKind::InvalidName,
            });
        }

        match lookup(name) {
            Some(value) => push_fragment(&mut frags, value),
            None => {
                return Err(RenderError {
                    offset: m,
                    kind: ErrorKind::UnknownName,
                })
            }
        }

        pos = close + 1;
    }

    Ok(finish(&frags))
}

// ------------------------------------------------------------------- expand

#[derive(Clone, Copy)]
struct Frame<'a> {
    text: &'a str,
    pos: usize,
    /// 该文本所属变量的名字；根模板为 None。
    source: Option<&'a str>,
}

fn syntax<'a>(source: Option<&'a str>, offset: usize, kind: ErrorKind) -> ExpansionError<'a> {
    ExpansionError {
        source,
        offset,
        kind: ExpansionKind::Syntax(kind),
    }
}

fn leave_path<'a>(active: &mut HashMap<&'a str, usize>, name: &'a str) {
    if let Some(count) = active.get_mut(name) {
        *count -= 1;
        if *count == 0 {
            active.remove(name);
        }
    }
}

pub fn expand<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, ExpansionError<'a>>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut frags: Vec<&'a str> = Vec::new();
    // 显式栈代替递归，栈空间是堆上的 Vec，调用栈不随深度增长。
    let mut stack: Vec<Frame<'a>> = vec![Frame {
        text: template,
        pos: 0,
        source: None,
    }];
    // 当前展开路径上的变量名 -> 进入次数。
    let mut active: HashMap<&'a str, usize> = HashMap::new();

    while let Some(frame) = stack.last().copied() {
        let text = frame.text;
        let pos = frame.pos;

        let m = match next_marker(text, pos) {
            None => {
                // 本层收尾：发出剩余文字，退出该变量。
                push_fragment(&mut frags, &text[pos..]);
                stack.pop();
                if let Some(name) = frame.source {
                    leave_path(&mut active, name);
                }
                continue;
            }
            Some(m) => m,
        };

        push_fragment(&mut frags, &text[pos..m]);

        if text.as_bytes()[m + 1] == b'$' {
            // `$$` 转义：片段取本层文本中该 `$` 的切片。
            frags.push(&text[m..m + 1]);
            stack.last_mut().expect("frame").pos = m + 2;
            continue;
        }

        // `${name}`
        let body = &text[m + 2..];
        let close = match body.find('}') {
            Some(k) => m + 2 + k,
            None => return Err(syntax(frame.source, m, ErrorKind::Unclosed)),
        };

        let name = &text[m + 2..close];
        if !valid_name(name) {
            return Err(syntax(frame.source, m, ErrorKind::InvalidName));
        }

        // 名字合法后才检查环；环上出现不调用 lookup。
        if active.contains_key(name) {
            return Err(ExpansionError {
                source: frame.source,
                offset: m,
                kind: ExpansionKind::Cycle,
            });
        }

        let value = match lookup(name) {
            Some(v) => v,
            None => return Err(syntax(frame.source, m, ErrorKind::UnknownName)),
        };

        // 继续本层的位置先落地，再进入子文本（深度优先）。
        stack.last_mut().expect("frame").pos = close + 1;
        *active.entry(name).or_insert(0) += 1;
        stack.push(Frame {
            text: value,
            pos: 0,
            source: Some(name),
        });
    }

    Ok(finish(&frags))
}
