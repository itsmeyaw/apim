//! Query strings and forms as `qs` reads them, and multipart forms as `busboy` and
//! `append-field` do.

use std::collections::BTreeMap;

use indexmap::IndexMap;

use crate::request::percent_decode;
use crate::template::value::{Object, Value};

/// `qs` reads no more pairs than this.
const MAX_PAIRS: usize = 1000;
/// The largest number `qs` takes as a position in a list.
const MAX_QS_INDEX: usize = 20;
/// The largest number `append-field` takes as one.
const MAX_FIELD_INDEX: usize = 10_000;
/// Parts of one multipart field name.
const MAX_FIELD_DEPTH: usize = 32;

enum Segment<'a> {
    Key(&'a str),
    Index(usize),
    /// `[]`
    Push,
}

/// Fields being put together.
#[derive(Default)]
enum Tree {
    #[default]
    Empty,
    Value(Value),
    List(BTreeMap<usize, Tree>),
    Map(IndexMap<String, Tree>),
}

impl Tree {
    fn insert(&mut self, path: &[Segment<'_>], value: Value) {
        let Some((segment, rest)) = path.split_first() else {
            return self.put(value);
        };
        // A value that turns out to have parts becomes the first of a list.
        if matches!(self, Self::Value(_)) {
            let first = std::mem::take(self);
            let mut items = BTreeMap::from([(0, first)]);
            if matches!(segment, Segment::Key(_)) {
                items.entry(1).or_default().insert(path, value);
                *self = Self::List(items);
                return;
            }
            *self = Self::List(items);
        }
        if matches!(self, Self::Empty) {
            *self = match segment {
                Segment::Key(_) => Self::Map(IndexMap::new()),
                _ => Self::List(BTreeMap::new()),
            };
        }
        match (self, segment) {
            (this @ Self::List(_), Segment::Key(key)) => {
                let Self::List(items) = std::mem::take(this) else {
                    return;
                };
                let items = items.into_iter();
                let mut map: IndexMap<String, Tree> =
                    items.map(|(i, item)| (i.to_string(), item)).collect();
                map.entry((*key).to_owned())
                    .or_default()
                    .insert(rest, value);
                *this = Self::Map(map);
            }
            (Self::List(items), Segment::Index(index)) => {
                items.entry(*index).or_default().insert(rest, value);
            }
            (Self::List(items), Segment::Push) => {
                // As `qs` merges them, `a[][x]=1&a[][y]=2` fills the first object.
                let first = items.first_key_value();
                let first = first.filter(|(_, item)| {
                    matches!(rest.first(), Some(Segment::Key(_))) && matches!(item, Self::Map(_))
                });
                let index = first.map_or_else(|| next_index(items), |(&index, _)| index);
                items.entry(index).or_default().insert(rest, value);
            }
            (Self::Map(map), segment) => {
                let key = match segment {
                    Segment::Key(key) => (*key).to_owned(),
                    Segment::Index(index) => index.to_string(),
                    Segment::Push => map.len().to_string(),
                };
                map.entry(key).or_default().insert(rest, value);
            }
            (Self::Empty | Self::Value(_), _) => {}
        }
    }

    /// Sets a value; a second one for the same place makes a list.
    fn put(&mut self, value: Value) {
        match self {
            Self::Empty => *self = Self::Value(value),
            Self::List(items) => {
                items.insert(next_index(items), Self::Value(value));
            }
            Self::Value(_) | Self::Map(_) => {
                let first = std::mem::take(self);
                *self = Self::List(BTreeMap::from([(0, first), (1, Self::Value(value))]));
            }
        }
    }

    /// Nests no deeper than the paths that made it, which are short.
    fn into_value(self) -> Value {
        match self {
            Self::Empty => Value::Undefined,
            Self::Value(value) => value,
            Self::List(items) => {
                Value::shallow_array(items.into_values().map(Self::into_value).collect())
            }
            Self::Map(map) => {
                let entries = map.into_iter();
                let entries: Object = entries
                    .map(|(key, item)| (key.into(), item.into_value()))
                    .collect();
                Value::shallow_object(entries)
            }
        }
    }
}

fn next_index(items: &BTreeMap<usize, Tree>) -> usize {
    items.last_key_value().map_or(0, |(&last, _)| last + 1)
}

/// The finished object; fields are always one, even if empty.
fn finish(tree: Tree) -> Value {
    match tree {
        Tree::Map(map) => Tree::Map(map).into_value(),
        _ => Value::shallow_object(Object::new()),
    }
}

/// `+` is a space; what cannot be percent-decoded stays as written.
fn decode(text: &str) -> String {
    let text = text.replace('+', " ");
    percent_decode(&text).unwrap_or(text)
}

/// `a[b][0][]`: at most `depth` brackets, and what is left is one last name.
fn qs_path(key: &str, depth: usize) -> Vec<Segment<'_>> {
    let Some(mut open) = key.find('[') else {
        return vec![Segment::Key(key)];
    };
    let mut path = Vec::new();
    if open > 0 {
        path.push(Segment::Key(&key[..open]));
    }
    for taken in 0.. {
        let close = (taken < depth).then(|| closing(&key[open..])).flatten();
        let Some(close) = close else {
            // Past the depth, or never closed: the rest is one name.
            path.push(Segment::Key(&key[open..]));
            break;
        };
        path.push(qs_segment(&key[open + 1..open + close]));
        let after = open + close + 1;
        match key[after..].find('[') {
            Some(next) => open = after + next,
            None => break,
        }
    }
    path
}

/// Where the `]` is that closes the `[` `text` starts with, counting the ones between.
fn closing(text: &str) -> Option<usize> {
    let mut level = 0_usize;
    text.find(|c| {
        match c {
            '[' => level += 1,
            ']' => level -= 1,
            _ => {}
        }
        level == 0
    })
}

fn qs_segment(inner: &str) -> Segment<'_> {
    if inner.is_empty() {
        return Segment::Push;
    }
    match inner.parse::<usize>() {
        Ok(index) if index <= MAX_QS_INDEX && index.to_string() == inner => Segment::Index(index),
        _ => Segment::Key(inner),
    }
}

/// `qs.parse`, with brackets nesting at most `depth` deep.
pub(super) fn parse(text: &str, depth: usize) -> Value {
    let mut tree = Tree::Map(IndexMap::new());
    for pair in text.split('&').take(MAX_PAIRS) {
        // The `=` after a `]` wins, so that a name can hold one.
        let equals = pair.find("]=").map(|at| at + 1).or_else(|| pair.find('='));
        let (key, value) = match equals {
            Some(at) => (decode(&pair[..at]), decode(&pair[at + 1..])),
            None => (decode(pair), String::new()),
        };
        if key.is_empty() {
            continue;
        }
        let mut path = qs_path(&key, depth);
        // The result is an object, whatever the first name looks like.
        let first = match path.first() {
            Some(Segment::Index(index)) => Some(index.to_string()),
            Some(Segment::Push) => Some("0".to_owned()),
            _ => None,
        };
        if let (Some(first), Some(segment)) = (first.as_deref(), path.first_mut()) {
            *segment = Segment::Key(first);
        }
        tree.insert(&path, Value::string(value));
    }
    finish(tree)
}

/// `append-field`'s reading of a name; one it cannot read is kept whole.
fn field_path(name: &str) -> Vec<Segment<'_>> {
    let literal = || vec![Segment::Key(name)];
    let Some(open) = name.find('[') else {
        return literal();
    };
    if open == 0 {
        return literal();
    }
    let mut path = vec![Segment::Key(&name[..open])];
    let mut rest = &name[open..];
    while !rest.is_empty() {
        let Some((inner, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) else {
            return literal();
        };
        if path.len() > MAX_FIELD_DEPTH {
            return literal();
        }
        let digits = !inner.is_empty() && inner.bytes().all(|byte| byte.is_ascii_digit());
        // `[]` can only end a name.
        if inner.is_empty() && !after.is_empty() {
            return literal();
        }
        path.push(match inner.parse::<usize>() {
            _ if inner.is_empty() => Segment::Push,
            Ok(index) if digits && index <= MAX_FIELD_INDEX => Segment::Index(index),
            _ => Segment::Key(inner),
        });
        rest = after;
    }
    path
}

/// The fields and files of a multipart form. A file is its name, type and size. What was read
/// before a fault is kept.
pub(super) fn multipart(content_type: &str, body: &[u8]) -> Result<Value, (Value, String)> {
    let failed = |tree: Tree, error: &str| {
        let partly = match tree {
            Tree::Empty => Value::Undefined,
            tree => finish(tree),
        };
        Err((partly, error.to_owned()))
    };
    let Some(boundary) = parameter(content_type, "boundary").filter(|b| !b.is_empty()) else {
        return failed(Tree::Empty, "Multipart: Boundary not found");
    };
    let delimiter = format!("\r\n--{boundary}").into_bytes();
    let mut tree = Tree::Empty;
    // The first delimiter has no line break before it when nothing precedes it.
    let mut rest = match body.strip_prefix(&delimiter[2..]) {
        Some(rest) => rest,
        None => match find(body, &delimiter) {
            Some(at) => &body[at + delimiter.len()..],
            None => return failed(tree, "Unexpected end of form"),
        },
    };
    while !rest.starts_with(b"--") {
        let Some(head_end) = find(rest, b"\r\n\r\n") else {
            return failed(tree, "Unexpected end of form");
        };
        let head = String::from_utf8_lossy(&rest[..head_end]);
        let after = &rest[head_end + 4..];
        let Some(end) = find(after, &delimiter) else {
            return failed(tree, "Unexpected end of form");
        };
        part(&mut tree, &head, &after[..end]);
        rest = &after[end + delimiter.len()..];
    }
    Ok(match tree {
        Tree::Empty => Value::Undefined,
        tree => finish(tree),
    })
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Adds one part of a multipart form.
fn part(tree: &mut Tree, head: &str, content: &[u8]) {
    let header = |wanted: &str| {
        head.split("\r\n").find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case(wanted)
                .then(|| value.trim())
        })
    };
    let Some(disposition) = header("content-disposition") else {
        return;
    };
    let Some(name) = parameter(disposition, "name") else {
        return;
    };
    let content_type = header("content-type");
    let filename = parameter(disposition, "filename");
    let value = if filename.is_some() || content_type == Some("application/octet-stream") {
        let filename = filename.unwrap_or_default();
        let filename = filename.rsplit(['/', '\\']).next().unwrap_or_default();
        let file = [
            ("filename", Value::string(filename)),
            (
                "mimetype",
                Value::string(content_type.unwrap_or("text/plain")),
            ),
            ("size", Value::count(content.len())),
        ];
        let file: Object = file
            .map(|(key, value)| (key.into(), value))
            .into_iter()
            .collect();
        Value::shallow_object(file)
    } else {
        Value::string(String::from_utf8_lossy(content).into_owned())
    };
    if matches!(tree, Tree::Empty) {
        *tree = Tree::Map(IndexMap::new());
    }
    tree.insert(&field_path(&name), value);
}

/// A parameter of a header value, such as `boundary=x` or `name="a b"`.
fn parameter(header: &str, wanted: &str) -> Option<String> {
    let mut rest = header.split_once(';')?.1;
    loop {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let mut value = String::new();
            let mut chars = quoted.chars();
            loop {
                match chars.next()? {
                    '"' => break,
                    // Only `\"` and `\\` are escapes: Windows paths come with single `\`.
                    '\\' if chars.as_str().starts_with(['"', '\\']) => value.extend(chars.next()),
                    c => value.push(c),
                }
            }
            let next = chars.as_str().split_once(';').map(|(_, next)| next);
            (value, next)
        } else {
            let (value, next) = match after.split_once(';') {
                Some((value, next)) => (value, Some(next)),
                None => (after, None),
            };
            (value.trim_end().to_owned(), next)
        };
        if name.trim().eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
        rest = next?;
    }
}
