//! What `tools/list` answers: the tools, the data they give and what they do.

use serde_json::{Value, json};

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

fn array(items: &Value) -> Value {
    json!({ "type": "array", "items": items })
}

fn kind(kind: &str) -> Value {
    json!({ "type": kind })
}

fn told(kind: &str, description: &str) -> Value {
    json!({ "type": kind, "description": description })
}

/// A tool that changes nothing. `open` when it can reach other hosts.
fn reads(open: bool) -> Value {
    json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": open,
    })
}

/// A tool that changes something. `destructive` when something is lost or written over; `open`
/// when it can reach other hosts. Calling any of them again changes nothing more.
fn changes(destructive: bool, open: bool) -> Value {
    json!({
        "readOnlyHint": false,
        "destructiveHint": destructive,
        "idempotentHint": true,
        "openWorldHint": open,
    })
}

struct Tool {
    name: &'static str,
    description: &'static str,
    input: Value,
    output: Value,
    annotations: Value,
}

pub(super) fn definitions() -> Value {
    let data = told(
        "string",
        "Absolute path of the Environment or OpenAPI file, as list_mocks gives it",
    );
    let uuid = told(
        "string",
        "UUID as start_mock or list_running_mocks gives it",
    );
    let running = object(
        json!({
            "uuid": kind("string"),
            "name": kind("string"),
            "address": kind("string"),
            "port": kind("integer"),
        }),
        &["uuid", "name", "address", "port"],
    );
    let listed = object(
        json!({
            "uuid": kind("string"),
            "name": kind("string"),
            "port": kind("integer"),
            "file": kind("string"),
        }),
        &["uuid", "name", "file"],
    );
    let tools = [
        Tool {
            name: "list_mocks",
            description: "Lists the local mock files (Environment Files) with their UUID, name, \
                          port and path. Looks in the Mockaw app's data folder and the folders \
                          given with --data-dir.",
            input: object(json!({}), &[]),
            output: object(json!({ "mocks": array(&listed) }), &["mocks"]),
            annotations: reads(false),
        },
        Tool {
            name: "start_mock",
            description: "Starts a mock server from a local mock file, and gives its UUID, address \
                          and port. It listens on this computer only, unless the file names a \
                          hostname, and stops when this session ends.",
            input: object(
                json!({
                    "data": data,
                    "port": told("integer", "Port to use instead of the file's; 0 takes a free one"),
                }),
                &["data"],
            ),
            output: running.clone(),
            annotations: changes(false, true),
        },
        Tool {
            name: "list_running_mocks",
            description: "Lists the mock servers started in this session, with their UUID, name \
                          and port.",
            input: object(json!({}), &[]),
            output: object(json!({ "mocks": array(&running) }), &["mocks"]),
            annotations: reads(false),
        },
        Tool {
            name: "stop_mock",
            description: "Stops a mock server started in this session.",
            input: object(json!({ "uuid": uuid }), &["uuid"]),
            output: object(
                json!({ "uuid": kind("string"), "name": kind("string") }),
                &["uuid", "name"],
            ),
            annotations: changes(true, false),
        },
        Tool {
            name: "get_mock",
            description: "Gives the whole content of a local mock file as Environment JSON: \
                          routes, responses, rules and data. An OpenAPI file is given as the \
                          Environment it becomes.",
            input: object(json!({ "data": data }), &["data"]),
            output: object(json!({ "environment": kind("object") }), &[]),
            annotations: reads(true),
        },
    ];
    tools
        .into_iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": tool.input,
                "outputSchema": tool.output,
                "annotations": tool.annotations,
            })
        })
        .collect()
}
