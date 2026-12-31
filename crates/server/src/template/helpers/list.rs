//! Helpers for arrays, objects and JSON.

use std::cmp::Ordering;

use super::text::{bound, decode};
use super::{Args, Helper, object_path, value_at};
use crate::jmes_path;
use crate::template::render::Render;
use crate::template::value::{Object, Value, push};
use crate::template::{Error, MAX_OUTPUT};

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "array" => |_, args| Value::array(args.values),
        "object" => |_, args| Value::object(args.hash),
        "objectMerge" => |render, args| object_merge(render, &args),
        "len" => |_, args| Ok(len(&args)),
        "join" => |_, args| join(&args),
        "slice" => |_, args| slice(&args),
        "reverse" => |_, args| reverse(&args),
        "filter" => |render, args| filter(render, &args),
        "find" => |render, args| first_match(render, &args),
        "sort" => |_, args| sort(&args),
        "sortBy" => |_, args| sort_by(&args),
        "stringify" => |_, args| stringify(&args),
        "jsonParse" => |_, args| Ok(json_parse(&args)),
        "jsonPath" => |render, args| json_path(render, &args),
        "jmesPath" => |render, args| jmes(render, &args),
        "objectPath" => |_, args| Ok(with_path(&args, object_path)),
        "jwtHeader" => |_, args| Ok(jwt(&args, 0)),
        "jwtPayload" => |_, args| Ok(jwt(&args, 1)),
        _ => return None,
    })
}

fn object_merge(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() == 0 {
        return Ok(Value::string(""));
    }
    let mut merged = Object::new();
    for value in &args.values {
        if let Value::Object(object) = value {
            render.charge(object.items.len())?;
            for (key, value) in &object.items {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    Value::object(merged)
}

fn len(args: &Args<'_>) -> Value {
    Value::count(match args.values.first() {
        Some(Value::String(text)) => text.encode_utf16().count(),
        Some(Value::Array(array)) => array.items.len(),
        _ => 0,
    })
}

fn join(args: &Args<'_>) -> Result<Value, Error> {
    let array = match args.values.first() {
        Some(Value::Array(array)) => array,
        Some(value) => return Ok(value.clone()),
        // The options Handlebars passes instead.
        None => return Value::object(Object::new()),
    };
    let separator = match args.values.get(1) {
        Some(Value::String(separator)) => &**separator,
        _ => ", ",
    };
    let mut out = String::new();
    for (index, item) in array.items.iter().enumerate() {
        if index > 0 {
            push(&mut out, separator, MAX_OUTPUT)?;
        }
        if !matches!(item, Value::Undefined | Value::Null) {
            item.write_text(&mut out, MAX_OUTPUT)?;
        }
    }
    Ok(Value::string(out))
}

fn slice(args: &Args<'_>) -> Result<Value, Error> {
    let Value::Array(array) = args.get(0) else {
        return Ok(Value::string(""));
    };
    let length = array.items.len();
    let start = args
        .values
        .get(1)
        .map_or(0, |from| bound(from.to_number(), length, true));
    let end = match args.values.get(2) {
        Some(Value::Number(to)) => bound(*to, length, true),
        _ => length,
    };
    Value::array(array.items[start..end.max(start)].to_vec())
}

fn reverse(args: &Args<'_>) -> Result<Value, Error> {
    let Value::Array(array) = args.get(0) else {
        return Ok(Value::string(""));
    };
    Value::array(array.items.iter().rev().cloned().collect())
}

/// Whether `item` has every property of an object condition, or else equals it.
fn matches(item: &Value, condition: &Value) -> Result<bool, Error> {
    let Value::Object(wanted) = condition else {
        return Ok(item.strict_equals(condition));
    };
    if matches!(item, Value::Null) {
        return Err(Error::new("cannot read a property of null"));
    }
    if !item.is_object_type() {
        return Ok(false);
    }
    for (key, value) in &wanted.items {
        if !matches(&item.get(key), &value.clone().unsafed())? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The conditions are alternatives; an array of them in there must all hold, and so on in turn.
fn holds(
    render: &mut Render<'_>,
    item: &Value,
    conditions: &[Value],
    all: bool,
) -> Result<bool, Error> {
    for condition in conditions {
        render.step()?;
        let held = match condition {
            Value::Array(nested) => holds(render, item, &nested.items, !all)?,
            condition => matches(item, condition)?,
        };
        if held != all {
            return Ok(held);
        }
    }
    Ok(all)
}

/// The array and the conditions of `filter` and `find`; `None` if there is no array.
fn searched<'a>(args: &'a Args<'_>) -> Option<(&'a [Value], &'a [Value])> {
    match args.values.split_first()? {
        (Value::Array(array), conditions) => Some((&array.items, conditions)),
        _ => None,
    }
}

fn filter(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let Some((items, conditions)) = searched(args) else {
        return Ok(Value::string(""));
    };
    if items.is_empty() || conditions.is_empty() {
        return Ok(args.get(0));
    }
    let mut kept = Vec::new();
    for item in items {
        if holds(render, item, conditions, false)? {
            kept.push(item.clone());
        }
    }
    Value::array(kept)
}

fn first_match(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let Some((items, conditions)) = searched(args) else {
        return Ok(Value::string(""));
    };
    for item in items {
        if holds(render, item, conditions, false)? {
            return Ok(item.clone());
        }
    }
    Ok(Value::Undefined)
}

/// Close to `localeCompare` for plain text: punctuation, then digits, then letters without
/// regard to case, and a lower case letter before its capital.
fn compare_text(a: &str, b: &str) -> Ordering {
    let class = |c: char| {
        let rank = u8::from(c.is_numeric()) + 2 * u8::from(c.is_alphabetic());
        (rank, c.to_lowercase().next())
    };
    a.chars()
        .map(class)
        .cmp(b.chars().map(class))
        .then_with(|| b.cmp(a))
}

/// Numbers by value, or text as [`compare_text`] does when the first item is text.
fn order(first: &Value, a: &Value, b: &Value) -> Ordering {
    let text = |value: &Value| value.to_text(MAX_OUTPUT).ok();
    if first.as_str().is_some() {
        return compare_text(&text(a).unwrap_or_default(), &text(b).unwrap_or_default());
    }
    // A total order, as sorting needs: what is not a number goes last.
    let number = |value: &Value| {
        let number = value.to_number();
        (
            number.is_nan(),
            if number.is_nan() || number == 0.0 {
                0.0
            } else {
                number
            },
        )
    };
    let (a, b) = (number(a), number(b));
    a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
}

/// Whether the order argument at `index` asks for descending.
fn descending(args: &Args<'_>, index: usize) -> Result<bool, Error> {
    Ok(args.count() > index && args.text(index)?.eq_ignore_ascii_case("desc"))
}

fn sorted(mut items: Vec<Value>, key: Option<&str>, descending: bool) -> Result<Value, Error> {
    let of = |item: &Value| key.map_or_else(|| item.clone(), |key| item.get(key));
    let first = items.first().map_or(Value::Undefined, of);
    items.sort_by(|a, b| order(&first, &of(a), &of(b)));
    if descending {
        items.reverse();
    }
    Value::array(items)
}

fn sort(args: &Args<'_>) -> Result<Value, Error> {
    let Value::Array(array) = args.get(0) else {
        return Ok(Value::string(""));
    };
    if array.items.first().is_none_or(Value::is_object_type) {
        return Ok(args.get(0));
    }
    sorted(array.items.clone(), None, descending(args, 1)?)
}

fn sort_by(args: &Args<'_>) -> Result<Value, Error> {
    let Value::Array(array) = args.get(0) else {
        return Ok(Value::string(""));
    };
    let first = array.items.first().filter(|first| first.is_object_type());
    let key = args.values.get(1).map(|_| args.text(1)).transpose()?;
    let key = key.filter(|key| !key.is_empty());
    match (first, key) {
        (Some(first), Some(key)) if first.get(&key).truthy() => {
            sorted(array.items.clone(), Some(&key), descending(args, 2)?)
        }
        _ => Ok(args.get(0)),
    }
}

fn stringify(args: &Args<'_>) -> Result<Value, Error> {
    let data = args.get(0);
    if args.count() == 0 || !data.truthy() || !data.is_object_type() {
        return Ok(if args.count() == 0 {
            Value::Undefined
        } else {
            data
        });
    }
    let json = data.to_json(2, MAX_OUTPUT)?;
    Ok(json.map_or(Value::Undefined, Value::string))
}

/// `JSON.parse`, undefined for what is not JSON.
fn parse_json(text: &str) -> Value {
    serde_json::from_str::<serde_json::Value>(text).map_or(Value::Undefined, Value::from)
}

fn json_parse(args: &Args<'_>) -> Value {
    args.plain(0).as_str().map_or(Value::Undefined, parse_json)
}

/// Runs a path Helper: `name data path [default]`. Data that is not an object, or a path that
/// is not text, gives the data itself.
fn with_path(args: &Args<'_>, look_up: impl FnOnce(&Value, &str) -> Value) -> Value {
    if args.count() < 2 {
        return Value::Undefined;
    }
    let (data, path) = (args.plain(0), args.plain(1));
    match path.as_str() {
        Some(path) if data.is_object_type() && !path.is_empty() => match look_up(&data, path) {
            Value::Undefined => fallback(args),
            found => found,
        },
        _ => data,
    }
}

fn fallback(args: &Args<'_>) -> Value {
    match args.values.get(2) {
        Some(Value::Undefined | Value::Null) | None => Value::string(""),
        Some(value) => value.clone(),
    }
}

fn json_path(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let path = args.plain(1);
    match path.as_str() {
        // A path without `$` is still read as JSONPath here.
        Some(text) if args.count() >= 2 && !text.starts_with('$') && !text.is_empty() => {
            let rooted = Value::string(format!("$.{text}"));
            value_at(render, args.plain(0), &rooted, fallback(args))
        }
        _ if args.count() < 2 => Ok(Value::Undefined),
        _ => value_at(render, args.plain(0), &path, fallback(args)),
    }
}

fn jmes(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let mut visits = 0;
    let mut failed = None;
    let found = with_path(args, |data, path| {
        jmes_path::search(data, path, &mut visits).unwrap_or_else(|error| {
            failed = Some(error);
            Value::Undefined
        })
    });
    render.charge(visits)?;
    match failed {
        // Over a limit; a path that is not valid only gives the default.
        Some(error) => Err(error),
        None if matches!(found, Value::Null) => Ok(fallback(args)),
        None => Ok(found),
    }
}

/// A part of a JWT, or one property of it.
fn jwt(args: &Args<'_>, part: usize) -> Value {
    let Value::String(token) = args.plain(0) else {
        return Value::Undefined;
    };
    let token = token.strip_prefix("Bearer ").unwrap_or(&token);
    let Some(part) = token.split('.').nth(part) else {
        return Value::Undefined;
    };
    let decoded = parse_json(&String::from_utf8_lossy(&decode(part)));
    match args.plain(1) {
        Value::Undefined => decoded,
        key => match (key.to_text(MAX_OUTPUT), decoded) {
            (Ok(key), decoded) => decoded.get(&key),
            (Err(_), _) => Value::Undefined,
        },
    }
}
