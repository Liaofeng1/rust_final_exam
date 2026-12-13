use std::borrow::Cow;
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// 公开类型
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// 词法辅助（纯安全代码；只在 ASCII 标记处切片，因而不会切坏 UTF-8）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Marker {
    /// `$$`
    Dollar,
    /// `${`
    Open,
}

/// 从 `from` 起找下一个语法标记的起始字节位置。
/// 落单的 `$` 属于普通文本，扫描会越过它继续找。
fn find_marker(text: &str, from: usize) -> Option<(usize, Marker)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            match bytes.get(i + 1).copied() {
                Some(b'$') => return Some((i, Marker::Dollar)),
                Some(b'{') => return Some((i, Marker::Open)),
                _ => i += 1,
            }
        } else {
            i += 1;
        }
    }
    None
}

/// `open` 指向 `${` 的 `$`，返回第一个 `}` 的字节位置。
fn closing_brace(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    bytes[open + 2..]
        .iter()
        .position(|&c| c == b'}')
        .map(|rel| open + 2 + rel)
}

/// `[A-Za-z_][A-Za-z0-9_]*`
fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    match bytes.first() {
        Some(&c) if c == b'_' || c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    bytes[1..]
        .iter()
        .all(|&c| c == b'_' || c.is_ascii_alphanumeric())
}

fn push_frag<'a>(out: &mut Vec<&'a str>, s: &'a str) {
    if !s.is_empty() {
        out.push(s);
    }
}

fn join_fragments<'a>(frags: Vec<&'a str>) -> Cow<'a, str> {
    if frags.is_empty() {
        Cow::Borrowed("")
    } else if frags.len() == 1 {
        Cow::Borrowed(frags[0])
    } else {
        let mut out = String::with_capacity(frags.iter().map(|s| s.len()).sum());
        for s in frags {
            out.push_str(s);
        }
        Cow::Owned(out)
    }
}

// ---------------------------------------------------------------------------
// render：只替换一层
// ---------------------------------------------------------------------------

pub fn render<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut fragments: Vec<&'a str> = Vec::new();
    let mut run_start = 0usize;
    let mut pos = 0usize;

    loop {
        match find_marker(template, pos) {
            None => {
                push_frag(&mut fragments, &template[run_start..]);
                break;
            }
            Some((idx, Marker::Dollar)) => {
                push_frag(&mut fragments, &template[run_start..idx]);
                // `$$` 的片段取原模板里第一个 `$` 的切片
                push_frag(&mut fragments, &template[idx..idx + 1]);
                pos = idx + 2;
                run_start = pos;
            }
            Some((idx, Marker::Open)) => {
                let close = match closing_brace(template, idx) {
                    Some(c) => c,
                    None => {
                        return Err(RenderError {
                            offset: idx,
                            kind: ErrorKind::Unclosed,
                        })
                    }
                };
                let name = &template[idx + 2..close];
                if !valid_name(name) {
                    return Err(RenderError {
                        offset: idx,
                        kind: ErrorKind::InvalidName,
                    });
                }
                let value = match lookup(name) {
                    Some(v) => v,
                    None => {
                        return Err(RenderError {
                            offset: idx,
                            kind: ErrorKind::UnknownName,
                        })
                    }
                };
                push_frag(&mut fragments, &template[run_start..idx]);
                push_frag(&mut fragments, value);
                pos = close + 1;
                run_start = pos;
            }
        }
    }

    Ok(join_fragments(fragments))
}

// ---------------------------------------------------------------------------
// expand：递归解释查到的值（显式栈，深度不占调用栈）
// ---------------------------------------------------------------------------

struct Frame<'a> {
    /// 当前正在解析的文本（根模板或某个变量的值）
    text: &'a str,
    /// 产生这段文本的变量名；根模板为 None
    owner: Option<&'a str>,
    /// 下一个待扫描的字节位置
    pos: usize,
    /// 当前普通文本片段的起始字节位置
    run_start: usize,
}

pub fn expand<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, ExpansionError<'a>>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut fragments: Vec<&'a str> = Vec::new();
    // 当前展开路径上的变量名（同一路径上名字唯一，故用集合即可）
    let mut active: HashSet<&'a str> = HashSet::new();
    let mut stack: Vec<Frame<'a>> = Vec::new();
    stack.push(Frame {
        text: template,
        owner: None,
        pos: 0,
        run_start: 0,
    });

    while let Some(mut frame) = stack.pop() {
        let text = frame.text;

        match find_marker(text, frame.pos) {
            // 该文本处理完毕：补上末尾片段并退栈
            None => {
                push_frag(&mut fragments, &text[frame.run_start..]);
                if let Some(owner) = frame.owner {
                    active.remove(owner);
                }
            }
            Some((idx, Marker::Dollar)) => {
                push_frag(&mut fragments, &text[frame.run_start..idx]);
                push_frag(&mut fragments, &text[idx..idx + 1]);
                frame.pos = idx + 2;
                frame.run_start = idx + 2;
                stack.push(frame);
            }
            Some((idx, Marker::Open)) => {
                // 未闭合优先于名字校验
                let close = match closing_brace(text, idx) {
                    Some(c) => c,
                    None => {
                        return Err(ExpansionError {
                            source: frame.owner,
                            offset: idx,
                            kind: ExpansionKind::Syntax(ErrorKind::Unclosed),
                        })
                    }
                };
                let name = &text[idx + 2..close];
                if !valid_name(name) {
                    return Err(ExpansionError {
                        source: frame.owner,
                        offset: idx,
                        kind: ExpansionKind::Syntax(ErrorKind::InvalidName),
                    });
                }
                // 合法名字才检查环、查询值；环上不调用 lookup
                if active.contains(name) {
                    return Err(ExpansionError {
                        source: frame.owner,
                        offset: idx,
                        kind: ExpansionKind::Cycle,
                    });
                }
                let value = match lookup(name) {
                    Some(v) => v,
                    None => {
                        return Err(ExpansionError {
                            source: frame.owner,
                            offset: idx,
                            kind: ExpansionKind::Syntax(ErrorKind::UnknownName),
                        })
                    }
                };

                push_frag(&mut fragments, &text[frame.run_start..idx]);
                frame.pos = close + 1;
                frame.run_start = close + 1;
                stack.push(frame);

                active.insert(name);
                stack.push(Frame {
                    text: value,
                    owner: Some(name),
                    pos: 0,
                    run_start: 0,
                });
            }
        }
    }

    Ok(join_fragments(fragments))
}
