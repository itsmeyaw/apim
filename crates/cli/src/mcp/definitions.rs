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
    let method = told(
        "string",
        "Method of the Route, such as get; crud or ws for those types",
    );
    let path = told(
        "string",
        "Path of the Route as the file has it, such as /users/:id, with or without the prefix",
    );
    let route = told(
        "string",
        "UUID of the Route, when several have the method and path",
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
            description: "Gives the content of a local mock file as Environment JSON: routes, \
                          responses, rules and data. With method and path, only that Route; with \
                          summary, only the Routes and their Responses in short. An OpenAPI file \
                          is given as the Environment it becomes. TLS passphrase and proxy \
                          credentials are hidden, and a large result is cut.",
            input: object(
                json!({
                    "data": data,
                    "method": method,
                    "path": path,
                    "route": route,
                    "summary": told("boolean", "Give a summary instead of the whole file"),
                }),
                &["data"],
            ),
            output: object(
                json!({
                    "environment": kind("object"),
                    "route": kind("object"),
                    "summary": kind("object"),
                    "cut": told("string", "What was left out and why"),
                }),
                &[],
            ),
            annotations: reads(true),
        },
        Tool {
            name: "get_requests",
            description: "Gives the requests that a mock started in this session received, newest \
                          first, each with the answer it got, as in the log: secret headers are \
                          hidden. Each mock keeps its newest 100.",
            input: object(
                json!({
                    "uuid": uuid,
                    "method": told("string", "Only requests with this method"),
                    "path": told(
                        "string",
                        "Only requests to this path, such as /users/42, or answered by the Route \
                         with this path, such as /users/:id",
                    ),
                    "limit": told("integer", "How many to give, at most 100; 10 without it"),
                }),
                &["uuid"],
            ),
            output: object(
                json!({
                    "requests": array(&kind("object")),
                    "matching": told("integer", "How many of the kept requests pass the filters"),
                    "kept": told("integer", "How many requests are kept"),
                    "cut": told("string", "What was left out and why"),
                }),
                &["requests", "matching", "kept"],
            ),
            annotations: reads(false),
        },
        Tool {
            name: "reset_mock",
            description: "Puts a mock started in this session back to how it was at its start: \
                          Data Buckets, sequences and global variables. Its requests are cleared \
                          too. Its file is not changed.",
            input: object(json!({ "uuid": uuid }), &["uuid"]),
            output: object(
                json!({
                    "uuid": kind("string"),
                    "name": kind("string"),
                    "requestsCleared": kind("boolean"),
                }),
                &["uuid", "name", "requestsCleared"],
            ),
            annotations: changes(true, false),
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
