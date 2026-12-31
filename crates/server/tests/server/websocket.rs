//! WebSocket Routes. Expected values were recorded from Mockoon 9.12.0 (MIT licence, see
//! `THIRD_PARTY_NOTICES.md`), except where `docs/known-differences.md` says otherwise.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use mockaw_server::{Event, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue};
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::support::{Server, environment, response, route, send, start, start_with, uuid};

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

type Client = WebSocketStream<TcpStream>;

async fn connect(address: SocketAddr, path: &str) -> Client {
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
async fn say(client: &mut Client, text: &str) {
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
async fn hear(client: &mut Client) -> String {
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
