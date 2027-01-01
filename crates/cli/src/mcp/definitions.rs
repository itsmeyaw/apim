//! What `tools/list` answers: the tools, the data they give and what they do.

use serde_json::{Value, json};

fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({ "type": "object", "required": required });
    schema["properties"] = properties;
    schema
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

/// Said of the tools whose results can be long.
macro_rules! long {
    () => {
        " A long result is cut to about 64 KiB of data, sent both as text and as structured data."
    };
}

struct Tool {
    name: &'static str,
    description: &'static str,
    input: Value,
    output: Value,
    annotations: Value,
}

/// The `data` argument of the tools that read a file.
fn data() -> Value {
    told(
        "string",
        "Absolute path of the Environment or OpenAPI file, as list_mocks gives it",
    )
}

fn uuid() -> Value {
    told(
        "string",
        "UUID as start_mock or list_running_mocks gives it",
    )
}

fn method() -> Value {
    told(
        "string",
        "Method of the Route, such as get; crud or ws for those types",
    )
}

fn path() -> Value {
    told(
        "string",
        "Path of the Route as the file has it, such as /users/:id, with or without the prefix",
    )
}

fn route() -> Value {
    told(
        "string",
        "UUID of the Route, when several have the method and path",
    )
}

/// What is said of a running mock.
fn running() -> Value {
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

/// What `start_mock` gives.
fn started() -> Value {
    let mut schema = running();
    schema["properties"]["problems"] = json!({
        "type": "array",
        "items": kind("string"),
        "description": "The first problems that `validate --strict` reports of the file",
    });
    schema["properties"]["problemCount"] = told("integer", "How many problems the file has");
    schema
}

fn list_mocks() -> Tool {
    let listed = object(
        json!({
            "uuid": told("string", "Missing for an OpenAPI specification"),
            "name": kind("string"),
            "port": kind("integer"),
            "file": kind("string"),
            "sharedUuid": told("boolean", "Another listed file has the same UUID"),
            "openapi": told("boolean", "An OpenAPI specification"),
        }),
        &["name", "file"],
    );
    Tool {
        name: "list_mocks",
        description: concat!(
            "Lists the local mock files: Environment Files with their UUID, name, \
                      port and path, and OpenAPI specifications. Looks in the Mockaw app's \
                      data folder and the folders given with --data-dir.",
            long!()
        ),
        input: object(json!({}), &[]),
        output: object(
            json!({ "mocks": array(&listed), "cut": told("string", "What was left out and why") }),
            &["mocks"],
        ),
        annotations: reads(false),
    }
}

fn start_mock() -> Tool {
    Tool {
        name: "start_mock",
        description: "Starts a mock server from a local mock file, and gives its UUID, address \
                      and port. It listens on this computer only, unless the file names a \
                      hostname, and stops when this session ends. A file with problems is \
                      started too, and the result lists them. TLS without a certificate of its own uses \
                      Mockaw's, one per installation, kept in ~/.mockaw/tls.",
        input: object(
            json!({
                "data": data(),
                "port": told("integer", "Port to use instead of the file's; 0 takes a free one"),
            }),
            &["data"],
        ),
        output: started(),
        annotations: changes(false, true),
    }
}

fn list_running_mocks() -> Tool {
    Tool {
        name: "list_running_mocks",
        description: concat!(
            "Lists the mock servers started in this session, with their UUID, name \
                      and port.",
            long!()
        ),
        input: object(json!({}), &[]),
        output: object(
            json!({
                "mocks": array(&running()),
                "cut": told("string", "What was left out and why"),
            }),
            &["mocks"],
        ),
        annotations: reads(false),
    }
}

fn stop_mock() -> Tool {
    Tool {
        name: "stop_mock",
        description: "Stops a mock server started in this session.",
        input: object(json!({ "uuid": uuid() }), &["uuid"]),
        output: object(
            json!({ "uuid": kind("string"), "name": kind("string") }),
            &["uuid", "name"],
        ),
        annotations: changes(true, false),
    }
}

fn get_mock() -> Tool {
    Tool {
        name: "get_mock",
        description: concat!(
            "Gives the content of a local mock file as Environment JSON: routes, \
                      responses, rules and data. With method and path, only that Route; with \
                      summary, only the Routes and their Responses in short. An OpenAPI file \
                      is given as the Environment it becomes. TLS passphrase and proxy \
                      credentials are hidden.",
            long!()
        ),
        input: object(
            json!({
                "data": data(),
                "method": method(),
                "path": path(),
                "route": route(),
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
    }
}

fn get_requests() -> Tool {
    Tool {
        name: "get_requests",
        description: concat!(
            "Gives the requests that a mock started in this session received, newest \
                      first, each with the answer it got, as in the log: secret headers are \
                      hidden. Each mock keeps its newest 100.",
            long!()
        ),
        input: object(
            json!({
                "uuid": uuid(),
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
    }
}

fn reset_mock() -> Tool {
    Tool {
        name: "reset_mock",
        description: "Puts a mock started in this session back to how it was at its start: \
                      Data Buckets, sequences and global variables. A connection that stays \
                      open keeps its own count (UNICAST, replies). Its requests are cleared \
                      too, and requests still being answered are not added. Its file is not \
                      changed.",
        input: object(json!({ "uuid": uuid() }), &["uuid"]),
        output: object(
            json!({
                "uuid": kind("string"),
                "name": kind("string"),
                "requestsCleared": kind("boolean"),
            }),
            &["uuid", "name", "requestsCleared"],
        ),
        annotations: changes(true, false),
    }
}

/// What `set_response` gives.
fn done() -> Value {
    object(
        json!({
            "action": told("string", "added or changed"),
            "route": object(
                json!({
                    "uuid": kind("string"),
                    "method": kind("string"),
                    "path": kind("string"),
                }),
                &["uuid", "method", "path"],
            ),
            "response": object(
                json!({
                    "number": kind("integer"),
                    "uuid": kind("string"),
                    "status": kind("integer"),
                }),
                &["number", "uuid", "status"],
            ),
            "running": told("boolean", "Whether a running mock answers this way now"),
            "note": told("string", "What may not be as expected"),
        }),
        &["action", "route", "response", "running"],
    )
}

fn set_response() -> Tool {
    Tool {
        name: "set_response",
        description: "Changes the status, headers, body or latency of one Response of a \
                      Route of a local Environment File, named by method and path. With \
                      `add: true` it adds that Route instead; without it, a method and path \
                      that no Route has is refused. Writes the file, keeping the rest of it, \
                      and a mock running from it answers the new way at once. Refused if the \
                      file changed on disk since it was read.",
        input: object(
            json!({
                "data": told(
                    "string",
                    "Absolute path of the Environment File, as list_mocks gives it",
                ),
                "method": method(),
                "path": path(),
                "add": told(
                    "boolean",
                    "Add a new Route with this method and path. Without it none is added. \
                     With it, a Route that is there already is left as it is",
                ),
                "route": route(),
                "response": told(
                    "string",
                    "Which Response, if the Route has several: its number from 1, label or UUID",
                ),
                "status": told("integer", "HTTP status code"),
                "headers": {
                    "type": "array",
                    "items": object(
                        json!({ "key": kind("string"), "value": kind("string") }),
                        &["key", "value"],
                    ),
                    "description": "All headers of the Response; those not named are removed",
                },
                "body": told(
                    "string",
                    "The body, as text, in the place of a file or Data Bucket if the \
                     Response had one. It may use Handlebars Templates such as \
                     {{urlParam 'id'}}",
                ),
                "latency": told("integer", "Milliseconds to wait before answering"),
            }),
            &["data", "method", "path"],
        ),
        output: done(),
        annotations: changes(true, false),
    }
}

fn create_mock() -> Tool {
    Tool {
        name: "create_mock",
        description: "Creates a new mock file with a small working example: GET /users and \
                      /users/:id from a Data Bucket, POST /users that needs a name, and a \
                      CRUD Route /todos that refuses a new todo without a title. Change it \
                      with set_response. A file that exists is never overwritten.",
        input: object(
            json!({
                "data": told(
                    "string",
                    "Absolute path of the new .json file, in a folder that exists inside the \
                     Mockaw app's data folder or one given with --data-dir",
                ),
                "name": told("string", "Name of the mock"),
                "port": told("integer", "Port the file names; 3000 without it"),
            }),
            &["data", "name"],
        ),
        output: object(
            json!({
                "uuid": kind("string"),
                "name": kind("string"),
                "port": kind("integer"),
                "file": kind("string"),
            }),
            &["uuid", "name", "port", "file"],
        ),
        annotations: changes(false, false),
    }
}

fn get_guide() -> Tool {
    Tool {
        name: "get_guide",
        description: "Gives the guide to mock files and to these tools: how to write Routes, \
                      Responses, Rules, Templates and Data Buckets. Read it before you write or \
                      change a mock. Without a topic, the overview.",
        input: object(
            json!({
                "topic": told(
                    "string",
                    "One part in detail: format, rules, templates, data, testing, openapi or \
                     schema (the JSON Schema of the file)",
                ),
            }),
            &[],
        ),
        output: object(json!({ "text": kind("string") }), &["text"]),
        annotations: reads(false),
    }
}

pub(super) fn definitions() -> Value {
    let tools = [
        list_mocks(),
        start_mock(),
        list_running_mocks(),
        stop_mock(),
        get_mock(),
        get_requests(),
        reset_mock(),
        set_response(),
        create_mock(),
        get_guide(),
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
