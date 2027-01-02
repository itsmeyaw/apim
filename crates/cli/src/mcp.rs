//! `mockaw mcp`: a Model Context Protocol server on stdin and stdout, so that an assistant can list,
//! inspect, run and change local mocks.
//!
//! Both kinds of client are served: those that open with `initialize` (up to 2025-11-25) and those
//! that name the version with each request (2026-07-28). Only protocol messages go to stdout.

mod tools;

use std::io::{self, BufRead as _, IsTerminal as _, Read as _, Write as _};
use std::path::PathBuf;
use std::thread;

use mockaw_core::app_data_folder;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::start::stop_requested;
use crate::unless_closed;
use tools::Mocks;

/// Run a Model Context Protocol server, for AI assistants, on stdin and stdout.
#[derive(clap::Args)]
#[command(
    after_help = "Only the app's data folder and the folders named here are read or written.\n\n\
    Example:\n  mockaw mcp --data-dir ~/mocks"
)]
pub(crate) struct Args {
    /// More folder(s) with Environment or `OpenAPI` Files
    #[arg(long, value_name = "FOLDER", num_args = 1..)]
    data_dir: Vec<PathBuf>,
}

/// The first version without a handshake.
const STATELESS: &str = "2026-07-28";
/// The versions that open with `initialize`, the newest first.
const HANDSHAKE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const UNSUPPORTED_VERSION: i32 = -32022;

/// A request that cannot be served. A tool that fails is not one: it gives a result.
struct Refused {
    code: i32,
    message: String,
    data: Option<Value>,
}

impl Refused {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    fn response(self, id: &Value) -> Value {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(data) = self.data {
            error["data"] = data;
        }
        json!({ "jsonrpc": "2.0", "id": id, "error": error })
    }
}

/// What an assistant is told before it uses a tool.
const INSTRUCTIONS: &str = "Mock HTTP APIs, each described by one JSON file. Before you write or \
    change a mock, call get_guide: it explains the file and which tool does what. get_guide with a \
    topic gives the details.";

fn versions() -> Vec<&'static str> {
    [STATELESS].into_iter().chain(HANDSHAKE).collect()
}

fn server_info() -> Value {
    json!({ "name": "mockaw", "version": env!("CARGO_PKG_VERSION") })
}

/// A request of the stateless protocol says which version it speaks and what the client can do.
fn check_version(params: &Value) -> Result<(), Refused> {
    let meta = &params["_meta"];
    let Some(version) = meta["io.modelcontextprotocol/protocolVersion"].as_str() else {
        return Ok(());
    };
    if !versions().contains(&version) {
        let mut refused = Refused::new(UNSUPPORTED_VERSION, "Unsupported protocol version");
        refused.data = Some(json!({ "supported": versions(), "requested": version }));
        return Err(refused);
    }
    if version == STATELESS && !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
        let message = "Missing _meta field io.modelcontextprotocol/clientCapabilities";
        return Err(Refused::new(INVALID_PARAMS, message));
    }
    Ok(())
}

async fn dispatch(mocks: &mut Mocks, method: &str, params: &mut Value) -> Result<Value, Refused> {
    check_version(params)?;
    // How long a client may keep what never changes while the program runs.
    let cached = |mut result: Value| {
        result["ttlMs"] = 3_600_000.into();
        result["cacheScope"] = "public".into();
        result
    };
    match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str();
            let version = HANDSHAKE.iter().find(|&&known| Some(known) == asked);
            Ok(json!({
                "protocolVersion": version.unwrap_or(&HANDSHAKE[0]),
                "capabilities": { "tools": {} },
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "server/discover" => Ok(cached(json!({
            "supportedVersions": versions(),
            "capabilities": { "tools": {} },
            "instructions": INSTRUCTIONS,
        }))),
        "tools/list" => Ok(cached(json!({ "tools": tools::definitions() }))),
        "tools/call" => {
            let arguments = params.get_mut("arguments").map_or_default(Value::take);
            let name = params["name"].as_str().unwrap_or_default();
            let outcome = mocks.call(name, arguments).await;
            let outcome = outcome
                .ok_or_else(|| Refused::new(INVALID_PARAMS, format!("Unknown tool: {name}")))?;
            let (text, data) = match outcome {
                Ok(done) => (done.text, Some(done.data)),
                Err(message) => (vec![message], None),
            };
            let content = text
                .into_iter()
                .map(|text| json!({ "type": "text", "text": text }))
                .collect::<Vec<_>>();
            let mut result = json!({ "content": content });
            // Older clients ignore it.
            match data {
                Some(data) => result["structuredContent"] = data,
                None => result["isError"] = true.into(),
            }
            Ok(result)
        }
        _ => Err(Refused::new(
            METHOD_NOT_FOUND,
            format!("Method not found: {method}"),
        )),
    }
}

/// The answer to one message, or nothing for a notification or an answer of the client.
async fn respond(mocks: &mut Mocks, message: &mut Value) -> Option<Value> {
    let invalid = || Some(Refused::new(INVALID_REQUEST, "Invalid request").response(&Value::Null));
    let mut params = message.get_mut("params").map_or_default(Value::take);
    let Some(object) = message.as_object() else {
        return invalid();
    };
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        let answer = object.contains_key("result") || object.contains_key("error");
        return if answer { None } else { invalid() };
    };
    let id = object.get("id")?;
    if !id.is_string() && !id.is_number() {
        return invalid();
    }
    Some(match dispatch(mocks, method, &mut params).await {
        Ok(mut result) => {
            // Older clients ignore these two.
            result["resultType"] = "complete".into();
            result["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": server_info() });
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        }
        Err(refused) => refused.response(id),
    })
}

/// The answer to one line: a message, or a batch of them (protocol 2025-03-26).
async fn answer(mocks: &mut Mocks, line: &[u8]) -> Option<Value> {
    if line.trim_ascii().is_empty() {
        return None;
    }
    let mut message: Value = match serde_json::from_slice(line) {
        Ok(message) => message,
        Err(error) => {
            let refused = Refused::new(PARSE_ERROR, format!("Parse error: {error}"));
            return Some(refused.response(&Value::Null));
        }
    };
    match message.as_array_mut() {
        Some(batch) if !batch.is_empty() => {
            let mut answers = Vec::new();
            for message in batch {
                answers.extend(respond(mocks, message).await);
            }
            (!answers.is_empty()).then(|| answers.into())
        }
        _ => respond(mocks, &mut message).await,
    }
}

/// No message comes near it, and a line is held whole.
const MAX_LINE: u64 = 4 << 20;

/// The lines of stdin. A thread of its own reads them, so that a pending read cannot keep the
/// program alive after a signal.
fn input() -> mpsc::Receiver<Vec<u8>> {
    let (send, lines) = mpsc::channel(1);
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        loop {
            let mut line = Vec::new();
            match (&mut stdin).take(MAX_LINE + 1).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(read) if read as u64 > MAX_LINE => {
                    let limit = MAX_LINE >> 20;
                    let message = format!("Error: a message is longer than {limit} MiB");
                    // Nothing is left to do if this cannot be said.
                    drop(writeln!(io::stderr(), "{message}"));
                    break;
                }
                Ok(_) => {
                    if send.blocking_send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    lines
}

/// What someone who starts `mockaw mcp` in a terminal wants to know.
const HOW_TO: &str = r#"`mockaw mcp` is started by an AI assistant. Add it to your MCP client:

{
  "servers": {
    "mockaw": {
      "command": "mockaw",
      "args": ["mcp", "--data-dir", "/path/to/mocks"]
    }
  }
}

Some clients say "mcpServers" instead of "servers". Without --data-dir, only the mocks in the
Mockaw app's data folder are found."#;

pub(crate) async fn run(args: &Args) -> Result<(), String> {
    let write = |text: &str| {
        let mut out = io::stdout().lock();
        writeln!(out, "{text}").and_then(|()| out.flush())
    };
    if io::stdin().is_terminal() {
        return unless_closed(write(HOW_TO)).map_err(|error| error.to_string());
    }
    let mut folders: Vec<PathBuf> = app_data_folder().into_iter().collect();
    for folder in &args.data_dir {
        let folder = std::path::absolute(folder)
            .map_err(|error| format!("cannot use {}: {error}", folder.display()))?;
        folders.push(folder);
    }
    let mut mocks = Mocks::new(folders);
    let stopped = stop_requested().map_err(|error| format!("cannot handle signals: {error}"))?;
    let mut stopped = std::pin::pin!(stopped);
    let mut lines = input();
    loop {
        let line = tokio::select! {
            () = &mut stopped => break,
            line = lines.recv() => line,
        };
        // The client closed the input: it is gone.
        let Some(line) = line else { break };
        if let Some(response) = answer(&mut mocks, &line).await
            && write(&response.to_string()).is_err()
        {
            break;
        }
    }
    mocks.stop_all().await;
    Ok(())
}
