#![forbid(unsafe_code)]

use std::borrow::Cow;

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Unclosed,
    InvalidName,
    UnknownName,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenderError {
    pub offset: usize,
    pub kind: ErrorKind,
}

fn append<'a>(output: &mut Cow<'a, str>, fragment: &'a str) {
    if fragment.is_empty() {
        return;
    }
    if output.is_empty() {
        *output = Cow::Borrowed(fragment);
    } else {
        output.to_mut().push_str(fragment);
    }
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub fn render<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    let mut output = Cow::Borrowed("");
    let bytes = template.as_bytes();
    let mut position = 0;
    let mut literal = 0;

    while position < bytes.len() {
        if bytes[position] != b'$' {
            position += 1;
            continue;
        }
        match bytes.get(position + 1) {
            Some(b'$') => {
                append(&mut output, &template[literal..position]);
                append(&mut output, &template[position..position + 1]);
                position += 2;
                literal = position;
            }
            Some(b'{') => {
                append(&mut output, &template[literal..position]);
                let name_start = position + 2;
                let error = |kind| RenderError {
                    offset: position,
                    kind,
                };
                let tail = &template[name_start..];
                let close = tail.find('}').ok_or_else(|| error(ErrorKind::Unclosed))?;
                let name = &tail[..close];
                if !valid_name(name) {
                    return Err(error(ErrorKind::InvalidName));
                }
                let value = lookup(name).ok_or_else(|| error(ErrorKind::UnknownName))?;
                append(&mut output, value);
                position = name_start + close + 1;
                literal = position;
            }
            _ => position += 1,
        }
    }
    append(&mut output, &template[literal..]);
    Ok(output)
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExpansionError<'a> {
    pub source: Option<&'a str>,
    pub offset: usize,
    pub kind: ExpansionKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExpansionKind {
    Syntax(ErrorKind),
    Cycle,
}

struct Frame<'a> {
    source: Option<&'a str>,
    text: &'a str,
    cursor: usize,
}

pub fn expand<'a, F>(template: &'a str, mut lookup: F) -> Result<Cow<'a, str>, ExpansionError<'a>>
where
    F: FnMut(&str) -> Option<&'a str>,
{
    use std::collections::HashSet;
    let mut stack = vec![Frame {
        source: None,
        text: template,
        cursor: 0,
    }];
    let mut active = HashSet::new();
    let mut output = Cow::Borrowed("");
    while let Some(frame) = stack.last_mut() {
        let text = frame.text;
        let mut i = frame.cursor;
        let b = text.as_bytes();
        while i < b.len() {
            if b[i] == b'$' && matches!(b.get(i + 1), Some(b'$' | b'{')) {
                break;
            }
            i += 1;
        }
        append(&mut output, &text[frame.cursor..i]);
        if i == b.len() {
            if let Some(source) = frame.source {
                active.remove(source);
            }
            stack.pop();
            continue;
        }
        if b[i + 1] == b'$' {
            append(&mut output, &text[i..i + 1]);
            frame.cursor = i + 2;
            continue;
        }
        let source = frame.source;
        let err = |kind| ExpansionError {
            source,
            offset: i,
            kind,
        };
        let tail = &text[i + 2..];
        let close = tail
            .find('}')
            .ok_or_else(|| err(ExpansionKind::Syntax(ErrorKind::Unclosed)))?;
        let name = &tail[..close];
        if !valid_name(name) {
            return Err(err(ExpansionKind::Syntax(ErrorKind::InvalidName)));
        }
        if !active.insert(name) {
            return Err(err(ExpansionKind::Cycle));
        }
        let value =
            lookup(name).ok_or_else(|| err(ExpansionKind::Syntax(ErrorKind::UnknownName)))?;
        frame.cursor = i + 2 + close + 1;
        stack.push(Frame {
            source: Some(name),
            text: value,
            cursor: 0,
        });
    }
    Ok(output)
}
