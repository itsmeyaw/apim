//! The words that tools describe their arguments and results with.

use serde_json::{Value, json};

pub(super) fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({ "type": "object", "required": required });
    schema["properties"] = properties;
    schema
}

/// An object with no other properties than these, for what a tool is given.
pub(super) fn only(properties: Value, required: &[&str]) -> Value {
    let mut schema = object(properties, required);
    schema["additionalProperties"] = false.into();
    schema
}

/// Refuses what reading the arguments would pass over: a name that the schema does not have, and
/// a list in the place of an object.
pub(super) fn check(schema: &Value, given: &Value) -> Result<(), String> {
    if let (Some(items), Some(given)) = (schema.get("items"), given.as_array()) {
        return given.iter().try_for_each(|item| check(items, item));
    }
    let Some(known) = schema["properties"].as_object() else {
        return Ok(());
    };
    let expected = || {
        let names: Vec<_> = known.keys().map(|name| format!("`{name}`")).collect();
        if names.is_empty() {
            "nothing is expected".to_owned()
        } else {
            format!("expected {}", names.join(", "))
        }
    };
    let Some(given) = given.as_object() else {
        return Err(format!("not an object; {}", expected()));
    };
    given.iter().try_for_each(|(name, value)| {
        let property = known.get(name);
        let property = property.ok_or_else(|| format!("unknown name `{name}`; {}", expected()))?;
        check(property, value)
    })
}

pub(super) fn array(items: &Value) -> Value {
    json!({ "type": "array", "items": items })
}

pub(super) fn kind(kind: &str) -> Value {
    json!({ "type": kind })
}

pub(super) fn told(kind: &str, description: &str) -> Value {
    json!({ "type": kind, "description": description })
}

/// A number that is refused below `least` and above `most`.
pub(super) fn integer(least: u16, most: Option<u16>, description: &str) -> Value {
    let mut schema = told("integer", description);
    schema["minimum"] = least.into();
    if let Some(most) = most {
        schema["maximum"] = most.into();
    }
    schema
}

/// A tool that changes nothing. `open` when it can reach other hosts.
pub(super) fn reads(open: bool) -> Value {
    json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": open,
    })
}

/// A tool that changes something. `destructive` when something is lost or written over; `open`
/// when it can reach other hosts. Calling any of them again changes nothing more.
pub(super) fn changes(destructive: bool, open: bool) -> Value {
    json!({
        "readOnlyHint": false,
        "destructiveHint": destructive,
        "idempotentHint": true,
        "openWorldHint": open,
    })
}

/// The `data` argument of the tools that read a file.
pub(super) fn data() -> Value {
    told(
        "string",
        "Absolute path of the Environment or OpenAPI file, as list_mocks gives it",
    )
}

pub(super) fn uuid() -> Value {
    told(
        "string",
        "UUID as start_mock or list_running_mocks gives it",
    )
}

pub(super) fn method() -> Value {
    told(
        "string",
        "Method of the Route, such as get; crud or ws for those types",
    )
}

pub(super) fn path() -> Value {
    told(
        "string",
        "Path of the Route as the file has it, such as /users/:id, with or without the prefix",
    )
}

pub(super) fn route() -> Value {
    told(
        "string",
        "UUID of the Route, when several have the method and path",
    )
}

/// What is said of a running mock.
pub(super) fn running() -> Value {
    object(
        json!({
            "uuid": kind("string"),
            "name": kind("string"),
            "address": kind("string"),
            "port": kind("integer"),
        }),
        &["uuid", "name", "address", "port"],
    )
}
