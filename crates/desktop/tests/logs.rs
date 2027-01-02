//! The Logs view, driven headless, with real Mock Servers.

#[expect(dead_code, reason = "not every test uses every helper")]
mod common;
#[expect(dead_code, reason = "not every test uses every helper")]
mod ui;

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use common::{Folder, named, port, shown, wait, window};
use mockaw_desktop::Window;
use mockaw_desktop::state::{
    Action, BackgroundEffect, Effect, LibraryAction, LogsAction, Report, Server, ServerAction,
    Settings, View,
};
use rune::{ElementInfo, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use ui::{click, frames, loaded, server, settle};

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

/// Nothing listens here, and no test gets it from the system.
const DEAD: u16 = 1;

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

/// The button of the menu for all requests, and that for the one in detail.
const ALL: &str = "Record, export or clear the requests";
const ONE: &str = "More for this request";

/// Opens the files and starts the Mock Server of each named one, in order.
fn started(folder: &Folder, files: &[&Path], names: &[&str]) -> Runtime<Window> {
    let mut rt = window(folder, files);
    wait(&mut rt, "the files", loaded);
    for name in names {
        start(&mut rt, name);
    }
    rt
}

/// Opens one more file.
fn also(rt: &mut Runtime<Window>, file: PathBuf) {
    let count = rt.state.workspace.environments.len() + 1;
    let open = Action::Open(vec![file]);
    rt.update(move |window, tx| window.dispatch(open, tx));
    wait(rt, "the file", |w| {
        w.workspace.environments.len() == count && loaded(w)
    });
}

/// Starts the Mock Server of the Environment with this name.
fn start(rt: &mut Runtime<Window>, name: &str) {
    // The list shows the Environments; the header starts the selected one.
    select(rt, name);
    server(rt, "Start");
    wait(rt, "the start", |w| {
        matches!(named(w, name).server, Server::Running { .. })
    });
}

/// Makes `mock` forward to the running Mock Server `Target`.
fn forward(mock: &mut Value, rt: &Runtime<Window>) {
    mock["proxyMode"] = true.into();
    mock["proxyHost"] = format!("http://127.0.0.1:{}", port(&rt.state, "Target")).into();
}

fn select(rt: &mut Runtime<Window>, name: &str) {
    let id = named(&rt.state, name).id;
    rt.click(&format!("{id:?}"));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.workspace.selected, Some(id));
}

fn show_logs(rt: &mut Runtime<Window>) {
    rt.click_by_role("tab", "Logs");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.workspace.view, View::Logs);
}

fn listed(window: &Window) -> usize {
    let selected = window.workspace.selected_environment();
    selected.map_or(0, |e| e.logs.rows.len())
}

/// Picks the row of a request, by its method, path and status, and makes a Route from it.
fn create_route(rt: &mut Runtime<Window>, row: &str) -> String {
    rt.click_by_role("option", row);
    rt.frame(1.0 / 60.0);
    // The button is there only when no Route answered.
    if rt.find_by_role("button", "Create a Route").is_ok() {
        rt.click_by_role("button", "Create a Route");
    } else {
        rt.click_by_role("button", ONE);
        rt.frame(1.0 / 60.0);
        rt.click_by_role("menuitem", "Create a Route");
    }
    rt.frame(1.0 / 60.0);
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

/// A `Target` with answers that are hard to repeat, and a `Mock` that forwards to it. Both run.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn behind_a_proxy(folder: &Folder, bytes: &[u8]) -> Runtime<Window> {
    std::fs::write(folder.0.join("zipped"), ZIPPED).expect("a file");
    std::fs::write(folder.0.join("bytes"), bytes).expect("a file");
    let target = folder.environment("target.json", &environment("Target", 0, &hard_routes()));
    let mut rt = started(folder, &[&target], &["Target"]);
    let mut mock = environment(
        "Mock",
        0,
        &[route(5, "get", "local", json!({ "body": "{{add 1 2}}" }))],
    );
    forward(&mut mock, &rt);
    also(&mut rt, folder.environment("mock.json", &mock));
    start(&mut rt, "Mock");
    rt
}

#[test]
fn a_route_made_from_a_transaction_gives_the_same_answer() {
    let folder = Folder::new();
    let bytes: Vec<u8> = (0..=255).collect();
    let mut rt = behind_a_proxy(&folder, &bytes);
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
    half(&mut rt, "Response");
    assert!(shown(&rt).contains("Only the first 64 KiB"));

    let said = create_route(&mut rt, "GET /a%20b/(c) 404");
    assert!(said.ends_with("created"), "{said}");
    answers(&mut rt, port, "/a%20b/(c)", &missing);
}

/// Clears the requests, which asks first.
fn clear(rt: &mut Runtime<Window>) {
    let before = listed(&rt.state);
    rt.click_by_role("button", ALL);
    rt.frame(1.0 / 60.0);
    rt.click_by_role("menuitem", "Clear");
    rt.frame(1.0 / 60.0);
    assert_eq!(listed(&rt.state), before, "asks first");
    rt.click_by_role("menuitem", "Confirm clear");
    rt.frame(1.0 / 60.0);
    assert_eq!(listed(&rt.state), 0);
    assert!(shown(rt).contains("No requests yet"));
}

/// Fails if the request in detail can become a Route.
fn assert_no_route_to_make(rt: &mut Runtime<Window>) {
    assert!(rt.find_by_role("button", "Create a Route").is_err());
    rt.click_by_role("button", ONE);
    rt.frame(1.0 / 60.0);
    assert!(rt.find_by_role("menuitem", "Create a Route").is_err());
    rt.click_by_role("menuitem", "Export as HAR…");
    rt.frame(1.0 / 60.0);
    save_as(rt, None);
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
    rt.click_by_role("option", "POST /hello 200");
    rt.frame(1.0 / 60.0);
    for expected in ["Headers", "it's", "Query parameters", "Body"] {
        assert!(shown(&rt).contains(expected), "{expected}");
    }
    rt.click_by_role("button", "Copy as cURL");
    rt.frame(1.0 / 60.0);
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
    rt.update(|_, _| {});
    rt.frame(1.0 / 60.0);
    assert!(shown(&rt).contains("1 of 2"), "{}", shown(&rt));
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

    clear(&mut rt);
}

#[test]
fn recording_starts_the_mock_server_and_makes_a_route_of_each_new_request() {
    let folder = Folder::new();
    let target = environment(
        "Target",
        0,
        &[route(1, "get", "users", json!({ "body": "[{{add 1 1}}]" }))],
    );
    let target = folder.environment("target.json", &target);
    let mut rt = started(&folder, &[&target], &["Target"]);
    let mut mock = environment("Mock", 0, &[]);
    forward(&mut mock, &rt);
    also(&mut rt, folder.environment("mock.json", &mock));
    select(&mut rt, "Mock");
    show_logs(&mut rt);

    rt.click_by_role("button", ALL);
    rt.frame(1.0 / 60.0);
    click(&mut rt, "menuitem", "Record requests as Routes");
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
    assert!(shown(&rt).contains("Recording requests as Routes"));
    rt.click_by_role("button", "Stop recording");
    rt.frame(1.0 / 60.0);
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
    let file = folder.environment("mock.json", &callbacks_and_a_web_socket(DEAD));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    get(port, "/go");
    // The request, both Callbacks and what the first one asked for.
    wait(&mut rt, "the Callbacks", |w| listed(w) == 4);

    rt.click_by_role("option", &format!("GET http://127.0.0.1:{DEAD}/ 0"));
    rt.frame(1.0 / 60.0);
    let text = shown(&rt);
    for expected in ["Sent by the Callback unheard", "Callback failed"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert_no_route_to_make(&mut rt);
    assert!(!has(&rt, "exchange-tabs"), "nothing was answered");
    rt.click_by_role("option", &format!("GET http://127.0.0.1:{port}/heard 200"));
    rt.frame(1.0 / 60.0);
    rt.click_by_role("button", "Copy as cURL");
    rt.frame(1.0 / 60.0);
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    let url = format!("--request 'GET' 'http://127.0.0.1:{port}/heard'");
    assert!(copied.contains(&url), "{copied}");

    chat(port);
    wait(&mut rt, "the WebSocket", |w| listed(w) == 7);
    rt.click_by_role("option", "WS /chat Message");
    rt.frame(1.0 / 60.0);
    let text = shown(&rt);
    for expected in ["Message from the client at ", "hello", "Route /chat"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!has(&rt, "exchange-tabs"), "it has only one side");
    rt.click_by_role("option", "WS /chat Closed 1000");
    rt.frame(1.0 / 60.0);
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
    let mut mock = callbacks_and_a_web_socket(DEAD);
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
    mock["callbacks"][0]["uri"] = format!("http://127.0.0.1:{DEAD}/").into();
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

    rt.click_by_role("button", "Show 1 more");
    rt.frame(1.0 / 60.0);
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

    rt.click_by_role("button", "Show Logs");
    rt.frame(1.0 / 60.0);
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
    rt.click_by_role("button", opener);
    rt.frame(1.0 / 60.0);
    rt.click_by_role("menuitem", item);
    rt.frame(1.0 / 60.0);
}

/// Agrees to an export with sensitive data. The save dialog, which comes at once, is answered with
/// `file` or cancelled.
fn agree(rt: &mut Runtime<Window>, file: Option<&Path>) {
    rt.click_by_role("button", "Export with sensitive data");
    rt.frame(1.0 / 60.0);
    save_as(rt, file);
}

/// Refuses an export with sensitive data. The question is gone at once.
fn cancel(rt: &mut Runtime<Window>) {
    rt.click_by_role("button", "Cancel");
    rt.frame(1.0 / 60.0);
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

#[test]
fn a_har_file_is_written_though_its_environment_was_closed_since() {
    let folder = Folder::new();
    let hello = route(1, "get", "first", json!({ "body": "hello" }));
    let file = folder.environment("mock.json", &environment("Mock", 0, &[hello]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    get(port, "/first");
    wait(&mut rt, "the request", |w| listed(w) == 1);
    export(&mut rt, ALL, "Export all as HAR…");
    export(&mut rt, "Actions for Mock", "Close");
    wait(&mut rt, "the close", |w| {
        w.workspace.environments.is_empty()
    });
    let out = folder.0.join("all.har");
    save_as(&mut rt, Some(&out));
    assert!(said(&mut rt).starts_with("Exported 1 request. "));
    assert_eq!(entries(&har(&out)), 1);
}

/// Whether the button `key` of the detail is told that it has copied.
fn says_copied(rt: &Runtime<Window>, key: &str) -> bool {
    let environment = rt.state.workspace.selected_environment();
    let part = environment.map(|e| e.logs.part(key.trim_start_matches("copy-")));
    part.is_some_and(|part| rt.state.workspace.copied(&part))
}

/// Picks the tab of the request or of the answer, and lets it arrive.
fn half(rt: &mut Runtime<Window>, name: &str) {
    rt.click_by_role_in("exchange-tabs", "tab", name);
    settle(rt);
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
    rt.click_by_role("option", "GET /first 200");
    rt.frame(1.0 / 60.0);
    half(&mut rt, "Response");
    let places = |rt: &Runtime<Window>| -> Vec<(String, [f32; 4])> {
        let elements = rt.elements().into_iter();
        let others = elements.filter(|e| !e.path.contains("/copied"));
        others.map(|e| (e.path, e.rect)).collect()
    };
    let before = places(&rt);
    for (name, key) in [
        ("Copy as cURL", "copy-curl"),
        ("Copy the headers", "copy-response-headers"),
        ("Copy the body", "copy-response-body"),
    ] {
        let pressed = Instant::now();
        rt.click_by_role("button", name);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(says_copied(&rt, key), "{name}");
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
    rt.click_by_role("option", "GET /second 404");
    rt.frame(1.0 / 60.0);
    right_click(&mut rt, "GET /first 404");
    rt.click_by_role("menuitem", "Copy as cURL");
    rt.frame(1.0 / 60.0);
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    assert!(copied.contains("/first'"), "{copied}");
    // Said by the button in the detail of that request, and not by that of another.
    assert!(says_copied(&rt, "copy-curl"));
    rt.click_by_role("option", "GET /second 404");
    rt.frame(1.0 / 60.0);
    assert!(!says_copied(&rt, "copy-curl"));
    // The button that exports has no such item.
    rt.click_by_role("button", ONE);
    rt.frame(1.0 / 60.0);
    assert!(rt.find_by_role("menuitem", "Copy as cURL").is_err());
}

/// Fails unless the row `name` says `said` to a screen reader, and shows `words`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_outcome(rt: &Runtime<Window>, name: &str, said: &str, words: &str) {
    let row = row(rt, name);
    assert_eq!(row.description.as_deref(), Some(said), "{name}");
    let within = format!("{}/", row.path);
    let elements = rt.elements();
    let mut inside = elements.iter().filter(|e| e.path.starts_with(&within));
    let shown = inside.find(|e| e.key.as_deref() == Some("outcome"));
    let shown = shown.expect("what became of it");
    assert_eq!(shown.text.as_deref(), Some(words), "{name}");
    let end = shown.rect[0] + shown.rect[2];
    assert!(
        end <= row.rect[0] + row.rect[2],
        "{name} runs out of its row"
    );
}

#[test]
fn a_row_says_what_became_of_its_request() {
    let folder = Folder::new();
    let mut mock = callbacks_and_a_web_socket(DEAD);
    let long = "tells the warehouse and the accounting system of the order";
    mock["callbacks"][1]["name"] = long.into();
    let file = folder.environment("mock.json", &mock);
    let target = [route(1, "get", "users", json!({ "body": "[]" }))];
    let target = folder.environment("target.json", &environment("Target", 0, &target));
    let mut rt = started(&folder, &[&file, &target], &["Mock", "Target"]);
    select(&mut rt, "Mock");
    show_logs(&mut rt);
    let port = port(&rt.state, "Mock");
    get(port, "/go");
    get(port, "/nowhere");
    wait(&mut rt, "the requests", |w| listed(w) == 5);
    rt.frame(1.0 / 60.0);
    assert_outcome(&rt, "GET /go 200", "Answered by the Route /go", "OK");
    assert_outcome(&rt, "GET /nowhere 404", "No Route answered", "No Route");
    let callback = format!("GET http://127.0.0.1:{port}/heard 200");
    let said = "Sent by the Callback answered";
    assert_outcome(&rt, &callback, said, "Callback answered");
    let callback = format!("GET http://127.0.0.1:{DEAD}/ 0");
    let (said, words) = (
        format!("Sent by the Callback {long}"),
        format!("Callback {long}"),
    );
    assert_outcome(&rt, &callback, &said, &words);

    let mut proxy = environment("Proxy", 0, &[]);
    proxy["uuid"] = "33333333-3333-4333-8333-333333333339".into();
    forward(&mut proxy, &rt);
    also(&mut rt, folder.environment("proxy.json", &proxy));
    start(&mut rt, "Proxy");
    show_logs(&mut rt);
    get(common::port(&rt.state, "Proxy"), "/users");
    wait(&mut rt, "the request", |w| listed(w) == 1);
    rt.frame(1.0 / 60.0);
    let said = "Answered by the proxy target";
    assert_outcome(&rt, "GET /users 200", said, "Proxied");
}

const SECRET_REQUEST: &str = "GET /go?token=fake-secret HTTP/1.1\r\nHost: localhost\r\n\
    Authorization: Bearer fake-secret\r\nConnection: close\r\n\r\n";

#[test]
fn all_requests_and_one_are_exported_without_secrets() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &callbacks_and_a_web_socket(DEAD));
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
    rt.click_by_role("menuitem", "Export as HAR…");
    rt.frame(1.0 / 60.0);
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
        !effects
            .iter()
            .any(|e| matches!(e, Effect::Background(BackgroundEffect::Later(..)))),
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

    export(&mut rt, ALL, "Export all as HAR…");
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

    rt.click_by_role("option", &format!("GET http://127.0.0.1:{port}/heard 200"));
    rt.frame(1.0 / 60.0);
    export(&mut rt, ONE, "Export as HAR…");
    assert_eq!(save_as(&mut rt, Some(&one)), "get-heard.har");
    assert!(said(&mut rt).starts_with("Exported 1 request. "));
    assert_eq!(entries(&har(&one)), 1);
}

#[test]
fn sensitive_data_is_exported_only_after_a_confirmation() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &callbacks_and_a_web_socket(DEAD));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    send(port, SECRET_REQUEST);
    wait(&mut rt, "the Callbacks", |w| listed(w) == 4);
    let sensitive = "Export HAR with sensitive data…";
    let all_sensitive = "Export all with sensitive data…";

    let rest = "The file contains tokens, cookies, query strings and bodies as they were sent. \
                Anyone who has the file can use them.";
    export(&mut rt, ALL, all_sensitive);
    let asked = shown(&rt);
    let all = format!("This exports all 4 requests. {rest}");
    for expected in ["Export with sensitive data?", &all] {
        assert!(asked.contains(expected), "{expected}: {asked}");
    }
    assert!(rt.file_dialog().is_none(), "asks first");
    cancel(&mut rt);
    assert!(rt.file_dialog().is_none());
    assert!(!shown(&rt).contains("Export with sensitive data?"));

    // The filter is only spoken of when it hides something from a list of all.
    let filter = Action::Logs(LogsAction::Filter("go".into()));
    rt.state.workspace.apply(filter);
    rt.frame(1.0 / 60.0);
    export(&mut rt, ALL, all_sensitive);
    let asked = shown(&rt);
    let all = format!("This exports all 4 requests, including any the filter hides. {rest}");
    assert!(asked.contains(&all), "{asked}");
    cancel(&mut rt);
    rt.click_by_role("option", "GET /go 200");
    rt.frame(1.0 / 60.0);
    export(&mut rt, ONE, sensitive);
    let asked = shown(&rt);
    let one = format!("This exports 1 request. {rest}");
    assert!(asked.contains(&one), "{asked}");
    cancel(&mut rt);

    // Cancelling the save dialog writes nothing.
    export(&mut rt, ALL, all_sensitive);
    let out = folder.0.join("all.har");
    agree(&mut rt, None);
    assert!(rt.state.workspace.note.is_none());
    assert!(!out.exists());

    export(&mut rt, ALL, all_sensitive);
    agree(&mut rt, Some(&out));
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
    let mut environment = callbacks_and_a_web_socket(DEAD);
    environment["routes"][1]["responses"][0]["body"] = long.into();
    let file = folder.environment("mock.json", &environment);
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    show_logs(&mut rt);
    chat(port);
    wait(&mut rt, "the WebSocket", |w| listed(w) == 3);

    export(&mut rt, ALL, "Export all as HAR…");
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
    export(&mut rt, ALL, "Export all with sensitive data…");
    let out = folder.0.join("all.har");
    agree(&mut rt, Some(&out));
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

    export(&mut rt, ALL, "Export all as HAR…");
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
    rt.click_by_role("option", "POST /hello 200");
    rt.frame(1.0 / 60.0);
    for heading in ["Headers (4)", "Query parameters (1)", "Body (5 bytes)"] {
        assert!(rt.find_by_role("button", heading).is_ok(), "{heading}");
    }
    assert!(shown(&rt).contains("unfolded"));

    let headers = "fold-request-headers";
    assert_eq!(open(&mut rt, headers), Some(true));
    rt.click_by_role("button", "Headers (4)");
    rt.frame(1.0 / 60.0);
    assert_eq!(open(&mut rt, headers), Some(false));
    assert!(!shown(&rt).contains("unfolded"));
    assert!(has(&rt, "editor-request-body"));
    rt.click_by_role("button", "Body (5 bytes)");
    rt.frame(1.0 / 60.0);
    assert!(!has(&rt, "editor-request-body"));
    // Copy is a button of its own, and stays.
    assert!(rt.find_by_role("button", "Copy the body").is_ok());
    // The answer folds apart from the request.
    half(&mut rt, "Response");
    assert!(has(&rt, "editor-response-body"));
    half(&mut rt, "Request");

    // Another request, and back.
    for row in ["POST /other 404", "POST /hello 200"] {
        rt.click_by_role("option", row);
        rt.frame(1.0 / 60.0);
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

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn place(rt: &Runtime<Window>, key: &str) -> [f32; 4] {
    let mut elements = rt.elements().into_iter();
    let found = elements.find(|e| !e.exiting && e.key.as_deref() == Some(key));
    found.expect(key).rect
}

#[test]
fn a_request_and_its_answer_are_in_two_tabs_with_the_headers_above_the_body() {
    let folder = Folder::new();
    let hello = route(1, "post", "hello", json!({ "body": "greetings" }));
    let file = folder.environment("mock.json", &environment("Mock", 0, &[hello]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    send(
        port,
        "POST /hello HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\
         Connection: close\r\n\r\nhello",
    );
    get(port, "/other");
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);
    rt.click_by_role("option", "POST /hello 200");
    rt.frame(1.0 / 60.0);
    for (name, here, there) in [
        ("Request", "request", "response"),
        ("Response", "response", "request"),
    ] {
        half(&mut rt, name);
        let [headers, body] = ["headers", "body"].map(|part| place(&rt, &format!("{here}-{part}")));
        assert!(headers[1] + headers[3] < body[1], "{name}");
        for part in ["headers", "body"] {
            assert!(!has(&rt, &format!("{there}-{part}")), "{name}: {part}");
        }
    }
    rt.click_by_role("button", "Copy the headers");
    rt.frame(1.0 / 60.0);
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    assert!(copied.contains("content-length: 9"), "{copied}");

    // The tab stays when another request is selected, and when one arrives.
    rt.click_by_role("option", "GET /other 404");
    rt.frame(1.0 / 60.0);
    assert!(has(&rt, "response-headers") && !has(&rt, "request-headers"));
    get(port, "/third");
    wait(&mut rt, "the third", |w| listed(w) == 3);
    assert!(shown(&rt).contains("/other"));
    assert!(has(&rt, "response-headers"));
    half(&mut rt, "Request");
    assert!(shown(&rt).contains("No body"));
}

#[test]
fn a_tab_of_an_exchange_comes_from_its_side_and_another_request_is_there_at_once() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &environment("Mock", 0, &[]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    get(port, "/first");
    get(port, "/second");
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);
    settle(&mut rt);
    for (name, part, way) in [
        ("Response", "response-headers", 1.0),
        ("Request", "request-headers", -1.0),
    ] {
        rt.click_by_role_in("exchange-tabs", "tab", name);
        rt.frame(1.0 / 60.0);
        let first = place(&rt, part)[0];
        settle(&mut rt);
        let way = (first - place(&rt, part)[0]) * way;
        assert!((4.0..=12.0).contains(&way), "{name} comes from {way}");
    }
    rt.click_by_role("option", "GET /first 404");
    rt.frame(1.0 / 60.0);
    let at_once = place(&rt, "request-headers");
    settle(&mut rt);
    assert_eq!(at_once, place(&rt, "request-headers"));
}

#[test]
fn new_requests_do_not_move_what_is_read() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &environment("Mock", 0, &[]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    for number in 0..40 {
        get(port, &format!("/old-{number}"));
    }
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 40);
    rt.click_by_role("option", "GET /old-35 404");
    rt.frame(1.0 / 60.0);
    let [x, y, ..] = place(&rt, "log-list");
    rt.wheel(x + 20.0, y + 20.0, -300.0);
    settle(&mut rt);
    let read = row(&rt, "GET /old-30 404").rect;
    for number in 0..5 {
        get(port, &format!("/new-{number}"));
    }
    wait(&mut rt, "the new ones", |w| listed(w) == 45);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(row(&rt, "GET /old-30 404").rect, read);
    assert!(shown(&rt).contains("/old-35"), "the detail stays");
}

/// How far the row of a request lies under the top of the list.
fn under_top(rt: &Runtime<Window>, name: &str) -> f32 {
    row(rt, name).rect[1] - place(rt, "log-list")[1]
}

/// The row that has the keyboard.
fn focused(rt: &Runtime<Window>) -> Option<String> {
    let mut elements = rt.elements().into_iter();
    let row = elements.find(|e| !e.exiting && e.focused && e.role == "option")?;
    row.accessible_name
}

/// A Mock Server with 40 requests in its Logs, of which `/old-35` is selected and has the keyboard.
fn reading(folder: &Folder) -> (Runtime<Window>, u16) {
    let file = folder.environment("mock.json", &environment("Mock", 0, &[]));
    let mut rt = started(folder, &[&file], &["Mock"]);
    let port = port(&rt.state, "Mock");
    for number in 0..40 {
        get(port, &format!("/old-{number}"));
    }
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 40);
    rt.click_by_role("option", "GET /old-35 404");
    rt.frame(1.0 / 60.0);
    let key = row(&rt, "GET /old-35 404").key;
    rt.update(move |_, tx| tx.focus(key.unwrap_or_default(), true));
    frames(&mut rt, 40);
    assert_eq!(focused(&rt).as_deref(), Some("GET /old-35 404"));
    (rt, port)
}

fn newest(window: &Window) -> Option<&str> {
    let row = window.workspace.selected_environment()?.logs.rows.first()?;
    row.transaction().map(|t| t.path.as_str())
}

fn keep_at_most(rt: &mut Runtime<Window>, count: usize) {
    let settings = Settings {
        max_transactions: count,
        ..rt.state.workspace.settings.clone()
    };
    rt.update(move |window, tx| window.dispatch(Action::Prefer(Box::new(settings)), tx));
    frames(rt, 40);
}

#[test]
fn a_list_at_its_top_shows_the_newest_request() {
    let folder = Folder::new();
    let (mut rt, port) = reading(&folder);
    let top = under_top(&rt, "GET /old-39 404");

    burst(port, 300);
    get(port, "/last");
    wait(&mut rt, "the burst", |w| newest(w) == Some("/last"));
    frames(&mut rt, 40);
    assert_eq!(under_top(&rt, "GET /last 404"), top);
    assert_eq!(title(&rt), "/old-35", "it stays selected");
    // The keyboard goes on from the row it was in, which is out of sight now.
    let down = |rt: &mut Runtime<Window>| {
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        frames(rt, 40);
    };
    down(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("GET /old-34 404"));
    let [x, y, ..] = place(&rt, "log-list");
    rt.wheel(x + 20.0, y + 20.0, 99999.0);
    frames(&mut rt, 40);

    filter(&mut rt, "old");
    frames(&mut rt, 40);
    assert_eq!(under_top(&rt, "GET /old-39 404"), top);
    get(port, "/hidden");
    get(port, "/old-new");
    wait(&mut rt, "the one found", |w| newest(w) == Some("/old-new"));
    frames(&mut rt, 40);
    assert_eq!(under_top(&rt, "GET /old-new 404"), top);
    assert_eq!(title(&rt), "/old-35");
    filter(&mut rt, "");
    frames(&mut rt, 40);

    // The oldest fall out, the one that is read too.
    keep_at_most(&mut rt, 30);
    for number in 0..35 {
        get(port, &format!("/more-{number}"));
    }
    wait(&mut rt, "the last", |w| newest(w) == Some("/more-34"));
    frames(&mut rt, 40);
    assert_eq!(listed(&rt.state), 30);
    assert_eq!(under_top(&rt, "GET /more-34 404"), top);
    assert_eq!(title(&rt), "/old-35");
}

#[test]
fn a_list_that_is_scrolled_keeps_its_place_through_a_burst_a_filter_and_the_limit() {
    let folder = Folder::new();
    let (mut rt, port) = reading(&folder);
    let scroll = |rt: &mut Runtime<Window>| {
        let [x, y, ..] = place(rt, "log-list");
        rt.wheel(x + 20.0, y + 20.0, -150.0);
        frames(rt, 40);
    };
    scroll(&mut rt);
    let read = under_top(&rt, "GET /old-32 404");
    let stays = |rt: &Runtime<Window>, read: f32, when: &str| {
        assert_eq!(under_top(rt, "GET /old-32 404"), read, "{when}");
        assert_eq!(title(rt), "/old-35", "{when}");
        assert_eq!(focused(rt).as_deref(), Some("GET /old-35 404"), "{when}");
    };

    burst(port, 300);
    get(port, "/last");
    wait(&mut rt, "the burst", |w| newest(w) == Some("/last"));
    frames(&mut rt, 40);
    stays(&rt, read, "a burst");

    // The 20 oldest of 341 fall out while new ones come.
    keep_at_most(&mut rt, 321);
    get(port, "/a");
    get(port, "/b");
    wait(&mut rt, "two more", |w| newest(w) == Some("/b"));
    frames(&mut rt, 40);
    assert_eq!(listed(&rt.state), 321);
    stays(&rt, read, "the limit");

    filter(&mut rt, "old");
    frames(&mut rt, 40);
    let [x, y, ..] = place(&rt, "log-list");
    rt.wheel(x + 20.0, y + 20.0, 9000.0);
    frames(&mut rt, 40);
    scroll(&mut rt);
    let read = under_top(&rt, "GET /old-32 404");
    get(port, "/hidden");
    get(port, "/old-new");
    wait(&mut rt, "the one found", |w| newest(w) == Some("/old-new"));
    frames(&mut rt, 40);
    stays(&rt, read, "a filter");
}

/// The last row that is in the list as a whole.
fn last_in_sight(rt: &Runtime<Window>) -> Option<String> {
    let [_, y, _, height] = place(rt, "log-list");
    let rows = rt.elements().into_iter().filter(|e| {
        let inside = e.rect[1] >= y && e.rect[1] + e.rect[3] <= y + height;
        !e.exiting && e.role == "option" && inside
    });
    let last = rows.max_by(|a, b| a.rect[1].total_cmp(&b.rect[1]))?;
    last.accessible_name
}

/// What has the keyboard, by its key or that of the field it is in, and whether that shows.
fn keyboard(rt: &Runtime<Window>) -> Option<(String, bool)> {
    let mut elements = rt.elements().into_iter();
    let at = elements.find(|e| !e.exiting && e.focused)?;
    let key = if at.path.contains("/log-filter/") {
        "log-filter".to_owned()
    } else {
        at.key.unwrap_or_default()
    };
    Some((key, at.focus_visible))
}

#[test]
fn when_the_focused_request_falls_out_the_nearest_one_left_has_the_keyboard() {
    let folder = Folder::new();
    let (mut rt, port) = reading(&folder);
    keep_at_most(&mut rt, 30);
    let send = |rt: &mut Runtime<Window>, name: &str, count: usize| {
        for number in 0..count {
            get(port, &format!("/{name}-{number}"));
        }
        let last = format!("/{name}-{}", count - 1);
        wait(rt, "the last", |w| newest(w) == Some(&last));
        frames(rt, 40);
    };
    // The list stays at its top, so the nearest one is the last in sight.
    let top = under_top(&rt, "GET /old-39 404");
    send(&mut rt, "new", 35);
    assert_eq!(under_top(&rt, "GET /new-34 404"), top);
    let last = last_in_sight(&rt);
    assert!(last.is_some());
    assert_eq!(focused(&rt), last);
    assert!(keyboard(&rt).is_some_and(|(_, shows)| shows));
    assert_eq!(title(&rt), "/old-35", "what is read stays");
    assert!(shown(&rt).contains("No Route answered"));

    // Also when nothing that was listed is left.
    burst(port, 60);
    send(&mut rt, "more", 1);
    assert_eq!(focused(&rt), last_in_sight(&rt));
    assert_eq!(title(&rt), "/old-35");

    // At the end of the list that is the oldest left.
    let [x, y, ..] = place(&rt, "log-list");
    rt.wheel(x + 20.0, y + 20.0, -99999.0);
    frames(&mut rt, 40);
    let oldest = |w: &Window| {
        let logs = &w.workspace.selected_environment()?.logs;
        Some(format!("entry-{}", logs.rows.last()?.id))
    };
    let key = oldest(&rt.state).unwrap_or_default();
    rt.update(move |_, tx| tx.focus(key, true));
    frames(&mut rt, 40);
    send(&mut rt, "one", 1);
    assert_eq!(keyboard(&rt).map(|(key, _)| key), oldest(&rt.state));
    assert_eq!(title(&rt), "/old-35");

    // The filter is left when it finds nothing any more.
    filter(&mut rt, "more");
    frames(&mut rt, 40);
    let key = row(&rt, "GET /more-0 404").key.unwrap_or_default();
    rt.update(move |_, tx| tx.focus(key, true));
    frames(&mut rt, 40);
    for number in 0..31 {
        get(port, &format!("/other-{number}"));
    }
    wait(&mut rt, "an empty list", |w| listed(w) == 0);
    frames(&mut rt, 40);
    assert_eq!(keyboard(&rt), Some(("log-filter".to_owned(), true)));
}

#[test]
fn new_requests_take_the_keyboard_from_nothing_else() {
    let folder = Folder::new();
    let (mut rt, port) = reading(&folder);
    keep_at_most(&mut rt, 30);
    rt.update(|_, tx| tx.focus("log-filter", true));
    frames(&mut rt, 40);
    burst(port, 60);
    get(port, "/last");
    wait(&mut rt, "the last", |w| newest(w) == Some("/last"));
    frames(&mut rt, 40);
    assert_eq!(keyboard(&rt), Some(("log-filter".to_owned(), true)));
}

#[test]
fn a_cleared_list_leaves_the_keyboard_on_its_menu() {
    let folder = Folder::new();
    let (mut rt, _) = reading(&folder);
    // As the Admin API does it, with the keyboard still in the list.
    rt.update(|window, tx| window.dispatch(Action::Logs(LogsAction::Clear), tx));
    frames(&mut rt, 40);
    assert_eq!(keyboard(&rt), Some(("logs-actions".to_owned(), true)));

    let (mut rt, _) = reading(&folder);
    clear(&mut rt);
    frames(&mut rt, 40);
    let key = keyboard(&rt).map(|(key, _)| key);
    assert_eq!(key.as_deref(), Some("logs-actions"));
}

#[test]
fn after_clear_the_list_starts_at_its_top_again() {
    let folder = Folder::new();
    let (mut rt, port) = reading(&folder);
    let top = under_top(&rt, "GET /old-39 404");
    let [x, y, ..] = place(&rt, "log-list");
    rt.wheel(x + 20.0, y + 20.0, -600.0);
    frames(&mut rt, 40);
    clear(&mut rt);
    frames(&mut rt, 40);
    for number in 0..40 {
        get(port, &format!("/new-{number}"));
        rt.frame(1.0 / 60.0);
    }
    wait(&mut rt, "the new ones", |w| newest(w) == Some("/new-39"));
    frames(&mut rt, 40);
    assert_eq!(under_top(&rt, "GET /new-39 404"), top);
}

#[test]
fn a_long_header_without_a_space_stays_in_the_pane() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &environment("Mock", 0, &[]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let long = "0123456789abcdef".repeat(20);
    send(
        port(&rt.state, "Mock"),
        &format!(
            "GET /long HTTP/1.1\r\nHost: localhost\r\nX-Long: {long}\r\nConnection: close\r\n\r\n"
        ),
    );
    show_logs(&mut rt);
    wait(&mut rt, "the request", |w| listed(w) == 1);
    let [x, _, width, _] = place(&rt, "request-headers");
    let mut elements = rt.elements().into_iter();
    let value = elements.find(|e| e.text.as_deref() == Some(&long));
    let value = value.expect("the value").rect;
    assert!(value[0] + value[2] <= x + width, "{value:?}");
    assert!(value[3] > 40.0, "it has more than one line: {value:?}");
}

/// Types `words` into the filter.
fn filter(rt: &mut Runtime<Window>, words: &str) {
    let filter = Action::Logs(LogsAction::Filter(words.to_owned()));
    rt.update(move |window, tx| window.dispatch(filter, tx));
}

/// The path or address at the top of the detail.
fn title(rt: &Runtime<Window>) -> String {
    let mut elements = rt.elements().into_iter();
    let title = elements.find(|e| !e.exiting && e.key.as_deref() == Some("request-path"));
    title.and_then(|e| e.text).unwrap_or_default()
}

/// What the row `name` shows that starts with `start`, and its tooltip.
fn words(rt: &Runtime<Window>, name: &str, start: &str) -> Option<(String, Option<String>)> {
    let within = format!("{}/", row(rt, name).path);
    let mut elements = rt.elements().into_iter();
    let found = elements.find(|e| {
        let text = e.text.as_deref().unwrap_or_default();
        e.path.starts_with(&within) && text.starts_with(start)
    });
    found.map(|e| (e.text.unwrap_or_default(), e.help))
}

#[test]
fn a_row_leaves_out_the_path_prefix_and_everything_else_keeps_it() {
    let folder = Folder::new();
    let mut mock = callbacks_and_a_web_socket(DEAD);
    mock["endpointPrefix"] = "api/v1".into();
    mock["routes"][1]["endpoint"] = "orders".into();
    let hook = format!("http://127.0.0.1:{DEAD}/hooks/orders?id=1");
    mock["callbacks"][0]["uri"] = hook.as_str().into();
    let file = folder.environment("mock.json", &mock);
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    get(port, "/api/v1/orders?page=2");
    get(port, "/api/v10/x");
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);

    let (shown, whole) = words(&rt, "GET /api/v1/orders 200", "/").expect("a path");
    assert_eq!(shown.as_str(), "/orders?page=2");
    assert_eq!(whole.as_deref(), Some("/api/v1/orders?page=2"));
    let (shown, _) = words(&rt, "GET /api/v10/x 404", "/").expect("a path");
    assert_eq!(shown.as_str(), "/api/v10/x", "only the same letters");

    rt.click_by_role("option", "GET /api/v1/orders 200");
    rt.frame(1.0 / 60.0);
    assert_eq!(title(&rt), "/api/v1/orders?page=2");
    rt.click_by_role("button", "Copy as cURL");
    rt.frame(1.0 / 60.0);
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    assert!(copied.contains("/api/v1/orders?page=2"), "{copied}");

    for (words, found) in [("/orders", 1), ("/api/v1/orders", 1), ("/api/v1", 2)] {
        filter(&mut rt, words);
        assert_eq!(listed(&rt.state), found, "{words}");
    }

    // A Callback shows the path of its address, if there is one.
    get(port, "/api/v1/go");
    filter(&mut rt, "callback");
    wait(&mut rt, "the Callbacks", |w| listed(w) == 2);
    rt.frame(1.0 / 60.0);
    let (shown, whole) = words(&rt, &format!("GET {hook} 0"), "/").expect("a path");
    assert_eq!(shown.as_str(), "/hooks/orders?id=1");
    assert_eq!(whole.as_deref(), Some(hook.as_str()));
    let bare = mock["callbacks"][1]["uri"].as_str().unwrap_or_default();
    let (shown, _) = words(&rt, &format!("GET {bare} 0"), "http").expect("an address");
    assert_eq!(shown.as_str(), bare);
    rt.click_by_role("option", &format!("GET {hook} 0"));
    rt.frame(1.0 / 60.0);
    assert_eq!(title(&rt), hook);
    rt.click_by_role("button", "Copy as cURL");
    rt.frame(1.0 / 60.0);
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    assert!(copied.contains(&hook), "{copied}");
    filter(&mut rt, &hook);
    assert_eq!(listed(&rt.state), 1);
}

#[test]
fn one_thing_scrolls_in_a_tab_with_a_long_body() {
    let folder = Folder::new();
    let long = "a line of the body\n".repeat(500);
    let routes = [route(1, "get", "long", json!({ "body": long }))];
    let file = folder.environment("mock.json", &environment("Mock", 0, &routes));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    get(port(&rt.state, "Mock"), "/long");
    show_logs(&mut rt);
    wait(&mut rt, "the request", |w| listed(w) == 1);
    half(&mut rt, "Response");
    let before = place(&rt, "response-body");
    assert!(before[3] > 9000.0, "all of it is laid out: {before:?}");
    let [x, y, width, _] = place(&rt, "response-headers");
    rt.wheel(x + width / 2.0, y + 10.0, -600.0);
    settle(&mut rt);
    let moved = place(&rt, "response-body");
    assert!(moved[1] < before[1] - 300.0, "{before:?} {moved:?}");
    // With the pointer over the text, the same thing scrolls on.
    rt.wheel(x + width / 2.0, y + 40.0, -600.0);
    settle(&mut rt);
    let again = place(&rt, "response-body");
    assert!(again[1] < moved[1] - 300.0, "{moved:?} {again:?}");
}

#[test]
fn record_picked_in_the_menu_while_the_server_stops_records() {
    let folder = Folder::new();
    let slow = route(
        1,
        "get",
        "slow",
        json!({ "body": "late", "latency": 60_000 }),
    );
    let file = folder.environment("mock.json", &environment("Mock", 0, &[slow]));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    // A request in flight makes the stop take its full time limit.
    let mut held = TcpStream::connect(("127.0.0.1", port(&rt.state, "Mock"))).expect("a client");
    held.write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("a request");
    thread::sleep(Duration::from_millis(100));
    show_logs(&mut rt);
    let id = named(&rt.state, "Mock").id;
    rt.update(move |window, tx| window.dispatch(Action::Server(ServerAction::Stop(id)), tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(named(&rt.state, "Mock").server, Server::Stopping);

    click(&mut rt, "button", ALL);
    click(&mut rt, "menuitem", "Record requests as Routes");
    assert_eq!(named(&rt.state, "Mock").server, Server::Stopping);
    wait(&mut rt, "the next start", |w| {
        matches!(named(w, "Mock").server, Server::Running { .. })
    });
    assert!(named(&rt.state, "Mock").logs.recording);

    get(port(&rt.state, "Mock"), "/new");
    wait(&mut rt, "the request", |w| listed(w) > 0);
}

#[test]
fn logs_say_to_start_the_mock_server_only_when_that_can_be_done() {
    let folder = Folder::new();
    let file = folder.environment("mock.json", &environment("Mock", 0, &[]));
    let mut rt = started(&folder, &[&file], &[]);
    show_logs(&mut rt);
    let to_start = "Start the Mock Server and send it one.";
    for (server, words) in [
        (Server::Stopped, to_start),
        (Server::Starting, "Send one to see it here."),
        (Server::Running { port: 3000 }, "Send one to see it here."),
        (Server::Stopping, "The Mock Server is stopping."),
        (Server::Failed("no".to_owned()), to_start),
    ] {
        let at = format!("{server:?}");
        rt.update(|window, _| window.workspace.environments[0].server = server);
        settle(&mut rt);
        let shown = shown(&rt);
        assert!(shown.contains(words), "{at}: {shown}");
        assert_eq!(shown.contains(to_start), words == to_start, "{at}");
        assert_eq!(has(&rt, "start-from-logs"), words == to_start, "{at}");
    }
}

#[test]
fn a_body_that_reads_like_the_mark_of_a_file_is_text_and_a_file_is_not() {
    let folder = Folder::new();
    let marker = "#######BINARY-CONTENT#######";
    std::fs::write(folder.0.join("sent.bin"), "content").expect("writes");
    let routes = [
        route(1, "post", "marker", json!({ "body": marker })),
        route(
            2,
            "get",
            "file",
            json!({ "bodyType": "FILE", "filePath": "sent.bin", "sendFileAsBody": true }),
        ),
    ];
    let file = folder.environment("mock.json", &environment("Mock", 0, &routes));
    let mut rt = started(&folder, &[&file], &["Mock"]);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let port = port(&rt.state, "Mock");
    let request = format!(
        "POST /marker HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n\
         \r\n{marker}",
        marker.len()
    );
    assert_eq!(send(port, &request).body, marker.as_bytes());
    assert_eq!(get(port, "/file").body, b"content");
    show_logs(&mut rt);
    wait(&mut rt, "the requests", |w| listed(w) == 2);

    click(&mut rt, "option", "POST /marker 200");
    let logs = &rt.state.form.logs;
    for body in [&logs.request_body, &logs.response_body] {
        let edit = body.as_ref().and_then(|body| body.edit.as_ref());
        assert_eq!(edit.map(|edit| edit.text.as_str()), Some(marker));
    }
    click(&mut rt, "button", "Copy as cURL");
    let copied = clipboard.text().map_or_else(String::new, |t| t.to_string());
    let data = format!("--data-raw '{marker}'");
    assert!(copied.ends_with(&data), "{copied}");
    let said = create_route(&mut rt, "POST /marker 200");
    assert!(said.ends_with("created"), "{said}");
    let document = rt.state.workspace.document().expect("is loaded");
    let made = document.environment.routes.last();
    assert_eq!(made.map(|r| r.responses[0].body.as_str()), Some(marker));

    let said = create_route(&mut rt, "GET /file 200");
    assert!(said.contains("sent from a file"), "{said}");
    let body = rt.state.form.logs.response_body.as_ref();
    assert!(body.is_some_and(|body| body.edit.is_none()));
}
