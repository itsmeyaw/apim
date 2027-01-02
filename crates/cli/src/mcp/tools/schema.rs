//! The words that tools describe their arguments and results with.

use serde_json::{Value, json};

pub(super) fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({ "type": "object", "required": required });
    schema["properties"] = properties;
    schema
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
