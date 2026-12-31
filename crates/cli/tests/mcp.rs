//! `mockaw mcp`, run as a program and spoken to through its pipes.
//!
//! The tool names, messages and cases are Mockoon's, MIT license, see `THIRD_PARTY_NOTICES.md`.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(30);
const MODERN: &str = "2026-07-28";

/// A home folder of its own for each test.
struct Home(PathBuf);

impl Home {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new(name: &str) -> Self {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-{name}"));
        drop(std::fs::remove_dir_all(&home));
        std::fs::create_dir_all(&home).expect("folder");
        Self(home)
    }

    /// The folder of the desktop app.
    fn app_folder(&self) -> PathBuf {
        let base = if cfg!(target_os = "macos") {
            "Library/Application Support"
        } else {
            "data"
        };
        self.0.join(base).join("id.itsmeyaw.mockaw")
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }

    /// Writes a file, making its folders.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn write(&self, file: impl AsRef<Path>, content: &str) -> PathBuf {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::write(&path, content).expect("write");
        path
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mockaw"));
        command
            .arg("mcp")
            .args(args)
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env("APPDATA", self.0.join("data"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

/// An Environment File with one Route, `GET /test`, answering `name`.
fn environment(uuid: &str, name: &str) -> Value {
    json!({
        "uuid": uuid,
        "lastMigration": 33,
        "name": name,
        "endpointPrefix": "",
        "port": 3000,
        "hostname": "",
        "cors": false,
        "headers": [],
        "routes": [{
            "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3",
            "type": "http",
            "method": "get",
            "endpoint": "test",
            "responses": [{ "uuid": "88b0679d-7a00-4875-8d29-e66eece1b539", "body": name }],
        }],
        "rootChildren": [{ "type": "route", "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3" }],
    })
}

const FIRST: &str = "70d8639e-ef20-4d52-9749-c47d9ffc5c67";
const SECOND: &str = "0f6a1f43-3b7d-4a27-9d0c-6a7b0c6a1f43";
const THIRD: &str = "1b2c1f43-3b7d-4a27-9d0c-6a7b0c6a1f43";

/// A running `mockaw mcp` and the client's end of its pipes.
struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
}

impl Client {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new(mut command: Command) -> Self {
        let mut child = command.spawn().expect("runs");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        let (send, lines) = channel();
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            next_id: 0,
        }
    }

    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn send_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("open");
        writeln!(stdin, "{line}").expect("write");
    }

    /// The next message of the server. Every line on its stdout must be one.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn receive(&mut self) -> Value {
        let line = self.lines.recv_timeout(PATIENCE).expect("an answer");
        let message: Value = serde_json::from_str(&line).expect("stdout holds only JSON");
        if let Some(batch) = message.as_array() {
            assert!(batch.iter().all(|one| one["jsonrpc"] == "2.0"), "{line}");
        } else {
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
        }
        message
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send_line(&request.to_string());
        let response = self.receive();
        assert_eq!(response["id"], id, "{response}");
        response
    }

    /// Calls a tool and gives its text and whether it failed.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn call(&mut self, tool: &str, arguments: &Value) -> (String, bool) {
        let params = json!({ "name": tool, "arguments": arguments });
        let response = self.request("tools/call", &params);
        let result = &response["result"];
        assert_eq!(result["content"][0]["type"], "text", "{response}");
        let text = result["content"][0]["text"].as_str().expect("text");
        (text.to_owned(), result["isError"] == true)
    }

    /// The result of a tool call, as sent.
    fn result(&mut self, tool: &str, arguments: &Value) -> Value {
        let params = json!({ "name": tool, "arguments": arguments });
        self.request("tools/call", &params)["result"].take()
    }

    /// Calls a tool that must work and gives its structured result, which must be as the tool's
    /// `outputSchema` says.
    fn structured(&mut self, tool: &str, arguments: &Value) -> Value {
        let tools = self.request("tools/list", &json!({}))["result"]["tools"].take();
        let mut result = self.result(tool, arguments);
        assert_ne!(result["isError"], true, "{result}");
        let found = tools.as_array().into_iter().flatten();
        let schema = found
            .filter(|one| one["name"] == tool)
            .map(|one| &one["outputSchema"])
            .next();
        let structured = result["structuredContent"].take();
        assert!(structured.is_object(), "{tool}: {structured}");
        assert_conforms(schema.unwrap_or(&Value::Null), &structured, tool);
        structured
    }

    fn list(&mut self) -> String {
        let (text, failed) = self.call("list_mocks", &json!({}));
        assert!(!failed, "{text}");
        text
    }

    /// Starts a mock on a free port and gives the port.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn start(&mut self, data: &Path) -> u16 {
        let (text, failed) = self.call("start_mock", &json!({ "data": data, "port": 0 }));
        assert!(!failed, "{text}");
        let (_, port) = text.split_once("started on port ").expect("a port");
        port.trim_end_matches('.').parse().expect("a number")
    }

    /// Closes the input, waits for the program to end and gives its stderr.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn close(mut self) -> String {
        drop(self.stdin.take());
        let limit = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("waits") {
                break status;
            }
            assert!(Instant::now() < limit, "still running");
            thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "{status}");
        assert_eq!(self.lines.recv_timeout(PATIENCE).ok(), None);
        let mut errors = String::new();
        let stderr = self.child.stderr.as_mut().expect("piped");
        stderr.read_to_string(&mut errors).expect("reads");
        errors
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// The parts of JSON Schema that the tools use. A property that the schema does not name is a
/// fault too, so that nothing is sent that a client was not told of.
fn assert_conforms(schema: &Value, value: &Value, at: &str) {
    let fits = match schema["type"].as_str() {
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("string") => value.is_string(),
        Some("integer") => value.is_u64() || value.is_i64(),
        Some("boolean") => value.is_boolean(),
        _ => false,
    };
    assert!(fits, "{at}: {value} is not as {schema}");
    for name in schema["required"].as_array().into_iter().flatten() {
        let name = name.as_str().unwrap_or_default();
        assert!(value.get(name).is_some(), "{at}: no {name} in {value}");
    }
    if let (Some(properties), Some(object)) = (schema["properties"].as_object(), value.as_object())
    {
        for (name, value) in object {
            let property = properties.get(name).unwrap_or(&Value::Null);
            assert_conforms(property, value, &format!("{at}.{name}"));
        }
    }
    if let Some(items) = value.as_array() {
        for item in items {
            assert_conforms(&schema["items"], item, at);
        }
    }
}

#[test]
fn every_tool_says_what_it_does_and_what_it_gives() {
    let home = Home::new("annotations");
    let mut client = Client::new(home.command(&[]));

    let tools = client.request("tools/list", &json!({}))["result"]["tools"].take();

    let said: Vec<_> = tools
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| {
            assert_eq!(tool["outputSchema"]["type"], "object", "{tool}");
            let hint = |name: &str| tool["annotations"][name].as_bool();
            (
                tool["name"].as_str().unwrap_or_default().to_owned(),
                [
                    hint("readOnlyHint"),
                    hint("destructiveHint"),
                    hint("idempotentHint"),
                    hint("openWorldHint"),
                ],
            )
        })
        .collect();
    let hints = |read, destructive, repeatable, open| {
        [Some(read), Some(destructive), Some(repeatable), Some(open)]
    };
    let expected = [
        ("list_mocks", hints(true, false, true, false)),
        // Proxy Mode, Callbacks and the references of an OpenAPI file reach other hosts.
        ("start_mock", hints(false, false, true, true)),
        ("list_running_mocks", hints(true, false, true, false)),
        // What the mock holds in memory is lost.
        ("stop_mock", hints(false, true, true, false)),
        ("get_mock", hints(true, false, true, true)),
        ("get_requests", hints(true, false, true, false)),
        ("reset_mock", hints(false, true, true, false)),
    ];
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(name, hints)| (name.to_owned(), hints))
        .collect();
    assert_eq!(said, expected);
    client.close();
}

#[test]
fn the_lifecycle_tools_give_their_results_as_data_too() {
    let home = Home::new("structured");
    let file = home.write("named/first.json", &environment(FIRST, "First").to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let listed = client.structured("list_mocks", &json!({}));
    assert_eq!(
        listed["mocks"],
        json!([{ "uuid": FIRST, "name": "First", "port": 3000, "file": file }])
    );
    let started = client.structured("start_mock", &json!({ "data": file, "port": 0 }));
    let port = started["port"].as_u64().and_then(|p| u16::try_from(p).ok());
    let port = port.unwrap_or_default();
    let address = format!("http://127.0.0.1:{port}");
    assert_eq!(
        started,
        json!({ "uuid": FIRST, "name": "First", "address": address, "port": port })
    );
    assert!(get(port).is_ok_and(|answer| answer.ends_with("First")));
    let running = client.structured("list_running_mocks", &json!({}));
    assert_eq!(running["mocks"], json!([started]));
    let stopped = client.structured("stop_mock", &json!({ "uuid": FIRST }));
    assert_eq!(stopped, json!({ "uuid": FIRST, "name": "First" }));

    // A client without structured results reads the same from the text.
    let result = client.result("start_mock", &json!({ "data": file, "port": 0 }));
    let text = result["content"][1]["text"].as_str().unwrap_or_default();
    assert!(text.starts_with(&format!("UUID: {FIRST}\nAddress: http://127.0.0.1:")));
    // A failure has no data.
    let failed = client.result("start_mock", &json!({ "data": file }));
    assert_eq!(failed["isError"], true);
    assert_eq!(failed["structuredContent"], Value::Null);
    client.close();
}

#[test]
fn a_line_without_an_end_stops_the_server() {
    let home = Home::new("long-line");
    let mut client = Client::new(home.command(&[]));
    let stdin = client.stdin.as_mut().expect("open");
    // The program stops reading before all of it is written.
    drop(stdin.write_all(&vec![b' '; 8 << 20]));

    // The input is still open: it is the program that gives up.
    let ended = client.lines.recv_timeout(PATIENCE);
    assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
    let mut errors = String::new();
    let stderr = client.child.stderr.as_mut().expect("piped");
    stderr.read_to_string(&mut errors).expect("reads");
    assert!(errors.contains("longer than 4 MiB"), "{errors}");
}

/// The answer to `GET /test` on the local port.
fn get(port: u16) -> std::io::Result<String> {
    send(port, "GET /test", "", "")
}

/// The answer to one request, such as `POST /items`, with more header lines and a body.
fn send(port: u16, line: &str, headers: &str, body: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(PATIENCE))?;
    let length = body.len();
    let request = format!(
        "{line} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
         Content-Length: {length}\r\n{headers}\r\n{body}"
    );
    stream.write_all(request.as_bytes())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

/// The method and path of each request of `get_requests`, such as `get /test`.
fn requests(found: &Value) -> Vec<String> {
    let entries = found["requests"].as_array().into_iter().flatten();
    entries
        .map(|entry| {
            let request = &entry["request"];
            let part = |name: &str| request[name].as_str().unwrap_or_default().to_owned();
            format!("{} {}", part("method"), part("urlPath"))
        })
        .collect()
}

#[test]
fn the_requests_a_mock_received_are_given_newest_first_and_without_secrets() {
    let home = Home::new("requests");
    let file = home.write("named/first.json", &environment(FIRST, "First").to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);
    let found = client.structured("get_requests", &json!({ "uuid": FIRST }));
    assert_eq!(found, json!({ "requests": [], "matching": 0, "kept": 0 }));
    for number in 1..=11 {
        assert!(send(port, &format!("GET /other/{number}"), "", "").is_ok());
    }
    let headers = "Authorization: Bearer hush\r\nX-Api-Key: hush\r\n";
    assert!(send(port, "POST /test?page=2", headers, "sent").is_ok());

    let found = client.structured("get_requests", &json!({ "uuid": FIRST }));

    // Ten unless asked for otherwise, of all there are.
    assert_eq!(
        (&found["matching"], &found["kept"]),
        (&json!(12), &json!(12))
    );
    let asked = requests(&found);
    assert_eq!(asked.len(), 10);
    assert_eq!(&asked[..2], ["post /test", "get /other/11"]);
    let newest = &found["requests"][0];
    assert_eq!(newest["request"]["body"], "sent");
    assert_eq!(newest["request"]["query"], "page=2");
    assert_eq!(newest["response"]["statusCode"], 404);
    let text = found.to_string();
    assert!(
        text.contains("Bearer [REDACTED]") && !text.contains("hush"),
        "{text}"
    );

    let all = client.structured("get_requests", &json!({ "uuid": FIRST, "limit": 100 }));
    assert_eq!(requests(&all).len(), 12);
    let posts = client.structured("get_requests", &json!({ "uuid": FIRST, "method": "POST" }));
    assert_eq!(
        (requests(&posts), &posts["matching"]),
        (vec!["post /test".to_owned()], &json!(1))
    );
    let one = client.structured("get_requests", &json!({ "uuid": FIRST, "path": "other/3" }));
    assert_eq!(requests(&one), ["get /other/3"]);
    let none = json!({ "uuid": FIRST, "method": "post", "path": "/other/3" });
    let none = client.structured("get_requests", &none);
    assert_eq!((&none["matching"], &none["kept"]), (&json!(0), &json!(12)));

    // Without structured results, the text says the same.
    let result = client.result("get_requests", &json!({ "uuid": FIRST, "limit": 1 }));
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert_eq!(
        serde_json::from_str::<Value>(text).ok(),
        Some(result["structuredContent"].clone())
    );
    let (text, failed) = client.call("get_requests", &json!({ "uuid": SECOND }));
    assert!(failed && text.contains("No running mock server"), "{text}");
    client.close();
}

#[test]
fn only_the_newest_requests_are_kept_and_long_ones_are_cut() {
    let home = Home::new("requests-many");
    let mut mock = environment(FIRST, "First");
    mock["routes"][0]["method"] = "all".into();
    let file = home.write("named/first.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);
    for number in 1..=105 {
        assert!(send(port, &format!("GET /other/{number}"), "", "").is_ok());
    }

    let found = client.structured("get_requests", &json!({ "uuid": FIRST, "limit": 100 }));
    assert_eq!(
        (&found["matching"], &found["kept"]),
        (&json!(100), &json!(100))
    );
    assert_eq!(
        requests(&found).last().map(String::as_str),
        Some("get /other/6")
    );
    let cut = found["cut"].as_str().unwrap_or_default();
    assert!(
        cut.contains("Only the newest 100 requests are kept"),
        "{cut}"
    );

    let long = "x".repeat(60_000);
    for _ in 0..30 {
        assert!(send(port, "POST /test", "", &long).is_ok());
    }
    let result = client.result("get_requests", &json!({ "uuid": FIRST, "limit": 100 }));
    let size = result.to_string().len();
    assert!(size < 200_000, "{size}");
    let found = &result["structuredContent"];
    let newest = &found["requests"][0]["request"];
    assert_eq!(newest["truncated"], true);
    assert!(
        newest["body"]
            .as_str()
            .is_some_and(|body| body.len() < 5_000)
    );
    assert!(requests(found).len() < 100);
    let cut = found["cut"].as_str().unwrap_or_default();
    assert!(cut.contains("of the 100 asked for"), "{cut}");
    client.close();
}

#[test]
fn a_reset_mock_is_as_after_a_start() {
    let home = Home::new("reset");
    let mut mock = environment(FIRST, "First");
    mock["data"] = json!([{ "id": "list", "name": "list", "value": "[{\"id\":1}]" }]);
    mock["routes"][0]["responses"] = json!([
        { "uuid": "88b0679d-7a00-4875-8d29-e66eece1b539", "body": "one" },
        { "uuid": "99b0679d-7a00-4875-8d29-e66eece1b539", "body": "two" },
    ]);
    mock["routes"][0]["responseMode"] = "SEQUENTIAL".into();
    let items = "71ec2669-447e-4b55-a22b-2a1fda1e8da3";
    let crud = json!({
        "uuid": items, "type": "crud", "method": "", "endpoint": "items",
        "responses": [{ "uuid": "11b0679d-7a00-4875-8d29-e66eece1b539",
            "bodyType": "DATABUCKET", "databucketID": "list", "default": true }],
    });
    mock["routes"]
        .as_array_mut()
        .into_iter()
        .for_each(|routes| routes.push(crud.clone()));
    mock["rootChildren"] = json!([
        { "type": "route", "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3" },
        { "type": "route", "uuid": items },
    ]);
    let file = home.write("named/first.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);
    let body = |answer: std::io::Result<String>| {
        let answer = answer.unwrap_or_default();
        answer
            .split_once("\r\n\r\n")
            .map(|(_, body)| body.to_owned())
    };
    let seeded = body(send(port, "GET /items", "", ""));
    assert!(send(port, "DELETE /items/1", "", "").is_ok());
    assert_ne!(body(send(port, "GET /items", "", "")), seeded);
    assert_eq!(body(get(port)).as_deref(), Some("one"));
    assert_eq!(body(get(port)).as_deref(), Some("two"));

    let reset = client.structured("reset_mock", &json!({ "uuid": FIRST }));

    assert_eq!(
        reset,
        json!({ "uuid": FIRST, "name": "First", "requestsCleared": true })
    );
    let found = client.structured("get_requests", &json!({ "uuid": FIRST }));
    assert_eq!(found["kept"], 0);
    assert_eq!(body(send(port, "GET /items", "", "")), seeded);
    assert_eq!(body(get(port)).as_deref(), Some("one"));
    let (text, failed) = client.call("reset_mock", &json!({ "uuid": FIRST }));
    assert!(!failed && text.contains("requests were cleared"), "{text}");
    let (text, failed) = client.call("reset_mock", &json!({ "uuid": SECOND }));
    assert!(failed && text.contains("No running mock server"), "{text}");
    // The Admin API is off.
    let admin = send(port, "GET /mockoon-admin/logs", "", "");
    assert!(admin.is_ok_and(|answer| answer.starts_with("HTTP/1.1 404")));
    client.close();
}

#[test]
fn a_client_initializes_and_sees_the_tools() {
    let home = Home::new("initialize");
    let mut client = Client::new(home.command(&[]));
    for (asked, answered) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", "2025-11-25"),
    ] {
        let params = json!({
            "protocolVersion": asked,
            "capabilities": {},
            "clientInfo": { "name": "test-client", "version": "1.0.0" },
        });
        let result = client.request("initialize", &params)["result"].take();
        assert_eq!(result["protocolVersion"], answered);
        assert_eq!(result["serverInfo"]["name"], "mockaw");
        assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(result["capabilities"]["tools"].is_object());
    }
    client.send_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);

    let listed = client.request("tools/list", &json!({}));
    let tools = listed["result"]["tools"].as_array().cloned();
    let names: Vec<_> = tools.iter().flatten().map(|t| t["name"].clone()).collect();
    assert_eq!(
        names,
        [
            "list_mocks",
            "start_mock",
            "list_running_mocks",
            "stop_mock",
            "get_mock",
            "get_requests",
            "reset_mock"
        ]
    );
    let start = &listed["result"]["tools"][1]["inputSchema"];
    assert_eq!(start["type"], "object");
    assert_eq!(start["required"], json!(["data"]));
    assert_eq!(start["properties"]["data"]["type"], "string");
    assert_eq!(start["properties"]["port"]["type"], "integer");
    assert_eq!(
        client.request("ping", &json!({}))["result"]["resultType"],
        "complete"
    );
    assert_eq!(client.close(), "");
}

#[test]
fn a_client_of_the_stateless_protocol_needs_no_handshake() {
    let home = Home::new("stateless");
    let mut client = Client::new(home.command(&[]));
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientCapabilities": {},
    });

    let found = client.request("server/discover", &json!({ "_meta": meta }))["result"].take();
    assert_eq!(found["resultType"], "complete");
    assert_eq!(found["supportedVersions"][0], MODERN);
    assert!(found["capabilities"]["tools"].is_object());
    assert_eq!(
        found["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "mockaw"
    );
    assert!(found["ttlMs"].is_u64());
    assert!(found["cacheScope"].is_string());

    let tools = client.request("tools/list", &json!({ "_meta": meta }))["result"].take();
    assert!(tools["ttlMs"].is_u64());
    assert!(tools["cacheScope"].is_string());
    let params = json!({ "name": "list_running_mocks", "arguments": {}, "_meta": meta });
    let called = client.request("tools/call", &params)["result"].take();
    assert_eq!(called["resultType"], "complete");

    let old = json!({ "_meta": {
        "io.modelcontextprotocol/protocolVersion": "1900-01-01",
        "io.modelcontextprotocol/clientCapabilities": {},
    } });
    let error = client.request("tools/list", &old)["error"].take();
    assert_eq!(error["code"], -32022);
    assert_eq!(error["data"]["requested"], "1900-01-01");
    assert_eq!(error["data"]["supported"][0], MODERN);

    let incomplete = json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": MODERN } });
    let error = client.request("tools/list", &incomplete)["error"].take();
    assert_eq!(error["code"], -32602);
    client.close();
}

#[test]
fn messages_that_cannot_be_served_are_answered_with_errors_or_ignored() {
    let home = Home::new("errors");
    let mut client = Client::new(home.command(&[]));

    for (line, code) in [
        ("{not json", -32700),
        ("42", -32600),
        ("[]", -32600),
        (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":7}"#, -32600),
    ] {
        client.send_line(line);
        assert_eq!(client.receive()["error"]["code"], code, "{line}");
    }
    let unknown = client.request("resources/list", &json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
    let params = json!({ "name": "remove_everything", "arguments": {} });
    let unknown = client.request("tools/call", &params);
    assert_eq!(unknown["error"]["code"], -32602);
    let (text, failed) = client.call("start_mock", &json!({ "port": 70_000 }));
    assert!(failed && text.contains("Invalid arguments"), "{text}");

    // Notifications and answers get nothing back: the next answer is the ping's.
    client.send_line(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#);
    client.send_line(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
    client.send_line("");
    client.request("ping", &json!({}));

    // A batch, which the 2025-03-26 protocol allows.
    client.send_line(
        r#"[{"jsonrpc":"2.0","id":"a","method":"ping"},{"jsonrpc":"2.0","method":"x"}]"#,
    );
    let batch = client.receive();
    assert_eq!(batch.as_array().map(Vec::len), Some(1), "{batch}");
    assert_eq!(batch[0]["id"], "a");
    client.close();
}

#[test]
fn mocks_are_listed_from_the_app_folder_and_the_named_folders() {
    let home = Home::new("list");
    let mine = home.write(
        home.app_folder().join("mine.json"),
        &environment(FIRST, "Mine").to_string(),
    );
    let named = home.write(
        "named/other.json",
        &environment(SECOND, "Other").to_string(),
    );
    home.write("named/copy.json", &environment(SECOND, "Copy").to_string());
    home.write("named/settings.json", r#"{"environments": []}"#);
    home.write("named/broken.json", "{");
    home.write(
        "named/deeper/hidden.json",
        &environment(FIRST, "Deep").to_string(),
    );
    home.write("elsewhere/no.json", &environment(FIRST, "No").to_string());

    let mut client = Client::new(home.command(&["--data-dir", "named", "missing"]));
    let listed = client.list();

    let copy = home.path("named").join("copy.json");
    assert_eq!(
        listed,
        format!(
            "- [{FIRST}] Mine (port: 3000, file: {})\n- [{SECOND}] Copy (port: 3000, file: {})",
            mine.display(),
            copy.display()
        )
    );
    assert!(!listed.contains(&named.display().to_string()));
    client.close();
}

#[test]
fn a_file_over_64_mib_is_not_listed() {
    let home = Home::new("list-large");
    let mut large = environment(FIRST, "large");
    large["routes"][0]["responses"][0]["body"] = "x".repeat(64 << 20).into();
    home.write("mocks/large.json", &large.to_string());
    home.write(
        "mocks/small.json",
        &environment(SECOND, "small").to_string(),
    );

    let list = Client::new(home.command(&["--data-dir", "mocks"])).list();

    assert!(
        list.contains("] small (") && !list.contains("] large ("),
        "{list}"
    );
}

#[test]
fn an_empty_list_names_the_folders_searched() {
    let home = Home::new("empty");
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    assert_eq!(
        client.list(),
        format!(
            "No mocks found. Searched directories: {}, {}",
            home.app_folder().display(),
            home.path("named").display()
        )
    );
    client.close();
}

#[test]
fn a_mock_is_started_listed_and_stopped() {
    let home = Home::new("start");
    let file = home.write("named/first.json", &environment(FIRST, "First").to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let (text, failed) = client.call("list_running_mocks", &json!({}));
    assert_eq!(text, "No mock servers are currently running.");
    assert!(!failed);

    let port = client.start(&file);

    assert!(get(port).is_ok_and(|answer| answer.ends_with("First")));
    // An Environment without a hostname is not offered to the network, IPv6 included.
    assert!(TcpStream::connect(("::1", port)).is_err());
    let (text, _) = client.call("list_running_mocks", &json!({}));
    assert_eq!(text, format!("- [{FIRST}] First (port: {port})"));
    let (text, failed) = client.call("start_mock", &json!({ "data": file }));
    assert_eq!(text, "Server for mock 'First' is already running.");
    assert!(failed);

    let (text, failed) = client.call("stop_mock", &json!({ "uuid": FIRST }));
    assert_eq!(text, "Mock server 'First' stopped.");
    assert!(!failed);
    assert!(get(port).is_err());
    let (text, failed) = client.call("stop_mock", &json!({ "uuid": FIRST }));
    assert_eq!(
        text,
        format!("No running mock server found with UUID '{FIRST}'.")
    );
    assert!(failed);
    assert_eq!(client.close(), "");
}

#[test]
fn a_started_mock_serves_crud_routes() {
    let home = Home::new("crud");
    let mut mock = environment(FIRST, "First");
    mock["data"] = json!([{ "id": "list", "name": "list", "value": "[1,2]" }]);
    mock["routes"][0]["type"] = "crud".into();
    mock["routes"][0]["responses"][0]["bodyType"] = "DATABUCKET".into();
    mock["routes"][0]["responses"][0]["databucketID"] = "list".into();
    let file = home.write("named/first.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let port = client.start(&file);

    assert!(get(port).is_ok_and(|answer| answer.ends_with("[1,2]")));
    assert_eq!(client.close(), "");
}

#[test]
fn mocks_stop_when_the_client_goes_away() {
    let home = Home::new("disconnect");
    let file = home.write("named/first.json", &environment(FIRST, "First").to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);
    assert!(get(port).is_ok());

    // The requests of the mock go to its log file, not to the protocol.
    client.close();

    assert!(get(port).is_err());
    let log = std::fs::read_to_string(home.path(".mockaw/logs/first.log"));
    assert!(log.is_ok_and(|log| log.contains("Transaction recorded")));
}

#[test]
fn a_mock_that_cannot_start_says_why() {
    let home = Home::new("cannot-start");
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0));
    let port = taken.as_ref().ok().and_then(|t| t.local_addr().ok());
    let port = port.map_or(0, |address| address.port());
    let file = home.write("named/first.json", &environment(FIRST, "First").to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let (text, failed) = client.call("start_mock", &json!({ "data": file, "port": port }));

    assert_eq!(
        text,
        format!("Failed to start mock server 'First': Port {port} is already in use")
    );
    assert!(failed);
    let (text, _) = client.call("list_running_mocks", &json!({}));
    assert_eq!(text, "No mock servers are currently running.");
    client.close();
}

#[test]
fn a_mock_and_an_openapi_file_can_be_inspected() {
    let home = Home::new("inspect");
    let file = home.write("named/first.json", &environment(FIRST, "First").to_string());
    let specification = home.write(
        "named/api.yaml",
        "openapi: 3.0.0\ninfo: { title: Spec, version: '1' }\n\
         paths:\n  /pets:\n    get:\n      responses:\n        '200': { description: ok }\n",
    );
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for (data, name, endpoint) in [(&file, "First", "test"), (&specification, "Spec", "pets")] {
        let (text, failed) = client.call("get_mock", &json!({ "data": data }));
        assert!(!failed, "{text}");
        let found: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(found["name"], name);
        assert_eq!(found["routes"][0]["endpoint"], endpoint);
    }
    client.close();
}

/// A Route of `environment` for `method` and `endpoint`, listed after its first.
fn add_route(environment: &mut Value, uuid: &str, method: &str, endpoint: &str) {
    let route = json!({
        "uuid": uuid, "type": "http", "method": method, "endpoint": endpoint,
        "responses": [{ "uuid": uuid, "body": endpoint }],
    });
    environment["routes"]
        .as_array_mut()
        .into_iter()
        .for_each(|all| all.push(route.clone()));
    let child = json!({ "type": "route", "uuid": uuid });
    let root = environment["rootChildren"].as_array_mut().into_iter();
    root.for_each(|all| all.push(child.clone()));
}

const FOURTH: &str = "2c3d1f43-3b7d-4a27-9d0c-6a7b0c6a1f43";
const FIFTH: &str = "3d4e1f43-3b7d-4a27-9d0c-6a7b0c6a1f43";

#[test]
fn a_mock_is_shown_without_its_passwords() {
    let home = Home::new("redacted");
    let mut mock = environment(FIRST, "First");
    mock["tlsOptions"] = json!({ "enabled": false, "passphrase": "hush-1" });
    mock["proxyHost"] = "http://someone:hush-2@hush-3@proxy.test:8080/base".into();
    let file = home.write("named/first.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for arguments in [
        json!({ "data": file }),
        json!({ "data": file, "summary": true }),
    ] {
        let result = client.result("get_mock", &arguments);
        let shown = result.to_string();
        assert!(
            !shown.contains("hush") && !shown.contains("someone"),
            "{shown}"
        );
    }
    let found = client.structured("get_mock", &json!({ "data": file }));
    let environment = &found["environment"];
    assert_eq!(environment["tlsOptions"]["passphrase"], "[REDACTED]");
    assert_eq!(
        environment["proxyHost"],
        "http://[REDACTED]@proxy.test:8080/base"
    );
    client.close();
}

#[test]
fn one_route_or_a_summary_can_be_asked_for() {
    let home = Home::new("route");
    let mut mock = environment(FIRST, "First");
    mock["endpointPrefix"] = "api".into();
    add_route(&mut mock, SECOND, "post", "users/:id");
    add_route(&mut mock, THIRD, "get", "twice");
    add_route(&mut mock, FOURTH, "get", "twice");
    let file = home.write("named/first.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for path in ["/api/users/:id", "users/:id", "/users/:id"] {
        let arguments = json!({ "data": file, "method": "POST", "path": path });
        let found = client.structured("get_mock", &arguments);
        assert_eq!(found["route"]["uuid"], SECOND, "{path}");
        assert_eq!(found["environment"], Value::Null);
    }
    let twice = json!({ "data": file, "method": "get", "path": "/api/twice" });
    let (text, failed) = client.call("get_mock", &twice);
    assert!(
        failed && text.starts_with("2 Routes are GET /api/twice"),
        "{text}"
    );
    assert!(text.contains(THIRD) && text.contains(FOURTH), "{text}");
    let chosen = json!({ "data": file, "method": "get", "path": "/api/twice", "route": FOURTH });
    let found = client.structured("get_mock", &chosen);
    assert_eq!(found["route"]["uuid"], FOURTH);
    let absent = json!({ "data": file, "method": "put", "path": "/api/test" });
    let (text, failed) = client.call("get_mock", &absent);
    assert!(
        failed && text.starts_with("No Route is PUT /api/test"),
        "{text}"
    );
    assert!(text.contains("GET /api/test"), "{text}");
    let (text, failed) = client.call("get_mock", &json!({ "data": file, "path": "/api/test" }));
    assert!(failed && text.contains("both"), "{text}");

    let found = client.structured("get_mock", &json!({ "data": file, "summary": true }));
    let summary = &found["summary"];
    assert_eq!(
        (&summary["name"], &summary["port"]),
        (&json!("First"), &json!(3000))
    );
    assert_eq!(
        summary["routes"][1],
        json!({
            "uuid": SECOND, "method": "post", "path": "/api/users/:id",
            "responses": [{ "number": 1, "status": 200, "label": "", "default": false }],
        })
    );
    client.close();
}

#[test]
fn a_mock_too_large_for_one_result_is_cut_and_says_so() {
    let home = Home::new("large");
    let mut mock = environment(FIRST, "First");
    mock["routes"][0]["responses"][0]["body"] = "x".repeat(200_000).into();
    let file = home.write("named/first.json", &mock.to_string());
    for number in 0..2000 {
        add_route(&mut mock, FIFTH, "get", &format!("generated/{number}"));
    }
    let wide = home.write("named/wide.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let result = client.result("get_mock", &json!({ "data": file }));
    let size = result.to_string().len();
    assert!(size < 200_000, "{size}");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    let shown: Value = serde_json::from_str(text).expect("JSON");
    assert_eq!(shown["routes"][0]["endpoint"], "test");
    let body = shown["routes"][0]["responses"][0]["body"]
        .as_str()
        .unwrap_or_default();
    assert!(
        body.len() < 5_000 && body.ends_with("[cut]"),
        "{}",
        body.len()
    );
    let note = result["content"][1]["text"].as_str().unwrap_or_default();
    assert!(note.contains("Long texts are cut"), "{note}");
    assert_eq!(result["structuredContent"]["cut"], note);
    let one = json!({ "data": file, "method": "get", "path": "/test" });
    assert!(client.structured("get_mock", &one)["cut"].is_string());

    let found = client.structured("get_mock", &json!({ "data": wide }));
    assert_eq!(found["environment"], Value::Null);
    let listed = found["summary"]["routes"].as_array().map_or(0, Vec::len);
    assert!(listed > 0 && listed < 2001, "{listed}");
    let note = found["cut"].as_str().unwrap_or_default();
    assert!(note.contains("of the 2001 Routes"), "{note}");
    assert!(found.to_string().len() < 100_000);
    client.close();
}

/// Every way to name `secret` must be refused, with the words used for a file that is not there.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_refused(client: &mut Client, data: &Path) {
    for tool in ["start_mock", "get_mock"] {
        let (text, failed) = client.call(tool, &json!({ "data": data, "port": 0 }));
        assert!(failed, "{tool} {}: {text}", data.display());
        let (_, reason) = text
            .split_once(&format!("could not load file {}: ", data.display()))
            .expect("the file is named");
        assert!(
            reason.starts_with("it is not a file in the allowed folders"),
            "{text}"
        );
        assert!(!text.contains("Secret"), "{text}");
    }
}

#[test]
fn files_outside_the_allowed_folders_are_not_read() {
    let home = Home::new("outside");
    let secret = home.write("secret.json", &environment(FIRST, "Secret").to_string());
    // A folder whose name starts like an allowed one.
    let beside = home.write(
        "named-not/s.json",
        &environment(FIRST, "Secret").to_string(),
    );
    home.write("named/sub/x.json", "{}");
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for data in [
        secret,
        beside,
        home.path("named/../secret.json"),
        home.path("named/sub/../../secret.json"),
        PathBuf::from("secret.json"),
        home.path("named/absent.json"),
        home.path("absent.json"),
        home.path("named"),
        PathBuf::from("http://127.0.0.1:9/data.json"),
    ] {
        assert_refused(&mut client, &data);
    }
    assert_eq!(
        client.list().split_once(':').map(|(start, _)| start),
        Some("No mocks found. Searched directories")
    );
    client.close();
}

#[cfg(unix)]
#[test]
fn links_and_special_files_do_not_lead_out_of_the_allowed_folders() {
    use std::os::unix::fs::symlink;

    let home = Home::new("links");
    let secret = home.write(
        "outside/secret.json",
        &environment(FIRST, "Secret").to_string(),
    );
    home.write("real/ok.json", &environment(SECOND, "Fine").to_string());
    // A named folder may itself be a link.
    assert!(symlink(home.path("real"), home.path("named")).is_ok());
    assert!(symlink(&secret, home.path("real/link.json")).is_ok());
    assert!(symlink(home.path("outside"), home.path("real/folder")).is_ok());
    let fifo = home.path("real/pipe.json");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .is_ok_and(|s| s.success())
    );
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for data in [
        home.path("named/link.json"),
        home.path("named/folder/secret.json"),
        // `..` after a link goes up from where the link leads.
        home.path("named/folder/../secret.json"),
        fifo,
    ] {
        assert_refused(&mut client, &data);
    }
    let listed = client.list();
    assert!(
        listed.contains("Fine") && !listed.contains("Secret"),
        "{listed}"
    );
    client.close();
}

#[test]
fn a_mock_cannot_name_files_outside_the_allowed_folders() {
    let home = Home::new("references");
    home.write("secret.txt", "Secret");
    let mut tls = environment(FIRST, "Tls");
    tls["tlsOptions"] = json!({
        "enabled": true, "type": "CERT",
        "certPath": "../secret.txt", "keyPath": "../secret.txt",
        "pfxPath": "", "caPath": "", "passphrase": "",
    });
    let tls = home.write("named/tls.json", &tls.to_string());
    home.write("named/inside.txt", "Inside");
    // A file body, which the server never fills from outside.
    let mut inside = environment(THIRD, "Inside");
    inside["routes"][0]["responses"][0]["bodyType"] = "FILE".into();
    inside["routes"][0]["responses"][0]["filePath"] = "inside.txt".into();
    let inside = home.write("named/inside.json", &inside.to_string());
    let mut body = environment(SECOND, "Body");
    body["routes"][0]["responses"][0]["bodyType"] = "FILE".into();
    body["routes"][0]["responses"][0]["filePath"] = "../secret.txt".into();
    let body = home.write("named/body.json", &body.to_string());
    home.write("secret.json", r#"{"type": "string", "example": "Secret"}"#);
    let specification = home.write(
        "named/api.json",
        r#"{"openapi": "3.0.0", "info": {"title": "Spec", "version": "1"}, "paths": {"/pets": {
            "get": {"responses": {"200": {"description": "ok", "content": {"application/json":
            {"schema": {"$ref": "../secret.json"}}}}}}}}}}"#,
    );
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let (text, failed) = client.call("start_mock", &json!({ "data": tls, "port": 0 }));
    assert!(failed, "{text}");
    assert!(text.contains("outside the allowed folders"), "{text}");
    let port = client.start(&body);
    let answer = get(port);
    assert!(
        answer
            .as_ref()
            .is_ok_and(|answer| !answer.contains("Secret")
                && answer.contains("outside the allowed folders")),
        "{answer:?}"
    );
    let port = client.start(&inside);
    let answer = get(port);
    assert!(
        answer
            .as_ref()
            .is_ok_and(|answer| answer.ends_with("Inside")),
        "{answer:?}"
    );
    let (text, _) = client.call("get_mock", &json!({ "data": specification }));
    assert!(!text.contains("Secret"), "{text}");
    client.close();
}
