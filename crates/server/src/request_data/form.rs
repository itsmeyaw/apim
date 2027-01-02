//! Query strings and forms as `qs` reads them, and multipart forms as `busboy` and
//! `append-field` do.

use std::collections::BTreeMap;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::request::percent_decode;
use crate::template::value::Value as TemplateValue;

/// `qs` reads no more pairs than this.
const MAX_PAIRS: usize = 1000;
/// The largest number `qs` takes as a position in a list.
const MAX_QS_INDEX: usize = 20;
/// The largest number `append-field` takes as one.
const MAX_FIELD_INDEX: usize = 10_000;
/// How often a list is put around the same fields, as `a[k]=1&a=2` in turn would do without end.
const MAX_WRAPS: usize = 5;
/// Parts of one multipart field name.
const MAX_FIELD_DEPTH: usize = 32;

enum Segment {
    Key(String),
    Index(usize),
    /// `[]`
    Push,
}

/// What is left of a name.
type Path = std::vec::IntoIter<Segment>;

fn starts_with_key(path: &Path) -> bool {
    matches!(path.as_slice().first(), Some(Segment::Key(_)))
}

/// Fields being put together.
#[derive(Default)]
enum Tree {
    #[default]
    Empty,
    Value(Value),
    /// Boxed, as even a list of one makes room for eleven.
    List(BTreeMap<usize, Box<Tree>>),
    Map(IndexMap<String, Tree>),
    /// One field with parts, which get a tree only if another field shares them.
    Single(Path, Value),
}

impl Tree {
    fn insert(&mut self, mut path: Path, value: Value) {
        if matches!(self, Self::Empty) && !path.as_slice().is_empty() {
            *self = Self::Single(path, value);
            return;
        }
        self.expand();
        // A value that turns out to have parts becomes the first of a list.
        if matches!(self, Self::Value(_)) && !path.as_slice().is_empty() {
            let mut items = BTreeMap::from([(0, Box::new(std::mem::take(self)))]);
            if starts_with_key(&path) {
                items.entry(1).or_default().insert(path, value);
                *self = Self::List(items);
                return;
            }
            *self = Self::List(items);
        }
        let Some(segment) = path.next() else {
            return self.put(value);
        };
        match (self, segment) {
            (this @ Self::List(_), Segment::Key(key)) => {
                let Self::List(items) = std::mem::take(this) else {
                    return;
                };
                let items = items.into_iter();
                let mut map: IndexMap<String, Tree> =
                    items.map(|(i, item)| (i.to_string(), *item)).collect();
                map.entry(key).or_default().insert(path, value);
                *this = Self::Map(map);
            }
            (Self::List(items), Segment::Index(index)) => {
                items.entry(index).or_default().insert(path, value);
            }
            (Self::List(items), Segment::Push) => {
                // As `qs` merges them, `a[][x]=1&a[][y]=2` fills the first object.
                let first = items.first_key_value();
                let first = first.filter(|(_, item)| starts_with_key(&path) && item.is_map());
                let index = first.map_or_else(|| next_index(items), |(&index, _)| index);
                items.entry(index).or_default().insert(path, value);
            }
            (Self::Map(map), segment) => {
                let key = match segment {
                    Segment::Key(key) => key,
                    Segment::Index(index) => index.to_string(),
                    Segment::Push => map.len().to_string(),
                };
                map.entry(key).or_default().insert(path, value);
            }
            (Self::Empty | Self::Value(_) | Self::Single(..), _) => {}
        }
    }

    /// Gives a field that was the only one here a tree that others can join.
    fn expand(&mut self) {
        let is_map = self.is_map();
        if let Self::Single(path, value) = self {
            let (path, value) = (std::mem::take(path), value.take());
            *self = if is_map {
                Self::Map(IndexMap::new())
            } else {
                Self::List(BTreeMap::new())
            };
            self.insert(path, value);
        }
    }

    fn is_map(&self) -> bool {
        match self {
            Self::Map(_) => true,
            Self::Single(path, _) => starts_with_key(path),
            _ => false,
        }
    }

    fn first(&self) -> Option<&Self> {
        match self {
            Self::List(items) => items.get(&0).map(|first| &**first),
            Self::Map(map) => map.get("0"),
            Self::Empty | Self::Value(_) | Self::Single(..) => None,
        }
    }

    /// How deep the first fields nest, which is where each list put around them adds a level.
    fn wraps(&self) -> usize {
        std::iter::successors(self.first(), |tree| tree.first()).count()
    }

    /// Sets a value; a second one for the same place makes a list.
    fn put(&mut self, value: Value) {
        match self {
            Self::Empty => *self = Self::Value(value),
            Self::List(items) => {
                items.insert(next_index(items), Box::new(Self::Value(value)));
            }
            Self::Map(_) if self.wraps() >= MAX_WRAPS => {
                self.insert(vec![Segment::Push].into_iter(), value);
            }
            Self::Value(_) | Self::Map(_) | Self::Single(..) => {
                let items = [std::mem::take(self), Self::Value(value)];
                *self = Self::List(items.map(Box::new).into_iter().enumerate().collect());
            }
        }
    }

    /// Nests little deeper than the paths that made it, which are short.
    fn into_value(self) -> Value {
        match self {
            Self::Empty => Value::Null,
            Self::Value(value) => value,
            Self::List(items) => items.into_values().map(|item| item.into_value()).collect(),
            Self::Map(map) => {
                let entries = map.into_iter();
                entries
                    .map(|(key, item)| (key, item.into_value()))
                    .collect()
            }
            Self::Single(path, value) => path.rev().fold(value, |value, segment| match segment {
                Segment::Key(key) => Map::from_iter([(key, value)]).into(),
                Segment::Index(_) | Segment::Push => vec![value].into(),
            }),
        }
    }
}

fn next_index(items: &BTreeMap<usize, Box<Tree>>) -> usize {
    items.last_key_value().map_or(0, |(&last, _)| last + 1)
}

/// The finished object; fields are always one, even if empty.
fn finish(tree: Tree) -> Value {
    match tree {
        Tree::Map(map) => Tree::Map(map).into_value(),
        _ => Map::new().into(),
    }
}

/// `+` is a space; what cannot be percent-decoded stays as written.
fn decode(text: &str) -> String {
    if !text.bytes().any(|byte| matches!(byte, b'+' | b'%')) {
        return text.to_owned();
    }
    let text = text.replace('+', " ");
    percent_decode(&text).unwrap_or(text)
}

/// `a[b][0][]`: at most `depth` brackets, and what is left is one last name.
fn qs_path(key: &str, depth: usize) -> Vec<Segment> {
    let Some(mut open) = key.find('[') else {
        return vec![Segment::Key(key.to_owned())];
    };
    let mut path = Vec::new();
    if open > 0 {
        path.push(Segment::Key(key[..open].to_owned()));
    }
    for taken in 0.. {
        let close = (taken < depth).then(|| closing(&key[open..])).flatten();
        let Some(close) = close else {
            // Past the depth, or never closed: the rest is one name.
            path.push(Segment::Key(key[open..].to_owned()));
            break;
        };
        path.push(match &key[open + 1..open + close] {
            // The result is an object, whatever the first name looks like.
            "" if path.is_empty() => Segment::Key("0".to_owned()),
            inner if path.is_empty() => Segment::Key(inner.to_owned()),
            inner => qs_segment(inner),
        });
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

fn qs_segment(inner: &str) -> Segment {
    if inner.is_empty() {
        return Segment::Push;
    }
    match inner.parse::<usize>() {
        Ok(index) if index <= MAX_QS_INDEX && index.to_string() == inner => Segment::Index(index),
        _ => Segment::Key(inner.to_owned()),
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
        tree.insert(qs_path(&key, depth).into_iter(), value.into());
    }
    finish(tree)
}

/// `append-field`'s reading of a name; one it cannot read is kept whole.
fn field_path(name: &str) -> Vec<Segment> {
    let literal = || vec![Segment::Key(name.to_owned())];
    let Some(open) = name.find('[') else {
        return literal();
    };
    if open == 0 {
        return literal();
    }
    let mut path = vec![Segment::Key(name[..open].to_owned())];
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
            _ => Segment::Key(inner.to_owned()),
        });
        rest = after;
    }
    path
}

/// The fields and files of a multipart form. A file is its name, type and size. What was read
/// before a fault is kept.
pub(super) fn multipart(
    content_type: &str,
    body: &[u8],
) -> Result<TemplateValue, (TemplateValue, String)> {
    let failed = |tree: Tree, error: &str| {
        let partly = match tree {
            Tree::Empty => TemplateValue::Undefined,
            tree => finish(tree).into(),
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
        Tree::Empty => TemplateValue::Undefined,
        tree => finish(tree).into(),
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
        json!({
            "filename": filename,
            "mimetype": content_type.unwrap_or("text/plain"),
            "size": content.len(),
        })
    } else {
        String::from_utf8_lossy(content).into()
    };
    if matches!(tree, Tree::Empty) {
        *tree = Tree::Map(IndexMap::new());
    }
    tree.insert(field_path(&name).into_iter(), value);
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
