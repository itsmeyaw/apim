//! Mockoon's schema of the file format (`environment-schema.constants.ts`): what every property may
//! hold, and what replaces it when it holds something else or is missing.
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use serde_json::{Map, Value};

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

/// Repairs an Environment in place and returns what was wrong with it, first in Mockoon's wording
/// and then worded for a person: what was there and what is there now. Unknown properties stay.
pub(crate) fn repair(environment: &mut Map<String, Value>) -> (Vec<String>, Vec<String>) {
    let mut walk = Walk::default();
    walk.object(environment, ENVIRONMENT, "");
    (walk.problems, walk.explained)
}

#[derive(Default)]
struct Walk {
    problems: Vec<String>,
    explained: Vec<String>,
}

impl Walk {
    fn report(&mut self, path: &str, problem: &str, explained: &str) {
        self.problems.push(format!("\"{path}\" {problem}"));
        self.explained.push(format!("\"{path}\" {explained}"));
    }

    fn object(&mut self, object: &mut Map<String, Value>, fields: Fields, path: &str) {
        for &(key, kind) in fields {
            let path = if path.is_empty() {
                key.to_owned()
            } else {
                format!("{path}.{key}")
            };
            if let Some(value) = object.get_mut(key) {
                self.value(value, kind, &path);
            } else {
                let value = default(kind);
                if !matches!(kind, Kind::Optional(_)) {
                    let now = format!("was missing and is now {}", said(&value, kind));
                    self.report(&path, "is required", &now);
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
        let now = format!("{problem}, so it is now {}", said(&replacement, kind));
        self.report(path, &problem, &now);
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
                self.report(&path, problem, &now);
                *item = default(Kind::Object(fields));
            } else if let Value::Object(object) = item {
                self.object(object, fields, &path);
            }
            if !kept {
                // What was replaced inside it is gone with it.
                self.explained.truncate(before);
                let removed = format!("\"{path}\" could not be used and was removed");
                self.explained.push(removed);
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
