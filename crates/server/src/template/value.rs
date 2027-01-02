//! Values as JavaScript sees them: what Handlebars passes to Helpers and prints.

use std::sync::{Arc, OnceLock};

use indexmap::IndexMap;

use super::Error;
use super::MAX_VALUE_DEPTH;
use crate::date;

/// Properties in the order they were added.
pub(crate) type Object = IndexMap<Arc<str>, Value>;

/// Shared and immutable, so that copying a value is cheap.
#[derive(Clone, Debug, Default)]
pub(crate) enum Value {
    #[default]
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(Arc<str>),
    /// Handlebars' `SafeString`: printed without HTML escaping.
    Safe(Arc<str>),
    Array(Arc<Compound<Vec<Value>>>),
    Object(Arc<Compound<Object>>),
    /// A JavaScript `Date`, in milliseconds since 1970.
    Date(f64),
}

/// An array or object, with how deep it nests so that no recursion can exhaust the stack.
#[derive(Clone, Debug)]
pub(crate) struct Compound<T> {
    pub(crate) items: T,
    depth: usize,
    /// [`Value::size`], once something asked for it.
    size: OnceLock<usize>,
}

impl<T> Compound<T> {
    fn new(items: T, depth: usize) -> Self {
        Self {
            items,
            depth,
            size: OnceLock::new(),
        }
    }

    /// The items to change, when what is put in nests `holds` deep.
    fn items_mut(&mut self, holds: usize) -> &mut T {
        self.depth = self.depth.max(holds + 1);
        self.size = OnceLock::new();
        &mut self.items
    }
}

fn compound<T>(items: T, depth: usize) -> Result<Arc<Compound<T>>, Error> {
    if depth > MAX_VALUE_DEPTH {
        return Err(Error::new(format!(
            "values nest deeper than {MAX_VALUE_DEPTH} levels"
        )));
    }
    Ok(Arc::new(Compound::new(items, depth)))
}

impl Value {
    pub(crate) fn string(text: impl Into<Arc<str>>) -> Self {
        Self::String(text.into())
    }

    pub(crate) fn safe(text: impl Into<Arc<str>>) -> Self {
        Self::Safe(text.into())
    }

    /// A number from a count, exact up to 2^53.
    pub(crate) fn count(count: usize) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "counts are far below 2^53")]
        let number = count as f64;
        Self::Number(number)
    }

    pub(crate) fn array(items: Vec<Value>) -> Result<Self, Error> {
        let depth = 1 + items.iter().map(Self::depth).max().unwrap_or(0);
        Ok(Self::Array(compound(items, depth)?))
    }

    pub(crate) fn object(items: Object) -> Result<Self, Error> {
        let depth = 1 + items.values().map(Self::depth).max().unwrap_or(0);
        Ok(Self::Object(compound(items, depth)?))
    }

    /// An array that how it was made keeps within [`MAX_VALUE_DEPTH`].
    pub(crate) fn shallow_array(items: Vec<Value>) -> Self {
        let depth = 1 + items.iter().map(Self::depth).max().unwrap_or(0);
        Self::Array(Arc::new(Compound::new(items, depth)))
    }

    /// An object that how it was made keeps within [`MAX_VALUE_DEPTH`].
    pub(crate) fn shallow_object(items: Object) -> Self {
        let depth = 1 + items.values().map(Self::depth).max().unwrap_or(0);
        Self::Object(Arc::new(Compound::new(items, depth)))
    }

    /// The items of an array to change, copied first if something else shares them. `holds` is
    /// how deep what is put in nests.
    pub(crate) fn items_mut(&mut self, holds: usize) -> Option<&mut Vec<Value>> {
        let Self::Array(array) = self else {
            return None;
        };
        Some(Arc::make_mut(array).items_mut(holds))
    }

    /// [`Value::items_mut`] for the properties of an object.
    pub(crate) fn properties_mut(&mut self, holds: usize) -> Option<&mut Object> {
        let Self::Object(object) = self else {
            return None;
        };
        Some(Arc::make_mut(object).items_mut(holds))
    }

    pub(crate) fn depth(&self) -> usize {
        match self {
            Self::Array(array) => array.depth,
            Self::Object(object) => object.depth,
            _ => 0,
        }
    }

    /// The text of a string or `SafeString`.
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) | Self::Safe(text) => Some(text),
            _ => None,
        }
    }

    /// Mockoon's `fromSafeString`.
    pub(crate) fn unsafed(self) -> Self {
        match self {
            Self::Safe(text) => Self::String(text),
            value => value,
        }
    }

    /// JavaScript's `typeof value === 'object'`, which arrays and `null` also answer.
    pub(crate) fn is_object_type(&self) -> bool {
        matches!(
            self,
            Self::Null | Self::Safe(_) | Self::Array(_) | Self::Object(_) | Self::Date(_)
        )
    }

    pub(crate) fn truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(value) => *value,
            Self::Number(number) => *number != 0.0 && !number.is_nan(),
            Self::String(text) => !text.is_empty(),
            _ => true,
        }
    }

    /// An own property, as `object[key]`. Missing is `Undefined`.
    pub(crate) fn get(&self, key: &str) -> Value {
        let index = || key.parse::<usize>().ok();
        match self {
            Self::Object(object) => object.items.get(key).cloned().unwrap_or(Self::Undefined),
            Self::Array(array) if key == "length" => Self::count(array.items.len()),
            Self::Array(array) => index()
                .and_then(|index| array.items.get(index).cloned())
                .unwrap_or(Self::Undefined),
            Self::String(text) if key == "length" => Self::count(text.encode_utf16().count()),
            Self::String(text) => index()
                .and_then(|index| text.chars().nth(index))
                .map_or(Self::Undefined, |c| Self::string(c.to_string())),
            _ => Self::Undefined,
        }
    }

    /// The properties of an array or object, in order.
    pub(crate) fn entries(&self) -> Vec<(Arc<str>, Value)> {
        match self {
            Self::Object(object) => object
                .items
                .iter()
                .map(|(key, value)| (Arc::clone(key), value.clone()))
                .collect(),
            Self::Array(array) => array
                .items
                .iter()
                .enumerate()
                .map(|(index, value)| (index.to_string().into(), value.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// How much there is to look at: what a Helper is charged for.
    pub(crate) fn weight(&self) -> usize {
        match self {
            Self::String(text) | Self::Safe(text) => text.len(),
            Self::Array(array) => array.items.len(),
            Self::Object(object) => object.items.len(),
            _ => 0,
        }
    }

    /// The bytes of text and the values in it, however deep.
    pub(crate) fn size(&self) -> usize {
        fn all<'a>(values: impl Iterator<Item = &'a Value>) -> usize {
            values.fold(0, |size, value| {
                size.saturating_add(value.size()).saturating_add(1)
            })
        }
        match self {
            Self::Array(array) => *array.size.get_or_init(|| all(array.items.iter())),
            Self::Object(object) => *object.size.get_or_init(|| all(object.items.values())),
            value => value.weight(),
        }
    }

    /// JavaScript's `===`, where an array or object only equals itself.
    pub(crate) fn strict_equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            #[expect(clippy::float_cmp, reason = "`===` compares numbers exactly")]
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => Arc::ptr_eq(a, b),
            (Self::Object(a), Self::Object(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// JavaScript's `==` between the values JSON can hold.
    pub(crate) fn loose_equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Self::Undefined | Self::Null, Self::Undefined | Self::Null) => true,
            (Self::Undefined | Self::Null, _) | (_, Self::Undefined | Self::Null) => false,
            (Self::String(_), Self::String(_)) | (Self::Array(_), Self::Array(_)) => {
                self.strict_equals(other)
            }
            (Self::Object(_), Self::Object(_)) => self.strict_equals(other),
            #[expect(clippy::float_cmp, reason = "`==` compares numbers exactly")]
            (a, b) => a.to_number() == b.to_number(),
        }
    }

    /// JavaScript's `Number(value)`.
    pub(crate) fn to_number(&self) -> f64 {
        match self {
            Self::Undefined | Self::Object(_) => f64::NAN,
            Self::Null => 0.0,
            Self::Bool(value) => f64::from(u8::from(*value)),
            Self::Number(number) | Self::Date(number) => *number,
            Self::String(text) | Self::Safe(text) => parse_number(text),
            // As the joined text, which is a number only for an empty or single element array.
            Self::Array(array) => match array.items.as_slice() {
                [] | [Self::Null | Self::Undefined] => 0.0,
                [only @ (Self::Number(_) | Self::String(_) | Self::Array(_))] => only.to_number(),
                _ => f64::NAN,
            },
        }
    }

    /// JavaScript's `String(value)`, refused beyond `limit` bytes.
    pub(crate) fn to_text(&self, limit: usize) -> Result<String, Error> {
        let mut out = String::new();
        self.write_text(&mut out, limit)?;
        Ok(out)
    }

    pub(crate) fn write_text(&self, out: &mut String, limit: usize) -> Result<(), Error> {
        match self {
            Self::Undefined => push(out, "undefined", limit),
            Self::Null => push(out, "null", limit),
            Self::Bool(value) => push(out, if *value { "true" } else { "false" }, limit),
            Self::Number(number) => push(out, &number_text(*number), limit),
            Self::String(text) | Self::Safe(text) => push(out, text, limit),
            Self::Object(_) => push(out, "[object Object]", limit),
            Self::Date(time) => push(out, &date::to_js_string(*time), limit),
            Self::Array(array) => {
                for (index, item) in array.items.iter().enumerate() {
                    if index > 0 {
                        push(out, ",", limit)?;
                    }
                    if !matches!(item, Self::Undefined | Self::Null) {
                        item.write_text(out, limit)?;
                    }
                }
                Ok(())
            }
        }
    }

    /// `JSON.stringify(value, null, indent)`, refused beyond `limit` bytes. `None` for what
    /// JavaScript leaves out.
    pub(crate) fn to_json(&self, indent: usize, limit: usize) -> Result<Option<String>, Error> {
        if matches!(self, Self::Undefined) {
            return Ok(None);
        }
        let mut json = Json {
            out: String::new(),
            indent,
            limit,
        };
        json.value(self, 0)?;
        Ok(Some(json.out))
    }
}

impl From<serde_json::Value> for Value {
    /// Parsed JSON nests at most 128 levels, well within the limit.
    fn from(json: serde_json::Value) -> Self {
        match json {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(value) => Self::Bool(value),
            serde_json::Value::Number(number) => Self::Number(number.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(text) => Self::string(text),
            serde_json::Value::Array(items) => {
                Self::shallow_array(items.into_iter().map(Self::from).collect())
            }
            serde_json::Value::Object(entries) => {
                let entries = entries.into_iter();
                let entries = entries.map(|(key, value)| (key.into(), Self::from(value)));
                Self::shallow_object(entries.collect())
            }
        }
    }
}

/// Appends `text` unless `out` would pass `limit` bytes.
pub(crate) fn push(out: &mut String, text: &str, limit: usize) -> Result<(), Error> {
    if out.len().saturating_add(text.len()) > limit {
        return Err(Error::too_large());
    }
    out.push_str(text);
    Ok(())
}

/// JavaScript's `Number.prototype.toString`.
pub(crate) fn number_text(number: f64) -> String {
    if number.is_nan() {
        "NaN".to_owned()
    } else if number.is_infinite() {
        let sign = if number < 0.0 { "-" } else { "" };
        format!("{sign}Infinity")
    } else if number == 0.0 {
        "0".to_owned()
    } else if number.abs() >= 1e21 || number.abs() < 1e-6 {
        let text = format!("{number:e}");
        if text.contains("e-") {
            text
        } else {
            text.replace('e', "e+")
        }
    } else {
        number.to_string()
    }
}

/// JavaScript's `Number(text)`.
pub(crate) fn parse_number(text: &str) -> f64 {
    let text = text.trim();
    let radix = |digits: &str, radix| {
        digits.chars().try_fold(0.0, |number: f64, digit| {
            Some(number * f64::from(radix) + f64::from(digit.to_digit(radix)?))
        })
    };
    let prefixed = |prefix: &str, base| {
        let digits = text
            .strip_prefix(prefix)
            .or_else(|| text.strip_prefix(&prefix.to_ascii_uppercase()))?;
        (!digits.is_empty()).then(|| radix(digits, base).unwrap_or(f64::NAN))
    };
    match text {
        "" => 0.0,
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => prefixed("0x", 16)
            .or_else(|| prefixed("0o", 8))
            .or_else(|| prefixed("0b", 2))
            .unwrap_or_else(|| decimal(text)),
    }
}

fn decimal(text: &str) -> f64 {
    // Rust also reads `inf` and `nan`, which JavaScript does not.
    let decimal = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
    if text.chars().all(decimal) {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

struct Json {
    out: String,
    indent: usize,
    limit: usize,
}

impl Json {
    fn push(&mut self, text: &str) -> Result<(), Error> {
        push(&mut self.out, text, self.limit)
    }

    fn line(&mut self, level: usize) -> Result<(), Error> {
        if self.indent == 0 {
            return Ok(());
        }
        self.push("\n")?;
        self.push(&" ".repeat(self.indent * level))
    }

    fn string(&mut self, text: &str) -> Result<(), Error> {
        // Escaping never makes a string shorter.
        if self.out.len().saturating_add(text.len()) > self.limit {
            return Err(Error::too_large());
        }
        // Most strings need no escaping, so no copy of their own.
        if text
            .bytes()
            .all(|byte| byte >= 0x20 && byte != b'"' && byte != b'\\')
        {
            self.push("\"")?;
            self.push(text)?;
            return self.push("\"");
        }
        let quoted = serde_json::to_string(text)
            .map_err(|error| Error::new(format!("cannot write JSON: {error}")))?;
        self.push(&quoted)
    }

    fn value(&mut self, value: &Value, level: usize) -> Result<(), Error> {
        match value {
            Value::Bool(value) => self.push(if *value { "true" } else { "false" }),
            Value::Number(number) if number.is_finite() => self.push(&number_text(*number)),
            Value::String(text) | Value::Safe(text) => self.string(text),
            Value::Array(array) => self.array(&array.items, level),
            Value::Date(time) => match date::utc(*time, "%Y-%m-%dT%H:%M:%S%.3fZ") {
                Some(written) => self.string(&written),
                None => self.push("null"),
            },
            Value::Object(object) => self.object(&object.items, level),
            // Also Infinity and NaN.
            Value::Undefined | Value::Null | Value::Number(_) => self.push("null"),
        }
    }

    fn array(&mut self, items: &[Value], level: usize) -> Result<(), Error> {
        self.push("[")?;
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.push(",")?;
            }
            self.line(level + 1)?;
            self.value(item, level + 1)?;
        }
        if !items.is_empty() {
            self.line(level)?;
        }
        self.push("]")
    }

    fn object(&mut self, items: &Object, level: usize) -> Result<(), Error> {
        self.push("{")?;
        let present = items
            .iter()
            .filter(|(_, value)| !matches!(value, Value::Undefined));
        let mut empty = true;
        for (key, value) in present {
            if !empty {
                self.push(",")?;
            }
            empty = false;
            self.line(level + 1)?;
            self.string(key)?;
            self.push(if self.indent == 0 { ":" } else { ": " })?;
            self.value(value, level + 1)?;
        }
        if !empty {
            self.line(level)?;
        }
        self.push("}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_counts_what_is_inside_and_follows_a_change() {
        let inner = Value::array(vec![Value::string("four"), Value::Null]).expect("an array");
        let mut value = Value::array(vec![inner]).expect("an array");
        assert_eq!(value.size(), 7);

        let items = value.items_mut(0).expect("an array");
        items.push(Value::string("five5"));

        assert_eq!(value.size(), 13);
    }

    #[test]
    fn a_value_shared_again_and_again_has_a_size() {
        let mut value = Value::Null;
        for _ in 0..MAX_VALUE_DEPTH {
            value = Value::array(vec![value.clone(), value]).expect("an array");
        }

        assert_eq!(value.size(), usize::MAX);
    }
}
