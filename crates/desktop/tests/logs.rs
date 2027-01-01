//! The Logs view, driven headless, with real Mock Servers.

#[expect(dead_code, reason = "not every test uses every helper")]
mod common;
#[expect(dead_code, reason = "not every test uses every helper")]
mod ui;

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use common::{Folder, named, port, shown, wait, window};
use mockaw_desktop::Window;
use mockaw_desktop::state::{
    Action, Content, Effect, LibraryAction, LogsAction, Report, Server, Settings, View,
};
use rune::{ElementInfo, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use ui::server;

/// `{"zipped":"{{kept}}"}`, gzip.
const ZIPPED: [u8; 41] = [
    31, 139, 8, 0, 0, 0, 0, 0, 0, 255, 171, 86, 170, 202, 44, 40, 72, 77, 81, 178, 82, 170, 174,
    206, 78, 45, 40, 169, 173, 85, 170, 5, 0, 187, 151, 136, 50, 21, 0, 0, 0,
];

/// An answer: the status line, the headers sorted and the body.
#[derive(Debug, PartialEq)]
struct Answer {
    status: String,
    headers: Vec<String>,
    body: Vec<u8>,
}

impl Answer {
    fn without(mut self, names: &[&str]) -> Self {
        self.headers
            .retain(|line| !names.iter().any(|name| line.starts_with(name)));
        self
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn send(port: u16, request: &str) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let limit = Some(Duration::from_secs(10));
    stream.set_read_timeout(limit).expect("a timeout");
    stream.write_all(request.as_bytes()).expect("sends");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).expect("an answer");
    let end = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let head = String::from_utf8_lossy(&bytes[..end]).into_owned();
    let mut lines = head.split("\r\n").map(str::to_owned);
    let status = lines.next().expect("a status line");
    // Each answer has its own date, unless a proxied one is replayed with the one it came with.
    let mut headers: Vec<String> = lines
        .map(|line| match line.split_once(':') {
            Some((name, value)) => format!("{}:{value}", name.to_ascii_lowercase()),
            None => line,
        })
        .filter(|line| !line.starts_with("connection:") && !line.starts_with("date:"))
        .collect();
    headers.sort();
    Answer {
        status,
        headers,
        body: bytes[end + 4..].to_vec(),
    }
}

fn get(port: u16, path: &str) -> Answer {
    send(
        port,
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
    )
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.local_addr().expect("an address").port()
}

fn route(number: u8, method: &str, endpoint: &str, response: Value) -> Value {
    let mut response = response;
    response["uuid"] = format!("22222222-2222-4222-8222-2222222222{number:02}").into();
    response["default"] = true.into();
    json!({
        "uuid": format!("11111111-1111-4111-8111-1111111111{number:02}"),
        "type": "http",
        "method": method,
        "endpoint": endpoint,
        "responses": [response],
    })
}

fn environment(name: &str, port: u16, routes: &[Value]) -> Value {
    let children: Vec<Value> = routes
        .iter()
        .map(|r| json!({ "type": "route", "uuid": r["uuid"] }))
        .collect();
    let uuid = if name == "Target" { '1' } else { '2' };
    json!({
        "uuid": format!("33333333-3333-4333-8333-33333333333{uuid}"),
        "name": name,
        "hostname": "127.0.0.1",
        "port": port,
        "routes": routes,
        "rootChildren": children,
        "headers": [],
    })
}

fn loaded(window: &Window) -> bool {
    let entries = &window.workspace.environments;
    !entries.is_empty()
        && entries
            .iter()
            .all(|e| !matches!(e.content, Content::Loading))
}

fn click(rt: &mut Runtime<Window>, role: &str, name: &str) {
    rt.click_by_role(role, name);
    rt.frame(1.0 / 60.0);
}

/// Opens the files and starts the Mock Server of each named one, in order.
fn started(folder: &Folder, files: &[&Path], names: &[&str]) -> Runtime<Window> {
    let mut rt = window(folder, files);
    wait(&mut rt, "the files", loaded);
    for name in names {
        // The list shows the Environments; the header starts the selected one.
        select(&mut rt, name);
        server(&mut rt, "Start");
        wait(&mut rt, "the start", |w| {
            matches!(named(w, name).server, Server::Running { .. })
        });
    }
    rt
}

fn select(rt: &mut Runtime<Window>, name: &str) {
    let id = named(&rt.state, name).id;
    rt.click(&format!("{id:?}"));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.workspace.selected, Some(id));
}

fn show_logs(rt: &mut Runtime<Window>) {
    click(rt, "tab", "Logs");
    assert_eq!(rt.state.workspace.view, View::Logs);
}

fn listed(window: &Window) -> usize {
    let selected = window.workspace.selected_environment();
    selected.map_or(0, |e| e.logs.rows.len())
}

/// Picks the row of a request, by its method, path and status, and makes a Route from it.
fn create_route(rt: &mut Runtime<Window>, row: &str) -> String {
    click(rt, "option", row);
    click(rt, "button", "Create a Route");
    let entry = rt.state.workspace.selected_environment();
    let notice = entry.and_then(|e| e.logs.notice.as_ref());
    notice.map_or_else(String::new, |n| n.words.clone())
}

/// Waits for the running Mock Server to give the answer that is wanted.
fn answers(rt: &mut Runtime<Window>, port: u16, path: &str, wanted: &Answer) {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        rt.frame(1.0 / 60.0);
        let answer = get(port, path);
        if answer == *wanted {
            return;
        }
        assert!(Instant::now() < until, "{path}: {answer:?} != {wanted:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Makes a Route from each of the six requests, without leaving the Logs view.
fn create_routes(rt: &mut Runtime<Window>) {
    show_logs(rt);
    wait(rt, "the requests", |w| listed(w) == 6);
    for row in [
        "POST /braces 201",
        "GET /zipped 200",
        "GET /bytes 200",
        "GET /nothing 204",
        "GET /missing 404",
        "GET /local 200",
    ] {
        let said = create_route(rt, row);
        assert!(said.ends_with("created"), "{row}: {said}");
    }
    assert_eq!(rt.state.workspace.view, View::Logs);
}

/// Routes whose answers are hard to repeat.
fn hard_routes() -> [Value; 4] {
    let file = |name: &str, headers: Value| {
        json!({
            "bodyType": "FILE", "filePath": name, "sendFileAsBody": true,
            "disableTemplating": true, "headers": headers,
        })
    };
    [
        route(
            1,
            "post",
            "braces",
            json!({
                "statusCode": 201,
                "body": "{\"a\": \"{{now}}\"}",
                "disableTemplating": true,
                "headers": [
                    { "key": "Content-Type", "value": "application/json" },
                    { "key": "X-Custom", "value": "{{x}}" },
                    { "key": "Set-Cookie", "value": "a=1" },
                    { "key": "Set-Cookie", "value": "b=2" },
                ],
            }),
        ),
        route(
            2,
            "get",
            "zipped",
            file(
                "zipped",
                json!([
                    { "key": "Content-Type", "value": "application/json" },
                    { "key": "Content-Encoding", "value": "gzip" },
                ]),
            ),
        ),
        route(
            3,
            "get",
            "bytes",
            file(
                "bytes",
                json!([{ "key": "Content-Type", "value": "application/x-thing" }]),
            ),
        ),
        route(
            4,
            "get",
            "nothing",
            json!({ "statusCode": 204, "body": "" }),
        ),
    ]
}

/// A `Target` with answers that are hard to repeat, and a `Mock` that forwards to it. Returns the
/// files of both.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn behind_a_proxy(folder: &Folder, bytes: &[u8]) -> (PathBuf, PathBuf) {
    std::fs::write(folder.0.join("zipped"), ZIPPED).expect("a file");
    std::fs::write(folder.0.join("bytes"), bytes).expect("a file");
    let target_port = free_port();
    let target = environment("Target", target_port, &hard_routes());
    let mut mock = environment(
        "Mock",
        0,
        &[route(5, "get", "local", json!({ "body": "{{add 1 2}}" }))],
    );
    mock["proxyMode"] = true.into();
    mock["proxyHost"] = format!("http://127.0.0.1:{target_port}").into();
    let target = folder.environment("target.json", &target);
    (target, folder.environment("mock.json", &mock))
}

#[test]
fn a_route_made_from_a_transaction_gives_the_same_answer() {
    let folder = Folder::new();
    let bytes: Vec<u8> = (0..=255).collect();
    let (target, mock) = behind_a_proxy(&folder, &bytes);
    let mut rt = started(&folder, &[&target, &mock], &["Target", "Mock"]);
    let port = port(&rt.state, "Mock");

    let braces_request = "POST /braces HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                Content-Length: 0\r\n\r\n";
    let braces = send(port, braces_request);
    let zipped = get(port, "/zipped");
    let binary = get(port, "/bytes");
    let nothing = get(port, "/nothing");
    let missing = get(port, "/missing");
    let local = get(port, "/local");
    assert_eq!(braces.body, b"{\"a\": \"{{now}}\"}");
    assert_eq!(zipped.body, ZIPPED);
    assert_eq!(binary.body, bytes);
    assert_eq!(local.body, b"3");

    create_routes(&mut rt);

    // Nothing is left to forward to, so every answer is the Mock Server's own.
    select(&mut rt, "Target");
    server(&mut rt, "Stop");
    wait(&mut rt, "the stop", |w| {
        named(w, "Target").server == Server::Stopped
    });

    // A compressed body is kept decompressed; the rest is as it was.
    let encoding = ["content-encoding:", "content-length:"];
    let mut plain = zipped.without(&encoding);
    plain.body = b"{\"zipped\":\"{{kept}}\"}".to_vec();
    answers(&mut rt, port, "/bytes", &binary);
    assert_eq!(get(port, "/zipped").without(&encoding), plain);
    assert_eq!(send(port, braces_request), braces);
    assert_eq!(get(port, "/nothing"), nothing);
    assert_eq!(get(port, "/missing"), missing);
    assert_eq!(get(port, "/local"), local);
}

#[test]
fn a_cut_body_is_refused_with_the_reason_and_an_unmatched_request_gives_the_404_page() {
    let folder = Folder::new();
    let long = "x".repeat(70_000);
    let file = folder.environment(
        "mock.json",
        &environment(
            "Mock",
            0,
            &[route(1, "get", "long", json!({ "body": long }))],
        ),
    );
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    get(port, "/long");
    let missing = get(port, "/a%20b/(c)?d=1");
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);

    let said = create_route(&mut rt, "GET /long 200");
    assert!(said.contains("64 KiB"), "{said}");
    assert!(shown(&rt).contains("Only the first 64 KiB"));

    let said = create_route(&mut rt, "GET /a%20b/(c) 404");
    assert!(said.ends_with("created"), "{said}");
    answers(&mut rt, port, "/a%20b/(c)", &missing);
}

#[test]
fn requests_can_be_filtered_copied_and_cleared_and_stay_after_the_stop() {
    let folder = Folder::new();
    let file = folder.environment(
        "mock.json",
        &environment(
            "Mock",
            0,
            &[route(1, "post", "hello", json!({ "body": "hi" }))],
        ),
    );
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    let body = "@file '$(x)";
    send(
        port,
        &format!(
            "POST /hello?a=1&b=[2] HTTP/1.1\r\nHost: localhost\r\nX-Quote: it's\r\n\
             Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    get(port, "/other");
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);
    // The newest is first, and selected on arrival.
    let text = shown(&rt);
    assert!(text.contains("2 requests"), "{text}");

    click(&mut rt, "option", "POST /hello 200");
    for expected in ["Request body", "Response body", "it's", "Query parameters"] {
        assert!(shown(&rt).contains(expected), "{expected}");
    }
    click(&mut rt, "button", "Copy as cURL");
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    let expected = format!(
        "curl --location --globoff --request 'POST' 'http://127.0.0.1:{port}/hello?a=1&b=[2]' \
         --header 'host: localhost' --header 'x-quote: it'\\''s' --header 'connection: close' \
         --header 'Content-Type:' --data-raw '@file '\\''$(x)'"
    );
    assert_eq!(copied, expected);

    // The filter looks at headers too, and hides the detail of what it hides.
    rt.state.form.logs.filter.replace_text("it's");
    let filter = |text: &str| Action::Logs(LogsAction::Filter(text.into()));
    rt.state.workspace.apply(filter("it's"));
    assert_eq!(listed(&rt.state), 1);
    rt.state.workspace.apply(filter("other"));
    assert_eq!(listed(&rt.state), 1);
    let entry = rt.state.workspace.selected_environment();
    assert!(entry.is_some_and(|e| e.logs.selected().is_none()));
    rt.state.workspace.apply(filter(""));
    assert_eq!(listed(&rt.state), 2);

    server(&mut rt, "Stop");
    wait(&mut rt, "the stop", |w| {
        named(w, "Mock").server == Server::Stopped
    });
    assert_eq!(listed(&rt.state), 2);
    assert!(shown(&rt).contains("POST /hello"));

    click(&mut rt, "button", "Clear the requests");
    click(&mut rt, "button", "Confirm: Clear the requests");
    assert_eq!(listed(&rt.state), 0);
    assert!(shown(&rt).contains("No requests yet"));
}

#[test]
fn recording_starts_the_mock_server_and_makes_a_route_of_each_new_request() {
    let folder = Folder::new();
    let target_port = free_port();
    let target = environment(
        "Target",
        target_port,
        &[route(1, "get", "users", json!({ "body": "[{{add 1 1}}]" }))],
    );
    let mut mock = environment("Mock", 0, &[]);
    mock["proxyMode"] = true.into();
    mock["proxyHost"] = format!("http://127.0.0.1:{target_port}").into();
    let target = folder.environment("target.json", &target);
    let mock = folder.environment("mock.json", &mock);
    let mut rt = started(&folder, &[&target, &mock], &["Target"]);
    select(&mut rt, "Mock");
    show_logs(&mut rt);

    click(&mut rt, "switch", "Record");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Mock").server, Server::Running { .. })
    });
    let port = port(&rt.state, "Mock");
    let users = get(port, "/users");
    get(port, "/users");
    let routes = |w: &Window| {
        let routes = w.workspace.document().map(|d| &d.environment.routes);
        routes.map_or(0, Vec::len)
    };
    wait(&mut rt, "the Route", |w| routes(w) == 1 && listed(w) == 2);
    assert_eq!(rt.state.workspace.view, View::Logs);

    select(&mut rt, "Target");
    server(&mut rt, "Stop");
    wait(&mut rt, "the stop", |w| {
        named(w, "Target").server == Server::Stopped
    });
    answers(&mut rt, port, "/users", &users);

    select(&mut rt, "Mock");
    click(&mut rt, "switch", "Record");
    let before = listed(&rt.state);
    get(port, "/new");
    wait(&mut rt, "the request", |w| listed(w) > before);
    assert_eq!(routes(&rt.state), 1);
}

/// Sends `count` requests on one connection.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn burst(port: u16, count: usize) {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let mut reading = stream.try_clone().expect("a second handle");
    let reader = thread::spawn(move || {
        let mut answers = Vec::new();
        reading.read_to_end(&mut answers).expect("answers");
    });
    let mut requests = String::new();
    for number in 0..count {
        let close = if number + 1 == count {
            "Connection: close\r\n"
        } else {
            ""
        };
        let written = write!(
            requests,
            "GET /hello?n={number} HTTP/1.1\r\nHost: localhost\r\n{close}\r\n"
        );
        written.expect("written");
    }
    let mut stream = stream;
    stream.write_all(requests.as_bytes()).expect("sends");
    reader.join().expect("the reader");
}

/// The median and the longest of `times`, in milliseconds.
fn spread(mut times: Vec<Duration>) -> (f64, f64) {
    times.sort();
    let ms = |d: Option<&Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    (ms(times.get(times.len() / 2)), ms(times.last()))
}

/// How long each frame takes after a change to the list.
fn frames_of_a_full_list(rt: &mut Runtime<Window>) -> Vec<Duration> {
    let id = rt.state.workspace.selected_environment().map(|e| e.id);
    let arrived = |rt: &mut Runtime<Window>| {
        if let Some(id) = id {
            let action = Action::Logs(LogsAction::Arrived(id, Vec::new()));
            rt.state.workspace.apply(action);
        }
        let started = Instant::now();
        rt.frame(1.0 / 60.0);
        started.elapsed()
    };
    // The first one builds what the later ones keep.
    (0..40).map(|_| arrived(rt)).skip(1).collect()
}

#[test]
#[expect(clippy::print_stderr, reason = "the frame times are what is measured")]
fn a_thousand_requests_and_a_burst_are_listed_without_a_frame_for_each() {
    let folder = Folder::new();
    let body = json!({ "users": (0..20).collect::<Vec<_>>() }).to_string();
    let file = folder.environment(
        "mock.json",
        &environment(
            "Mock",
            0,
            &[route(1, "get", "hello", json!({ "body": body }))],
        ),
    );
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    burst(port, 1000);
    wait(&mut rt, "the requests", |w| listed(w) == 1000);

    let (median, longest) = spread(frames_of_a_full_list(&mut rt));
    eprintln!("1000 listed: frame median {median:.2} ms, longest {longest:.2} ms");

    let version = |w: &Window| {
        let entry = w.workspace.selected_environment();
        entry.map_or(0, |e| e.logs.version)
    };
    let before = version(&rt.state);
    let load = thread::spawn(move || {
        let began = Instant::now();
        let mut sent = 0;
        while began.elapsed() < Duration::from_secs(1) {
            burst(port, 500);
            sent += 500;
        }
        sent
    });
    let began = Instant::now();
    let mut times = Vec::new();
    while !load.is_finished() {
        let started = Instant::now();
        rt.frame(1.0 / 60.0);
        times.push(started.elapsed());
        thread::sleep(Duration::from_millis(16));
    }
    let sent = load.join().expect("the load");
    let refreshes = version(&rt.state) - before;
    let took = began.elapsed();
    let (median, longest) = spread(times);
    eprintln!(
        "{sent} requests in {took:?}: {refreshes} refreshes, frame median {median:.2} ms, \
         longest {longest:.2} ms"
    );
    // At most one refresh in 50 ms, not one for each request.
    let most = took.as_millis() / 50 + 2;
    assert!(u128::from(refreshes) <= most, "{refreshes} > {most}");
    assert_eq!(listed(&rt.state), 1000);

    // Idle once nothing arrives.
    thread::sleep(Duration::from_millis(200));
    rt.frame(1.0 / 60.0);
    let settled = version(&rt.state);
    thread::sleep(Duration::from_millis(200));
    rt.frame(1.0 / 60.0);
    assert_eq!(version(&rt.state), settled);
}

/// Connects to a WebSocket Route, says `hello` and closes.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn chat(port: u16) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let limit = Some(Duration::from_secs(10));
    stream.set_read_timeout(limit).expect("a timeout");
    let upgrade = "GET /chat HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\n\
                   Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                   Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    stream.write_all(upgrade.as_bytes()).expect("asks");
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).expect("an answer");
        head.push(byte[0]);
    }
    assert!(head.starts_with(b"HTTP/1.1 101"));
    // Frames of a client carry a mask; one of zeros leaves the content as it is.
    stream
        .write_all(b"\x81\x85\0\0\0\0hello")
        .expect("a message");
    let mut answered = [0; 4];
    stream.read_exact(&mut answered).expect("a reply");
    stream
        .write_all(b"\x88\x82\0\0\0\0\x03\xe8")
        .expect("a close");
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).expect("the end");
}

/// `GET /go` sends a Callback that is answered and one that is not. `/chat` is a WebSocket Route.
fn callbacks_and_a_web_socket(dead: u16) -> Value {
    let callback = |number: char, name: &str, uri: &str| {
        json!({
            "uuid": format!("44444444-4444-4444-8444-44444444444{number}"),
            "id": format!("abc{number}"), "name": name, "documentation": "", "method": "get",
            "uri": uri, "headers": [], "bodyType": "INLINE", "body": "", "databucketID": "",
            "filePath": "", "sendFileAsBody": false,
        })
    };
    let sent: Vec<Value> = ['1', '2']
        .map(|n| json!({ "uuid": format!("44444444-4444-4444-8444-44444444444{n}"), "latency": 0 }))
        .into();
    let mut socket = route(3, "get", "chat", json!({ "body": "hi" }));
    socket["type"] = "ws".into();
    let mut environment = environment(
        "Mock",
        0,
        &[
            route(
                1,
                "get",
                "go",
                json!({ "body": "going", "callbacks": sent }),
            ),
            route(2, "get", "heard", json!({ "body": "heard" })),
            socket,
        ],
    );
    environment["callbacks"] = json!([
        callback('1', "answered", "/heard"),
        callback('2', "unheard", &format!("http://127.0.0.1:{dead}/")),
    ]);
    environment
}

#[test]
fn callbacks_and_web_sockets_are_listed_within_the_limit() {
    let folder = Folder::new();
    let dead = free_port();
    let file = folder.environment("mock.json", &callbacks_and_a_web_socket(dead));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    get(port, "/go");
    // The request, both Callbacks and what the first one asked for.
    wait(&mut rt, "the Callbacks", |w| listed(w) == 4);

    click(
        &mut rt,
        "option",
        &format!("GET http://127.0.0.1:{dead}/ 0"),
    );
    let text = shown(&rt);
    for expected in ["Sent by the Callback unheard", "Callback failed"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(rt.find_by_role("button", "Create a Route").is_err());
    click(
        &mut rt,
        "option",
        &format!("GET http://127.0.0.1:{port}/heard 200"),
    );
    click(&mut rt, "button", "Copy as cURL");
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    let url = format!("--request 'GET' 'http://127.0.0.1:{port}/heard'");
    assert!(copied.contains(&url), "{copied}");

    chat(port);
    wait(&mut rt, "the WebSocket", |w| listed(w) == 7);
    let text = shown(&rt);
    assert!(text.contains("7 entries"), "{text}");
    click(&mut rt, "option", "WS /chat Message");
    let text = shown(&rt);
    for expected in ["Message from the client", "hello", "Route /chat"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    click(&mut rt, "option", "WS /chat Closed 1000");
    assert!(shown(&rt).contains("Closed with code 1000"));

    let settings = Settings {
        max_transactions: 2,
        ..rt.state.workspace.settings.clone()
    };
    rt.update(move |window, tx| window.dispatch(Action::Prefer(Box::new(settings)), tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(listed(&rt.state), 2);
    assert!(!named(&rt.state, "Mock").needs_restart);
    // The running Mock Server keeps to it too.
    get(port, "/heard");
    get(port, "/heard");
    get(port, "/heard");
    wait(&mut rt, "the requests", |w| {
        let rows = w.workspace.selected_environment().map(|e| &e.logs.rows);
        rows.is_some_and(|rows| {
            rows.len() == 2
                && rows
                    .iter()
                    .all(|r| r.transaction().is_some_and(|t| t.path == "/heard"))
        })
    });
}

#[test]
fn a_failed_callback_is_told_in_one_line_and_in_logs_only_by_their_list() {
    let folder = Folder::new();
    // Not a free port, which another test may take.
    let mut mock = callbacks_and_a_web_socket(1);
    // This one never gets as far as Logs.
    let mut broken = mock["callbacks"][0].clone();
    broken["uuid"] = "44444444-4444-4444-8444-444444444443".into();
    broken["name"] = "broken".into();
    broken["uri"] = "{{".into();
    mock["callbacks"]
        .as_array_mut()
        .expect("a list")
        .push(broken);
    let sent = json!([{ "uuid": "44444444-4444-4444-8444-444444444443", "latency": 0 }]);
    mock["routes"][1]["responses"][0]["callbacks"] = sent;
    mock["callbacks"][0]["uri"] = "http://127.0.0.1:1/".into();
    let file = folder.environment("mock.json", &mock);
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    let problems = |w: &Window| named(w, "Mock").problems.len();
    let notice = |rt: &Runtime<Window>| {
        let mut all = rt.elements().into_iter();
        all.find(|e| e.path.contains("/problems/") && e.help.is_some() && e.text.is_some())
    };

    get(port, "/go");
    wait(&mut rt, "both failures", |w| problems(w) == 2);
    let line = notice(&rt).expect("the notice");
    let words = line.text.as_deref().unwrap_or_default();
    assert!(words.starts_with("Callback "), "{words}");
    assert!(words.contains(" failed: "), "{words}");
    assert!(!words.contains("os error"), "{words}");
    let full = line.help.as_deref().unwrap_or_default();
    assert!(
        full.starts_with("Error while executing callback: "),
        "{full}"
    );

    click(&mut rt, "button", "Show 1 more");
    let text = shown(&rt);
    for name in ["Callback answered failed", "Callback unheard failed"] {
        assert!(text.contains(name), "{name}: {text}");
    }
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    click(&mut rt, "button", "Show Logs");
    wait(&mut rt, "the list", |w| listed(w) == 3);
    rt.frame(1.0 / 60.0);
    assert!(notice(&rt).is_none());

    // What no row of the list says is told here too.
    get(port, "/heard");
    wait(&mut rt, "the third", |w| problems(w) == 3);
    rt.frame(1.0 / 60.0);
    let line = notice(&rt).expect("the notice");
    let words = line.text.as_deref().unwrap_or_default();
    assert!(words.starts_with("Callback broken failed: "), "{words}");
    assert!(rt.find_by_role("button", "Show Logs").is_err());

    // An emptied list does not bring back what was in it.
    rt.update(|window, tx| window.dispatch(Action::Logs(LogsAction::Clear), tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(problems(&rt.state), 1);
}

/// Answers the save dialog with `file`, or cancels it. Returns the name it offered.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn save_as(rt: &mut Runtime<Window>, file: Option<&Path>) -> String {
    let (_, options) = rt.file_dialog().expect("a save dialog");
    let offered = options.file_name.clone().unwrap_or_default();
    let file = file.map(Path::to_path_buf);
    rt.resolve_file_dialog(file).expect("answered");
    rt.frame(1.0 / 60.0);
    offered
}

/// Picks `item` of the menu that the button `opener` opens.
fn export(rt: &mut Runtime<Window>, opener: &str, item: &str) {
    click(rt, "button", opener);
    click(rt, "menuitem", item);
}

/// Waits for the note that says what was written.
fn said(rt: &mut Runtime<Window>) -> String {
    wait(rt, "the export", |w| w.workspace.note.is_some());
    let note = rt.state.workspace.note.take();
    note.map_or_else(String::new, |n| n.words)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn har(file: &Path) -> Value {
    let text = std::fs::read_to_string(file).expect("the file");
    serde_json::from_str(&text).expect("JSON")
}

fn entries(har: &Value) -> usize {
    har["log"]["entries"].as_array().map_or(0, Vec::len)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn row(rt: &Runtime<Window>, name: &str) -> ElementInfo {
    let mut elements = rt.elements().into_iter();
    let row = elements.find(|e| e.role == "option" && e.accessible_name.as_deref() == Some(name));
    row.expect("the row")
}

fn right_click(rt: &mut Runtime<Window>, name: &str) {
    let [x, y, width, height] = row(rt, name).rect;
    rt.secondary_down(x + width / 2.0, y + height / 2.0);
    rt.secondary_up(x + width / 2.0, y + height / 2.0);
    rt.frame(1.0 / 60.0);
}

/// Whether the button `key` says that it has copied.
fn says_copied(rt: &Runtime<Window>, key: &str) -> bool {
    let within = format!("{key}/copied");
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.path.contains(&within))
}

#[test]
fn a_button_that_copies_says_so_itself_for_three_seconds_and_nothing_moves() {
    let folder = Folder::new();
    let hello = route(1, "get", "first", json!({ "body": "hello" }));
    let file = folder.environment("mock.json", &environment("Mock", 0, &[hello]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    get(port, "/first");
    wait(&mut rt, "the request", |w| listed(w) == 1);
    click(&mut rt, "option", "GET /first 200");
    let places = |rt: &Runtime<Window>| -> Vec<(String, [f32; 4])> {
        let elements = rt.elements().into_iter();
        let others = elements.filter(|e| !e.path.contains("/copied"));
        others.map(|e| (e.path, e.rect)).collect()
    };
    let before = places(&rt);
    for (name, key) in [
        ("Copy as cURL", "copy-curl"),
        ("Copy the response body", "copy-response-body"),
    ] {
        let pressed = Instant::now();
        click(&mut rt, "button", name);
        rt.frame(1.0 / 60.0);
        assert!(says_copied(&rt, key));
        assert_eq!(places(&rt), before, "{name}");
        // It is still named for what it does.
        assert!(rt.find_by_role("button", name).is_ok());
        while says_copied(&rt, key) {
            assert!(pressed.elapsed() < Duration::from_secs(10), "{name}");
            thread::sleep(Duration::from_millis(20));
            rt.frame(1.0 / 60.0);
        }
        assert!(pressed.elapsed() >= Duration::from_secs(3), "{name}");
        assert_eq!(places(&rt), before, "{name}");
    }
}

#[test]
fn a_rows_menu_copies_its_request_as_curl() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &environment("Mock", 0, &[]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    get(port, "/first");
    get(port, "/second");
    wait(&mut rt, "the requests", |w| listed(w) == 2);
    click(&mut rt, "option", "GET /second 404");
    right_click(&mut rt, "GET /first 404");
    click(&mut rt, "menuitem", "Copy as cURL");
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    assert!(copied.contains("/first'"), "{copied}");
    // Said by the button in the detail of that request, and not by that of another.
    assert!(says_copied(&rt, "copy-curl"));
    click(&mut rt, "option", "GET /second 404");
    assert!(!says_copied(&rt, "copy-curl"));
    // The button that exports has no such item.
    click(&mut rt, "button", "Export this request as HAR");
    assert!(rt.find_by_role("menuitem", "Copy as cURL").is_err());
}

/// Fails unless the row `name` says `said` with an icon and to a screen reader, and shows `words`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_outcome(rt: &Runtime<Window>, name: &str, said: &str, words: Option<&str>) {
    let row = row(rt, name);
    assert_eq!(row.description.as_deref(), Some(said), "{name}");
    let within = format!("{}/", row.path);
    let elements = rt.elements();
    let mut inside = elements.iter().filter(|e| e.path.starts_with(&within));
    let icon = inside.find(|e| e.key.as_deref() == Some("outcome"));
    let icon = icon.expect("an icon");
    assert_eq!(icon.help.as_deref(), Some(said), "{name}");
    assert_eq!(icon.rect[2..], [14.0, 14.0]);
    let beside = inside.find(|e| e.text.is_some());
    assert_eq!(beside.and_then(|e| e.text.as_deref()), words, "{name}");
    if let Some(beside) = beside {
        let middle = |e: &ElementInfo| e.rect[1] + e.rect[3] / 2.0;
        assert!((middle(icon) - middle(beside)).abs() <= 0.5, "{name}");
        assert!(icon.rect[0] + icon.rect[2] <= beside.rect[0], "{name}");
        let end = beside.rect[0] + beside.rect[2];
        assert!(
            end <= row.rect[0] + row.rect[2],
            "{name} runs out of its row"
        );
    }
}

#[test]
fn a_row_says_with_an_icon_what_became_of_its_request() {
    let folder = Folder::new();
    let dead = free_port();
    let mut mock = callbacks_and_a_web_socket(dead);
    let long = "tells the warehouse and the accounting system of the order";
    mock["callbacks"][1]["name"] = long.into();
    let file = folder.environment("mock.json", &mock);
    let target_port = free_port();
    let target = [route(1, "get", "users", json!({ "body": "[]" }))];
    let target = folder.environment("target.json", &environment("Target", target_port, &target));
    let mut rt = started(&folder, &[&file, &target], &["Mock", "Target"]);
    select(&mut rt, "Mock");
    show_logs(&mut rt);
    let port = port(&rt.state, "Mock");
    get(port, "/go");
    get(port, "/nowhere");
    wait(&mut rt, "the requests", |w| listed(w) == 5);
    rt.frame(1.0 / 60.0);
    assert_outcome(&rt, "GET /go 200", "Answered by the Route /go", None);
    assert_outcome(
        &rt,
        "GET /nowhere 404",
        "No Route answered",
        Some("No Route"),
    );
    let callback = format!("GET http://127.0.0.1:{port}/heard 200");
    let said = "Sent by the Callback answered";
    assert_outcome(&rt, &callback, said, Some("Callback answered"));
    let callback = format!("GET http://127.0.0.1:{dead}/ 0");
    let (said, words) = (
        format!("Sent by the Callback {long}"),
        format!("Callback {long}"),
    );
    assert_outcome(&rt, &callback, &said, Some(&words));

    let mut proxy = environment("Proxy", 0, &[]);
    proxy["uuid"] = "33333333-3333-4333-8333-333333333339".into();
    proxy["proxyMode"] = true.into();
    proxy["proxyHost"] = format!("http://127.0.0.1:{target_port}").into();
    let proxy = folder.environment("proxy.json", &proxy);
    let open = Action::Open(vec![proxy]);
    rt.update(move |window, tx| window.dispatch(open, tx));
    wait(&mut rt, "the file", |w| {
        w.workspace.environments.len() == 3 && loaded(w)
    });
    select(&mut rt, "Proxy");
    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Proxy").server, Server::Running { .. })
    });
    show_logs(&mut rt);
    get(common::port(&rt.state, "Proxy"), "/users");
    wait(&mut rt, "the request", |w| listed(w) == 1);
    rt.frame(1.0 / 60.0);
    let said = "Answered by the proxy target";
    assert_outcome(&rt, "GET /users 200", said, Some("Proxied"));
}

const SECRET_REQUEST: &str = "GET /go?token=fake-secret HTTP/1.1\r\nHost: localhost\r\n\
    Authorization: Bearer fake-secret\r\nConnection: close\r\n\r\n";

#[test]
fn all_requests_and_one_are_exported_without_secrets() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &callbacks_and_a_web_socket(free_port()));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    send(port, SECRET_REQUEST);
    wait(&mut rt, "the Callbacks", |w| listed(w) == 4);
    chat(port);
    wait(&mut rt, "the WebSocket", |w| listed(w) == 7);
    // From its row, without selecting it first.
    let one = folder.0.join("one.har");
    right_click(&mut rt, "GET /go 200");
    click(&mut rt, "menuitem", "Export as HAR…");
    assert_eq!(save_as(&mut rt, Some(&one)), "get-go.har");
    said(&mut rt);
    assert_eq!(
        har(&one)["log"]["entries"][0]["request"]["url"],
        format!("http://127.0.0.1:{port}/go")
    );

    // This can take a while to read, and to act on.
    let report = Report::ExportedHar("Exported 1 request.".to_owned());
    let done = Action::Library(LibraryAction::Done(report));
    let effects = rt.state.workspace.apply(done);
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Later(..))),
        "goes away by itself"
    );
    rt.update(|_, _| {});
    rt.frame(1.0 / 60.0);
    rt.click_by_role_in("toast-region", "button", "Dismiss");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.workspace.note.is_none());

    // What the filter hides is exported too.
    let filter = Action::Logs(LogsAction::Filter("heard".into()));
    rt.state.workspace.apply(filter);
    rt.frame(1.0 / 60.0);

    export(&mut rt, "Export all requests", "Export as HAR…");
    let all = folder.0.join("all.har");
    assert_eq!(save_as(&mut rt, Some(&all)), "mockaw-logs.har");
    let words = said(&mut rt);
    assert_eq!(
        words,
        "Exported 4 requests. Left out: 1 WebSocket connection. Known secrets are hidden. \
         Tokens in your own headers or in paths are not: check the file before you share it."
    );
    let written = har(&all);
    assert_eq!(entries(&written), 4);
    let text = written.to_string();
    for expected in ["Sent by a Callback", "Bearer [REDACTED]"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!text.contains("fake-secret"), "{text}");

    click(
        &mut rt,
        "option",
        &format!("GET http://127.0.0.1:{port}/heard 200"),
    );
    export(&mut rt, "Export this request as HAR", "Export as HAR…");
    assert_eq!(save_as(&mut rt, Some(&one)), "get-heard.har");
    assert!(said(&mut rt).starts_with("Exported 1 request. "));
    assert_eq!(entries(&har(&one)), 1);
}

#[test]
fn sensitive_data_is_exported_only_after_a_confirmation() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &callbacks_and_a_web_socket(free_port()));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    send(port, SECRET_REQUEST);
    wait(&mut rt, "the Callbacks", |w| listed(w) == 4);
    let sensitive = "Export HAR with sensitive data…";

    let rest = "The file contains tokens, cookies, query strings and bodies as they were sent. \
                Anyone who has the file can use them.";
    export(&mut rt, "Export all requests", sensitive);
    let asked = shown(&rt);
    let all = format!("This exports all 4 requests. {rest}");
    for expected in ["Export with sensitive data?", &all] {
        assert!(asked.contains(expected), "{expected}: {asked}");
    }
    assert!(rt.file_dialog().is_none(), "asks first");
    click(&mut rt, "button", "Cancel");
    assert!(rt.file_dialog().is_none());
    assert!(!shown(&rt).contains("Export with sensitive data?"));

    // The filter is only spoken of when it hides something from a list of all.
    let filter = Action::Logs(LogsAction::Filter("go".into()));
    rt.state.workspace.apply(filter);
    rt.frame(1.0 / 60.0);
    export(&mut rt, "Export all requests", sensitive);
    let asked = shown(&rt);
    let all = format!("This exports all 4 requests, including any the filter hides. {rest}");
    assert!(asked.contains(&all), "{asked}");
    click(&mut rt, "button", "Cancel");
    click(&mut rt, "option", "GET /go 200");
    export(&mut rt, "Export this request as HAR", sensitive);
    let asked = shown(&rt);
    let one = format!("This exports 1 request. {rest}");
    assert!(asked.contains(&one), "{asked}");
    click(&mut rt, "button", "Cancel");

    // Cancelling the save dialog writes nothing.
    export(&mut rt, "Export all requests", sensitive);
    click(&mut rt, "button", "Export with sensitive data");
    let out = folder.0.join("all.har");
    save_as(&mut rt, None);
    assert!(rt.state.workspace.note.is_none());
    assert!(!out.exists());

    export(&mut rt, "Export all requests", sensitive);
    click(&mut rt, "button", "Export with sensitive data");
    save_as(&mut rt, Some(&out));
    let words = said(&mut rt);
    assert!(words.contains("with sensitive data"), "{words}");
    assert!(!words.contains("Known secrets"), "{words}");
    let text = har(&out).to_string();
    assert!(text.contains("Bearer fake-secret"), "{text}");
    assert!(text.contains("token=fake-secret"), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&out)
            .expect("the file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn what_cannot_be_exported_or_written_is_said() {
    let folder = Folder::new();
    let long = "x".repeat(70_000);
    let mut environment = callbacks_and_a_web_socket(free_port());
    environment["routes"][1]["responses"][0]["body"] = long.into();
    let file = folder.environment("mock.json", &environment);
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    chat(port);
    wait(&mut rt, "the WebSocket", |w| listed(w) == 3);

    export(&mut rt, "Export all requests", "Export as HAR…");
    assert!(rt.file_dialog().is_none());
    let text = shown(&rt);
    assert!(
        text.contains("There are no HTTP requests to export"),
        "{text}"
    );

    send(
        port,
        "POST /heard HTTP/1.1\r\nHost: localhost\r\nContent-Length: 3\r\n\
         Connection: close\r\n\r\na\0b",
    );
    get(port, "/heard");
    wait(&mut rt, "the requests", |w| listed(w) == 5);
    export(
        &mut rt,
        "Export all requests",
        "Export HAR with sensitive data…",
    );
    click(&mut rt, "button", "Export with sensitive data");
    let out = folder.0.join("all.har");
    save_as(&mut rt, Some(&out));
    let words = said(&mut rt);
    assert!(
        words.contains("1 body is cut to 64 KiB and marked so."),
        "{words}"
    );
    let written = har(&out).to_string();
    for expected in [
        "Cut: only the first 64 KiB of the body were kept.",
        "A binary body is left out.",
    ] {
        assert!(written.contains(expected), "{expected}");
    }

    export(&mut rt, "Export all requests", "Export as HAR…");
    save_as(&mut rt, Some(&folder.0.join("missing").join("all.har")));
    wait(&mut rt, "the error", |w| {
        w.workspace
            .messages
            .iter()
            .any(|m| m.starts_with("Cannot export to "))
    });
    assert!(rt.state.workspace.note.is_none());
}

/// Whether the button keyed `key` says that it is open.
fn open(rt: &mut Runtime<Window>, key: &str) -> Option<bool> {
    let tree = rt.accessibility_tree();
    let node = tree
        .nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some(key));
    node.and_then(|(_, node)| node.is_expanded())
}

fn has(rt: &Runtime<Window>, key: &str) -> bool {
    let elements = rt.elements();
    elements
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

/// Presses `key` with the focus on the element keyed `on`.
fn press(rt: &mut Runtime<Window>, on: &'static str, key: Key) {
    rt.update(move |_, tx| tx.focus(on, true));
    rt.frame(1.0 / 60.0);
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn parts_fold_by_mouse_and_keyboard_and_stay_folded() {
    let folder = Folder::new();
    let file = folder.environment(
        "mock.json",
        &environment(
            "Mock",
            0,
            &[route(1, "post", "hello", json!({ "body": "greetings" }))],
        ),
    );
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    let request = |path: &str| {
        format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nX-Mine: unfolded\r\n\
             Content-Length: 5\r\nConnection: close\r\n\r\nhello"
        )
    };
    send(port, &request("/hello?a=1"));
    send(port, &request("/other?b=2"));
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);
    click(&mut rt, "option", "POST /hello 200");
    let text = shown(&rt);
    for heading in [
        "Request headers (4)",
        "Query parameters (1)",
        "Request body (5 bytes)",
        "Response body (9 bytes)",
    ] {
        assert!(
            rt.find_by_role("button", heading).is_ok(),
            "{heading}: {text}"
        );
    }
    assert!(text.contains("unfolded"));

    let headers = "fold-request-headers";
    assert_eq!(open(&mut rt, headers), Some(true));
    click(&mut rt, "button", "Request headers (4)");
    assert_eq!(open(&mut rt, headers), Some(false));
    assert!(!shown(&rt).contains("unfolded"));
    assert!(has(&rt, "editor-request-body"));
    click(&mut rt, "button", "Request body (5 bytes)");
    assert!(!has(&rt, "editor-request-body"));
    // Copy is a button of its own, and stays.
    assert!(rt.find_by_role("button", "Copy the request body").is_ok());

    // Another request, and back.
    for row in ["POST /other 404", "POST /hello 200"] {
        click(&mut rt, "option", row);
        assert_eq!(open(&mut rt, headers), Some(false), "{row}");
        assert!(!has(&rt, "editor-request-body"), "{row}");
        assert!(!shown(&rt).contains("unfolded"), "{row}");
    }

    for key in [Key::Enter, Key::Text(" ".to_owned())] {
        let was = open(&mut rt, headers);
        press(&mut rt, headers, key.clone());
        assert_ne!(open(&mut rt, headers), was, "{key:?}");
    }
}
