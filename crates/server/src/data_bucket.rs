//! The Data Buckets of a running Environment, and the ways to change what one holds.
//!
//! Changes follow Mockoon's `setData` helper and the `object-path` library it uses, both MIT
//! licence, see `THIRD_PARTY_NOTICES.md`.
//!
//! A value is shared by everything that reads it, so a change copies only the arrays and objects
//! on its way, and only while something else still reads them.

use std::borrow::Cow;
use std::sync::{Arc, PoisonError, RwLock};

use crate::template::value::{Object, Value, parse_number};
use crate::template::{Error, MAX_VALUE_DEPTH};

/// The `null`s an array may be filled with to reach a new index.
const MAX_GAP: usize = 100_000;

/// The longest text written from a Data Bucket, as long as a JavaScript string can be.
pub(crate) const MAX_BODY: usize = 512 * 1024 * 1024;

/// A body as it is sent: text as it is, nothing for a deleted value, anything else as JSON.
pub(crate) fn body_text(value: &Value) -> Result<Cow<'_, str>, Error> {
    Ok(match value.as_str() {
        Some(text) => Cow::Borrowed(text),
        None => value
            .to_json(0, MAX_BODY)?
            .map_or(Cow::Borrowed(""), Cow::Owned),
    })
}

/// What a Data Bucket holds once its Template has been rendered.
#[derive(Clone)]
pub(crate) struct Content {
    pub(crate) value: Value,
    /// Whether the rendered Template was JSON. Changes leave it, as in Mockoon.
    pub(crate) valid_json: bool,
    /// What [`Bucket::add`] last knew.
    pub(crate) highest: Option<Highest>,
}

/// A key and the highest number the items of the list have there, if any has one, so that
/// numbering a new item does not read them all again.
pub(crate) type Highest = (Arc<str>, Option<f64>);

pub(crate) struct Bucket {
    pub(crate) uuid: String,
    pub(crate) id: String,
    pub(crate) name: String,
    /// The name in lower case, which Templates search.
    pub(crate) lower_name: String,
    /// The Template as written.
    pub(crate) source: String,
    /// It reads the request, so it is rendered at the first request that asks for it.
    pub(crate) per_request: bool,
    /// Held only to copy the value out or to change it, never while a Template is rendered.
    content: RwLock<Option<Content>>,
}

impl Bucket {
    pub(crate) fn new(source: &mockaw_core::DataBucket, per_request: bool) -> Self {
        Self {
            uuid: source.uuid.clone(),
            id: source.id.clone(),
            name: source.name.clone(),
            lower_name: source.name.to_lowercase(),
            source: source.value.clone(),
            per_request,
            content: RwLock::new(None),
        }
    }

    /// Whether this is still the Data Bucket `other` describes.
    pub(crate) fn is(&self, other: &mockaw_core::DataBucket) -> bool {
        self.uuid == other.uuid
            && self.id == other.id
            && self.name == other.name
            && self.source == other.value
    }

    /// `None` until rendered. Cheap: the value is shared, not copied.
    pub(crate) fn content(&self) -> Option<Content> {
        // A change never leaves half a value behind.
        let content = self.content.read();
        content.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Sets the rendered content, unless another request got here first.
    pub(crate) fn fill(&self, content: Content) -> Value {
        let slot = self.content.write();
        let mut slot = slot.unwrap_or_else(PoisonError::into_inner);
        slot.get_or_insert(content).value.clone()
    }

    /// Changes the value while nobody else does. `None` if it is not rendered yet.
    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut Value) -> T) -> Option<T> {
        self.add(|value, highest| {
            *highest = None;
            change(value)
        })
    }

    /// [`Bucket::change`] that only adds to a list, so what is known of its ids stays true.
    pub(crate) fn add<T>(
        &self,
        add: impl FnOnce(&mut Value, &mut Option<Highest>) -> T,
    ) -> Option<T> {
        let slot = self.content.write();
        let mut slot = slot.unwrap_or_else(PoisonError::into_inner);
        slot.as_mut()
            .map(|content| add(&mut content.value, &mut content.highest))
    }
}

/// An array index as JavaScript writes one.
fn index(key: &str) -> Option<usize> {
    let index: u32 = key.parse().ok()?;
    let canonical = index.to_string() == key && index < u32::MAX;
    canonical.then(|| usize::try_from(index).ok()).flatten()
}

/// Puts the keys that are array indexes first and in order, as JavaScript does.
pub(crate) fn js_order(object: &mut Object) {
    if object.keys().any(|key| index(key).is_some()) {
        object.sort_by_cached_key(|key, _| index(key).map_or((1, 0), |index| (0, index)));
    }
}

/// JavaScript's `{...value}`, for what Mockoon spreads: only objects and arrays give anything.
pub(crate) fn spread(value: &Value) -> Object {
    match value {
        Value::Object(_) | Value::Array(_) => value.entries().into_iter().collect(),
        _ => Object::new(),
    }
}

/// `{...old, ...new}`.
pub(crate) fn merged(old: &Value, new: &Value) -> Value {
    let mut all = spread(old);
    all.extend(spread(new));
    js_order(&mut all);
    Value::shallow_object(all)
}

/// The segments of an `object-path` path, where `\.` is a dot inside a name.
pub(crate) fn segments(path: &str) -> Vec<String> {
    let mut segments = vec![String::new()];
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(last) = segments.last_mut() else {
            break;
        };
        match c {
            '\\' if chars.peek() == Some(&'.') => last.extend(chars.next()),
            '.' => segments.push(String::new()),
            c => last.push(c),
        }
    }
    segments
}

pub(crate) fn get(value: &Value, path: &[String]) -> Value {
    path.iter().fold(value.clone(), |value, key| value.get(key))
}

fn cannot_set(target: &Value, key: &str) -> Error {
    Error::new(match target {
        Value::Undefined => format!("Cannot set properties of undefined (setting '{key}')"),
        Value::Null => format!("Cannot set properties of null (setting '{key}')"),
        other => {
            let kind = match other {
                Value::Number(_) => "number",
                Value::Bool(_) => "boolean",
                _ => "string",
            };
            let text = other.as_str().map_or_else(String::new, str::to_owned);
            format!("Cannot create property '{key}' on {kind} '{text}'")
        }
    })
}

/// An empty array or object to go on with: an array if the next segment is a number.
fn container(next: &str) -> Value {
    let number = next
        .parse::<i64>()
        .is_ok_and(|number| number.to_string() == next);
    if number {
        Value::shallow_array(Vec::new())
    } else {
        Value::shallow_object(Object::new())
    }
}

/// `object-path`'s `set`, refused if the value would nest too deeply.
pub(crate) fn set(target: &mut Value, path: &[String], value: Value) -> Result<(), Error> {
    if path.len().saturating_add(value.depth()) > MAX_VALUE_DEPTH {
        return Err(Error::new(format!(
            "values nest deeper than {MAX_VALUE_DEPTH} levels"
        )));
    }
    set_at(target, path, value)
}

/// [`set`] below the checked depth.
fn set_at(target: &mut Value, path: &[String], value: Value) -> Result<(), Error> {
    let Some((key, rest)) = path.split_first() else {
        return Ok(());
    };
    let holds = rest.len() + value.depth();
    if let Some(object) = target.properties_mut(holds) {
        let added = !object.contains_key(key.as_str());
        let slot = object.entry(key.as_str().into()).or_default();
        put(slot, rest, value)?;
        if added && index(key).is_some() {
            js_order(object);
        }
        return Ok(());
    }
    if let Some(items) = target.items_mut(holds) {
        // What an array holds besides its items is not part of its JSON.
        let Some(at) = index(key) else {
            return Ok(());
        };
        if at >= items.len() {
            if at - items.len() > MAX_GAP {
                return Err(Error::new("the array index is too far past the end"));
            }
            items.resize(at + 1, Value::Undefined);
        }
        return match items.get_mut(at) {
            Some(slot) => put(slot, rest, value),
            None => Ok(()),
        };
    }
    Err(cannot_set(target, key))
}

fn put(slot: &mut Value, rest: &[String], value: Value) -> Result<(), Error> {
    let Some(next) = rest.first() else {
        *slot = value;
        return Ok(());
    };
    if matches!(slot, Value::Undefined) {
        *slot = container(next);
    }
    set_at(slot, rest, value)
}

/// `object-path`'s `del`: nothing happens where there is nothing.
fn delete(target: &mut Value, path: &[String]) {
    let Some((key, rest)) = path.split_first() else {
        return;
    };
    if let Some(object) = target.properties_mut(0) {
        if rest.is_empty() {
            object.shift_remove(key.as_str());
        } else if let Some(child) = object.get_mut(key.as_str()) {
            delete(child, rest);
        }
        return;
    }
    let Some(items) = target.items_mut(0) else {
        return;
    };
    let Some(at) = index(key).filter(|&at| at < items.len()) else {
        return;
    };
    if rest.is_empty() {
        items.remove(at);
    } else if let Some(child) = items.get_mut(at) {
        delete(child, rest);
    }
}

fn push(target: &mut Value, path: &[String], value: Value) -> Result<(), Error> {
    let Value::Array(_) = get(target, path) else {
        return Ok(());
    };
    if path.len().saturating_add(value.depth()) >= MAX_VALUE_DEPTH {
        return Err(Error::new(format!(
            "values nest deeper than {MAX_VALUE_DEPTH} levels"
        )));
    }
    let holds = path.len() + value.depth();
    let slot = path.iter().try_fold(target, |slot, key| {
        if matches!(slot, Value::Object(_)) {
            slot.properties_mut(holds)?.get_mut(key.as_str())
        } else {
            slot.items_mut(holds)?.get_mut(index(key)?)
        }
    });
    if let Some(items) = slot.and_then(|slot| slot.items_mut(value.depth())) {
        items.push(value);
    }
    Ok(())
}

/// Sets `value` at `path`, or replaces the whole value without one.
fn assign(target: &mut Value, path: &[String], value: Value) -> Result<(), Error> {
    if path.is_empty() {
        *target = value;
        return Ok(());
    }
    set(target, path, value)
}

/// JavaScript's `Number(value)`, `NaN` where there is nothing.
fn number(value: &Value) -> f64 {
    match value.as_str() {
        Some(text) => parse_number(text),
        None => value.to_number(),
    }
}

/// `inc` and `dec`: by `by`, or by one. Nothing happens unless both are numbers.
fn add(target: &mut Value, path: &[String], by: &Value, sign: f64) -> Result<(), Error> {
    if by.truthy() && number(by).is_nan() {
        return Ok(());
    }
    let current = number(&get(target, path));
    if current.is_nan() {
        return Ok(());
    }
    let step = Some(number(by)).filter(|step| *step != 0.0 && !step.is_nan());
    let sum = Value::Number(current + step.unwrap_or(1.0) * sign);
    assign(target, path, sum)
}

/// One `setData` call. `path` is empty for the whole value; an unknown operator sets.
pub(crate) fn apply(
    target: &mut Value,
    operator: &str,
    path: &[String],
    value: Value,
) -> Result<(), Error> {
    match operator {
        "push" => push(target, path, value),
        "del" if path.is_empty() => {
            *target = Value::Undefined;
            Ok(())
        }
        "del" => {
            delete(target, path);
            Ok(())
        }
        "inc" => add(target, path, &value, 1.0),
        "dec" => add(target, path, &value, -1.0),
        "invert" => match get(target, path) {
            Value::Bool(current) => assign(target, path, Value::Bool(!current)),
            _ => Ok(()),
        },
        "merge" => {
            let current = get(target, path);
            let value = match (&current, &value) {
                (Value::Object(_), Value::Object(_)) => merged(&current, &value),
                _ => value,
            };
            assign(target, path, value)
        }
        _ => assign(target, path, value),
    }
}
