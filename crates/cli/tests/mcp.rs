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
        // By its parts, so that Windows gets no `/`.
        self.0.join(file).components().collect()
    }

    /// Writes a file, making its folders.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn write(&self, file: impl AsRef<Path>, content: &str) -> PathBuf {
        let path: PathBuf = self.0.join(file).components().collect();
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
        let schema = schema.unwrap_or(&Value::Null);
        assert_eq!(conforms(schema, &structured, tool), Ok(()));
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
fn conforms(schema: &Value, value: &Value, at: &str) -> Result<(), String> {
    let kinds = schema["type"].as_array().map_or_else(
        || vec![schema["type"].clone()],
        |kinds| kinds.iter().map(Value::clone).collect(),
    );
    let fits = kinds.iter().any(|kind| match kind.as_str() {
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("string") => value.is_string(),
        // JSON Schema counts 1.0 as an integer.
        Some("integer") => value.as_f64().is_some_and(|number| number.fract() == 0.0),
        Some("boolean") => value.is_boolean(),
        Some("number") => value.is_number(),
        _ => false,
    });
    let number = value.as_f64();
    let beyond = |limit: &str, over: fn(&f64, &f64) -> bool| {
        let limit = schema[limit].as_f64();
        number
            .zip(limit)
            .is_some_and(|(one, limit)| over(&one, &limit))
    };
    if !fits || beyond("minimum", f64::lt) || beyond("maximum", f64::gt) {
        return Err(format!("{at}: {value} is not as {schema}"));
    }
    for name in schema["required"].as_array().into_iter().flatten() {
        let name = name.as_str().unwrap_or_default();
        if value.get(name).is_none() {
            return Err(format!("{at}: no {name} in {value}"));
        }
    }
    if let (Some(properties), Some(object)) = (schema["properties"].as_object(), value.as_object())
    {
        for (name, value) in object {
            let property = properties.get(name).unwrap_or(&Value::Null);
            conforms(property, value, &format!("{at}.{name}"))?;
        }
    }
    let mut items = value.as_array().into_iter().flatten();
    items.try_for_each(|item| conforms(&schema["items"], item, at))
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
        ("set_response", hints(false, true, true, false)),
        ("create_mock", hints(false, false, true, false)),
        ("get_guide", hints(true, false, true, false)),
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
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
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
fn callbacks_do_not_push_received_requests_out() {
    let home = Home::new("requests-callbacks");
    let mut mock = environment(FIRST, "First");
    mock["callbacks"] = json!([{
        "uuid": THIRD, "id": "abcd", "name": "nowhere", "documentation": "", "method": "post",
        "uri": "http://127.0.0.1:1/", "headers": [], "bodyType": "INLINE", "body": "",
        "databucketID": "", "filePath": "", "sendFileAsBody": false,
    }]);
    mock["routes"][0]["method"] = "all".into();
    mock["routes"][0]["responses"][0]["callbacks"] = json!([{ "uuid": THIRD, "latency": 0 }]);
    let file = home.write("named/first.json", &mock.to_string());
    let mut command = home.command(&["--data-dir", "named"]);
    // Each Callback fails, which is said there, and nothing reads it.
    command.stderr(Stdio::null());
    let mut client = Client::new(command);
    let port = client.start(&file);
    for number in 1..=100 {
        assert!(send(port, &format!("GET /test?n={number}"), "", "").is_ok());
    }

    let found = client.structured("get_requests", &json!({ "uuid": FIRST, "limit": 100 }));

    assert_eq!(
        (&found["matching"], &found["kept"]),
        (&json!(100), &json!(100))
    );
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
        let answer = answer.ok().unwrap_or_default();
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
            "reset_mock",
            "set_response",
            "create_mock",
            "get_guide"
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
    let described = home.write(
        "named/spec.json",
        r#"{"openapi": "3.0.0", "info": {"title": "Shop", "version": "1"}, "paths": {}}"#,
    );
    let yaml = home.write("named/spec.yaml", "openapi: 3.0.0\ninfo:\n  title: Pets\n");
    let swagger = home.write("named/old.yml", "# old\nswagger: \"2.0\"\n");
    home.write("named/pipeline.yml", "steps:\n  openapi: none\n");
    home.write(
        "named/deeper/hidden.json",
        &environment(FIRST, "Deep").to_string(),
    );
    home.write("elsewhere/no.json", &environment(FIRST, "No").to_string());

    let mut client = Client::new(home.command(&["--data-dir", "named", "missing"]));
    let listed = client.list();

    let copy = home.path("named").join("copy.json");
    let shared = "[same UUID as another file]";
    assert_eq!(
        listed,
        [
            format!("- [{FIRST}] Mine (port: 3000, file: {})", mine.display()),
            format!(
                "- [{SECOND}] Copy (port: 3000, file: {}) {shared}",
                copy.display()
            ),
            format!(
                "- OpenAPI specification: old.yml (file: {})",
                swagger.display()
            ),
            format!(
                "- [{SECOND}] Other (port: 3000, file: {}) {shared}",
                named.display()
            ),
            format!(
                "- OpenAPI specification: Shop (file: {})",
                described.display()
            ),
            format!(
                "- OpenAPI specification: spec.yaml (file: {})",
                yaml.display()
            ),
        ]
        .join("\n")
    );
    let found = client.structured("list_mocks", &json!({}));
    assert_eq!(found["mocks"][1]["sharedUuid"], true);
    assert_eq!(found["mocks"][4]["openapi"], true);
    assert_eq!(found["mocks"][4]["uuid"], Value::Null);
    client.close();
}

#[test]
fn a_file_over_64_mib_is_not_read() {
    let home = Home::new("list-large");
    let mut large = environment(FIRST, "large");
    large["routes"][0]["responses"][0]["body"] = "x".repeat(64 << 20).into();
    let large = home.write("mocks/large.json", &large.to_string());
    home.write(
        "mocks/small.json",
        &environment(SECOND, "small").to_string(),
    );
    let mut client = Client::new(home.command(&["--data-dir", "mocks"]));

    let result = client.result("list_mocks", &json!({}));

    let list = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        list.contains("] small (") && !list.contains("] large ("),
        "{list}"
    );
    let left_out = result["structuredContent"]["cut"]
        .as_str()
        .unwrap_or_default();
    assert!(
        left_out.contains("larger than 64 MiB") && left_out.contains("large.json"),
        "{left_out}"
    );
    for (tool, mut arguments) in [
        ("get_mock", json!({})),
        ("start_mock", json!({})),
        (
            "set_response",
            json!({ "method": "get", "path": "/test", "latency": 1 }),
        ),
    ] {
        arguments["data"] = json!(large);
        let (text, failed) = client.call(tool, &arguments);
        assert!(
            failed && text.contains("larger than 64 MiB"),
            "{tool}: {text}"
        );
    }
    client.close();
}

#[test]
fn the_running_mocks_fit_in_one_result() {
    let home = Home::new("running-long");
    let mut client = Client::new(home.command(&["--data-dir", "mocks"]));
    // Short enough to name a log file with.
    let mut mock = environment(FIRST, &"long ".repeat(48));
    for number in 0..200 {
        mock["uuid"] = format!("{number:08}-ef20-4d52-9749-c47d9ffc5c67").into();
        let file = home.write(format!("mocks/{number:03}.json"), &mock.to_string());
        client.start(&file);
    }

    let result = client.result("list_running_mocks", &json!({}));

    let size = result.to_string().len();
    assert!(size < 200_000, "{size}");
    let found = &result["structuredContent"];
    let listed = found["mocks"].as_array().map_or(0, Vec::len);
    assert!(listed > 100 && listed < 200, "{listed}");
    let cut = found["cut"].as_str().unwrap_or_default();
    assert!(cut.contains("of the 200 running mocks"), "{cut}");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert_eq!(text.lines().count(), listed);
    assert_eq!(result["content"][1]["text"], cut);
    client.close();
}

#[test]
fn a_started_mock_says_what_is_wrong_with_its_file() {
    let home = Home::new("start-problems");
    let mut mock = environment(FIRST, "Wrong");
    mock["routes"][0]["responses"][0]["body"] = "{{#if}".into();
    let headers: Vec<_> = (0..11)
        .map(|number| json!({ "key": format!("X-{number}"), "value": "{{data 'gone'}}" }))
        .collect();
    mock["routes"][0]["responses"][0]["headers"] = headers.into();
    let wrong = whole_environment(&home, "named/wrong.json", &mock);
    let right = whole_environment(&home, "named/right.json", &environment(SECOND, "Right"));
    let specification = home.write(
        "named/api.json",
        r#"{"openapi": "3.0.0", "info": {"title": "Spec", "version": "1"}, "paths": {}}"#,
    );
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let started = client.structured("start_mock", &json!({ "data": wrong, "port": 0 }));

    assert_eq!(started["problemCount"], 12, "{started}");
    let problems = started["problems"].as_array().map_or(0, Vec::len);
    assert_eq!(problems, 10, "{started}");
    client.call("stop_mock", &json!({ "uuid": FIRST }));
    let result = client.result("start_mock", &json!({ "data": wrong, "port": 0 }));
    let text = result["content"][2]["text"].as_str().unwrap_or_default();
    assert!(
        text.starts_with("The file has 12 problems") && text.contains("The first 10:"),
        "{text}"
    );
    assert_eq!(text.lines().count(), 11, "{text}");
    for file in [right, specification] {
        let started = client.structured("start_mock", &json!({ "data": file, "port": 0 }));
        assert_eq!(started["problemCount"], Value::Null, "{started}");
    }
    client.close();
}

#[test]
fn a_new_mock_is_made_where_it_is_allowed_and_over_nothing() {
    let home = Home::new("create");
    let kept = home.write("named/kept.json", "mine");
    home.write("elsewhere/x.json", "{}");
    let mut outside = vec![
        home.path("elsewhere/new.json"),
        home.path("named/../new.json"),
        PathBuf::from("new.json"),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        assert!(symlink(home.path("elsewhere"), home.path("named/up")).is_ok());
        assert!(symlink(home.path("gone.json"), home.path("named/dangling.json")).is_ok());
        outside.push(home.path("named/up/new.json"));
        outside.push(home.path("named/dangling.json"));
    }
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for data in &outside {
        let (text, failed) = client.call("create_mock", &json!({ "data": data, "name": "New" }));
        assert!(failed, "{}: {text}", data.display());
        assert!(!data.is_file(), "{}", data.display());
    }
    assert!(!home.path("gone.json").exists());
    for (data, why) in [
        (kept.clone(), "exists already"),
        (home.path("named/new.txt"), ".json"),
        (home.path("named/absent/new.json"), "allowed folders"),
    ] {
        let (text, failed) = client.call("create_mock", &json!({ "data": data, "name": "New" }));
        assert!(failed && text.contains(why), "{}: {text}", data.display());
    }
    assert_eq!(std::fs::read_to_string(&kept).ok().as_deref(), Some("mine"));

    let file = home.path("named/shop.json");
    let arguments = json!({ "data": file, "name": "Shop", "port": 4100 });
    let made = client.structured("create_mock", &arguments);

    assert_eq!(
        (&made["name"], &made["port"]),
        (&json!("Shop"), &json!(4100))
    );
    let saved = json_in(&file);
    assert_eq!(
        (&saved["name"], &saved["uuid"]),
        (&json!("Shop"), &made["uuid"])
    );
    let started = client.structured("start_mock", &json!({ "data": file, "port": 0 }));
    assert_eq!(started["problemCount"], Value::Null, "{started}");
    let port = started["port"].as_u64().and_then(|p| u16::try_from(p).ok());
    assert!(
        parts(send(port.unwrap_or_default(), "GET /users", "", ""))
            .0
            .contains("200")
    );
    client.close();
}

#[test]
fn the_guide_is_read_without_a_shell() {
    const SKILL: &str = include_str!("../../../skills/mockaw/SKILL.md");
    let home = Home::new("guide");
    let mut client = Client::new(home.command(&[]));

    for method in ["initialize", "server/discover"] {
        let said = client.request(method, &json!({ "protocolVersion": "2025-11-25" }));
        let instructions = said["result"]["instructions"].as_str().unwrap_or_default();
        assert!(instructions.contains("get_guide"), "{method}: {said}");
    }
    assert_eq!(client.structured("get_guide", &json!({}))["text"], SKILL);
    for topic in [
        "format",
        "rules",
        "templates",
        "data",
        "testing",
        "openapi",
        "schema",
    ] {
        let printed = home.command(&[]).get_program().to_owned();
        let printed = Command::new(printed).args(["skill", topic]).output();
        let printed = printed.map(|run| String::from_utf8_lossy(&run.stdout).into_owned());
        let (text, failed) = client.call("get_guide", &json!({ "topic": topic }));
        assert!(
            !failed && printed.is_ok_and(|printed| printed == text),
            "{topic}"
        );
    }
    let (text, failed) = client.call("get_guide", &json!({ "topic": "crud" }));
    assert!(
        failed && text.contains("there is no topic `crud`"),
        "{text}"
    );
    // What the guide does with a shell, it says which tool does.
    let section = SKILL
        .split_once("## Over MCP\n")
        .map_or("", |(_, rest)| rest);
    let section = section
        .split_once("\n## ")
        .map_or("", |(section, _)| section);
    let tools = client.request("tools/list", &json!({}))["result"]["tools"].take();
    for tool in tools.as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        assert!(section.contains(&format!("`{name}`")), "{name}: {section}");
    }
    client.close();
}

#[test]
fn a_list_too_long_for_one_result_is_cut_and_says_so() {
    let home = Home::new("list-long");
    let mut mock = environment(FIRST, &"long ".repeat(100));
    for number in 0..300 {
        mock["uuid"] = format!("{number:08}-ef20-4d52-9749-c47d9ffc5c67").into();
        home.write(format!("mocks/{number:03}.json"), &mock.to_string());
    }
    let mut client = Client::new(home.command(&["--data-dir", "mocks"]));

    let result = client.result("list_mocks", &json!({}));

    let size = result.to_string().len();
    assert!(size < 200_000, "{size}");
    let found = &result["structuredContent"];
    let listed = found["mocks"].as_array().map_or(0, Vec::len);
    assert!(listed > 0 && listed < 300, "{listed}");
    let cut = found["cut"].as_str().unwrap_or_default();
    assert!(cut.contains("of the 300 mocks"), "{cut}");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert_eq!(text.lines().count(), listed);
    assert_eq!(result["content"][1]["text"], cut);
    client.close();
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
    assert_eq!(
        text,
        format!(
            "Server for mock 'First' is already running. It was started from {} and listens on \
             port {port}.",
            file.display()
        )
    );
    assert!(failed);
    let copy = home.write("named/copy.json", &environment(FIRST, "Copy").to_string());
    let (text, failed) = client.call("start_mock", &json!({ "data": copy }));
    assert!(
        failed && text.contains("first.json and listens on port") && text.contains("same UUID"),
        "{text}"
    );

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

#[test]
fn a_tool_that_reads_a_specification_says_what_was_left_out() {
    let home = Home::new("left-out");
    let specification = home.write(
        "named/api.yaml",
        "openapi: 3.0.0\ninfo: { title: Spec, version: '1' }\n\
         paths:\n  /pets:\n    get:\n      responses:\n        '200': { description: ok }\n        \
         2XX: { description: ok }\n",
    );
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let got = client.result("get_mock", &json!({ "data": specification }));
    let started = client.result("start_mock", &json!({ "data": specification, "port": 0 }));
    let errors = client.close();

    let left_out = "status code(s) that are not a number left out";
    assert_eq!(errors.matches(left_out).count(), 2, "stderr: {errors}");
    for result in [got, started] {
        assert_ne!(result["isError"], true, "{result}");
        let said = result["structuredContent"]["warnings"][0].as_str();
        assert!(said.is_some_and(|said| said.contains(left_out)), "{result}");
        // For a client without structured results, and after what it reads from the first block.
        let text = result["content"].as_array().and_then(|all| all.last());
        let text = text.and_then(|last| last["text"].as_str());
        assert!(
            text.is_some_and(|text| text.starts_with("Warnings:\n- 1 status code(s)")),
            "{result}"
        );
    }
}

#[test]
fn a_tool_that_opens_a_file_says_what_was_replaced_in_it() {
    let home = Home::new("replaced");
    let whole = whole_environment(&home, "named/whole.json", &environment(FIRST, "First"));
    let mut mock = json_in(&whole);
    mock["port"] = "abc".into();
    mock["latency"].take();
    mock.as_object_mut()
        .expect("an object")
        .remove("proxyHost")
        .expect("there");
    let file = home.write("named/first.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let expected = json!([
        "\"latency\" must be a number, so it is now 0",
        "\"port\" must be a number, so it is now 3000",
        "1 missing value(s) replaced by the defaults",
    ]);
    for arguments in [
        json!({ "data": file }),
        json!({ "data": file, "summary": true }),
        json!({ "data": file, "method": "get", "path": "/test" }),
    ] {
        let found = client.structured("get_mock", &arguments);
        assert_eq!(found["warnings"], expected, "{arguments}");
    }
    let started = client.structured("start_mock", &json!({ "data": file, "port": 0 }));
    assert_eq!(started["warnings"], expected);
    client.call("stop_mock", &json!({ "uuid": FIRST }));

    let found = client.structured("get_mock", &json!({ "data": whole }));
    assert_eq!(found["warnings"], Value::Null);
    client.close();
}

#[test]
fn warnings_count_against_the_size_of_a_result() {
    let home = Home::new("warnings-size");
    let mut mock = environment(FIRST, "First");
    mock["routes"][0]["responses"][0]["body"] = "x".repeat(4000).into();
    let whole = whole_environment(&home, "named/whole.json", &mock);
    let mut mock = json_in(&whole);
    let response = mock["routes"][0]["responses"][0].clone();
    let responses = mock["routes"][0]["responses"].as_array_mut();
    responses.expect("a list").resize(12, response);
    // So that it is just small enough to be given whole.
    let pretty = |mock: &Value| serde_json::to_string_pretty(mock).map_or(0, |text| text.len());
    let room = (64 << 10) - pretty(&mock) - 10;
    mock["hostname"] = "h".repeat(room).into();
    let fits = home.write("named/fits.json", &mock.to_string());
    for response in 0..12 {
        mock["routes"][0]["responses"][response]["statusCode"] = "x".into();
    }
    let warned = home.write("named/warned.json", &mock.to_string());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let found = client.structured("get_mock", &json!({ "data": fits }));
    assert_eq!(found["cut"], Value::Null, "{found}");
    let found = client.structured("get_mock", &json!({ "data": warned }));
    assert_eq!(found["warnings"].as_array().map(Vec::len), Some(11));
    assert!(found["cut"].is_string());
    let size = pretty(&found["environment"]) + pretty(&found["warnings"]);
    assert!(size <= 64 << 10, "{size}");
    client.close();
}

#[test]
fn a_file_over_64_mib_is_not_read_for_a_specification_either() {
    let home = Home::new("reference-large");
    let specification = home.write(
        "named/api.json",
        r#"{"openapi": "3.0.0", "paths": {"/a": {"get": {"responses": {"200": {"content":
            {"application/json": {"schema": {"$ref": "large.json"}}}}}}}}}"#,
    );
    let large = std::fs::File::create(home.path("named/large.json"));
    large
        .and_then(|file| file.set_len((64 << 20) + 1))
        .expect("a file");
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let (text, failed) = client.call("get_mock", &json!({ "data": specification }));

    assert!(
        failed && text.contains("cannot load $ref large.json: it is larger than 64 MiB"),
        "{text}"
    );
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
const SIXTH: &str = "3d4e1f43-3b7d-4a27-9d0c-6a7b0c6a1f44";
const SEVENTH: &str = "3d4e1f43-3b7d-4a27-9d0c-6a7b0c6a1f45";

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

/// The status line, the header lines and the body of an answer.
fn parts(answer: std::io::Result<String>) -> (String, String, String) {
    let answer = answer.ok().unwrap_or_default();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or_default();
    let (status, headers) = head.split_once("\r\n").unwrap_or_default();
    (status.to_owned(), headers.to_owned(), body.to_owned())
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn json_in(file: &Path) -> Value {
    let text = std::fs::read_to_string(file).expect("reads");
    serde_json::from_str(&text).expect("JSON")
}

/// An Environment File as the app writes it, so that a write that changes nothing but what was
/// asked for can be told by comparing.
fn whole_environment(home: &Home, file: &str, mock: &Value) -> PathBuf {
    let path = home.write(file, &mock.to_string());
    let opened = mockaw_core::Environment::open(&path).map(|opened| opened.environment);
    let json = opened
        .ok()
        .and_then(|environment| environment.to_json().ok());
    home.write(file, &json.unwrap_or_default())
}

#[test]
fn a_response_is_changed_and_a_running_mock_answers_so_at_once() {
    let home = Home::new("set");
    let mut mock = environment(FIRST, "First");
    mock["mine"] = json!({ "keep": [1, 2] });
    mock["routes"][0]["note"] = "route".into();
    mock["routes"][0]["responses"][0]["note"] = "response".into();
    mock["routes"][0]["responses"][0]["headers"] =
        json!([{ "key": "X-Old", "value": "1" }, { "key": "X-Kept", "value": "2", "note": "h" }]);
    add_route(&mut mock, SECOND, "get", "other");
    let file = whole_environment(&home, "named/first.json", &mock);
    let before = json_in(&file);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);

    let done = client.structured(
        "set_response",
        &json!({
            "data": file, "method": "GET", "path": "/test",
            "status": 503, "body": "{\"down\": true}", "latency": 1,
            "headers": [{ "key": "x-kept", "value": "3" }, { "key": "Retry-After", "value": "2" }],
        }),
    );

    let response = "88b0679d-7a00-4875-8d29-e66eece1b539";
    let route = "61ec2669-447e-4b55-a22b-2a1fda1e8da3";
    assert_eq!(
        done,
        json!({
            "action": "changed",
            "route": { "uuid": route, "method": "get", "path": "/test" },
            "response": { "number": 1, "uuid": response, "status": 503 },
            "running": true,
        })
    );
    let (status, headers, body) = parts(get(port));
    let headers = headers.to_ascii_lowercase();
    assert!(status.ends_with("503 Service Unavailable"), "{status}");
    assert!(
        headers.contains("retry-after: 2") && headers.contains("x-kept: 3"),
        "{headers}"
    );
    assert!(!headers.contains("x-old"), "{headers}");
    assert_eq!(body, "{\"down\": true}");
    // Nothing else of the file changed, unknown properties included.
    let mut expected = before;
    let changed = &mut expected["routes"][0]["responses"][0];
    changed["statusCode"] = 503.into();
    changed["body"] = "{\"down\": true}".into();
    changed["latency"] = 1.into();
    changed["headers"] = json!([
        { "key": "x-kept", "value": "3", "note": "h" },
        { "key": "Retry-After", "value": "2" },
    ]);
    assert_eq!(json_in(&file), expected);
    client.close();
}

#[test]
fn a_route_that_is_not_there_is_added() {
    let home = Home::new("add");
    let mut mock = environment(FIRST, "First");
    mock["endpointPrefix"] = "api".into();
    add_route(&mut mock, SECOND, "get", "users/:id");
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);

    let mut arguments = json!({
        "data": file, "method": "post", "path": "/api/users", "status": 201, "body": "made",
    });
    // A Route is only added when that is asked for, so that a mistyped one is not made.
    let before = std::fs::read(&file).ok();
    let (text, failed) = client.call("set_response", &arguments);
    assert!(
        failed && text.starts_with("No Route is POST /api/users. The closest Routes are: "),
        "{text}"
    );
    assert!(
        text.contains("are: GET /api/users/:id, GET /api/test.") && text.contains("`add: true`"),
        "{text}"
    );
    assert_eq!(std::fs::read(&file).ok(), before);
    arguments["add"] = true.into();
    let done = client.structured("set_response", &arguments);

    assert_eq!(done["action"], "added");
    assert_eq!(done["route"]["path"], "/api/users");
    assert_eq!(done["note"], Value::Null);
    let (status, _, body) = parts(send(port, "POST /api/users", "", ""));
    assert!(
        status.ends_with("201 Created") && body == "made",
        "{status} {body}"
    );
    let saved = json_in(&file);
    let added = &saved["routes"][2];
    assert_eq!(added["endpoint"], "users");
    assert_eq!(saved["rootChildren"][2]["uuid"], added["uuid"]);
    let problems = mockaw_core::check(&saved.to_string());
    assert!(problems.is_ok_and(|problems| problems.is_empty()));
    // It is there now, so asking to add it again changes nothing.
    let (text, failed) = client.call("set_response", &arguments);
    assert!(
        failed && text.contains("already") && text.contains("nothing was changed"),
        "{text}"
    );
    assert_eq!(json_in(&file), saved);
    // Without `add` it changes the same Response.
    arguments["add"] = false.into();
    let again = client.structured("set_response", &arguments);
    assert_eq!(again["action"], "changed");
    assert_eq!(json_in(&file), saved);

    // A Route listed earlier answers this path, so the new one never does.
    let shadowed = json!({
        "data": file, "method": "get", "path": "users/me", "body": "me", "add": true,
    });
    let done = client.structured("set_response", &shadowed);
    let note = done["note"].as_str().unwrap_or_default();
    assert!(
        note.contains("GET /api/users/:id, answers requests to this path first"),
        "{note}"
    );
    client.close();
}

#[test]
fn an_earlier_route_that_takes_a_method_of_a_crud_route_is_named() {
    let home = Home::new("shadow-crud");
    let mut mock = environment(FIRST, "First");
    add_route(&mut mock, SECOND, "delete", "items/:id");
    add_route(&mut mock, SIXTH, "all", "rules/:id?");
    mock["routes"][2]["responseMode"] = "FALLBACK".into();
    mock["routes"][2]["responses"][0]["rules"] =
        json!([{ "target": "query", "modifier": "a", "value": "1" }]);
    for (uuid, endpoint) in [
        (THIRD, "test"),
        (FOURTH, "items"),
        (FIFTH, "other"),
        (SEVENTH, "rules"),
    ] {
        add_route(&mut mock, uuid, "get", endpoint);
        let at = mock["routes"].as_array().map_or(0, Vec::len) - 1;
        mock["routes"][at]["type"] = "crud".into();
        mock["routes"][at]["method"] = "".into();
    }
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for (path, first) in [
        ("/test", Some("GET /test")),
        ("/items", Some("DELETE /items/:id")),
        ("/other", None),
        ("/rules", Some("ALL /rules/:id?")),
    ] {
        let arguments = json!({ "data": file, "method": "crud", "path": path, "latency": 1 });
        let done = client.structured("set_response", &arguments);
        let expected = first.map(|first| {
            format!("An earlier Route, {first}, may answer requests to this path first.")
        });
        assert_eq!(done["note"].as_str(), expected.as_deref(), "{path}");
    }
    client.close();
}

#[test]
fn a_route_that_earlier_ones_take_together_is_said_to_be_never_reached() {
    let home = Home::new("shadow-together");
    let mut mock = environment(FIRST, "First");
    add_route(&mut mock, SECOND, "get", "both/:x");
    mock["routes"][1]["responseMode"] = "FALLBACK".into();
    mock["routes"][1]["responses"][0]["rules"] =
        json!([{ "target": "query", "modifier": "a", "value": "1" }]);
    add_route(&mut mock, THIRD, "get", "both/:y");
    add_route(&mut mock, FOURTH, "get", "both/me");
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let arguments = json!({ "data": file, "method": "get", "path": "/both/me", "latency": 1 });
    let done = client.structured("set_response", &arguments);

    assert_eq!(
        done["note"],
        "An earlier Route, GET /both/:x, may answer requests to this path first. Earlier Routes \
         take all of them, so this Route is never reached."
    );
    client.close();
}

#[test]
fn a_choice_that_is_not_made_is_not_guessed() {
    let home = Home::new("choose");
    let mut mock = environment(FIRST, "First");
    mock["routes"][0]["responses"] = json!([
        { "uuid": SECOND, "label": "fine", "default": true },
        { "uuid": THIRD, "label": "broken", "statusCode": 500 },
    ]);
    add_route(&mut mock, FOURTH, "get", "twice");
    add_route(&mut mock, FIFTH, "get", "twice");
    let file = whole_environment(&home, "named/first.json", &mock);
    let before = std::fs::read(&file).ok();
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let set = |more: Value| {
        let mut arguments = json!({ "data": file, "method": "get", "path": "/test", "latency": 5 });
        for (name, value) in more.as_object().into_iter().flatten() {
            arguments[name] = value.clone();
        }
        arguments
    };

    let (text, failed) = client.call("set_response", &set(json!({})));
    assert!(failed && text.contains("2 Responses"), "{text}");
    assert!(
        text.contains("1: status 200, label \"fine\", default"),
        "{text}"
    );
    assert!(text.contains("2: status 500, label \"broken\""), "{text}");
    let (text, failed) = client.call("set_response", &set(json!({ "response": 3 })));
    assert!(failed && text.contains("2 Responses"), "{text}");
    let (text, failed) = client.call("set_response", &set(json!({ "path": "/twice" })));
    assert!(
        failed && text.starts_with("2 Routes are GET /twice"),
        "{text}"
    );
    assert!(text.contains(FOURTH) && text.contains(FIFTH), "{text}");
    assert_eq!(std::fs::read(&file).ok(), before);

    for (chosen, number) in [
        (json!(2), 1),
        (json!("fine"), 0),
        (json!(THIRD), 1),
        (json!("1"), 0),
    ] {
        let done = client.structured("set_response", &set(json!({ "response": chosen })));
        assert_eq!(done["response"]["number"], number + 1, "{chosen}");
        assert_eq!(
            json_in(&file)["routes"][0]["responses"][number]["latency"],
            5
        );
    }
    let done = client.structured(
        "set_response",
        &set(json!({ "path": "/twice", "route": FIFTH })),
    );
    assert_eq!(done["route"]["uuid"], FIFTH);
    assert_eq!(json_in(&file)["routes"][2]["responses"][0]["latency"], 5);
    client.close();
}

/// Asks `set_response` for changes that it must refuse, saying why, and leave the file as it was.
fn refuses(client: &mut Client, file: &Path, cases: &[(&str, &str, Value, &str)]) {
    let before = std::fs::read(file).ok();
    for (method, path, change, why) in cases {
        let mut arguments = json!({ "data": file, "method": method, "path": path });
        for (name, value) in change.as_object().into_iter().flatten() {
            arguments[name] = value.clone();
        }
        let (text, failed) = client.call("set_response", &arguments);
        assert!(failed && text.contains(why), "{arguments}: {text}");
        assert_eq!(std::fs::read(file).ok(), before, "{arguments}");
    }
}

#[test]
fn a_status_or_header_that_cannot_be_sent_is_not_saved() {
    let home = Home::new("unsendable");
    let mut mock = environment(FIRST, "First");
    add_route(&mut mock, SECOND, "get", "ok");
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let cases = [
        ("get", "/ok", json!({ "status": 42 }), "status 42"),
        // hyper cannot send these.
        ("get", "/ok", json!({ "status": 101 }), "status 101"),
        ("get", "/ok", json!({ "status": 1000 }), "status 1000"),
        (
            "get",
            "/ok",
            json!({ "headers": [{ "key": "A B", "value": "1" }] }),
            "header",
        ),
        (
            "get",
            "/ok",
            json!({ "headers": [{ "key": "A", "value": "1\r\nB: 2" }] }),
            "header",
        ),
        (
            "get",
            "/ok",
            json!({ "headers": [{ "key": "X@Bad", "value": "1" }] }),
            "header",
        ),
        (
            "get",
            "/ok",
            json!({ "headers": [{ "key": "X-Euro", "value": "1 \u{20ac}" }] }),
            "header",
        ),
        (
            "get",
            "/ok",
            json!({ "headers": [{ "key": "X-Empty", "value": "" }] }),
            "header",
        ),
    ];
    refuses(&mut client, &file, &cases);
    client.close();
}

/// A file may hold what cannot be sent. That does not stop another change, nor giving it again.
#[test]
fn a_status_or_header_that_could_not_be_sent_before_may_stay() {
    let home = Home::new("unsent");
    let mut mock = environment(FIRST, "First");
    let headers = json!([
        { "key": "A B", "value": "1" }, { "key": "X-Empty", "value": "" },
        { "key": "", "value": "" },
    ]);
    mock["routes"][0]["responses"][0]["statusCode"] = 101.into();
    mock["routes"][0]["responses"][0]["headers"] = headers.clone();
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for change in [json!({ "latency": 1 }), json!({ "headers": headers })] {
        let mut arguments = json!({ "data": file, "method": "get", "path": "/test" });
        for (name, value) in change.as_object().into_iter().flatten() {
            arguments[name] = value.clone();
        }
        client.structured("set_response", &arguments);
    }
    let more =
        json!({ "headers": [{ "key": "A B", "value": "1" }, { "key": "C D", "value": "1" }] });
    refuses(&mut client, &file, &[("get", "/test", more, "C D")]);
    client.close();
}

#[test]
fn a_change_that_cannot_be_served_is_not_saved() {
    let home = Home::new("invalid");
    let mut mock = environment(FIRST, "First");
    mock["routes"][0]["type"] = "crud".into();
    mock["routes"][0]["method"] = "".into();
    mock["routes"][0]["responses"][0]["default"] = true.into();
    add_route(&mut mock, SECOND, "get", "ok");
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let cases = [
        ("get", "/ok", json!({}), "at least one"),
        ("fetch", "/new", json!({ "add": true }), "not a method"),
        ("crud", "/new", json!({ "add": true }), "not a method"),
        ("get", "/a)(", json!({ "add": true }), "cannot be served"),
        ("get", "/ok", json!({ "body": "{{#if}" }), "Template"),
        ("crud", "/test", json!({ "body": "x" }), "Data Bucket"),
        (
            "get",
            "/ok",
            json!({ "response": "absent", "latency": 1 }),
            "1 Response",
        ),
        (
            "get",
            "/new",
            json!({ "response": 1 }),
            "No Route is GET /new",
        ),
    ];
    refuses(&mut client, &file, &cases);
    // A CRUD Route's headers can change.
    let arguments = json!({ "data": file, "method": "crud", "path": "/test", "latency": 1 });
    client.structured("set_response", &arguments);
    client.close();
}

#[test]
fn only_problems_that_a_change_adds_are_refused() {
    let home = Home::new("strict");
    let mut mock = environment(FIRST, "First");
    // What `validate --strict` reports of the file as it is.
    mock["routes"][0]["responses"][0]["body"] = "{{data 'gone'}}".into();
    mock["routes"][0]["responses"][0]["headers"] =
        json!([{ "key": "X-Data", "value": "{{data 'gone'}}" }]);
    add_route(&mut mock, SECOND, "get", "broken");
    mock["routes"][1]["responses"][0]["body"] = "{{#if}".into();
    add_route(&mut mock, THIRD, "get", "search?q=1");
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    // The header that was wrong before, moved down by a new one.
    let moved = json!([
        { "key": "X-New", "value": "1" },
        { "key": "X-Data", "value": "{{data 'gone'}}" },
    ]);

    for change in [
        json!({ "latency": 1 }),
        json!({ "headers": moved }),
        // It still reads what is not there, as it did.
        json!({ "body": "[{{data 'gone'}}]" }),
    ] {
        let mut arguments = json!({ "data": file, "method": "get", "path": "/test" });
        for (name, value) in change.as_object().into_iter().flatten() {
            arguments[name] = value.clone();
        }
        client.structured("set_response", &arguments);
    }
    let again = json!([
        { "key": "X-Data", "value": "{{data 'gone'}}" },
        { "key": "X-More", "value": "{{data 'gone'}}" },
    ]);
    let cases = [
        (
            "get",
            "/test",
            json!({ "body": "{{data 'other'}}" }),
            "Data Bucket \"other\"",
        ),
        (
            "get",
            "/test",
            json!({ "body": "{{#if}" }),
            "not a Template",
        ),
        // Another text that cannot be read in the place of one.
        (
            "get",
            "/broken",
            json!({ "body": "a {{#if}" }),
            "not a Template",
        ),
        // The same mistake in one more place is one more problem.
        ("get", "/test", json!({ "headers": again }), "headers[1]"),
        (
            "get",
            "/new?x=1",
            json!({ "add": true }),
            "starts no query string",
        ),
    ];
    refuses(&mut client, &file, &cases);
    client.close();
}

#[test]
fn start_mock_and_set_response_give_what_strict_has_come_to_report() {
    let home = Home::new("newer");
    let mut mock = environment(FIRST, "First");
    mock["routes"][0]["responses"][0]["body"] = "{{bodyy 'x'}}".into();
    mock["data"] = json!([{
        "uuid": THIRD, "id": "abcd", "name": "users", "documentation": "",
        "value": "[{\"id\":1,}]",
    }]);
    add_route(&mut mock, SECOND, "get", "items/{id}");
    add_route(&mut mock, FOURTH, "get", "typo");
    mock["routes"][2]["responses"][0]["body"] = "{{data 'usres'}}".into();
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    let started = client.structured("start_mock", &json!({ "data": file, "port": 0 }));

    let problems = started["problems"].to_string();
    for told in [
        "calls \\\"bodyy\\\", which is not a helper; did you mean \\\"body\\\"?",
        "starts like JSON but does not parse",
        "did you mean \\\":id\\\"?",
        "\\\"usres\\\", which does not exist; did you mean \\\"users\\\"?",
    ] {
        assert!(problems.contains(told), "{told}: {problems}");
    }
    // The call that was wrong before is still there.
    let kept = json!({ "data": file, "method": "get", "path": "/test", "body": "[{{bodyy 'x'}}]" });
    client.structured("set_response", &kept);
    let more = "{{bodyy 'x'}}{{lowercas 'a'}}";
    let cases = [
        (
            "get",
            "/test",
            json!({ "body": more }),
            "did you mean \"lowercase\"?",
        ),
        (
            "get",
            "/things/{id}",
            json!({ "add": true }),
            "did you mean \":id\"?",
        ),
    ];
    refuses(&mut client, &file, &cases);
    // Written after the file was opened, which would have replaced it.
    let mut twice = json_in(&file);
    twice["routes"][2]["uuid"] = twice["routes"][1]["uuid"].clone();
    let twice = home.write("named/twice.json", &twice.to_string());
    client.call("stop_mock", &json!({ "uuid": FIRST }));
    let started = client.structured("start_mock", &json!({ "data": twice, "port": 0 }));
    let problems = started["problems"].to_string();
    assert!(problems.contains("which is used already"), "{problems}");
    client.close();
}

#[test]
fn a_file_that_changed_since_it_was_read_is_not_overwritten() {
    let home = Home::new("changed");
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);
    let arguments = json!({ "data": file, "method": "get", "path": "/test", "body": "mine" });
    // As the app would, between two calls.
    let edit_by_hand = |name: &str| {
        let mut saved = json_in(&file);
        saved["name"] = name.into();
        std::fs::write(&file, saved.to_string()).is_ok()
    };

    assert!(client.result("get_mock", &json!({ "data": file }))["isError"] != true);
    assert!(edit_by_hand("Theirs"));
    let before = std::fs::read(&file).ok();
    for _ in 0..2 {
        let (text, failed) = client.call("set_response", &arguments);
        assert!(failed && text.contains("changed on disk"), "{text}");
        assert!(text.contains("get_mock"), "{text}");
    }
    assert_eq!(std::fs::read(&file).ok(), before);
    assert!(get(port).is_ok_and(|answer| answer.ends_with("First")));

    assert!(client.result("get_mock", &json!({ "data": file }))["isError"] != true);
    client.structured("set_response", &arguments);
    assert_eq!(json_in(&file)["name"], "Theirs");
    assert!(get(port).is_ok_and(|answer| answer.ends_with("mine")));
    // Its own write does not count as a change.
    client.structured("set_response", &arguments);
    client.close();
}

#[test]
fn a_file_that_cannot_be_kept_as_it_is_is_not_written() {
    let home = Home::new("unwritable");
    // Saving would replace the latency with 0.
    let mut damaged = environment(FIRST, "Damaged");
    damaged["latency"] = "soon".into();
    let damaged = home.write("named/damaged.json", &damaged.to_string());
    let mut old = environment(SECOND, "Old");
    old["lastMigration"] = 20.into();
    let old = home.write("named/old.json", &old.to_string());
    let specification = home.write(
        "named/api.json",
        r#"{"openapi": "3.0.0", "info": {"title": "Spec", "version": "1"}, "paths": {}}"#,
    );
    let locked = whole_environment(&home, "named/locked.json", &environment(THIRD, "Locked"));
    let permissions = std::fs::metadata(&locked).map(|found| found.permissions());
    let locked_now = permissions.map(|mut permissions| {
        permissions.set_readonly(true);
        std::fs::set_permissions(&locked, permissions)
    });
    assert!(locked_now.is_ok_and(|done| done.is_ok()));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for (file, why) in [
        (&damaged, "latency"),
        (&old, "older version"),
        (&specification, "not an Environment File"),
        (&locked, "read-only"),
    ] {
        let before = std::fs::read(file).ok();
        let arguments = json!({ "data": file, "method": "get", "path": "/test", "body": "x" });
        let (text, failed) = client.call("set_response", &arguments);
        assert!(failed && text.contains(why), "{}: {text}", file.display());
        assert_eq!(std::fs::read(file).ok(), before);
    }
    client.close();
}

#[test]
fn files_outside_the_allowed_folders_are_not_written() {
    let home = Home::new("outside-write");
    let secret = whole_environment(&home, "secret.json", &environment(FIRST, "Secret"));
    home.write("named/sub/x.json", "{}");
    let mut paths = vec![
        secret.clone(),
        home.path("named/../secret.json"),
        home.path("named/sub/../../secret.json"),
        PathBuf::from("secret.json"),
        home.path("named/new.json"),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        assert!(symlink(&secret, home.path("named/link.json")).is_ok());
        assert!(symlink(&home.0, home.path("named/up")).is_ok());
        paths.push(home.path("named/link.json"));
        paths.push(home.path("named/up/secret.json"));
        paths.push(home.path("named/up/../secret.json"));
    }
    let before = std::fs::read(&secret).ok();
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    for data in paths {
        let arguments = json!({ "data": data, "method": "get", "path": "/test", "body": "x" });
        let (text, failed) = client.call("set_response", &arguments);
        assert!(failed, "{}: {text}", data.display());
        assert!(
            text.contains("it is not a file in the allowed folders"),
            "{text}"
        );
    }
    assert_eq!(std::fs::read(&secret).ok(), before);
    assert!(!home.path("named/new.json").exists());
    client.close();
}

#[test]
fn an_assistant_works_on_a_mock_until_it_answers_as_wanted() {
    let home = Home::new("loop");
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let meta = json!({
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": { "name": "test-client", "version": "1" },
    });
    client.request("initialize", &meta);
    client.send_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);

    let found = client.structured("list_mocks", &json!({}));
    let data = found["mocks"][0]["file"].clone();
    let started = client.structured("start_mock", &json!({ "data": data, "port": 0 }));
    let port = started["port"].as_u64().and_then(|p| u16::try_from(p).ok());
    let port = port.unwrap_or_default();
    // What is tested asks for a user, which the mock does not have yet.
    assert!(parts(send(port, "GET /users/7", "", "")).0.contains("404"));
    let asked = client.structured("get_requests", &json!({ "uuid": started["uuid"] }));
    let missing = &asked["requests"][0]["request"];
    assert_eq!(missing["urlPath"], "/users/7");
    let reset = client.structured("reset_mock", &json!({ "uuid": started["uuid"] }));
    assert_eq!(reset["requestsCleared"], true);
    let mock = client.structured("get_mock", &json!({ "data": file, "summary": true }));
    assert_eq!(mock["summary"]["routes"][0]["path"], "/test");
    let change = json!({
        "data": data, "method": missing["method"], "path": "/users/:id", "add": true,
        "body": "{\"id\": {{urlParam 'id'}} }",
    });
    client.structured("set_response", &change);

    assert_eq!(parts(send(port, "GET /users/7", "", "")).2, "{\"id\": 7 }");
    let asked = client.structured("get_requests", &json!({ "uuid": started["uuid"] }));
    assert_eq!(
        (
            &asked["kept"],
            &asked["requests"][0]["response"]["statusCode"]
        ),
        (&json!(1), &json!(200))
    );
    client.structured("stop_mock", &json!({ "uuid": started["uuid"] }));
    assert_eq!(client.close(), "");
}

/// Every way to name `secret` must be refused, with the words used for a file that is not there.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_refused(client: &mut Client, data: &Path) {
    for tool in ["start_mock", "get_mock"] {
        let (text, failed) = client.call(tool, &json!({ "data": data }));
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

#[test]
fn a_misspelled_argument_is_refused_by_every_tool() {
    let home = Home::new("misspelled");
    let first = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let second = whole_environment(&home, "named/second.json", &environment(SECOND, "Second"));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    client.start(&first);
    let created = home.path("named/new.json");
    let mut accepted = Vec::new();

    for (tool, mut arguments) in [
        ("list_mocks", json!({})),
        ("list_running_mocks", json!({})),
        ("get_guide", json!({})),
        ("create_mock", json!({ "data": created, "name": "New" })),
        ("get_mock", json!({ "data": second })),
        (
            "set_response",
            json!({ "data": second, "method": "get", "path": "/test", "status": 201 }),
        ),
        ("start_mock", json!({ "data": second, "port": 0 })),
        ("get_requests", json!({ "uuid": FIRST })),
        ("reset_mock", json!({ "uuid": FIRST })),
        ("stop_mock", json!({ "uuid": FIRST })),
    ] {
        arguments["lattency"] = 500.into();
        let (text, failed) = client.call(tool, &arguments);
        if !(failed && text.contains("lattency")) {
            accepted.push(format!(
                "{tool}: failed={failed} {:.60}",
                text.replace('\n', " ")
            ));
        }
    }
    let header = json!({ "data": second, "method": "get", "path": "/test",
        "headers": [{ "key": "A", "value": "1", "vlaue": "2" }] });
    let (text, failed) = client.call("set_response", &header);
    if !(failed && text.contains("vlaue")) {
        accepted.push(format!(
            "set_response header item: failed={failed} {text:.60}"
        ));
    }
    assert!(accepted.is_empty(), "{}", accepted.join("\n"));
    assert!(!created.exists());
}

/// Values of every kind, and those next to a limit of an argument.
fn samples() -> Vec<Value> {
    let header = |header: Value| json!([header]);
    vec![
        json!(null),
        json!(true),
        json!(-1),
        json!(0),
        json!(1),
        json!(-1.0),
        json!(-0.0),
        json!(0.0),
        json!(1.0),
        json!(1.5),
        json!(199),
        json!(200),
        json!(200.0),
        json!(999),
        json!(1000),
        json!(65_535),
        json!(65_536),
        json!(65_536.0),
        json!("x"),
        json!([]),
        json!({}),
        header(json!({ "key": "A", "value": "1" })),
        header(json!({ "key": "A", "value": "1", "vlaue": "2" })),
        header(json!({ "key": "A", "value": 1 })),
        header(json!({ "key": "A" })),
        header(json!(["A", "1"])),
        header(json!(null)),
    ]
}

/// The least a tool can be called with, by its schema.
fn least(input: &Value, file: &Path) -> Value {
    let known =
        json!({ "data": file, "uuid": FIRST, "name": "x", "method": "get", "path": "/test" });
    let mut arguments = json!({});
    for name in input["required"].as_array().into_iter().flatten() {
        let name = name.as_str().unwrap_or_default();
        arguments[name] = known[name].clone();
    }
    // `set_response` looks at nothing else if there is nothing to change.
    if input["properties"]["latency"].is_object() {
        arguments["latency"] = 0.into();
    }
    arguments
}

/// The arguments without each optional one that is null. The tools take null as "not given" on
/// purpose, as many clients send it, and the schemas do not advertise it: the one known gap between
/// what a schema allows and what its tool accepts.
fn without_nulls(input: &Value, arguments: &Value) -> Value {
    let mut arguments = arguments.clone();
    if let Some(given) = arguments.as_object_mut() {
        let required = input["required"].as_array();
        let optional = |name: &str| {
            let known = input["properties"].get(name).is_some();
            known && required.is_none_or(|all| all.iter().all(|one| one != name))
        };
        given.retain(|name, value| !(value.is_null() && optional(name)));
    }
    arguments
}

#[test]
fn every_tool_accepts_what_its_schema_allows_and_nothing_else() {
    let home = Home::new("types");
    let mut mock = environment(FIRST, "First");
    mock["port"] = 0.into();
    let file = whole_environment(&home, "named/first.json", &mock);
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let tools = client.request("tools/list", &json!({}))["result"]["tools"].take();
    let mut faults = Vec::new();
    for tool in tools.as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        let input = &tool["inputSchema"];
        assert_eq!(input["additionalProperties"], false, "{name}");
        let least = least(input, &file);
        let mut cases = vec![least.clone(), json!("x"), json!(["x"]), json!([])];
        for required in least.as_object().into_iter().flat_map(|least| least.keys()) {
            let mut arguments = least.clone();
            arguments.as_object_mut().map(|one| one.remove(required));
            cases.push(arguments);
        }
        let properties = input["properties"].as_object().into_iter().flatten();
        for property in properties
            .map(|(name, _)| name.as_str())
            .chain(["lattency"])
        {
            for value in samples() {
                let mut arguments = least.clone();
                arguments[property] = value;
                cases.push(arguments);
            }
        }
        for arguments in cases {
            let allowed = conforms(input, &without_nulls(input, &arguments), name);
            let (text, failed) = client.call(name, &arguments);
            let starts = |with: &str| failed && text.starts_with(with);
            let invalid = starts("Invalid arguments") || starts("A Mock Server cannot send status");
            // A number that no Response has is refused once the file is read.
            let refused = invalid || starts("The Route has 1 Response.");
            match allowed {
                Ok(()) if invalid => faults.push(format!("{name} refuses {arguments}: {text}")),
                Err(why) if !refused => faults.push(format!("{name} accepts {arguments}: {why}")),
                _ => {}
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    client.close();
}

#[test]
fn a_whole_number_may_be_written_as_a_decimal() {
    let home = Home::new("decimals");
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let set = |more: Value| {
        let mut arguments = json!({ "data": file, "method": "get", "path": "/test" });
        for (name, value) in more.as_object().into_iter().flatten() {
            arguments[name] = value.clone();
        }
        arguments
    };

    let more = json!({ "status": 201.0, "latency": 2.0, "response": 1.0 });
    let done = client.structured("set_response", &set(more));
    assert_eq!(done["response"]["number"], 1);
    let saved = json_in(&file)["routes"][0]["responses"][0].take();
    assert_eq!(
        (&saved["statusCode"], &saved["latency"]),
        (&json!(201), &json!(2))
    );
    let started = client.structured("start_mock", &json!({ "data": file, "port": 0.0 }));
    assert_ne!(started["port"], 3000);
    client.structured("get_requests", &json!({ "uuid": FIRST, "limit": 1.0 }));
    let new = json!({ "data": home.path("named/new.json"), "name": "New", "port": 4000.0 });
    assert_eq!(client.structured("create_mock", &new)["port"], 4000);

    let before = std::fs::read(&file).ok();
    for name in ["status", "latency", "response"] {
        let (text, failed) = client.call("set_response", &set(json!({ "body": "", name: 1.5 })));
        assert!(
            failed && text.starts_with("Invalid arguments"),
            "{name}: {text}"
        );
    }
    assert_eq!(std::fs::read(&file).ok(), before);
    client.close();
}

#[test]
fn a_number_that_is_not_surely_a_whole_one_is_refused_by_name() {
    let home = Home::new("exact");
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let arguments = json!({ "data": file, "method": "get", "path": "/test", "latency": "NUMBER" });
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "set_response", "arguments": arguments } });
    // As text, since a `Value` holds a decimal rounded already.
    let mut send = |number: &str| {
        client.send_line(&request.to_string().replace("\"NUMBER\"", number));
        let result = client.receive()["result"].take();
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        let latency = json_in(&file)["routes"][0]["responses"][0]["latency"].as_u64();
        (result["isError"] == true, text.to_owned(), latency)
    };

    for (number, saved) in [
        // Without a decimal point every number is exact.
        ("9007199254740993", 9_007_199_254_740_993),
        ("1125899906842623.0", 1_125_899_906_842_623),
    ] {
        let (failed, text, latency) = send(number);
        assert!(
            !failed && latency == Some(saved),
            "{number}: {latency:?} {text}"
        );
    }
    // From 2^50 on, a decimal may be read as another number, so the message has the one that was
    // read.
    for (number, read) in [
        ("1.5", "1.5"),
        ("1928893932076604.00", "1928893932076604.2"),
        ("-1", "-1"),
        ("-1.0", "-1.0"),
        ("1125899906842624.0", "1125899906842624.0"),
        ("9007199254740991.0", "9007199254740990.0"),
        ("9007199254740992.0", "9007199254740992.0"),
        ("9007199254740993.0", "9007199254740994.0"),
        ("18446744073709551615.0", "1.8446744073709552e+19"),
    ] {
        let (failed, text, latency) = send(number);
        let why = format!("Invalid arguments: `latency`: {read} is not a whole number in range");
        assert_eq!((failed, text), (true, why), "{number}");
        assert_eq!(latency, Some(1_125_899_906_842_623), "{number}");
    }
    client.close();
}

#[test]
fn a_number_too_large_to_hold_is_refused_by_name() {
    let home = Home::new("huge");
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let port = client.start(&file);
    let before = std::fs::read(&file).ok();
    let set = json!({ "data": file, "method": "get", "path": "/test", "body": "" });
    let of_tool = [
        ("get_requests", "limit", json!({ "uuid": FIRST })),
        ("set_response", "response", set.clone()),
        ("set_response", "latency", set.clone()),
    ];

    // The first is 2^64, one more than fits.
    for number in [
        "18446744073709551616",
        "18446744073709551616.0",
        "1e20",
        "100000000000000000000.0",
    ] {
        let number: Value = serde_json::from_str(number).unwrap();
        for (tool, name, arguments) in &of_tool {
            let mut arguments = arguments.clone();
            arguments[name] = number.clone();
            let (text, failed) = client.call(tool, &arguments);
            let named =
                text.starts_with("Invalid arguments") && text.contains(&format!("`{name}`"));
            assert!(failed && named, "{tool} {number}: {text}");
        }
    }
    assert_eq!(std::fs::read(&file).ok(), before);

    // The largest that fits.
    client.structured("get_requests", &json!({ "uuid": FIRST, "limit": u64::MAX }));
    let mut arguments = set.clone();
    arguments["response"] = u64::MAX.into();
    let (text, failed) = client.call("set_response", &arguments);
    assert!(
        failed && text.starts_with("The Route has 1 Response."),
        "{text}"
    );
    let mut arguments = set;
    arguments["latency"] = u64::MAX.into();
    client.structured("set_response", &arguments);
    assert_eq!(
        json_in(&file)["routes"][0]["responses"][0]["latency"],
        u64::MAX
    );
    // A request that has to wait that long does no harm.
    let mut waiting = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(waiting, "GET /test HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    assert_eq!(client.close(), "");
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_elsewhere_since_it_was_read_is_not_written_through() {
    use std::os::unix::fs::symlink;

    let home = Home::new("retargeted");
    let first = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let second = whole_environment(&home, "named/second.json", &environment(SECOND, "Second"));
    let link = home.path("named/link.json");
    assert!(symlink(&first, &link).is_ok());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    assert!(client.result("get_mock", &json!({ "data": link }))["isError"] != true);
    assert!(std::fs::remove_file(&link).is_ok());
    assert!(symlink(&second, &link).is_ok());
    let before = std::fs::read(&second).ok();
    let arguments = json!({ "data": link, "method": "get", "path": "/test", "body": "mine" });
    let (text, failed) = client.call("set_response", &arguments);
    assert!(failed && text.contains("changed on disk"), "{text}");
    // Serving it does not show it.
    client.start(&link);
    let (text, failed) = client.call("set_response", &arguments);
    assert!(failed && text.contains("changed on disk"), "{text}");
    assert_eq!(std::fs::read(&second).ok(), before);

    assert!(client.result("get_mock", &json!({ "data": link }))["isError"] != true);
    client.structured("set_response", &arguments);
    assert_ne!(std::fs::read(&second).ok(), before);
    client.close();
}

#[cfg(unix)]
#[test]
fn two_spellings_of_a_file_are_known_as_the_same_file() {
    use std::os::unix::fs::symlink;

    let home = Home::new("spellings");
    let file = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    home.write("named/sub/x.json", "{}");
    let (link, around) = (
        home.path("named/link.json"),
        home.path("named/sub/../first.json"),
    );
    assert!(symlink(&file, &link).is_ok());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let set = |data: &Path| json!({ "data": data, "method": "get", "path": "/test", "body": "x" });

    assert!(client.result("get_mock", &json!({ "data": link }))["isError"] != true);
    // What is written by one name is no change for the others.
    for data in [&file, &link, &around, &link] {
        client.structured("set_response", &set(data));
    }
    let mut theirs = json_in(&file);
    theirs["name"] = "Theirs".into();
    assert!(std::fs::write(&file, theirs.to_string()).is_ok());
    for data in [&file, &link, &around] {
        let (text, failed) = client.call("set_response", &set(data));
        assert!(failed && text.contains("changed on disk"), "{text}");
    }
    assert_eq!(json_in(&file)["name"], "Theirs");
    client.close();
}

#[cfg(unix)]
#[test]
fn a_link_is_the_same_link_by_every_spelling() {
    use std::os::unix::fs::symlink;

    let home = Home::new("link-spellings");
    let first = whole_environment(&home, "named/first.json", &environment(FIRST, "First"));
    let second = whole_environment(&home, "named/second.json", &environment(SECOND, "Second"));
    home.write("named/sub/x.json", "{}");
    let link = home.path("named/link.json");
    let around = home.path("named/sub/../link.json");
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let set = |data: &Path| json!({ "data": data, "method": "get", "path": "/test", "body": "x" });

    for (read, written) in [(&around, &link), (&link, &around)] {
        drop(std::fs::remove_file(&link));
        assert!(symlink(&first, &link).is_ok());
        assert!(client.result("get_mock", &json!({ "data": read }))["isError"] != true);
        assert!(std::fs::remove_file(&link).is_ok());
        assert!(symlink(&second, &link).is_ok());
        let before = std::fs::read(&second).ok();
        let (text, failed) = client.call("set_response", &set(written));
        assert!(failed && text.contains("changed on disk"), "{text}");
        assert_eq!(std::fs::read(&second).ok(), before);
        // Looked at by one name, it can be changed by the other.
        assert!(client.result("get_mock", &json!({ "data": written }))["isError"] != true);
        client.structured("set_response", &set(read));
    }
    client.close();
}

#[cfg(unix)]
#[test]
fn a_folder_that_leads_elsewhere_since_it_was_read_is_not_written_through() {
    use std::os::unix::fs::symlink;

    let home = Home::new("retargeted-folder");
    whole_environment(&home, "named/a/mock.json", &environment(FIRST, "First"));
    let second = whole_environment(&home, "named/b/mock.json", &environment(SECOND, "Second"));
    let folder = home.path("named/folder");
    assert!(symlink(home.path("named/a"), &folder).is_ok());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));
    let data = folder.join("mock.json");

    assert!(client.result("get_mock", &json!({ "data": data }))["isError"] != true);
    assert!(std::fs::remove_file(&folder).is_ok());
    assert!(symlink(home.path("named/b"), &folder).is_ok());
    let before = std::fs::read(&second).ok();
    let arguments = json!({ "data": data, "method": "get", "path": "/test", "body": "mine" });
    let (text, failed) = client.call("set_response", &arguments);
    assert!(failed && text.contains("changed on disk"), "{text}");
    assert_eq!(std::fs::read(&second).ok(), before);
    client.close();
}

#[cfg(unix)]
#[test]
fn a_way_up_from_a_linked_folder_is_not_another_spelling() {
    use std::os::unix::fs::symlink;

    let home = Home::new("way-up");
    let near = whole_environment(&home, "named/mock.json", &environment(FIRST, "Near"));
    let far = whole_environment(&home, "named/far/mock.json", &environment(SECOND, "Far"));
    home.write("named/far/deep/x.json", "{}");
    assert!(symlink(home.path("named/far/deep"), home.path("named/sub")).is_ok());
    let mut client = Client::new(home.command(&["--data-dir", "named"]));

    // `..` goes up from where the link leads.
    let data = home.path("named/sub/../mock.json");
    let (text, _) = client.call("get_mock", &json!({ "data": data }));
    assert!(text.contains("Far"), "{text}");
    let before = std::fs::read(&far).ok();
    let arguments = json!({ "data": near, "method": "get", "path": "/test", "body": "mine" });
    client.structured("set_response", &arguments);
    assert_eq!(std::fs::read(&far).ok(), before);
    client.close();
}
