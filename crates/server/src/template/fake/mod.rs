//! The fake data Helpers: `faker` with Mockoon's method names, and the shortcuts for some of them.
//!
//! The methods follow faker.js 9.9.0, MIT licence, see `THIRD_PARTY_NOTICES.md`. Their word lists
//! are cut to 100 entries each.

mod collection;
mod color;
mod date;
mod finance;
mod image;
mod input;
mod internet;
mod location;
mod misc;
mod number;
mod person;
mod rng;
mod system;
mod text;
mod words;

use self::input::Input;
pub(crate) use self::rng::{Rng, Seeds};
use super::helpers::{Args, Helper};
use super::render::Render;
use super::value::{Object, Value};
use super::{Error, MAX_OUTPUT};

/// Why a method gave no value.
pub(crate) enum Fail {
    /// What faker.js calls a `FakerError`: Mockoon then gives an empty string.
    Faker,
    Template(Error),
}

impl From<Error> for Fail {
    fn from(error: Error) -> Self {
        Self::Template(error)
    }
}

type Output = Result<Value, Fail>;
type Generator = fn(&mut Render<'_>, &Input<'_>) -> Output;

/// One `module.method` of faker.js.
#[derive(Clone, Copy)]
enum Method {
    Code(Generator),
    /// Picks from the list of that name.
    List(&'static str),
}

fn lookup(name: &str) -> Option<Method> {
    let (module, method) = name.split_once('.')?;
    let code = match module {
        "airline" | "database" | "vehicle" => misc::find(name),
        "color" => color::find(method),
        "commerce" | "finance" => finance::find(name),
        "company" | "food" | "git" | "hacker" | "lorem" | "word" => text::find(name),
        "date" => date::find(method),
        "datatype" | "number" | "string" => number::find(name),
        "helpers" => collection::find(name),
        "image" => image::find(method),
        "internet" => internet::find(name),
        "location" => location::find(method),
        "person" | "phone" => person::find(name),
        "system" => system::find(method),
        _ => None,
    };
    match code {
        Some(generator) => Some(Method::Code(generator)),
        // A list whose name is no method, such as `location.state_abbr`, has a `_` or more dots.
        None => words::name(name)
            .filter(|_| !method.contains(['_', '.']))
            .map(Method::List),
    }
}

/// Calls a method; a `FakerError` gives an empty string.
fn call(render: &mut Render<'_>, method: Method, values: &[Value]) -> Result<Value, Error> {
    render.step()?;
    let result = render.faking(|render| match method {
        Method::Code(generator) => generator(render, &Input(values)),
        Method::List(name) => text::picked(render, name),
    });
    match result {
        Ok(value) => Ok(value),
        Err(Fail::Faker) => Ok(Value::string("")),
        Err(Fail::Template(error)) => Err(error),
    }
}

/// The Helpers of this module.
pub(crate) fn helper(name: &str) -> Option<Helper> {
    Some(match name {
        "faker" => |render, args| faker(render, &args),
        "title" => |render, args| {
            let sex = args.values.first().filter(|value| value.as_str().is_some());
            let values: Vec<Value> = sex.into_iter().cloned().collect();
            shortcut(render, "person.prefix", &values)
        },
        "lorem" => |render, args| {
            let count = args.values.first();
            let count = count.filter(|value| matches!(value, Value::Number(_)));
            let values: Vec<Value> = count.into_iter().cloned().collect();
            shortcut(render, "lorem.sentence", &values)
        },
        "city" => |render, _| shortcut(render, "location.city", &[]),
        "color" => |render, _| shortcut(render, "color.human", &[]),
        "company" => |render, _| shortcut(render, "company.name", &[]),
        "country" => |render, _| shortcut(render, "location.country", &[]),
        "countryCode" => |render, _| shortcut(render, "location.countryCode", &[]),
        "domain" => |render, _| shortcut(render, "internet.domainName", &[]),
        "email" => |render, _| shortcut(render, "internet.email", &[]),
        "firstName" => |render, _| shortcut(render, "person.firstName", &[]),
        "lastName" => |render, _| shortcut(render, "person.lastName", &[]),
        "phone" => |render, _| shortcut(render, "phone.number", &[]),
        "postcode" | "zipcode" => |render, _| shortcut(render, "location.zipCode", &[]),
        "street" => |render, _| shortcut(render, "location.streetAddress", &[]),
        "tld" => |render, _| shortcut(render, "internet.domainSuffix", &[]),
        _ => return None,
    })
}

fn shortcut(render: &mut Render<'_>, name: &str, values: &[Value]) -> Result<Value, Error> {
    match lookup(name) {
        Some(method) => call(render, method, values),
        None => Ok(Value::string("")),
    }
}

/// `faker 'module.method' args... key=value`, with Mockoon's messages.
fn faker(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let refused = |problem: String| {
        let examples = r#"(valid: "location.zipCode", "date.past", etc)"#;
        Error::new(format!("{problem} {examples}"))
    };
    let name = match args.values.first() {
        None => return Err(refused("Faker method name is missing".to_owned())),
        Some(name) => name.clone().unsafed(),
    };
    let Value::String(name) = name else {
        return Err(refused("Faker method name must be a string".to_owned()));
    };
    let Some(method) = lookup(&name).filter(|_| well_formed(&name)) else {
        let problem = if name.is_empty() {
            "Faker method name is missing".to_owned()
        } else {
            format!("{name} is not a valid Faker method")
        };
        return Err(refused(problem));
    };
    let mut values = Vec::with_capacity(args.values.len());
    for value in args.values.iter().skip(1) {
        values.push(object_argument(value)?);
    }
    if !args.hash.is_empty() {
        values.push(Value::object(args.hash.clone())?);
    }
    call(render, method, &values)
}

/// `^[a-z]+\.[a-z0-9]+$`, ignoring case.
fn well_formed(name: &str) -> bool {
    name.split_once('.').is_some_and(|(module, method)| {
        !module.is_empty()
            && module.bytes().all(|byte| byte.is_ascii_alphabetic())
            && !method.is_empty()
            && method.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

/// Mockoon's `objectFromSafeString`: a string in braces is read as JSON, whose keys need no quotes.
fn object_argument(value: &Value) -> Result<Value, Error> {
    let Value::String(text) = value else {
        return Ok(value.clone());
    };
    if !(text.starts_with('{') && text.ends_with('}')) {
        return Ok(value.clone());
    }
    let refused = || Error::new(format!("Error in parsing object argument {text}"));
    let json = quote_keys(&text.replace('\\', ""));
    match serde_json::from_str::<serde_json::Value>(&json) {
        Ok(json) => Ok(Value::from(json)),
        Err(_not_json) => Err(refused()),
    }
}

/// Mockoon's `.replace(/(['"])?([a-zA-Z0-9_]+)(['"])?:/g, '"$2": ')`, in one pass: a regular
/// expression takes a time that grows with the square of a long word.
fn quote_keys(text: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    for part in text.split_inclusive(':') {
        let before = part.strip_suffix(':');
        let before = before.map(|before| before.strip_suffix(['"', '\'']).unwrap_or(before));
        let name = before.map(|before| before.trim_end_matches(word).len());
        match before.zip(name) {
            Some((before, start)) if start < before.len() => {
                let (head, name) = before.split_at(start);
                let head = head.strip_suffix(['"', '\'']).unwrap_or(head);
                out.extend([head, "\"", name, "\": "]);
            }
            _ => out.push_str(part),
        }
    }
    out
}

/// An object with these properties, in this order.
fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let entries = entries.into_iter();
    let entries: Object = entries.map(|(key, value)| (key.into(), value)).collect();
    Value::shallow_object(entries)
}

/// A string, unless it is larger than a Template may make.
fn string(text: String) -> Output {
    if text.len() > MAX_OUTPUT {
        return Err(Fail::Template(Error::new("faker makes too much text")));
    }
    Ok(Value::string(text))
}
