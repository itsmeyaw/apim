//! WebSocket Routes. Expected values were recorded from Mockoon 9.12.0 (MIT licence, see
//! `THIRD_PARTY_NOTICES.md`), except where `docs/known-differences.md` says otherwise.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use mockaw_server::{AdminApi, Event, MockServer, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::task::{block_in_place, yield_now};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::support::{
    Server, environment, is_first_again, positions, response, route, send, start, start_with,
    tasks, until_tasks, uuid,
};

/// How long anything may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// A WebSocket Route; `changes` replaces properties.
fn socket(endpoint: &str, responses: &[Value], changes: Value) -> Value {
    let mut route = json!({
        "uuid": uuid(&format!("ws {endpoint}")),
        "type": "ws",
        "method": "",
        "endpoint": endpoint,
        "responses": responses,
    });
    if let (Some(target), Value::Object(changes)) = (route.as_object_mut(), changes) {
        target.extend(changes);
    }
    route
}

pub(crate) type Client = WebSocketStream<TcpStream>;

pub(crate) async fn connect(address: SocketAddr, path: &str) -> Client {
    connect_with(address, path, &[]).await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn connect_with(address: SocketAddr, path: &str, headers: &[(&str, &str)]) -> Client {
    let stream = TcpStream::connect(address).await.expect("connects");
    let url = format!("ws://{address}{path}");
    let mut request = url.into_client_request().expect("a URL");
    for &(name, value) in headers {
        let name = HeaderName::from_bytes(name.as_bytes()).expect("a name");
        let value = HeaderValue::from_str(value).expect("a value");
        request.headers_mut().insert(name, value);
    }
    let (client, _) = client_async(request, stream).await.expect("upgrades");
    client
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn say(client: &mut Client, text: &str) {
    client.send(Message::text(text)).await.expect("sends");
}

/// The next message that is not a ping or pong.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn next(client: &mut Client) -> Message {
    let next = async {
        loop {
            match client.next().await.expect("open").expect("reads") {
                Message::Ping(_) | Message::Pong(_) => {}
                message => return message,
            }
        }
    };
    timeout(PATIENCE, next).await.expect("answers in time")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn hear(client: &mut Client) -> String {
    let message = next(client).await;
    message.into_text().expect("text").as_str().to_owned()
}

#[tokio::test]
async fn each_message_gets_a_reply() {
    let echo = response("ECHO: {{bodyRaw}}");
    let server = start(&[socket("test/ws/echo", &[echo], json!({}))], json!({})).await;
    let mut client = connect(server.address(), "/test/ws/echo").await;
    for message in ["one", "two"] {
        say(&mut client, message).await;
        assert_eq!(hear(&mut client).await, format!("ECHO: {message}"));
    }
}

fn ruled(body: &str, rules: &[Value]) -> Value {
    json!({ "uuid": uuid(body), "body": body, "statusCode": 200, "rules": rules })
}

fn rule(target: &str, modifier: &str, value: &str) -> Value {
    json!({ "target": target, "modifier": modifier, "value": value, "operator": "equals" })
}

async fn replies(client: &mut Client, messages: &[&str]) -> Vec<String> {
    let mut replies = Vec::new();
    for message in messages {
        say(client, message).await;
        replies.push(hear(client).await);
    }
    replies
}

#[tokio::test]
async fn rules_read_the_message() {
    let responses = [
        response("default"),
        ruled("property", &[rule("body", "a", "1")]),
        ruled("whole", &[rule("body", "", "plain")]),
        ruled("third", &[rule("request_number", "", "3")]),
        ruled("template", &[rule("templating", "{{bodyRaw}}", "TT")]),
        ruled("query", &[rule("query", "k", "v")]),
        ruled("route", &[rule("params", "id", "7")]),
    ];
    let route = socket("rules/:id", &responses, json!({}));
    let server = start(&[route], json!({ "endpointPrefix": "pre" })).await;

    let mut client = connect(server.address(), "/pre/rules/1").await;
    assert_eq!(
        replies(&mut client, &["other", "plain", "x", "TT"]).await,
        ["default", "whole", "third", "template"]
    );

    let json = [("content-type", "application/json")];
    let mut client = connect_with(server.address(), "/pre/rules/1", &json).await;
    assert_eq!(replies(&mut client, &[r#"{"a":1}"#]).await, ["property"]);

    let mut client = connect(server.address(), "/pre/rules/1?k=v").await;
    assert_eq!(replies(&mut client, &["x"]).await, ["query"]);
    let mut client = connect(server.address(), "/pre/rules/7").await;
    assert_eq!(replies(&mut client, &["x"]).await, ["route"]);
}

#[tokio::test]
async fn templates_read_the_upgrade_request_and_the_message() {
    let body = "{{body 'a'}}|{{bodyRaw}}|{{hostname}}|{{ip}}|{{method}}|{{baseUrl}}|\
                {{queryParam 'x'}}|{{urlParam 'id'}}|{{cookie 'c'}}|{{header 'x-h'}}{{status 404}}";
    let route = socket("t/:id", &[response(body)], json!({}));
    let server = start(&[route], json!({ "endpointPrefix": "pre" })).await;
    let address = server.address();
    let headers = [
        ("x-h", "hv"),
        ("cookie", "c=%41; d=2"),
        ("x-forwarded-for", "1.2.3.4"),
        ("content-type", "application/json"),
    ];
    let mut client = connect_with(address, "/pre/t/7?x=2", &headers).await;
    say(&mut client, r#"{"a":{"z":1}}"#).await;
    let port = address.port();
    // Mockoon writes the port twice in `baseUrl`, and finds no parameter behind a prefix.
    assert_eq!(
        hear(&mut client).await,
        format!(
            "{{\"z\":1}}|[object Object]|{address}|1.2.3.4|GET|http://127.0.0.1:{port}/pre|2|7|A|hv"
        )
    );
    // Not the JSON it said it would send.
    say(&mut client, "text").await;
    assert!(hear(&mut client).await.starts_with("text|text|"));
}

#[tokio::test]
async fn response_modes_count_the_messages_of_one_connection() {
    let sequential = json!({ "responseMode": "SEQUENTIAL" });
    // An empty body sends nothing, but takes its turn.
    let responses = [response("a"), response(""), response("c")];
    let fallback = [
        ruled("one", &[rule("body", "", "x")]),
        ruled("second", &[rule("request_number", "", "2")]),
    ];
    let routes = [
        socket("seq", &responses, sequential),
        socket("fallback", &fallback, json!({ "responseMode": "FALLBACK" })),
    ];
    let server = start(&routes, json!({})).await;

    for _ in 0..2 {
        let mut client = connect(server.address(), "/seq").await;
        assert_eq!(replies(&mut client, &["1"]).await, ["a"]);
        say(&mut client, "2").await;
        assert_eq!(replies(&mut client, &["3", "4"]).await, ["c", "a"]);
    }

    let mut client = connect(server.address(), "/fallback").await;
    // No Rule holds for `y`, so only the answered messages are counted.
    say(&mut client, "y").await;
    assert_eq!(replies(&mut client, &["x", "y"]).await, ["one", "second"]);
}

#[tokio::test]
async fn each_reply_waits_for_its_own_latency() {
    let mut slow = ruled("slow", &[rule("body", "", "slow")]);
    slow["latency"] = json!(200);
    let route = socket("lat", &[response("fast"), slow], json!({}));
    let server = start(&[route], json!({ "latency": 60_000 })).await;
    let mut client = connect(server.address(), "/lat").await;
    say(&mut client, "slow").await;
    say(&mut client, "quick").await;
    assert_eq!(hear(&mut client).await, "fast");
    assert_eq!(hear(&mut client).await, "slow");
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ws-{name}"));
    drop(fs::remove_dir_all(&folder));
    fs::create_dir_all(&folder).expect("folder");
    folder
}

/// The next message closes the connection; `None` for a close without a code.
#[expect(clippy::panic, reason = "a test helper fails the test")]
async fn closed(client: &mut Client) -> Option<u16> {
    let message = next(client).await;
    let Message::Close(frame) = message else {
        panic!("not a close: {message:?}");
    };
    // Reading on sends the answer to the close.
    while let Some(Ok(_)) = client.next().await {}
    frame.map(|frame| frame.code.into())
}

#[tokio::test]
async fn a_body_can_come_from_a_data_bucket_or_a_file() {
    let folder = folder("bodies");
    fs::write(folder.join("reply.bin"), "file {{bodyRaw}}").expect("writes");
    let mut bucket = response("unused");
    bucket["bodyType"] = json!("DATABUCKET");
    bucket["databucketID"] = json!("abcd");
    let mut file = response("unused file");
    file["bodyType"] = json!("FILE");
    file["filePath"] = json!("reply.bin");
    let mut missing = response("unused missing");
    missing["bodyType"] = json!("FILE");
    missing["filePath"] = json!("none.txt");
    // Mockoon renders a Data Bucket's Template once for the bucket, and once more for a reply.
    let data = json!([{ "uuid": uuid("bucket"), "id": "abcd", "name": "list",
                        "value": "{\"m\":\"\\{{bodyRaw}}\"}" }]);
    let routes = [
        socket("bucket", &[bucket], json!({})),
        socket("file", &[file], json!({})),
        socket("missing", &[missing], json!({})),
    ];
    let options = Options {
        folder,
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({ "data": data })), options).await;

    let mut client = connect(server.address(), "/bucket").await;
    assert_eq!(replies(&mut client, &["hi"]).await, [r#"{"m":"hi"}"#]);
    let mut client = connect(server.address(), "/file").await;
    assert_eq!(replies(&mut client, &["hi"]).await, ["file hi"]);
    let mut client = connect(server.address(), "/missing").await;
    let told = replies(&mut client, &["hi"]).await.remove(0);
    assert!(
        told.starts_with("Status: 500, File reading error! ("),
        "{told}"
    );
    assert_eq!(closed(&mut client).await, None);
}

#[tokio::test]
async fn binary_messages_and_bad_templates_send_nothing() {
    let responses = [
        response("ECHO {{bodyRaw}}"),
        ruled("{{#if}}", &[rule("body", "", "broken")]),
    ];
    let server = start(&[socket("echo", &responses, json!({}))], json!({})).await;
    let mut client = connect(server.address(), "/echo").await;
    client
        .send(Message::binary(vec![1, 2, 3]))
        .await
        .expect("sends");
    say(&mut client, "broken").await;
    // The connection goes on.
    assert_eq!(replies(&mut client, &["after"]).await, ["ECHO after"]);
    let errors: Vec<String> = errors(&server);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].starts_with("Unsupported content received from websocket"));
    assert!(errors[1].starts_with("Error while serving the content: "));
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn errors(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock");
    events
        .iter()
        .filter_map(|event| match event {
            Event::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

/// A handshake as written; `changes` replaces a line.
fn upgrade(method: &str, path: &str, version: &str, key: &str) -> String {
    format!(
        "{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: keep-alive, Upgrade\r\n\
         Upgrade: WebSocket\r\nSec-WebSocket-Version: {version}\r\nSec-WebSocket-Key: {key}\r\n\
         Sec-WebSocket-Protocol: first, second\r\n\r\n"
    )
}

/// The head of the answer.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn head(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(address).await.expect("connects");
    stream.write_all(request.as_bytes()).await.expect("sends");
    let mut answer = Vec::new();
    let read = async {
        while !answer.windows(4).any(|window| window == b"\r\n\r\n") {
            let mut chunk = [0; 512];
            let read = stream.read(&mut chunk).await.expect("reads");
            assert_ne!(read, 0, "closed early");
            answer.extend_from_slice(&chunk[..read]);
        }
    };
    timeout(PATIENCE, read).await.expect("answers in time");
    String::from_utf8_lossy(&answer).to_ascii_lowercase()
}

const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

#[tokio::test]
async fn the_handshake_is_answered_as_mockoon_does() {
    let routes = [socket("echo", &[response("e")], json!({}))];
    let server = start(&routes, json!({ "endpointPrefix": "pre" })).await;
    let address = server.address();

    let accepted = head(address, &upgrade("GET", "/PRE/echo/", "13", KEY)).await;
    assert!(accepted.starts_with("http/1.1 101 switching protocols"));
    assert!(accepted.contains("sec-websocket-accept: s3pplmbitxaq9kygzzhzrbk+xoo=\r\n"));
    assert!(accepted.contains("sec-websocket-protocol: first\r\n"));

    for (request, status) in [
        (upgrade("GET", "/pre/none", "13", KEY), "404 not found"),
        (upgrade("GET", "//pre//echo", "13", KEY), "404 not found"),
        (upgrade("GET", "/echo", "13", KEY), "404 not found"),
        (
            upgrade("POST", "/pre/echo", "13", KEY),
            "405 method not allowed",
        ),
        (upgrade("GET", "/pre/echo", "7", KEY), "400 bad request"),
        (
            upgrade("GET", "/pre/echo", "13", "short"),
            "400 bad request",
        ),
    ] {
        let refused = head(address, &request).await;
        assert!(
            refused.starts_with(&format!("http/1.1 {status}")),
            "{refused}"
        );
        assert!(refused.contains("connection: close\r\n"), "{refused}");
    }
    let unknown = head(address, &upgrade("GET", "/pre/none", "13", KEY)).await;
    assert!(unknown.ends_with("no websocket route found for this path"));
}

#[tokio::test]
async fn upgrades_that_are_not_for_a_web_socket_route_are_ordinary_requests() {
    let echo = socket("echo", &[response("e")], json!({}));
    let server = start(&[route("get", "h", "http"), echo], json!({})).await;
    // Another protocol.
    let request = "GET /h HTTP/1.1\r\nHost: test\r\nConnection: Upgrade, close\r\n\
                   Upgrade: h2c\r\n\r\n";
    assert_eq!(send(server.address(), request).await.text(), "http");
    // No WebSocket Route at all.
    let server = start(&[route("get", "h", "http")], json!({})).await;
    let answer = head(server.address(), &upgrade("GET", "/h", "13", KEY)).await;
    assert!(answer.starts_with("http/1.1 200 ok"), "{answer}");
}

fn streaming(mode: &str) -> Value {
    json!({ "streamingMode": mode, "streamingInterval": 10, "responseMode": "SEQUENTIAL" })
}

async fn hears(client: &mut Client, count: usize) -> Vec<String> {
    let mut heard = Vec::new();
    for _ in 0..count {
        heard.push(hear(client).await);
    }
    heard
}

#[tokio::test]
async fn unicast_streams_to_each_client_on_its_own() {
    let responses = [
        response("a {{queryParam 'x'}}{{bodyRaw}}"),
        response(""),
        response("c"),
    ];
    let route = socket("uni", &responses, streaming("UNICAST"));
    let server = start(&[route], json!({})).await;
    let mut first = connect(server.address(), "/uni?x=1").await;
    say(&mut first, "ignored").await;
    assert_eq!(hears(&mut first, 3).await, ["a 1", "c", "a 1"]);
    // The second client starts at the first Response, whatever the first one has had.
    let mut second = connect(server.address(), "/uni?x=2").await;
    assert_eq!(hears(&mut second, 2).await, ["a 2", "c"]);
    assert_eq!(errors(&server), Vec::<String>::new());
}

#[tokio::test]
async fn broadcast_sends_every_client_the_same_messages() {
    // `global` counts how often the Template is rendered.
    let body =
        "{{setGlobalVar 'n' (add (getGlobalVar 'n') 1)}}{{getGlobalVar 'n'}} {{queryParam 'x'}}";
    let route = socket("br", &[response(body)], streaming("BROADCAST"));
    let server = start(&[route], json!({})).await;
    let mut first = connect(server.address(), "/br?x=A").await;
    assert_eq!(hears(&mut first, 2).await, ["1 A", "2 A"]);

    let mut second = connect(server.address(), "/br?x=B").await;
    let later = hears(&mut second, 3).await;
    // Rendered for the first client's request, once for both.
    assert!(
        later.iter().all(|message| message.ends_with(" A")),
        "{later:?}"
    );
    let mut seen = hear(&mut first).await;
    while seen != later[0] {
        seen = hear(&mut first).await;
    }
    assert_eq!(hears(&mut first, 2).await, later[1..]);
}

/// A `BROADCAST` Route with the Responses of [`positions`].
fn positioned(mode: Value, responses: &[Value]) -> Value {
    let mut changes = streaming("BROADCAST");
    changes["responseMode"] = mode;
    socket("br", responses, changes)
}

#[tokio::test]
async fn a_reset_restarts_a_broadcast_for_the_clients_that_stay() {
    for (mode, responses) in positions() {
        let server = start(&[positioned(mode, &responses)], json!({})).await;
        let mut client = connect(server.address(), "/br").await;
        assert_eq!(
            hears(&mut client, 3).await,
            ["first 1", "second 2", "later 3"]
        );

        server.server.reset().expect("resets");

        while !is_first_again(&hear(&mut client).await) {}
        let next = hear(&mut client).await;
        assert!(next.starts_with("second "), "{next}");
    }
}

#[tokio::test]
async fn a_reset_restarts_a_broadcast_that_nobody_hears() {
    for (mode, responses) in positions() {
        // Tasks of the last round would be counted as idle ones.
        until_tasks(0).await;
        let server = start(&[positioned(mode, &responses)], json!({})).await;
        let idle = tasks();
        let mut first = connect(server.address(), "/br").await;
        hears(&mut first, 2).await;
        drop(first);
        until_tasks(idle).await;

        server.server.reset().expect("resets");

        let mut second = connect(server.address(), "/br").await;
        assert_eq!(
            hears(&mut second, 3).await,
            ["first 1", "second 2", "later 3"]
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_under_way_during_a_reset_is_not_sent() {
    let [_, (mode, mut responses)] = positions();
    // A Rule that is given up on, so that each choice of a Response is reported from inside it.
    let mut unchecked = response("never");
    unchecked["default"] = json!(false);
    unchecked["rules"] = json!([{
        "target": "templating", "modifier": "a".repeat(70_000), "value": "(a)\\1",
        "operator": "regex",
    }]);
    responses.insert(1, unchecked);
    let (under_way, mut waiting) = tokio::sync::mpsc::unbounded_channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let choices = AtomicUsize::new(0);
    let events = move |event| {
        // The third message waits while it is made.
        if matches!(event, Event::Error { .. }) && choices.fetch_add(1, Ordering::Relaxed) == 2 {
            under_way.send(()).expect("the test waits");
            let released = released.lock().expect("lock");
            // Over too when the test fails and drops `release`.
            block_in_place(|| released.recv_timeout(PATIENCE).unwrap_or_else(drop));
        }
    };
    let environment = environment(&[positioned(mode, &responses)], json!({}));
    let server = MockServer::start(environment, Options::default(), events)
        .await
        .expect("starts");
    let mut first = connect(server.address(), "/br").await;
    assert_eq!(hears(&mut first, 2).await, ["first 1", "second 2"]);
    let held = timeout(PATIENCE, waiting.recv()).await;
    held.expect("in time").expect("is held");

    server.reset().expect("resets");
    let mut second = connect(server.address(), "/br").await;
    // The pong shows that its task reads, so it has joined the Route.
    let sent = second.send(Message::Ping(Vec::new().into())).await;
    sent.expect("sends");
    let pong = timeout(PATIENCE, second.next()).await.expect("in time");
    assert!(matches!(pong, Some(Ok(Message::Pong(_)))), "{pong:?}");
    release.send(()).expect("is held");

    let next = [hear(&mut first).await, hear(&mut second).await];
    assert_eq!(next, ["first 1", "first 1"]);
}

#[tokio::test]
async fn a_state_purge_keeps_the_position_of_a_broadcast() {
    let options = Options {
        admin_api: Some(AdminApi {
            token: Some("test-token".to_owned()),
            cors_origins: Vec::new(),
        }),
        ..Options::default()
    };
    let purge = "POST /mockoon-admin/state/purge HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
        Authorization: Bearer test-token\r\nContent-Length: 0\r\n\r\n";
    for (mode, responses) in positions() {
        // Tasks of the last round would be counted as idle ones.
        until_tasks(0).await;
        let routes = [positioned(mode, &responses)];
        let server = start_with(environment(&routes, json!({})), options.clone()).await;
        let idle = tasks();
        let mut first = connect(server.address(), "/br").await;
        hears(&mut first, 2).await;
        drop(first);
        until_tasks(idle).await;

        assert_eq!(send(server.address(), purge).await.status, 200);

        let mut second = connect(server.address(), "/br").await;
        let message = hear(&mut second).await;
        // The global variables are gone, so the count starts again; the position does not.
        assert_eq!(message, "later 1");
    }
}

#[tokio::test]
async fn a_broadcast_waits_for_clients_and_then_goes_on() {
    let body =
        "{{setGlobalVar 'n' (add (getGlobalVar 'n') 1)}}{{getGlobalVar 'n'}} {{queryParam 'x'}}";
    let route = socket("br", &[response(body)], streaming("BROADCAST"));
    let server = start(&[route], json!({})).await;
    let idle = tasks();
    let mut first = connect(server.address(), "/br?x=A").await;
    hear(&mut first).await;
    drop(first);
    // The connection's task and the ticker end.
    until_tasks(idle).await;

    let mut second = connect(server.address(), "/br?x=B").await;
    let message = hear(&mut second).await;
    let (number, x) = message.split_once(' ').expect("two words");
    // Nothing was rendered while nobody listened, and the new first client's request counts.
    assert!(number.parse::<u32>().expect("a number") >= 2, "{message}");
    assert_eq!(x, "B");
}

/// Waits until the Mock Server has told of `count` closed connections.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn until_closed(server: &Server, count: usize) -> Vec<(u16, String)> {
    let closed = async {
        loop {
            let closed: Vec<(u16, String)> = server
                .events
                .lock()
                .expect("lock")
                .iter()
                .filter_map(|event| match event {
                    Event::WebSocketClosed { code, reason, .. } => Some((*code, reason.clone())),
                    _ => None,
                })
                .collect();
            if closed.len() >= count {
                return closed;
            }
            yield_now().await;
        }
    };
    timeout(PATIENCE, closed).await.expect("closes")
}

#[tokio::test]
async fn closed_and_vanished_clients_leave_nothing_behind() {
    let routes = [
        socket("echo", &[response("e")], json!({})),
        socket("uni", &[response("u")], streaming("UNICAST")),
        socket("br", &[response("b")], streaming("BROADCAST")),
    ];
    let server = start(&routes, json!({})).await;
    let idle = tasks();
    let mut clients = Vec::new();
    for path in ["/echo", "/uni", "/br"] {
        for _ in 0..3 {
            clients.push(connect(server.address(), path).await);
        }
    }
    assert!(tasks() > idle);
    // Half close properly, half just vanish.
    for (index, mut client) in clients.into_iter().enumerate() {
        if index % 2 == 0 {
            client.close(None).await.expect("closes");
            // Dropping it with messages unread could reset the connection.
            while let Some(Ok(_)) = client.next().await {}
        }
    }
    until_tasks(idle).await;
    let codes: Vec<u16> = until_closed(&server, 9).await.iter().map(|c| c.0).collect();
    assert_eq!(
        codes.iter().filter(|&&code| code == 1005).count(),
        5,
        "{codes:?}"
    );
    assert_eq!(
        codes.iter().filter(|&&code| code == 1006).count(),
        4,
        "{codes:?}"
    );
}

#[tokio::test]
async fn a_client_that_answers_no_ping_is_dropped() {
    let routes = [socket("echo", &[response("e")], json!({}))];
    let options = Options {
        web_socket_ping: Duration::from_millis(200),
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({})), options).await;
    // A client that reads answers pings, and stays.
    let mut awake = connect(server.address(), "/echo").await;
    let silent = connect(server.address(), "/echo").await;
    let pings = async {
        for _ in 0..4 {
            while !matches!(awake.next().await, Some(Ok(Message::Ping(_)))) {}
        }
    };
    timeout(PATIENCE, pings).await.expect("is pinged");
    assert_eq!(until_closed(&server, 1).await, [(1006, String::new())]);
    assert_eq!(replies(&mut awake, &["x"]).await, ["e"]);
    drop(silent);
}

#[tokio::test]
async fn a_client_that_takes_no_message_does_not_pile_them_up() {
    // Each message is large, and counts how often it is made.
    let large = "x".repeat(1 << 20);
    let body = format!("{{{{setGlobalVar 'n' (add (getGlobalVar 'n') 1)}}}}{large}");
    let routes = [
        socket("uni", &[response(&body)], streaming("UNICAST")),
        socket("n", &[response("{{getGlobalVar 'n'}}")], json!({})),
    ];
    let options = Options {
        web_socket_ping: Duration::from_millis(500),
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({})), options).await;
    let slow = connect(server.address(), "/uni").await;
    // It is given up once it has taken nothing for two pings.
    assert_eq!(until_closed(&server, 1).await, [(1006, String::new())]);
    let mut client = connect(server.address(), "/n").await;
    let made: u32 = replies(&mut client, &["?"]).await[0]
        .parse()
        .expect("a number");
    // What the socket's buffers hold, not one for every 10 ms of the second it took.
    assert!(made < 40, "{made} messages were made");
    drop(slow);
}

#[tokio::test]
async fn a_slow_client_does_not_hold_up_a_broadcast() {
    let large = "x".repeat(1 << 20);
    let route = socket("br", &[response(&large)], streaming("BROADCAST"));
    let server = start(&[route], json!({})).await;
    let slow = connect(server.address(), "/br").await;
    let mut fast = connect(server.address(), "/br").await;
    // Many more than the slow one's buffers and the channel hold.
    for _ in 0..64 {
        assert_eq!(hear(&mut fast).await.len(), large.len());
    }
    drop(slow);
}

#[tokio::test]
async fn a_message_over_the_size_limit_closes_with_1009() {
    let routes = [socket("echo", &[response("e")], json!({}))];
    let options = Options {
        max_request_body_size: 1024,
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({})), options).await;
    let mut client = connect(server.address(), "/echo").await;
    assert_eq!(replies(&mut client, &[&"x".repeat(1024)]).await, ["e"]);
    say(&mut client, &"x".repeat(1025)).await;
    assert_eq!(closed(&mut client).await, Some(1009));
}

#[tokio::test]
async fn replies_that_wait_hold_no_more_than_16_mib() {
    let mut slow = response("ok");
    slow["latency"] = json!(2000);
    let server = start(&[socket("slow", &[slow], json!({}))], json!({})).await;
    let (mut say, mut hear) = connect(server.address(), "/slow").await.split();
    let large = Message::text("x".repeat(1 << 20));
    let said = tokio::spawn(async move {
        for _ in 0..48 {
            say.send(large.clone()).await.expect("sends");
        }
        say
    });
    let ok = Message::text("ok");
    let mut reply = async || {
        let next = timeout(PATIENCE, hear.next()).await.expect("in time");
        next.expect("open").expect("reads")
    };

    assert_eq!(reply().await, ok);
    let read = {
        let events = server.events.lock().expect("lock");
        let messages = events
            .iter()
            .filter(|event| matches!(event, Event::WebSocketMessage { .. }));
        messages.count()
    };
    // 16 MiB, and a few more for the replies that are on their way by now.
    assert!(read <= 32, "{read} messages were read");
    // The rest is read once replies have gone.
    for _ in 1..20 {
        assert_eq!(reply().await, ok);
    }
    said.abort();
}

#[tokio::test]
async fn stopping_closes_connections_as_going_away() {
    let routes = [
        socket("echo", &[response("e")], json!({})),
        socket("br", &[response("b")], streaming("BROADCAST")),
    ];
    let server = start(&routes, json!({})).await;
    let mut echo = connect(server.address(), "/echo").await;
    let mut broadcast = connect(server.address(), "/br").await;
    hear(&mut broadcast).await;
    let listen = async {
        assert_eq!(closed(&mut echo).await, Some(1001));
        let mut code = None;
        while let Some(Ok(message)) = broadcast.next().await {
            if let Message::Close(Some(frame)) = message {
                code = Some(u16::from(frame.code));
            }
        }
        assert_eq!(code, Some(1001));
    };
    tokio::join!(server.server.stop(PATIENCE), listen);
    // Neither a connection nor the broadcast's ticker is left.
    until_tasks(0).await;
}

#[tokio::test]
async fn an_edited_route_closes_its_connections_and_others_stay() {
    let edited = socket("edited", &[response("old")], json!({}));
    let kept = socket("kept", &[response("kept")], json!({}));
    let server = start(&[edited.clone(), kept.clone()], json!({})).await;
    let mut first = connect(server.address(), "/edited").await;
    let mut second = connect(server.address(), "/kept").await;
    assert_eq!(replies(&mut first, &["x"]).await, ["old"]);
    let mut changed = edited;
    changed["responses"] = json!([response("new")]);
    server
        .server
        .update(environment(&[changed, kept], json!({})), Vec::new())
        .expect("updates");
    assert_eq!(closed(&mut first).await, Some(1012));
    assert_eq!(replies(&mut second, &["x"]).await, ["kept"]);
    let mut first = connect(server.address(), "/edited").await;
    assert_eq!(replies(&mut first, &["x"]).await, ["new"]);
}

#[tokio::test]
async fn connections_are_told_of_as_mockoon_logs_them() {
    let routes = [socket("echo", &[response("e")], json!({}))];
    let server = start(&routes, json!({ "endpointPrefix": "pre" })).await;
    let headers = [("authorization", "Bearer secret")];
    let mut client = connect_with(server.address(), "/pre/echo?a=1&a=2", &headers).await;
    assert_eq!(replies(&mut client, &["hello"]).await, ["e"]);
    let close = CloseFrame {
        code: 4001.into(),
        reason: "bye".into(),
    };
    client.close(Some(close)).await.expect("closes");
    assert_eq!(until_closed(&server, 1).await, [(4001, "bye".to_owned())]);

    let events = server.events.lock().expect("lock");
    // A WebSocket is not a Transaction.
    let [
        Event::WebSocketOpened(connection),
        Event::WebSocketMessage {
            message,
            truncated: false,
            ..
        },
        Event::WebSocketClosed { .. },
    ] = events.as_slice()
    else {
        panic!("{events:?}");
    };
    assert_eq!(message, "hello");
    assert!(server.server.transactions().list().is_empty());
    let entry = connection.log_entry();
    assert_eq!(entry["routeUUID"], json!(uuid("ws echo")));
    assert_eq!(entry["request"]["method"], "GET");
    assert_eq!(entry["request"]["urlPath"], "/pre/echo");
    assert_eq!(entry["request"]["route"], "echo");
    assert_eq!(entry["request"]["query"], "?a=1&a=2");
    assert_eq!(
        entry["request"]["queryParams"],
        json!([{ "name": "a", "value": ["1", "2"] }])
    );
    let headers = entry["request"]["headers"].as_array().expect("headers");
    assert!(headers.contains(&json!({ "key": "authorization", "value": "Bearer [REDACTED]" })));
}

#[tokio::test]
async fn files_outside_the_allowed_folders_are_not_sent() {
    let folder = folder("confined");
    let allowed = folder.join("allowed");
    fs::create_dir(&allowed).expect("folder");
    fs::write(folder.join("secret.txt"), "secret").expect("writes");
    let mut outside = response("x");
    outside["bodyType"] = json!("FILE");
    outside["filePath"] = json!("../secret.txt");
    let mut escaping = response("y");
    escaping["bodyType"] = json!("FILE");
    escaping["filePath"] = json!("{{bodyRaw}}");
    let routes = [
        socket("outside", &[outside], json!({})),
        socket("asked", &[escaping], json!({})),
    ];
    let options = Options {
        folder: allowed.clone(),
        allowed_folders: Some(vec![allowed]),
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({})), options).await;
    for (path, message) in [("/outside", "x"), ("/asked", "../secret.txt")] {
        let mut client = connect(server.address(), path).await;
        let told = replies(&mut client, &[message]).await.remove(0);
        assert!(
            told.starts_with("Status: 500, File reading error! ("),
            "{told}"
        );
        assert!(!told.contains("secret\n"), "{told}");
        assert_eq!(closed(&mut client).await, None);
    }
}

#[tokio::test]
async fn a_stop_or_a_change_closes_a_connection_whose_reply_waits() {
    for stop in [false, true] {
        let mut slow = response("late");
        // Longer than the test may take.
        slow["latency"] = json!(60_000);
        let server = start(&[socket("slow", &[slow], json!({}))], json!({})).await;
        let mut client = connect(server.address(), "/slow").await;
        say(&mut client, "x").await;
        let came = |event: &Event| matches!(event, Event::WebSocketMessage { .. });
        let read = async {
            while !server.events.lock().expect("lock").iter().any(came) {
                yield_now().await;
            }
        };
        timeout(PATIENCE, read).await.expect("is read");
        if stop {
            let (code, ()) = tokio::join!(closed(&mut client), server.server.stop(PATIENCE));
            assert_eq!(code, Some(1001));
        } else {
            let changed = socket("slow", &[response("new")], json!({}));
            let changed = environment(&[changed], json!({}));
            server.server.update(changed, Vec::new()).expect("updates");
            assert_eq!(closed(&mut client).await, Some(1012));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_joins_during_a_change_leaves_the_broadcast_of_the_changed_route_alone() {
    let broadcast = |place: &str| {
        let body = format!("{place} {{{{queryParam 'x'}}}}");
        environment(
            &[socket("br", &[response(&body)], streaming("BROADCAST"))],
            json!({}),
        )
    };
    let connections = AtomicUsize::new(0);
    // The first client waits between its upgrade and its first look at the Route.
    let (events, mut waiting, release) = holding(move |event| {
        matches!(event, Event::WebSocketOpened(_))
            && connections.fetch_add(1, Ordering::Relaxed) == 0
    });
    let server = MockServer::start(broadcast("old"), Options::default(), events)
        .await
        .expect("starts");
    let mut early = connect(server.address(), "/br?x=A").await;
    let held = timeout(PATIENCE, waiting.recv()).await;
    held.expect("in time").expect("is held");

    server
        .update(broadcast("new"), Vec::new())
        .expect("updates");
    let mut second = connect(server.address(), "/br?x=B").await;
    assert_eq!(hear(&mut second).await, "new B");
    release.send(()).expect("is held");

    assert_eq!(closed(&mut early).await, Some(1012));
    let mut third = connect(server.address(), "/br?x=C").await;
    assert_eq!(hears(&mut third, 2).await, ["new B", "new B"]);
}

#[tokio::test]
async fn a_reset_leaves_the_count_of_a_connection_as_it_is() {
    // Chosen by number, as a sequence would start again by itself on a slow machine.
    let [_, (mode, responses)] = positions();
    let mut unicast = streaming("UNICAST");
    unicast["responseMode"] = mode;
    let sequential = json!({ "responseMode": "SEQUENTIAL" });
    let routes = [
        socket("uni", &responses, unicast),
        socket("replies", &["a", "b", "c"].map(response), sequential),
    ];
    let server = start(&routes, json!({})).await;
    let mut replied = connect(server.address(), "/replies").await;
    assert_eq!(replies(&mut replied, &["x"]).await, ["a"]);
    let mut streamed = connect(server.address(), "/uni").await;
    assert_eq!(hears(&mut streamed, 2).await, ["first 1", "second 2"]);

    server.server.reset().expect("resets");

    assert_eq!(replies(&mut replied, &["x", "x"]).await, ["b", "c"]);
    // The global variable starts again, the Responses do not.
    let mut message = hear(&mut streamed).await;
    while !message.ends_with(" 1") {
        message = hear(&mut streamed).await;
    }
    assert_eq!(message, "later 1");
}

/// Waits until the Mock Server has begun to send the client something.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn until_sent(client: &Client) {
    let sent = timeout(PATIENCE, client.get_ref().peek(&mut [0])).await;
    assert_eq!(sent.expect("in time").expect("open"), 1);
}

/// Holds the first event that `held` picks: tells of it, and returns from it when released.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn holding(
    held: impl Fn(&Event) -> bool + Send + Sync + 'static,
) -> (
    impl Fn(Event) + Send + Sync + 'static,
    tokio::sync::mpsc::UnboundedReceiver<()>,
    mpsc::Sender<()>,
) {
    let (reached, waiting) = tokio::sync::mpsc::unbounded_channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let events = move |event| {
        if held(&event) {
            reached.send(()).expect("the test waits");
            let released = released.lock().expect("lock");
            // Over too when the test fails and drops `release`.
            block_in_place(|| released.recv_timeout(PATIENCE).unwrap_or_else(drop));
        }
    };
    (events, waiting, release)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broadcast_reads_the_path_as_the_route_is_served_when_it_starts() {
    let body = "{{queryParam 'x'}} {{urlParam 'id'}} {{urlParam 'p'}}";
    let under = |prefix: &str| {
        let route = socket("br/:id", &[response(body)], streaming("BROADCAST"));
        environment(&[route], json!({ "endpointPrefix": prefix }))
    };
    let connections = AtomicUsize::new(0);
    let (events, mut waiting, release) = holding(move |event| {
        // The second client waits before it joins.
        matches!(event, Event::WebSocketOpened(_))
            && connections.fetch_add(1, Ordering::Relaxed) == 1
    });
    let server = MockServer::start(under("pre"), Options::default(), events)
        .await
        .expect("starts");
    let idle = tasks();
    let mut first = connect(server.address(), "/pre/br/7?x=A").await;
    assert_eq!(hear(&mut first).await, "A 7 ");
    // A broadcast that runs keeps what it has read.
    server.update(under(":p"), Vec::new()).expect("updates");
    hears(&mut first, 20).await;
    assert_eq!(hear(&mut first).await, "A 7 ");
    drop(first);
    until_tasks(idle).await;
    server.update(under("pre"), Vec::new()).expect("updates");

    let mut second = connect(server.address(), "/pre/br/8?x=B").await;
    let held = timeout(PATIENCE, waiting.recv()).await;
    held.expect("in time").expect("is held");
    server.update(under(":p"), Vec::new()).expect("updates");
    release.send(()).expect("is held");
    assert_eq!(hear(&mut second).await, "B 8 pre");
}

/// The messages of a `BROADCAST` Route: the first is more than a connection takes before its
/// client reads, so until then the connection sees no change of the Route.
fn blocking(place: &str) -> Value {
    let named = |text: &str| response(&format!("{place} {{{{queryParam 'x'}}}}{text}"));
    let mut large = named(&"x".repeat(6 << 20));
    large["rules"] = json!([rule("request_number", "", "1")]);
    large["default"] = json!(false);
    // Given up on, so that each choice of a Response is told of from inside it.
    let mut unchecked = response("never");
    unchecked["default"] = json!(false);
    unchecked["rules"] = json!([{
        "target": "templating", "modifier": "a".repeat(70_000), "value": "(a)\\1",
        "operator": "regex",
    }]);
    let mut changes = streaming("BROADCAST");
    changes["responseMode"] = Value::Null;
    socket("br", &[named(""), unchecked, large], changes)
}

/// Reads what was under way when the broadcast ended, and then the close.
#[expect(clippy::panic, reason = "a test helper fails the test")]
async fn closed_after_the_rest(client: &mut Client) -> Option<u16> {
    // The large message, and what the channel holds at most.
    for _ in 0..=17 {
        match next(client).await {
            Message::Close(frame) => return frame.map(|frame| frame.code.into()),
            message => assert!(message.is_text(), "{message:?}"),
        }
    }
    panic!("the old broadcast goes on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_route_changed_and_changed_back_does_not_keep_its_old_broadcast() {
    let plain = socket("br", &[response("other")], streaming("BROADCAST"));
    let [route, other] = [blocking("route"), plain].map(|route| environment(&[route], json!({})));
    let choices = AtomicUsize::new(0);
    // The ticker waits in its second choice, so it sees no change either.
    let (events, mut waiting, release) = holding(move |event| {
        matches!(event, Event::Error { .. }) && choices.fetch_add(1, Ordering::Relaxed) == 1
    });
    let server = MockServer::start(route.clone(), Options::default(), events)
        .await
        .expect("starts");
    let mut early = connect(server.address(), "/br?x=A").await;
    until_sent(&early).await;
    let held = timeout(PATIENCE, waiting.recv()).await;
    held.expect("in time").expect("is held");

    server.update(other, Vec::new()).expect("updates");
    let mut second = connect(server.address(), "/br?x=B").await;
    assert_eq!(hear(&mut second).await, "other");
    server.update(route, Vec::new()).expect("updates");
    let mut third = connect(server.address(), "/br?x=C").await;
    assert!(hear(&mut third).await.starts_with("route Cxxx"));
    release.send(()).expect("is held");

    assert_eq!(closed_after_the_rest(&mut early).await, Some(1012));
    assert_eq!(hear(&mut third).await, "route C");
    let mut fourth = connect(server.address(), "/br?x=D").await;
    assert_eq!(hear(&mut fourth).await, "route C");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_does_not_wait_for_a_broadcast_that_a_change_has_ended() {
    let plain = socket("br", &[response("other")], streaming("BROADCAST"));
    let [route, other] = [blocking("route"), plain].map(|route| environment(&[route], json!({})));
    let server = start_with(route.clone(), Options::default()).await;
    let mut early = connect(server.address(), "/br?x=A").await;
    until_sent(&early).await;
    let busy = tasks();

    server.server.update(other, Vec::new()).expect("updates");
    // The ticker ends; the connection is still sending.
    until_tasks(busy - 1).await;
    server.server.update(route, Vec::new()).expect("updates");

    assert_eq!(closed_after_the_rest(&mut early).await, Some(1012));
    let mut second = connect(server.address(), "/br?x=B").await;
    assert!(hear(&mut second).await.starts_with("route B"));
}
