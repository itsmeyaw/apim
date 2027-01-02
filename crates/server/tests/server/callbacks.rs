//! Callbacks: what a Mock Server sends after it has answered.

use std::time::{Duration, Instant};

use mockaw_server::{AdminApi, Event, MAX_STORED_BODY, Options, Transaction};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{advance, pause, resume, sleep, timeout};

use crate::support::{Server, environment, route, send, start, start_with, uuid};

/// What the target of a Callback received.
#[derive(Debug)]
struct Received {
    /// `POST /path HTTP/1.1`.
    line: String,
    /// Names in lower case.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// A server that answers every request with `answer`, and tells what it got.
struct Target {
    url: String,
    received: mpsc::UnboundedReceiver<Received>,
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn read_request(stream: &mut TcpStream) -> Option<Received> {
    let mut bytes = Vec::new();
    let end = loop {
        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break end;
        }
        if stream.read_buf(&mut bytes).await.expect("reads") == 0 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&bytes[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let line = lines.next().unwrap_or_default().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(key, value)| (key.to_ascii_lowercase(), value.to_owned()))
        .collect();
    let mut received = Received {
        line,
        headers,
        body: bytes.split_off(end + 4),
    };
    let length = received.header("content-length");
    let length: usize = length.map_or(0, |length| length.parse().expect("length"));
    while received.body.len() < length {
        if stream.read_buf(&mut received.body).await.expect("reads") == 0 {
            return None;
        }
    }
    Some(received)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn target(answer: &'static str) -> Target {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let (got, received) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let got = got.clone();
            tokio::spawn(async move {
                while let Some(request) = read_request(&mut stream).await {
                    drop(got.send(request));
                    drop(stream.write_all(answer.as_bytes()).await);
                }
            });
        }
    });
    Target { url, received }
}

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 4\r\ncontent-type: text/plain\r\n\r\ndone";

impl Target {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    async fn next(&mut self) -> Received {
        let next = timeout(Duration::from_secs(10), self.received.recv()).await;
        next.expect("a Callback in time").expect("target runs")
    }
}

fn callback(name: &str, method: &str, uri: &str, changes: Value) -> Value {
    let mut callback = json!({
        "uuid": uuid(name), "id": "abcd", "name": name, "documentation": "", "method": method,
        "uri": uri, "headers": [], "bodyType": "INLINE", "body": "", "databucketID": "",
        "filePath": "", "sendFileAsBody": false,
    });
    if let (Some(target), Value::Object(changes)) = (callback.as_object_mut(), changes) {
        target.extend(changes);
    }
    callback
}

/// A Route that answers `body` and sends the named Callbacks, each after its latency.
fn calling(endpoint: &str, body: &str, callbacks: &[(&str, u64)], changes: Value) -> Value {
    let mut route = route("post", endpoint, body);
    route["method"] = "all".into();
    let invocations: Vec<Value> = callbacks
        .iter()
        .map(|&(name, latency)| json!({ "uuid": uuid(name), "latency": latency }))
        .collect();
    let response = &mut route["responses"][0];
    response["callbacks"] = invocations.into();
    if let (Some(target), Value::Object(changes)) = (response.as_object_mut(), changes) {
        target.extend(changes);
    }
    route
}

/// A server with one Route `/go` that sends `callback`.
async fn sending(callback: Value, changes: Value) -> Server {
    let name = callback["name"].as_str().unwrap_or_default().to_owned();
    let routes = [calling("go", "answered", &[(&name, 0)], json!({}))];
    let mut environment_changes = json!({ "callbacks": [callback] });
    if let (Some(target), Value::Object(changes)) = (environment_changes.as_object_mut(), changes) {
        target.extend(changes);
    }
    start(&routes, environment_changes).await
}

fn post(path: &str, headers: &str, body: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Length: {}\r\n\
         {headers}\r\n{body}",
        body.len()
    )
}

/// Waits until `found` gives something.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn until<T>(mut found: impl FnMut() -> Option<T>) -> T {
    let waiting = async {
        loop {
            if let Some(found) = found() {
                return found;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), waiting)
        .await
        .expect("in time")
}

/// The records of `count` Callbacks.
async fn records(server: &Server, count: usize) -> Vec<std::sync::Arc<Transaction>> {
    until(|| {
        let kept = server.server.transactions().list();
        let sent: Vec<_> = kept.into_iter().filter(|t| t.callback.is_some()).collect();
        (sent.len() >= count).then_some(sent)
    })
    .await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn errors(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock");
    let messages = events.iter().filter_map(|event| match event {
        Event::Error { message, .. } => Some(message.clone()),
        _ => None,
    });
    messages.collect()
}

async fn error_with(server: &Server, part: &str) -> String {
    until(|| {
        errors(server)
            .into_iter()
            .find(|message| message.contains(part))
    })
    .await
}

#[tokio::test]
async fn templates_fill_the_url_headers_and_body_and_the_exchange_is_recorded() {
    let mut target = target(OK).await;
    let uri = format!(
        "{}/hook/{{{{body 'id'}}}}?q={{{{queryParam 'q'}}}}",
        target.url
    );
    let server = sending(
        callback(
            "notify",
            "put",
            &uri,
            json!({
                "headers": [
                    { "key": "X-From", "value": "{{method}}" },
                    { "key": "Authorization", "value": "Bearer secret" },
                ],
                "body": "id={{body 'id'}}",
            }),
        ),
        json!({}),
    )
    .await;

    let reply = send(
        server.address(),
        &post(
            "/go?q=a%20b",
            "Content-Type: application/json\r\n",
            r#"{"id":7}"#,
        ),
    )
    .await;
    assert_eq!(reply.text(), "answered");

    let got = target.next().await;
    assert_eq!(got.line, "PUT /hook/7?q=a%20b HTTP/1.1");
    assert_eq!(got.text(), "id=7");
    assert_eq!(got.header("x-from"), Some("POST"));
    assert_eq!(got.header("authorization"), Some("Bearer secret"));
    assert_eq!(got.header("content-type"), Some("text/plain;charset=UTF-8"));
    assert_eq!(got.header("content-length"), Some("4"));
    assert_eq!(got.header("x-mockoon-callback-depth"), Some("1"));

    let record = records(&server, 1).await.remove(0);
    assert_eq!(record.callback.as_deref(), Some("notify"));
    let entry = record.log_entry();
    assert_eq!(entry["type"], "callback");
    assert_eq!(entry["routeUUID"], "");
    assert_eq!(entry["request"]["method"], "put");
    assert_eq!(
        entry["request"]["urlPath"],
        format!("{}/hook/7?q=a b", target.url)
    );
    assert_eq!(entry["request"]["queryParams"], json!({ "q": "a b" }));
    assert_eq!(entry["request"]["route"], Value::Null);
    assert_eq!(entry["request"]["body"], "id=7");
    assert_eq!(entry["response"]["statusCode"], 200);
    assert_eq!(entry["response"]["statusMessage"], "OK");
    assert_eq!(entry["response"]["body"], "done");
    let headers = entry["request"]["headers"].to_string();
    assert!(headers.contains("Bearer [REDACTED]") && !headers.contains("secret"));
}

#[tokio::test]
async fn the_response_does_not_wait_for_the_callback() {
    // It never answers.
    let mut target = target("").await;
    let server = sending(callback("slow", "post", &target.url, json!({})), json!({})).await;

    let reply = timeout(Duration::from_secs(10), server.get("/go")).await;

    assert_eq!(reply.expect("answered").text(), "answered");
    target.next().await;
}

#[tokio::test]
async fn a_callback_waits_its_latency() {
    let mut target = target(OK).await;
    let routes = [calling("go", "", &[("late", 300)], json!({}))];
    let callbacks = json!({ "callbacks": [callback("late", "get", &target.url, json!({}))] });
    let server = start(&routes, callbacks).await;

    let asked = Instant::now();
    server.get("/go").await;
    target.next().await;

    // Timers may be coarse.
    assert!(asked.elapsed() >= Duration::from_millis(280));
}

#[tokio::test]
async fn a_callback_has_the_headers_that_mockoons_has() {
    let mut target = target(OK).await;
    let server = sending(callback("plain", "get", &target.url, json!({})), json!({})).await;

    server.get("/go").await;

    let received = target.next().await;
    for (name, value) in [
        ("accept", "*/*"),
        ("accept-language", "*"),
        ("connection", "keep-alive"),
        ("sec-fetch-mode", "cors"),
    ] {
        assert_eq!(received.header(name), Some(value), "{name}");
    }
}

#[tokio::test]
async fn only_post_put_and_patch_send_a_body() {
    let mut target = target(OK).await;
    for method in ["get", "head", "delete", "options", "post", "put", "patch"] {
        let changes = json!({ "body": "content" });
        let server = sending(callback("any", method, &target.url, changes), json!({})).await;
        server.get("/go").await;

        let got = target.next().await;

        let upper = method.to_ascii_uppercase();
        assert!(got.line.starts_with(&upper), "{}", got.line);
        if ["post", "put", "patch"].contains(&method) {
            assert_eq!(got.text(), "content", "{method}");
        } else {
            assert_eq!(got.text(), "", "{method}");
            assert_eq!(got.header("content-type"), None, "{method}");
        }
    }
}

#[tokio::test]
async fn a_data_bucket_gives_the_body_as_json() {
    let mut target = target(OK).await;
    let bucket = json!({
        "uuid": uuid("bucket"), "id": "bkt1", "name": "users", "documentation": "",
        "value": "[{\"name\": \"{{lowercase 'ADA'}}\"}]",
    });
    let changes = json!({ "bodyType": "DATABUCKET", "databucketID": "bkt1" });
    let server = sending(
        callback("data", "post", &target.url, changes),
        json!({ "data": [bucket] }),
    )
    .await;

    server.get("/go").await;

    assert_eq!(target.next().await.text(), r#"[{"name":"ada"}]"#);
}

#[tokio::test]
async fn a_body_over_64_mib_is_not_sent() {
    // Short as a Template and long as JSON, where `1e20` is written out in full.
    let items = vec!["1e20"; 1000].join(",");
    let bucket = json!({
        "uuid": uuid("bucket"), "id": "big1", "name": "big", "documentation": "",
        "value": format!("[{{{{#repeat 3400}}}}{items}{{{{/repeat}}}}]"),
    });
    let changes = json!({ "bodyType": "DATABUCKET", "databucketID": "big1" });
    let server = sending(
        callback("big", "post", "http://127.0.0.1:1", changes),
        json!({ "data": [bucket] }),
    )
    .await;

    server.get("/go").await;

    let message = error_with(&server, "`big` was not sent").await;
    assert!(message.contains("larger than 64 MiB"), "{message}");
}

#[tokio::test]
async fn a_response_without_templating_sends_the_body_as_written() {
    let mut target = target(OK).await;
    let uri = format!("{}/{{{{method}}}}", target.url);
    let changes = json!({ "body": "{{method}}" });
    let routes = [calling(
        "go",
        "",
        &[("raw", 0)],
        json!({ "disableTemplating": true }),
    )];
    let callbacks = json!({ "callbacks": [callback("raw", "post", &uri, changes)] });
    let server = start(&routes, callbacks).await;

    server.get("/go").await;

    let got = target.next().await;
    assert_eq!(got.line, "POST /GET HTTP/1.1");
    assert_eq!(got.text(), "{{method}}");
}

/// A folder with `files` for one test.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("mockaw-callbacks-{}-{name}", std::process::id()));
    for (path, content) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, content).expect("write");
    }
    root
}

async fn sending_from(folder: std::path::PathBuf, callback: Value) -> Server {
    let name = callback["name"].as_str().unwrap_or_default().to_owned();
    let routes = [calling("go", "answered", &[(&name, 0)], json!({}))];
    let options = Options {
        folder,
        ..Options::default()
    };
    let changes = json!({ "callbacks": [callback] });
    start_with(environment(&routes, changes), options).await
}

fn file_callback(name: &str, uri: &str, path: &str, as_body: bool) -> Value {
    let changes = json!({ "bodyType": "FILE", "filePath": path, "sendFileAsBody": as_body });
    callback(name, "post", uri, changes)
}

#[tokio::test]
async fn a_file_as_the_body_has_its_type_and_is_a_template_if_it_is_text() {
    let mut target = target(OK).await;
    let folder = folder(
        "body",
        &[
            ("a.json", br#"{"m":"{{method}}"}"#),
            ("a.bin", b"\0\xff{{method}}"),
        ],
    );
    let json = file_callback("json", &target.url, "a.json", true);
    let server = sending_from(folder.clone(), json).await;
    server.get("/go").await;
    let got = target.next().await;
    assert_eq!(got.text(), r#"{"m":"GET"}"#);
    assert_eq!(got.header("content-type"), Some("application/json"));

    let binary = file_callback("bin", &target.url, "a.bin", true);
    let server = sending_from(folder, binary).await;
    server.get("/go").await;
    let got = target.next().await;
    assert_eq!(got.body, b"\0\xff{{method}}");
    assert_eq!(got.header("content-type"), Some("application/octet-stream"));
}

#[tokio::test]
async fn a_file_that_is_not_the_body_goes_in_a_form() {
    let mut target = target(OK).await;
    let folder = folder("form", &[("a.txt", b"as is {{method}}")]);
    let server = sending_from(folder, file_callback("form", &target.url, "a.txt", false)).await;
    server.get("/go").await;

    let got = target.next().await;

    let content_type = got.header("content-type").expect("type");
    let boundary = content_type
        .strip_prefix("multipart/form-data; boundary=")
        .expect("a form");
    let expected = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"blob\"\r\n\
         Content-Type: application/octet-stream\r\n\r\nas is {{{{method}}}}\r\n--{boundary}--\r\n"
    );
    assert_eq!(got.text(), expected);
    let entry = records(&server, 1).await[0].log_entry();
    assert_eq!(entry["request"]["body"], "<buffer of a.txt>");
}

#[tokio::test]
async fn a_file_that_cannot_be_read_or_may_not_be_stops_only_its_callback() {
    let mut target = target(OK).await;
    let root = folder("allowed", &[("secret.txt", b"secret"), ("env/a.txt", b"a")]);
    let outside = format!("{}/outside", target.url);
    let callbacks = json!([
        file_callback("missing", &target.url, "nope.txt", true),
        file_callback("outside", &outside, "../secret.txt", true),
        callback("fine", "post", &target.url, json!({ "body": "fine" })),
    ]);
    let routes = [calling(
        "go",
        "answered",
        &[("missing", 0), ("outside", 0), ("fine", 0)],
        json!({}),
    )];
    let options = Options {
        folder: root.join("env"),
        allowed_folders: Some(vec![root.join("env")]),
        ..Options::default()
    };
    let changes = json!({ "callbacks": callbacks });
    let server = start_with(environment(&routes, changes), options).await;

    assert_eq!(server.get("/go").await.text(), "answered");

    assert_eq!(target.next().await.text(), "fine");
    for name in ["missing", "outside"] {
        let message = error_with(&server, &format!("`{name}`")).await;
        assert!(message.starts_with("Error while attaching file to callback request: "));
    }
    assert!(target.received.try_recv().is_err());
}

#[tokio::test]
async fn a_relative_url_is_this_server_with_its_prefix_or_the_public_base_url() {
    let routes = [
        calling("go", "answered", &[("own", 0)], json!({})),
        route("post", "hook", "hooked"),
    ];
    let callbacks = json!({ "callbacks": [callback("own", "post", "/hook", json!({}))],
        "endpointPrefix": "api" });
    let server = start(&routes, callbacks.clone()).await;
    server.get("/api/go").await;

    let record = records(&server, 1).await.remove(0);
    assert_eq!(record.path, format!("http://{}/api/hook", server.address()));
    assert_eq!(record.status, 200);

    let mut target = target(OK).await;
    let options = Options {
        public_base_url: Some(target.url.clone()),
        ..Options::default()
    };
    let server = start_with(environment(&routes, callbacks), options).await;
    server.get("/api/go").await;
    assert_eq!(target.next().await.line, "POST /api/hook HTTP/1.1");
}

/// How many requests a server has had for `path`, Callbacks left out.
fn received(server: &Server, path: &str) -> usize {
    let kept = server.server.transactions().list();
    let requests = kept.iter().filter(|t| t.callback.is_none());
    requests.filter(|t| t.path == path).count()
}

#[tokio::test]
async fn a_server_that_calls_itself_stops_at_the_depth_limit() {
    let routes = [calling("loop", "", &[("again", 0)], json!({}))];
    let callbacks = json!({ "callbacks": [callback("again", "post", "/loop", json!({}))] });
    let options = Options {
        max_callback_depth: 3,
        ..Options::default()
    };
    let server = start_with(environment(&routes, callbacks), options).await;

    server.get("/loop").await;

    let message = error_with(&server, "Max callback depth reached (3)").await;
    assert!(message.contains("prevent infinite loops"));
    records(&server, 3).await;
    assert_eq!(received(&server, "/loop"), 4);
}

#[tokio::test]
async fn the_depth_travels_between_two_servers() {
    let routes = [calling("pong", "", &[("ping", 0)], json!({}))];
    let options = Options {
        max_callback_depth: 4,
        ..Options::default()
    };
    // The first is started to learn an address for the second, then told where to send.
    let first = start_with(environment(&routes, json!({})), options.clone()).await;
    let to_first = format!("http://{}/pong", first.address());
    let second = start_with(
        environment(
            &routes,
            json!({ "callbacks": [callback("ping", "post", &to_first, json!({}))] }),
        ),
        options,
    )
    .await;
    let to_second = format!("http://{}/pong", second.address());
    let callbacks = json!({ "callbacks": [callback("ping", "post", &to_second, json!({}))] });
    first
        .server
        .update(environment(&routes, callbacks), Vec::new())
        .expect("updates");

    first.get("/pong").await;

    error_with(&first, "Max callback depth reached (4)").await;
    assert_eq!(received(&first, "/pong") + received(&second, "/pong"), 5);
}

#[tokio::test]
async fn a_request_that_is_deep_already_sends_nothing() {
    let mut target = target(OK).await;
    let server = sending(callback("deep", "get", &target.url, json!({})), json!({})).await;

    for depth in ["100", "101", "999999999999999999999999"] {
        let request = format!(
            "GET /go HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
             X-Mockoon-Callback-Depth: {depth}\r\n\r\n"
        );
        assert_eq!(send(server.address(), &request).await.text(), "answered");
    }
    // A depth that is no number counts as none.
    let request = "GET /go HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
                   X-Mockoon-Callback-Depth: -5\r\n\r\n";
    send(server.address(), request).await;

    assert_eq!(
        target.next().await.header("x-mockoon-callback-depth"),
        Some("1")
    );
    assert_eq!(errors(&server).len(), 3);
    assert!(target.received.try_recv().is_err());
}

#[tokio::test]
async fn a_callback_that_is_not_answered_is_recorded_as_failed() {
    // It hangs up without an answer.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let uri = format!("http://{}/x", listener.local_addr().expect("address"));
    tokio::spawn(async move { while listener.accept().await.is_ok() {} });
    let server = sending(callback("gone", "post", &uri, json!({})), json!({})).await;

    server.get("/go").await;

    let entry = records(&server, 1).await[0].log_entry();
    assert_eq!(entry["response"]["statusCode"], 0);
    assert_eq!(entry["response"]["statusMessage"], "Callback failed");
    assert_eq!(entry["response"]["headers"], json!([]));
    let why = entry["response"]["body"].as_str().expect("why");
    assert_ne!(why, "");
    let message = error_with(&server, "`gone`").await;
    assert!(message.starts_with("Error while executing callback: "));
}

#[tokio::test]
async fn a_url_that_cannot_be_used_is_recorded_without_its_password() {
    for (uri, why) in [
        ("http://me:hunter2@localhost/x", "includes credentials"),
        ("ftp://localhost/x", "Invalid URL"),
        ("not a url", "Invalid URL"),
    ] {
        let server = sending(callback("bad", "post", uri, json!({})), json!({})).await;
        server.get("/go").await;

        let entry = records(&server, 1).await[0].log_entry().to_string();

        assert!(entry.contains(why), "{entry}");
        assert!(!entry.contains("hunter2"), "{entry}");
        let message = error_with(&server, why).await;
        assert!(!message.contains("hunter2"));
    }
}

#[tokio::test]
async fn a_template_that_fails_stops_only_its_callback() {
    let mut target = target(OK).await;
    let callbacks = json!([
        callback("broken", "post", &target.url, json!({ "body": "{{#if}}" })),
        callback("fine", "post", &target.url, json!({ "body": "fine" })),
    ]);
    let routes = [calling(
        "go",
        "answered",
        // The second name is of no Callback.
        &[("broken", 0), ("deleted", 0), ("fine", 0)],
        json!({}),
    )];
    let server = start(&routes, json!({ "callbacks": callbacks })).await;

    assert_eq!(server.get("/go").await.text(), "answered");

    assert_eq!(target.next().await.text(), "fine");
    error_with(&server, "`broken`").await;
    assert_eq!(errors(&server).len(), 1);
}

#[tokio::test]
async fn an_answer_that_is_not_the_response_sends_nothing() {
    let mut target = target(OK).await;
    let folder = folder("range", &[("a.bin", b"0123456789")]);
    let file = json!({ "bodyType": "FILE", "filePath": "a.bin" });
    let routes = [calling("go", "", &[("after", 0)], file)];
    let callbacks = json!({ "callbacks": [callback("after", "get", &target.url, json!({}))] });
    let options = Options {
        folder,
        ..Options::default()
    };
    let server = start_with(environment(&routes, callbacks), options).await;
    let range = |range: &str| {
        format!("GET /go HTTP/1.1\r\nHost: test\r\nConnection: close\r\nRange: {range}\r\n\r\n")
    };

    assert_eq!(
        send(server.address(), &range("bytes=20-")).await.status,
        416
    );
    assert_eq!(
        send(server.address(), &range("bytes=0-1")).await.status,
        206
    );

    target.next().await;
    records(&server, 1).await;
    assert!(target.received.try_recv().is_err());
}

#[tokio::test]
async fn redirects_are_followed_as_fetch_follows_them() {
    let mut end = target(OK).await;
    for (status, method, body) in [(303, "GET", ""), (307, "POST", "content")] {
        let answer = format!(
            "HTTP/1.1 {status} Moved\r\ncontent-length: 0\r\nlocation: {}/end\r\n\r\n",
            end.url
        );
        let first = target(answer.leak()).await;
        let changes = json!({
            "body": "content",
            "headers": [{ "key": "Authorization", "value": "Bearer secret" }],
        });
        let server = sending(callback("moved", "post", &first.url, changes), json!({})).await;
        server.get("/go").await;

        let got = end.next().await;

        assert_eq!(got.line, format!("{method} /end HTTP/1.1"));
        assert_eq!(got.text(), body);
        // Another server gets no secrets.
        assert_eq!(got.header("authorization"), None);
        assert_eq!(records(&server, 1).await[0].status, 200);
    }
}

#[tokio::test]
async fn only_the_start_of_a_large_answer_is_kept() {
    let body = "a".repeat(3 * MAX_STORED_BODY);
    let answer = format!(
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    let target = target(answer.leak()).await;
    let server = sending(callback("big", "get", &target.url, json!({})), json!({})).await;

    server.get("/go").await;

    let entry = records(&server, 1).await[0].log_entry();
    assert_eq!(entry["response"]["truncated"], true);
    let kept = entry["response"]["body"].as_str().map(str::len);
    assert_eq!(kept, Some(MAX_STORED_BODY));
}

#[tokio::test]
async fn no_more_than_1024_callbacks_wait() {
    let waiting = vec![("later", 3_600_000); 1025];
    let routes = [calling("go", "answered", &waiting, json!({}))];
    let callbacks =
        json!({ "callbacks": [callback("later", "get", "http://127.0.0.1:1", json!({}))] });
    let server = start(&routes, callbacks).await;

    assert_eq!(server.get("/go").await.text(), "answered");

    let message = error_with(&server, "too many Callbacks are waiting").await;
    assert!(message.contains("`later`"));
    assert_eq!(errors(&server).len(), 1);
}

#[tokio::test]
async fn waiting_callbacks_hold_no_more_than_64_mib() {
    // 30 MiB fit twice.
    let body = "{{#repeat 30 comma=false}}".to_owned() + &"x".repeat(1 << 20) + "{{/repeat}}";
    let routes = [calling("go", "", &[("large", 3_600_000); 3], json!({}))];
    let changes = json!({ "body": body });
    let callbacks =
        json!({ "callbacks": [callback("large", "post", "http://127.0.0.1:1", changes)] });
    let server = start(&routes, callbacks).await;

    server.get("/go").await;

    error_with(&server, "too many Callbacks are waiting").await;
    assert_eq!(errors(&server).len(), 1);
}

#[tokio::test]
async fn stopping_the_server_cancels_what_waits() {
    let mut target = target(OK).await;
    let routes = [calling("go", "", &[("late", 200)], json!({}))];
    let callbacks = json!({ "callbacks": [callback("late", "get", &target.url, json!({}))] });
    let server = start(&routes, callbacks).await;
    server.get("/go").await;

    server.server.stop(Duration::from_secs(1)).await;

    let got = timeout(Duration::from_millis(600), target.received.recv()).await;
    assert!(got.is_err(), "{got:?}");
}

#[tokio::test]
async fn a_callback_has_a_time_limit() {
    let mut target = target("").await;
    let server = sending(callback("hung", "get", &target.url, json!({})), json!({})).await;
    server.get("/go").await;
    target.next().await;

    // The paused clock runs ahead while all wait, also for a socket, so not before this.
    pause();
    sleep(Duration::from_secs(61)).await;

    let record = records(&server, 1).await.remove(0);
    let entry = record.log_entry();
    assert_eq!(entry["response"]["body"], "no answer within 60 seconds");
}

/// Gives a server whose Callback has arrived at a target that has not answered yet.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn with_a_callback_on_its_way() -> (Server, TcpStream) {
    let target = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let uri = format!("http://{}/slow", target.local_addr().expect("address"));
    let options = Options {
        admin_api: Some(AdminApi {
            token: Some("test-token".to_owned()),
            cors_origins: Vec::new(),
        }),
        ..Options::default()
    };
    let routes = [calling("go", "answered", &[("slow", 0)], json!({}))];
    let callbacks = json!({ "callbacks": [callback("slow", "get", &uri, json!({}))] });
    let server = start_with(environment(&routes, callbacks), options).await;
    server.get("/go").await;
    let (mut sent, _) = target.accept().await.expect("sent");
    read_request(&mut sent).await.expect("a Callback");
    (server, sent)
}

/// The Callback that the owner is told of, which is after its record is kept or dropped.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn told(server: &Server) -> std::sync::Arc<Transaction> {
    until(|| {
        let events = server.events.lock().expect("lock");
        events.iter().find_map(|event| match event {
            Event::Transaction(told) if told.callback.is_some() => Some(told.clone()),
            _ => None,
        })
    })
    .await
}

#[tokio::test]
async fn a_callback_sent_before_a_reset_is_not_kept_after_it() {
    let (server, mut sent) = with_a_callback_on_its_way().await;

    server.server.reset().expect("resets");
    sent.write_all(OK.as_bytes()).await.expect("answers");
    told(&server).await;

    let kept = server.server.transactions().list();
    assert!(kept.is_empty(), "{kept:?}");
}

/// On one thread and with an hour of latency, so that only the test ends the wait.
#[tokio::test]
async fn a_callback_that_waits_during_a_reset_is_sent_but_not_kept() {
    let mut target = target(OK).await;
    let routes = [calling("go", "", &[("late", 3_600_000)], json!({}))];
    // Its header cannot be rendered, which is told right before the wait.
    let headers = json!({ "headers": [{ "key": "X-Told", "value": "{{#if}}" }] });
    let callbacks = json!({ "callbacks": [callback("late", "get", &target.url, headers)] });
    let server = start(&routes, callbacks).await;
    server.get("/go").await;
    error_with(&server, "Header parsing error").await;

    server.server.reset().expect("resets");
    assert!(target.received.is_empty(), "sent before the reset");
    // Paused only for this step: a paused clock also runs ahead while a socket is waited for.
    pause();
    advance(Duration::from_secs(3_600)).await;
    resume();

    target.next().await;
    assert_eq!(told(&server).await.status, 200);
    let kept = server.server.transactions().list();
    assert!(kept.is_empty(), "{kept:?}");
}

#[tokio::test]
async fn a_callback_sent_before_a_purge_is_kept_after_it() {
    for what in ["logs", "state"] {
        let (server, mut sent) = with_a_callback_on_its_way().await;
        let path = format!("/mockoon-admin/{what}/purge");
        let purge = post(&path, "Authorization: Bearer test-token\r\n", "");
        assert_eq!(send(server.address(), &purge).await.status, 200);

        sent.write_all(OK.as_bytes()).await.expect("answers");

        records(&server, 1).await;
        // The request that led to it was answered before the purge.
        assert_eq!(server.server.transactions().list().len(), 1, "{what}");
    }
}
