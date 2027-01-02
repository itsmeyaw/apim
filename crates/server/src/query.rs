//! Query strings as Express reads them for Mockoon: the `qs` library's nesting and arrays.

use serde_json::{Map, Value};

use crate::request::percent_decode;

/// `qs`'s defaults.
const MAX_PARAMETERS: usize = 1000;
const MAX_DEPTH: usize = 5;
const MAX_INDEX: usize = 20;

/// `a=1&a=2` is an array, `a[b]=1` an object, `a[]=1` and `a[0]=1` arrays.
pub(crate) fn parse(query: &str) -> Value {
    let mut root = Map::new();
    let decode = |text: &str| {
        let text = text.replace('+', " ");
        percent_decode(&text).unwrap_or(text)
    };
    for pair in query.split('&').take(MAX_PARAMETERS) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(key);
        let path = segments(&key);
        let Some((first, rest)) = path.split_first() else {
            continue;
        };
        let slot = root.entry((*first).to_owned()).or_insert(Value::Null);
        insert(slot, rest, decode(value));
    }
    root.iter_mut().for_each(|(_, value)| compact(value));
    root.into()
}

/// `a[b][]` as `a`, `b` and the empty segment. What is nested too deeply stays one segment.
fn segments(key: &str) -> Vec<&str> {
    let (first, mut rest) = key.split_at(key.find('[').unwrap_or(key.len()));
    let mut segments = Vec::new();
    if !first.is_empty() {
        segments.push(first);
    }
    while segments.len() <= MAX_DEPTH {
        let Some((segment, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) else {
            break;
        };
        segments.push(segment);
        rest = after;
    }
    if !rest.is_empty() {
        segments.push(rest);
    }
    segments
}

/// Puts `value` at `path` below `slot`. Recurses at most `MAX_DEPTH + 1` times.
fn insert(slot: &mut Value, path: &[&str], value: String) {
    let Some((&key, rest)) = path.split_first() else {
        match slot {
            Value::Null => *slot = value.into(),
            Value::Array(values) => values.push(value.into()),
            Value::Object(object) => _ = object.insert(value, true.into()),
            _ => {
                let first = slot.take();
                *slot = Value::Array(vec![first, value.into()]);
            }
        }
        return;
    };
    if key.is_empty() && !slot.is_object() {
        if slot.is_null() {
            *slot = Value::Array(Vec::new());
        } else if !slot.is_array() {
            *slot = Value::Array(vec![slot.take()]);
        }
        if let Value::Array(values) = slot {
            let mut added = Value::Null;
            insert(&mut added, rest, value);
            values.push(added);
        }
        return;
    }
    if !slot.is_object() {
        let old = match slot.take() {
            Value::Null => Vec::new(),
            Value::Array(values) => values,
            other => vec![other],
        };
        let indexed = old.into_iter().enumerate();
        *slot = Value::Object(indexed.map(|(i, v)| (i.to_string(), v)).collect());
    }
    if let Value::Object(object) = slot {
        let key = if key.is_empty() {
            object.len().to_string()
        } else {
            key.to_owned()
        };
        insert(object.entry(key).or_insert(Value::Null), rest, value);
    }
}

/// Objects whose keys are all small numbers are arrays.
fn compact(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(compact),
        Value::Object(object) => {
            object.iter_mut().for_each(|(_, value)| compact(value));
            let index = |key: &String| key.parse().ok().filter(|&i: &usize| i <= MAX_INDEX);
            if object.is_empty() || !object.keys().all(|key| index(key).is_some()) {
                return;
            }
            let mut indexed: Vec<(usize, Value)> = std::mem::take(object)
                .into_iter()
                .filter_map(|(key, value)| Some((index(&key)?, value)))
                .collect();
            indexed.sort_by_key(|(index, _)| *index);
            *value = indexed.into_iter().map(|(_, value)| value).collect();
        }
        _ => {}
    }
}

/// JavaScript's `parseInt`, `None` for `NaN`.
pub(crate) fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let digits = &digits[..end.unwrap_or(digits.len())];
    // Only too many digits can fail once there is one.
    (!digits.is_empty()).then(|| sign * digits.parse().unwrap_or(i64::MAX))
}

/// JavaScript's `slice(start, end)`: a negative position counts from the end.
pub(crate) fn slice<T>(items: &[T], start: i64, end: i64) -> &[T] {
    let position = |at: i64| {
        let from_end = usize::try_from(at.unsigned_abs()).unwrap_or(usize::MAX);
        if at < 0 {
            items.len().saturating_sub(from_end)
        } else {
            from_end.min(items.len())
        }
    };
    items
        .get(position(start)..position(end))
        .unwrap_or_default()
}
