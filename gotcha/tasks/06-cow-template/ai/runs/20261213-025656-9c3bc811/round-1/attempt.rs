use std::borrow::Cow;
use std::collections::HashSet;

// ---------------------------------------------------------------------
// 公开类型
// ---------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// `${` 之后找不到 `}`
    Unclosed,
    /// 名字不符合 `[A-Za-z_][A-Za-z0-9_]*`
    InvalidName,
    /// 名字合法但查找回调返回 `None`
    UnknownName,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenderError {
    pub offset: usize,
    pub kind: ErrorKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExpansionKind {
    Syntax(ErrorKind),
    Cycle,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExpansionError<'a> {
    pub source: Option<&'a str>,
    pub offset: usize,
    pub kind: ExpansionKind,
}

// ---------------------------------------------------------------------
// 内部词法分析：把一段文本切成片段/替换/转义/错误
// ---------------------------------------------------------------------

#[derive(Clone, Copy)]
enum LexKind {
    Unclosed,
    InvalidName,
}

impl LexKind {
    fn to_error_kind(self) -> ErrorKind {
        match self {
            LexKind::Unclosed => ErrorKind::Unclosed,
            LexKind::InvalidName => ErrorKind::InvalidName,
        }
    }
}

/// 词法单元；全部是原字符串的零拷贝切片，因此可以 `Copy`。
#[derive(Clone, Copy)]
enum Item<'a> {
    /// 两个语法标记之间的最大连续普通文本
    Text(&'a str),
    /// `$$`，片段取原串里第一个 `$` 的切片
    Escape(&'a str),
    /// `${name}`，offset 指向开头的 `$`
    Var { name: &'a str, offset: usize },
    /// 语法错误，offset 指向开头的 `$`
    Err { offset: usize, kind: LexKind },
}

fn is_valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let first = match bytes.first() {
        Some(&c) => c,
        None => return false,
    };
    if !(first == b'_' || first.is_ascii_alphabetic()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&c| c == b'_' || c.is_ascii_alphanumeric())
}

/// 从左到右扫描 `text`；遇到第一个语法错误后停止（错误之后的内容不会再被处理）。
fn lex<'a>(text: &'a str) -> Vec<Item<'a>> {
    let bytes = text.as_bytes();
    let mut items = Vec::new();
    let mut i = 0usize;
    let mut run = 0usize; // 当前普通文本段的起点

    while i < bytes.len() {
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        // `$` 是语法标记的开始：先收拢前面的普通文本
        if run < i {
            items.push(Item::Text(&text[run..i]));
        }
        let second = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        if second == b'$' {
            // `$$` -> 字面 `$`
            items.push(Item::Escape(&text[i..i + 1]));
            i += 2;
            run = i;
        } else if second == b'{' {
            // `${name}`：先找第一个 `}`
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] != b'}' {
                j += 1;
            }
            if j == bytes.len() {
                items.push(Item::Err { offset: i, kind: LexKind::Unclosed });
                return items;
            }
            let name = &text[i + 2..j];
            if is_valid_name(name) {
                items.push(Item::Var { name, offset: i });
            } else {
                items.push(Item::Err { offset: i, kind: LexKind::InvalidName });
                return items;
            }
            i = j + 1;
            run = i;
        } else {
            // 落单的 `$` 属于普通文本
            i += 1;
        }
    }
    if run < bytes.len() {
        items.push(Item::Text(&text[run..]));
    }
    items
}

/// 按片段数决定所有权：0 个 -> 借用空串，1 个 -> 借用原片段，多个 -> 拼接。
fn assemble<'a>(frags: Vec<&'a str>) -> Cow<'a, str> {
    match frags.len() {
        0 => Cow::Borrowed(""),
        1 => Cow::Borrowed(frags[0]),
        _ => {
            let cap = frags.iter().map(|s| s.len()).sum();
            let mut out = String::with_capacity(cap);
            for f in frags {
                out.push_str(f);
            }
            Cow::Owned(out)
        }
    }
}

// ---------------------------------------------------------------------
// render：只替换一层
// ---------------------------------------------------------------------

pub fn render<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut frags: Vec<&'a str> = Vec::new();
    for item in lex(template) {
        match item {
            Item::Text(t) => {
                if !t.is_empty() {
                    frags.push(t);
                }
            }
            Item::Escape(e) => frags.push(e),
            Item::Var { name, offset } => match lookup(name) {
                Some(value) => {
                    if !value.is_empty() {
                        frags.push(value);
                    }
                }
                None => return Err(RenderError { offset, kind: ErrorKind::UnknownName }),
            },
            Item::Err { offset, kind } => {
                return Err(RenderError {
                    offset,
                    kind: kind.to_error_kind(),
                });
            }
        }
    }
    Ok(assemble(frags))
}

// ---------------------------------------------------------------------
// expand：递归解释查到的值
// ---------------------------------------------------------------------

/// 一层正在处理的文本（显式栈的一帧，调用栈深度与嵌套深度无关）。
struct Frame<'a> {
    items: Vec<Item<'a>>,
    pos: usize,
    /// 所属变量名；根模板为 `None`
    source: Option<&'a str>,
}

pub fn expand<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, ExpansionError<'a>>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut stack: Vec<Frame<'a>> = Vec::new();
    stack.push(Frame {
        items: lex(template),
        pos: 0,
        source: None,
    });
    // 当前展开路径上的变量名（路径上的名字互不相同，否则早已报 Cycle）
    let mut active: HashSet<&'a str> = HashSet::new();
    let mut frags: Vec<&'a str> = Vec::new();

    loop {
        // 取出内层最深一帧的下一个词法单元；耗尽的帧在这里弹出。
        let mut head: Option<(Item<'a>, Option<&'a str>)> = None;
        let mut finished: Option<Option<&'a str>> = None;
        if let Some(frame) = stack.last_mut() {
            if frame.pos < frame.items.len() {
                let item = frame.items[frame.pos];
                frame.pos += 1;
                head = Some((item, frame.source));
            } else {
                finished = Some(frame.source);
            }
        }
        if let Some(owner) = finished {
            stack.pop();
            if let Some(name) = owner {
                active.remove(name);
            }
            continue;
        }
        let (item, source) = match head {
            Some(pair) => pair,
            None => return Ok(assemble(frags)),
        };

        match item {
            Item::Text(t) => {
                if !t.is_empty() {
                    frags.push(t);
                }
            }
            Item::Escape(e) => frags.push(e),
            Item::Var { name, offset } => {
                // 合法名字先查环，再查询；环上不调用 lookup
                if active.contains(name) {
                    return Err(ExpansionError {
                        source,
                        offset,
                        kind: ExpansionKind::Cycle,
                    });
                }
                match lookup(name) {
                    Some(value) => {
                        active.insert(name);
                        stack.push(Frame {
                            items: lex(value),
                            pos: 0,
                            source: Some(name),
                        });
                    }
                    None => {
                        return Err(ExpansionError {
                            source,
                            offset,
                            kind: ExpansionKind::Syntax(ErrorKind::UnknownName),
                        });
                    }
                }
            }
            Item::Err { offset, kind } => {
                return Err(ExpansionError {
                    source,
                    offset,
                    kind: ExpansionKind::Syntax(kind.to_error_kind()),
                });
            }
        }
    }
}

// ---------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_borrows_the_only_fragment() {
        let t = String::from("前缀${e}");
        let empty = String::new();
        let out = render(&t, |_| Some(empty.as_str())).unwrap();
        assert_eq!(&*out, "前缀");
        assert!(matches!(out, Cow::Borrowed(s) if s.as_ptr() == t.as_ptr()));
    }

    #[test]
    fn render_calls_lookup_once_per_occurrence() {
        let v = String::from("V");
        let mut calls = 0usize;
        let out = render("a${x}${x}", |n| {
            calls += 1;
            assert_eq!(n, "x");
            Some(v.as_str())
        })
        .unwrap();
        assert_eq!(&*out, "aVV");
        assert_eq!(calls, 2);
        assert!(matches!(out, Cow::Owned(_)));
    }

    #[test]
    fn render_escape_uses_first_dollar_slice() {
        let t = String::from("a$$b");
        let out = render(&t, |_| None).unwrap();
        assert_eq!(&*out, "a$b");
        assert!(matches!(out, Cow::Owned(_)));
    }

    #[test]
    fn render_error_precedence_and_offsets() {
        assert_eq!(
            render("${!}", |_| None).unwrap_err(),
            RenderError { offset: 0, kind: ErrorKind::InvalidName }
        );
        assert_eq!(
            render("x${a b", |_| None).unwrap_err(),
            RenderError { offset: 1, kind: ErrorKind::Unclosed }
        );
        assert_eq!(
            render("x${zz}", |_| None).unwrap_err(),
            RenderError { offset: 1, kind: ErrorKind::UnknownName }
        );
    }

    #[test]
    fn expand_fragments_are_not_merged_across_layers() {
        let x = String::from("c${y}d");
        let y = String::from("e");
        let t = String::from("a${x}b");
        let out = expand(&t, |n| match n {
            "x" => Some(x.as_str()),
            "y" => Some(y.as_str()),
            _ => None,
        })
        .unwrap();
        assert_eq!(&*out, "acedb");
        assert!(matches!(out, Cow::Owned(_)));
    }

    #[test]
    fn expand_reports_cycle() {
        let a = String::from("${a}");
        let t = String::from("${a}");
        let e = expand(&t, |_| Some(a.as_str())).unwrap_err();
        assert_eq!(e.source, Some("a"));
        assert_eq!(e.offset, 0);
        assert_eq!(e.kind, ExpansionKind::Cycle);
    }

    #[test]
    fn expand_nested_error_source() {
        let a = String::from("x${");
        let t = String::from("${a}tail");
        let e = expand(&t, |_| Some(a.as_str())).unwrap_err();
        assert_eq!(e.source, Some("a"));
        assert_eq!(e.offset, 1);
        assert_eq!(e.kind, ExpansionKind::Syntax(ErrorKind::Unclosed));
    }

    #[test]
    fn expand_zero_fragments_borrow_empty() {
        let empty = String::new();
        let t = String::from("${x}");
        let out = expand(&t, |_| Some(empty.as_str())).unwrap();
        assert!(matches!(out, Cow::Borrowed(s) if s.is_empty()));
    }

    #[test]
    fn expand_deep_nesting_is_iterative() {
        let mut map = std::collections::HashMap::new();
        for i in 0..20000 {
            map.insert(format!("v{}", i), format!("${{v{}}}", i + 1));
        }
        map.insert(String::from("v20000"), String::from("leaf"));
        let t = String::from("${v0}");
        let out = expand(&t, |n| map.get(n).map(|s| s.as_str())).unwrap();
        assert_eq!(&*out, "leaf");
    }
}
