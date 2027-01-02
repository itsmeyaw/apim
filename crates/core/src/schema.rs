//! Mockoon's schema of the file format (`environment-schema.constants.ts`): what every property may
//! hold, and what replaces it when it holds something else or is missing.
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use std::fmt;

use serde_json::{Map, Value, json};

use crate::migrations::NEWEST;
use crate::model::{
    BodyType, ChildType, LogicalOperator, Method, ResponseMode, RouteType, RuleOperator,
    RuleTarget, StreamingMode, TlsType,
};

/// What one property may hold.
#[derive(Clone, Copy)]
enum Kind {
    /// A string, replaced by the default when it is not one.
    Text(&'static str),
    /// The same, and the empty string is not allowed.
    Filled(&'static str),
    Uuid,
    /// The four character id of a Data Bucket or Callback.
    ShortId,
    Flag(bool),
    /// A whole number. `min` is `f64::NEG_INFINITY` where Mockoon sets no lower limit.
    Number {
        min: f64,
        max: f64,
        default: u32,
    },
    OneOf(&'static [&'static str], &'static str),
    /// One of the values or `null`, which is also the default.
    Nullable(&'static [&'static str]),
    Object(Fields),
    /// An array of objects. An item that fails `keep` is removed; with no `keep`, an item that is
    /// not an object becomes one with all defaults.
    Objects(Fields, Option<fn(&Value) -> bool>),
    /// May be missing without that being a fault.
    Optional(&'static Kind),
}

/// Properties in the order Mockoon's schema lists them, which is the order missing ones are added.
type Fields = &'static [(&'static str, Kind)];

const fn number(min: f64, max: f64, default: u32) -> Kind {
    Kind::Number { min, max, default }
}

const fn objects(fields: Fields) -> Kind {
    Kind::Objects(fields, None)
}

const MILLISECONDS: Kind = number(0.0, f64::INFINITY, 0);
const TEXT: Kind = Kind::Text("");
/// Callbacks cannot use `""` or `all`.
const CALLBACK_METHODS: &[&str] = Method::NAMES.split_at(2).1;
const ROUTE_METHODS: &[&str] = Method::NAMES;

const HEADER: Fields = &[("key", TEXT), ("value", TEXT)];

const DATA_BUCKET: Fields = &[
    ("uuid", Kind::Uuid),
    ("id", Kind::ShortId),
    ("name", Kind::Text("New data")),
    ("documentation", TEXT),
    ("value", Kind::Text("[\n]")),
];

const TLS_OPTIONS: Fields = &[
    ("enabled", Kind::Flag(false)),
    ("type", Kind::OneOf(TlsType::NAMES, "CERT")),
    ("pfxPath", TEXT),
    ("certPath", TEXT),
    ("keyPath", TEXT),
    ("caPath", TEXT),
    ("passphrase", TEXT),
];

const RULE: Fields = &[
    ("target", Kind::OneOf(RuleTarget::NAMES, "body")),
    ("modifier", TEXT),
    ("value", TEXT),
    ("invert", Kind::Flag(false)),
    ("operator", Kind::OneOf(RuleOperator::NAMES, "equals")),
];

const CALLBACK: Fields = &[
    ("uuid", Kind::Uuid),
    ("id", Kind::ShortId),
    ("name", Kind::Filled("Callback")),
    ("documentation", TEXT),
    ("method", Kind::OneOf(CALLBACK_METHODS, "post")),
    ("uri", TEXT),
    ("headers", objects(HEADER)),
    ("body", TEXT),
    ("bodyType", Kind::OneOf(BodyType::NAMES, "INLINE")),
    ("filePath", TEXT),
    ("sendFileAsBody", Kind::Flag(true)),
    ("databucketID", TEXT),
];

const CALLBACK_INVOCATION: Fields = &[
    ("uuid", Kind::Uuid),
    (
        "latency",
        Kind::Optional(&number(f64::NEG_INFINITY, f64::INFINITY, 0)),
    ),
];

const ROUTE_RESPONSE: Fields = &[
    ("uuid", Kind::Uuid),
    ("body", Kind::Text("{}")),
    ("latency", MILLISECONDS),
    ("statusCode", number(100.0, 999.0, 200)),
    ("label", TEXT),
    ("headers", objects(HEADER)),
    ("bodyType", Kind::OneOf(BodyType::NAMES, "INLINE")),
    ("filePath", TEXT),
    ("databucketID", TEXT),
    ("sendFileAsBody", Kind::Flag(false)),
    ("rules", objects(RULE)),
    ("rulesOperator", Kind::OneOf(LogicalOperator::NAMES, "OR")),
    ("disableTemplating", Kind::Flag(false)),
    ("fallbackTo404", Kind::Flag(false)),
    ("default", Kind::Flag(false)),
    ("crudKey", Kind::Filled("id")),
    (
        "callbacks",
        Kind::Objects(CALLBACK_INVOCATION, Some(Value::is_object)),
    ),
];

const FOLDER_CHILD: Fields = &[
    ("uuid", Kind::Uuid),
    ("type", Kind::OneOf(ChildType::NAMES, "route")),
];

/// Mockoon removes a child whose `type` it does not know; it never guesses one.
fn is_folder_child(value: &Value) -> bool {
    value["type"]
        .as_str()
        .is_some_and(|kind| ChildType::NAMES.contains(&kind))
}

const CHILDREN: Kind = Kind::Objects(FOLDER_CHILD, Some(is_folder_child));

const FOLDER: Fields = &[
    ("uuid", Kind::Uuid),
    ("name", Kind::Text("New folder")),
    ("children", CHILDREN),
];

const ROUTE: Fields = &[
    ("uuid", Kind::Uuid),
    ("type", Kind::OneOf(RouteType::NAMES, "http")),
    ("documentation", TEXT),
    ("method", Kind::OneOf(ROUTE_METHODS, "get")),
    ("endpoint", TEXT),
    ("responses", objects(ROUTE_RESPONSE)),
    ("responseMode", Kind::Nullable(ResponseMode::NAMES)),
    ("streamingMode", Kind::Nullable(StreamingMode::NAMES)),
    ("streamingInterval", MILLISECONDS),
];

const ENVIRONMENT: Fields = &[
    ("uuid", Kind::Uuid),
    (
        "lastMigration",
        number(f64::NEG_INFINITY, NEWEST as f64, NEWEST),
    ),
    ("name", Kind::Text("New environment")),
    ("endpointPrefix", TEXT),
    ("latency", MILLISECONDS),
    ("port", number(0.0, 65535.0, 3000)),
    ("hostname", TEXT),
    ("rootChildren", CHILDREN),
    ("folders", objects(FOLDER)),
    ("routes", objects(ROUTE)),
    ("proxyMode", Kind::Flag(false)),
    ("proxyHost", TEXT),
    ("proxyRemovePrefix", Kind::Flag(false)),
    ("tlsOptions", Kind::Optional(&Kind::Object(TLS_OPTIONS))),
    ("cors", Kind::Flag(true)),
    ("headers", objects(HEADER)),
    ("proxyReqHeaders", objects(HEADER)),
    ("proxyResHeaders", objects(HEADER)),
    ("data", objects(DATA_BUCKET)),
    ("callbacks", objects(CALLBACK)),
];

/// Something wrong with an Environment File, in Mockoon's wording.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Problem {
    /// Such as `routes[0].method`; empty when the message is about the file.
    pub path: String,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.path.as_str() {
            "" => formatter.write_str(&self.message),
            path => write!(formatter, "\"{path}\" {}", self.message),
        }
    }
}

/// Our own property of a Response: its headers are sent as written, and no `Content-Type` or
/// charset is added, when templating is off too.
pub const AS_WRITTEN: &str = "mockawAsWritten";

/// The properties of this object and the ones in it that the format does not have.
pub fn unknown_properties(environment: &Value) -> Vec<Problem> {
    let mut problems = Vec::new();
    unknown(environment, ENVIRONMENT, "", &mut problems);
    problems
}

fn unknown(value: &Value, fields: Fields, path: &str, problems: &mut Vec<Problem>) {
    let Value::Object(object) = value else {
        return;
    };
    for (key, value) in object {
        let path = joined(path, key);
        let Some(&(_, kind)) = fields.iter().find(|(known, _)| known == key) else {
            if key != AS_WRITTEN {
                let meant = did_you_mean(key, fields.iter().map(|&(name, _)| name));
                let message = format!("is not a known property{meant}");
                problems.push(Problem { path, message });
            }
            continue;
        };
        match kind {
            Kind::Optional(&Kind::Object(inner)) | Kind::Object(inner) => {
                unknown(value, inner, &path, problems);
            }
            Kind::Objects(inner, _) => {
                for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                    unknown(item, inner, &format!("{path}[{index}]"), problems);
                }
            }
            _ => {}
        }
    }
}

/// The most letters that `did_you_mean` overlooks.
const FAR: usize = 2;

/// `; did you mean "…"?`, if one of `names` is close to `wrong`: two letters off at most, or one
/// letter off the start of a longer name, as `staus` is of `statusCode`.
pub fn did_you_mean<'a>(wrong: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let likely = likely(wrong, names);
    likely.map_or_else(String::new, |name| format!("; did you mean \"{name}\"?"))
}

fn likely<'a>(key: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let key = key.to_lowercase();
    let length = key.chars().count();
    let near = |name: &str| {
        let name = name.to_lowercase();
        let start: String = name.chars().take(length + 1).collect();
        let whole = distance(&key, &name);
        if whole <= (length / 2).min(FAR) {
            Some(whole)
        } else {
            (length >= 4 && distance(&key, &start) <= 1).then_some(3)
        }
    };
    let names = names
        .into_iter()
        .filter_map(|name| Some((near(name)?, name)));
    names.min_by_key(|&(far, _)| far).map(|(_, name)| name)
}

/// Levenshtein's: the letters to add, remove or change to get from `a` to `b`. Gives up with a
/// number above `FAR` once it cannot be less, as most of thousands of UUIDs are told apart early.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, a) in a.chars().enumerate() {
        let mut diagonal = i;
        let mut left = i + 1;
        let mut least = left;
        for (b, cell) in b.chars().zip(row.iter_mut().skip(1)) {
            let changed = diagonal + usize::from(a != b);
            diagonal = *cell;
            left = changed.min(left + 1).min(*cell + 1);
            *cell = left;
            least = least.min(left);
        }
        if least > FAR {
            return least;
        }
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
    }
    row.last().copied().unwrap_or(0)
}

/// A JSON Schema (draft-07) of the Environment File, made from the same table that [`repair`]
/// follows. Properties it does not name are allowed, as they are kept when a file is saved.
pub fn json_schema() -> Value {
    let mut schema = schema_of(Kind::Object(ENVIRONMENT));
    schema["$schema"] = "http://json-schema.org/draft-07/schema#".into();
    schema["title"] = "Environment File".into();
    schema
}

/// The whole numbers below `n`, as parts of a regular expression. With `digits` above 1, only
/// those that have at least so many.
fn below(n: u64, digits: usize) -> Vec<String> {
    let text = n.to_string();
    let length = text.len();
    let mut parts: Vec<String> = match digits {
        1 if length > 1 => vec![format!("[0-9]{{1,{}}}", length - 1)],
        1 => Vec::new(),
        _ => (digits..length)
            .map(|count| format!("[1-9][0-9]{{{}}}", count - 1))
            .collect(),
    };
    for (index, digit) in text.bytes().enumerate() {
        let first = u8::from(index == 0 && length > 1);
        let digit = digit - b'0';
        if digit > first {
            let (start, rest) = (&text[..index], length - index - 1);
            parts.push(format!("{start}[{first}-{}][0-9]{{{rest}}}", digit - 1));
        }
    }
    parts
}

/// The strings [`as_number`] reads as a number from `min` to `max`. A pattern cannot reckon with
/// an exponent, so every number that has one passes. `min` is 0, a power of ten or no limit.
fn number_pattern(min: f64, max: f64) -> String {
    const DECIMAL: &str = r"([0-9]+(\.[0-9]*)?|\.[0-9]+)";
    let mut plain = Vec::new();
    if max.is_finite() {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the limits are small whole numbers"
        )]
        let (least, most) = (min.max(0.0) as u64, max as u64);
        let digits = if least == 0 {
            1
        } else {
            least.to_string().len()
        };
        let below = below(most, digits).join("|");
        plain.push(format!(r"\+?0*({below})(\.[0-9]*)?"));
        plain.push(format!(r"\+?0*{most}(\.0*)?"));
        if min <= 0.0 {
            plain.push(r"\+?\.[0-9]+".to_owned());
        }
    } else {
        plain.push(format!(r"\+?{DECIMAL}"));
    }
    if min == f64::NEG_INFINITY {
        plain.push(format!("-{DECIMAL}"));
    } else if min <= 0.0 {
        plain.push(r"-(0+(\.0*)?|\.0+)".to_owned());
    }
    plain.push(format!("[+-]?{DECIMAL}[eE][+-]?[0-9]+"));
    format!(r"^\s*({})\s*$", plain.join("|"))
}

fn schema_of(kind: Kind) -> Value {
    let mut schema = match kind {
        Kind::Text(_) | Kind::ShortId => json!({ "type": "string" }),
        Kind::Filled(_) => json!({ "type": "string", "minLength": 1 }),
        Kind::Uuid => json!({
            "type": "string",
            "pattern": "^[0-9a-fA-F]{8}(-?[0-9a-fA-F]{4}){3}-?[0-9a-fA-F]{12}$"
        }),
        Kind::Flag(_) => json!({ "type": "boolean" }),
        Kind::Number { min, max, .. } => {
            // `validate` also takes a number written as a string, and cuts off a fraction.
            let pattern = number_pattern(min, max);
            let mut schema = json!({ "type": ["number", "string"], "pattern": pattern });
            // An infinite limit is no limit.
            for (word, limit) in [("minimum", min), ("maximum", max)] {
                if limit.is_finite() {
                    schema[word] = limit.into();
                }
            }
            schema
        }
        Kind::OneOf(allowed, _) => json!({ "type": "string", "enum": allowed }),
        Kind::Nullable(allowed) => {
            let allowed = allowed.iter().map(|&name| Value::from(name));
            let allowed: Vec<Value> = [Value::Null].into_iter().chain(allowed).collect();
            json!({ "enum": allowed })
        }
        Kind::Object(fields) => {
            let required = fields
                .iter()
                .filter(|(_, kind)| !matches!(kind, Kind::Optional(_)));
            let required: Vec<&str> = required.map(|&(name, _)| name).collect();
            let properties = fields
                .iter()
                .map(|&(name, kind)| (name.to_owned(), schema_of(kind)));
            let properties: Map<String, Value> = properties.collect();
            json!({ "type": "object", "required": required, "properties": properties })
        }
        Kind::Objects(fields, _) => {
            json!({ "type": "array", "items": schema_of(Kind::Object(fields)) })
        }
        Kind::Optional(kind) => return schema_of(*kind),
    };
    if matches!(
        kind,
        Kind::Text(_) | Kind::Filled(_) | Kind::Flag(_) | Kind::Number { .. } | Kind::OneOf(..)
    ) {
        schema["default"] = default(kind);
    }
    schema
}

fn joined(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// What was replaced by a default, worded for a person: what was there and what is there now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explained {
    pub words: String,
    /// Nothing was there, so that nothing was lost.
    pub missing: bool,
}

/// Repairs an Environment in place and returns what was wrong with it, first in Mockoon's wording
/// and then worded for a person: what was there and what is there now. Unknown properties stay.
pub(crate) fn repair(environment: &mut Map<String, Value>) -> (Vec<Problem>, Vec<Explained>) {
    let mut walk = Walk::default();
    walk.object(environment, ENVIRONMENT, "");
    (walk.problems, walk.explained)
}

#[derive(Default)]
struct Walk {
    problems: Vec<Problem>,
    explained: Vec<Explained>,
}

impl Walk {
    fn report(&mut self, path: &str, problem: &str, explained: &str, missing: bool) {
        self.problems.push(Problem {
            path: path.to_owned(),
            message: problem.to_owned(),
        });
        self.explain(path, explained, missing);
    }

    fn explain(&mut self, path: &str, explained: &str, missing: bool) {
        let words = format!("\"{path}\" {explained}");
        self.explained.push(Explained { words, missing });
    }

    fn object(&mut self, object: &mut Map<String, Value>, fields: Fields, path: &str) {
        for &(key, kind) in fields {
            let path = joined(path, key);
            if let Some(value) = object.get_mut(key) {
                self.value(value, kind, &path);
            } else {
                let value = default(kind);
                if !matches!(kind, Kind::Optional(_)) {
                    let now = format!("was missing and is now {}", said(&value, kind));
                    self.report(&path, "is required", &now, true);
                }
                object.insert(key.to_owned(), value);
            }
        }
    }

    fn value(&mut self, value: &mut Value, kind: Kind, path: &str) {
        let problem = match kind {
            Kind::Optional(kind) => return self.value(value, *kind, path),
            Kind::Object(fields) => match value {
                Value::Object(object) => return self.object(object, fields, path),
                _ => "must be of type object".to_owned(),
            },
            Kind::Objects(fields, keep) => match value {
                Value::Array(items) => return self.items(items, fields, keep, path),
                _ => "must be an array".to_owned(),
            },
            leaf => match check(value, leaf) {
                Ok(()) => return,
                Err(problem) => problem,
            },
        };
        let replacement = default(kind);
        let why = allowed(kind).unwrap_or_else(|| problem.clone());
        let now = format!("{why}, so it is now {}", said(&replacement, kind));
        self.report(path, &problem, &now, false);
        *value = replacement;
    }

    fn items(
        &mut self,
        items: &mut Vec<Value>,
        fields: Fields,
        keep: Option<fn(&Value) -> bool>,
        path: &str,
    ) {
        let mut index = 0;
        items.retain_mut(|item| {
            let path = format!("{path}[{index}]");
            index += 1;
            let kept = keep.is_none_or(|keep| keep(item));
            let before = self.explained.len();
            if !item.is_object() {
                let problem = "must be of type object";
                let now = format!("{problem}, so it was replaced by the defaults");
                self.report(&path, problem, &now, false);
                *item = default(Kind::Object(fields));
            } else if let Value::Object(object) = item {
                self.object(object, fields, &path);
            }
            if !kept {
                // What was replaced inside it is gone with it.
                self.explained.truncate(before);
                self.explain(&path, "could not be used and was removed", false);
            }
            kept
        });
    }
}

/// Checks a property that holds no other properties, turning a number written as a string or with a
/// fraction into a whole number.
fn check(value: &mut Value, kind: Kind) -> Result<(), String> {
    let text = value.as_str();
    match kind {
        Kind::Text(_) | Kind::Filled(_) | Kind::ShortId => match text {
            None => Err("must be a string".to_owned()),
            Some("") if matches!(kind, Kind::Filled(_)) => {
                Err("is not allowed to be empty".to_owned())
            }
            Some(_) => Ok(()),
        },
        Kind::Uuid => match text {
            Some(uuid) if is_uuid(uuid) => Ok(()),
            _ => Err("must be a valid GUID".to_owned()),
        },
        Kind::Flag(_) if value.is_boolean() => Ok(()),
        Kind::Flag(_) => Err("must be a boolean".to_owned()),
        Kind::Number { min, max, .. } => check_number(value, min, max),
        Kind::OneOf(allowed, _) => match text {
            Some(name) if allowed.contains(&name) => Ok(()),
            _ => Err(format!("must be one of [{}]", allowed.join(", "))),
        },
        Kind::Nullable(allowed) => match text {
            Some(name) if allowed.contains(&name) => Ok(()),
            _ if value.is_null() => Ok(()),
            _ => Err(format!("must be one of [null, {}]", allowed.join(", "))),
        },
        Kind::Object(_) | Kind::Objects(..) | Kind::Optional(_) => Ok(()),
    }
}

fn check_number(value: &mut Value, min: f64, max: f64) -> Result<(), String> {
    let number = as_number(value).ok_or("must be a number")?;
    if number < min {
        return Err(format!("must be greater than or equal to {min}"));
    }
    if number > max {
        return Err(format!("must be less than or equal to {max}"));
    }
    if !value.is_u64() {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "float to integer casts saturate, and fractions are meant to be cut off"
        )]
        let whole = number.max(0.0) as u64;
        *value = whole.into();
    }
    Ok(())
}

/// The number a JSON value stands for. Mockoon also reads numbers written as strings.
pub(crate) fn as_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}

fn is_uuid(text: &str) -> bool {
    !text.starts_with("urn:") && uuid::Uuid::try_parse(text).is_ok()
}

pub(crate) fn new_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub(crate) fn new_short_id() -> String {
    let mut random = uuid::Uuid::new_v4().as_u128();
    (0..4)
        .filter_map(|_| {
            let digit = (random % 36) as u32;
            random /= 36;
            char::from_digit(digit, 36)
        })
        .collect()
}

/// What a value of `kind` may be, in words for a person, where that is one of a few.
fn allowed(kind: Kind) -> Option<String> {
    let (names, other) = match kind {
        Kind::OneOf(names, _) => (names, names.contains(&"").then_some("empty")),
        Kind::Nullable(names) => (names, Some("not set")),
        _ => return None,
    };
    let names = names.iter().filter(|name| !name.is_empty());
    let mut words: Vec<String> = names.map(|name| format!("\"{name}\"")).collect();
    words.extend(other.map(str::to_owned));
    let last = words.pop()?;
    Some(format!("must be {} or {last}", words.join(", ")))
}

/// A default as a person reads it.
fn said(value: &Value, kind: Kind) -> String {
    match (kind, value) {
        (Kind::Uuid | Kind::ShortId, _) => "a new id".to_owned(),
        (_, Value::String(text)) if text.is_empty() => "empty".to_owned(),
        (_, Value::Array(_)) => "an empty list".to_owned(),
        (_, Value::Object(_)) => "the defaults".to_owned(),
        (_, Value::Null) => "not set".to_owned(),
        _ => value.to_string(),
    }
}

fn default(kind: Kind) -> Value {
    match kind {
        Kind::Text(text) | Kind::Filled(text) | Kind::OneOf(_, text) => text.into(),
        Kind::Uuid => new_uuid().into(),
        Kind::ShortId => new_short_id().into(),
        Kind::Flag(flag) => flag.into(),
        Kind::Number { default, .. } => default.into(),
        Kind::Nullable(_) => Value::Null,
        Kind::Object(fields) => {
            let mut object = Map::new();
            Walk::default().object(&mut object, fields, "");
            Value::Object(object)
        }
        Kind::Objects(..) => Value::Array(Vec::new()),
        Kind::Optional(kind) => default(*kind),
    }
}
