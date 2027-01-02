//! What the same body, Data Bucket or file gives as an HTTP answer, as a chunk of a streaming
//! Route, as a WebSocket message and as the body of a Callback. Each case names what differs.
//!
//! The differences are Mockoon's (MIT licence, see `THIRD_PARTY_NOTICES.md`), except where
//! `docs/known-differences.md` says otherwise.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mockaw_server::{Event, Options};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::callbacks::until;
use crate::streaming::Client;
use crate::support::{Server, environment, response, route, start_with, uuid};
use crate::websocket::{connect, hear, say};

/// What the next Response sends, so that one that sends nothing is noticed.
const AFTER: &str = "after";

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn files() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("content");
    fs::create_dir_all(&folder).expect("creates");
    let files: [(&str, &[u8]); 7] = [
        ("a.txt", b"{{method}}"),
        ("a.handlebars", b"{{method}}"),
        ("a.bin", b"{{method}}"),
        ("bytes.bin", b"\xff{{method}}"),
        ("status.txt", b"{{status 101}}text"),
        ("broken.txt", b"{{#if}}"),
        ("empty.txt", b""),
    ];
    for (name, content) in files {
        fs::write(folder.join(name), content).expect("writes");
    }
    let large = fs::File::create(folder.join("large.bin")).expect("creates");
    large.set_len(33 << 20).expect("grows");
    folder
}

fn with(mut target: Value, changes: &Value) -> Value {
    if let (Some(target), Value::Object(changes)) = (target.as_object_mut(), changes.clone()) {
        target.extend(changes);
    }
    target
}

/// A server that sends what `set` describes in each way.
async fn serving(set: &Value) -> Server {
    let described = with(response("{{method}}"), set);
    let repeated = |endpoint: &str, changes: Value| {
        let mut route = route("get", endpoint, "");
        route["responses"] = json!([described, response(AFTER)]);
        route["responseMode"] = json!("SEQUENTIAL");
        with(route, &changes)
    };
    let mut calling = route("get", "callback", "answered");
    calling["responses"][0]["callbacks"] = json!([{ "uuid": uuid("callback"), "latency": 0 }]);
    // A Callback has no setting of its own for this.
    calling["responses"][0]["disableTemplating"] =
        json!(set.get("disableTemplating") == Some(&json!(true)));
    let routes = [
        repeated("http", json!({})),
        repeated(
            "streaming",
            json!({ "streamingMode": "UNICAST", "streamingInterval": 10 }),
        ),
        repeated("ws", json!({ "type": "ws", "method": "" })),
        calling,
        route("post", "target", ""),
    ];
    let callback = json!({
        "uuid": uuid("callback"), "id": "call", "name": "callback", "method": "post",
        "uri": "/target", "headers": [], "bodyType": "INLINE", "body": "{{method}}",
    });
    let bucket =
        |id: &str, value: &str| json!({ "uuid": uuid(id), "id": id, "name": id, "value": value });
    let changes = json!({
        "callbacks": [with(callback, set)],
        "data": [bucket("once", "{\"m\":\"\\{{method}}\"}"), bucket("stat", "b{{status 101}}")],
    });
    let options = Options {
        folder: files(),
        ..Options::default()
    };
    start_with(environment(&routes, changes), options).await
}

/// The first error reported for the Route at `path`, or for none.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn reported(server: &Server, path: Option<&str>) -> Option<String> {
    let events = server.events.lock().expect("lock");
    events.iter().find_map(|event| match event {
        Event::Error { message, route } if route.as_ref().map(|r| r.path.as_str()) == path => {
            Some(message.clone())
        }
        _ => None,
    })
}

/// `heard`, or why there is nothing to hear.
fn or_nothing(server: &Server, path: &str, heard: String) -> String {
    if heard == AFTER {
        let why = reported(server, Some(path)).unwrap_or_default();
        format!("nothing {why}")
    } else {
        heard
    }
}

/// What `set` sends over HTTP, a streaming Route, a WebSocket and as a Callback.
async fn sent(set: &Value) -> [String; 4] {
    let server = serving(set).await;

    let reply = server.get("/http").await;
    let http = format!("{} {}", reply.status, reply.text());

    let mut client = Client::get(server.address(), "/streaming").await;
    let streaming = or_nothing(&server, "/streaming", client.chunks(1).await.remove(0));
    // Always the status of the Response, whatever the chunks ask for or run into.
    let (head, _) = client.parts();
    assert!(head.starts_with("http/1.1 200 "), "{set}: {head}");

    let mut client = connect(server.address(), "/ws").await;
    say(&mut client, "first").await;
    let first = timeout(Duration::from_millis(200), hear(&mut client)).await;
    let web_socket = if let Ok(heard) = first {
        heard
    } else {
        say(&mut client, "second").await;
        hear(&mut client).await
    };
    let web_socket = or_nothing(&server, "/ws", web_socket);

    server.get("/callback").await;
    let callback = until(|| {
        let kept = server.server.transactions().list();
        let made = kept.iter().find(|one| one.callback.is_some());
        let body = made.and_then(|one| one.request_body.as_ref());
        let body = body.map(|body| body.text().0.into_owned());
        body.or_else(|| reported(&server, None))
    })
    .await;
    [http, streaming, web_socket, callback]
}

/// Each case with what it sends over HTTP, a streaming Route, a WebSocket and as a Callback. `*`
/// stands for the rest of a text.
#[expect(clippy::too_many_lines, reason = "a table")]
fn cases() -> Vec<(&'static str, Value, [&'static str; 4])> {
    let file = |path: &str| json!({ "bodyType": "FILE", "filePath": path, "sendFileAsBody": true });
    let bucket = |id: &str| json!({ "bodyType": "DATABUCKET", "databucketID": id });
    let unread = "Status: 500, File reading error! (*";
    let unattached = "Error while attaching file to callback request: *";
    vec![
        (
            "a file of a text type is a Template everywhere",
            file("a.txt"),
            ["200 GET", "GET", "GET", "GET"],
        ),
        (
            "a .handlebars file is no Template as the body of a Callback",
            file("a.handlebars"),
            ["200 GET", "GET", "GET", "{{method}}"],
        ),
        (
            "every file is a Template for a streaming or WebSocket Route",
            file("a.bin"),
            ["200 {{method}}", "GET", "GET", "{{method}}"],
        ),
        (
            "a file that is not the body goes into a form of a Callback, not filled in",
            with(file("a.txt"), &json!({ "sendFileAsBody": false })),
            ["200 GET", "GET", "GET", "<buffer of a.txt>"],
        ),
        (
            "a streaming or WebSocket Route sends a file as text, others byte for byte",
            file("bytes.bin"),
            [
                "200 <not UTF-8>",
                "\u{fffd}GET",
                "\u{fffd}GET",
                // How a Transaction shows the bytes.
                "\u{fffd}{{method}}",
            ],
        ),
        (
            "a streaming or WebSocket Route sends a file as text without templating too",
            with(file("bytes.bin"), &json!({ "disableTemplating": true })),
            [
                "200 <not UTF-8>",
                "\u{fffd}{{method}}",
                "\u{fffd}{{method}}",
                "\u{fffd}{{method}}",
            ],
        ),
        (
            "only HTTP sends a file over 32 MiB",
            file("large.bin"),
            ["200 \0*", unread, unread, unattached],
        ),
        (
            "only a WebSocket Route fills in a Data Bucket once more",
            bucket("once"),
            [
                r#"200 {"m":"{{method}}"}"#,
                r#"{"m":"{{method}}"}"#,
                r#"{"m":"GET"}"#,
                r#"{"m":"{{method}}"}"#,
            ],
        ),
        (
            "without its Data Bucket only a WebSocket Route fills in the body",
            bucket("none"),
            ["200 {{method}}", "{{method}}", "GET", "{{method}}"],
        ),
        (
            "without an id it is the inline body",
            bucket(""),
            ["200 GET", "GET", "GET", "GET"],
        ),
        (
            "without a path it is the inline body",
            file(""),
            ["200 GET", "GET", "GET", "GET"],
        ),
        (
            "a Response without templating turns it off for its Callback too",
            json!({ "disableTemplating": true }),
            ["200 {{method}}", "{{method}}", "{{method}}", "{{method}}"],
        ),
        (
            "only HTTP heeds the status an inline body asks for",
            json!({ "body": "{{status 101}}text" }),
            [
                "500 Error while serving the content: status 101 cannot be sent",
                "text",
                "text",
                "text",
            ],
        ),
        (
            "only HTTP heeds the status a file asks for",
            file("status.txt"),
            [
                "500 Error while serving the file content: status 101 cannot be sent",
                "text",
                "text",
                "text",
            ],
        ),
        (
            "a Data Bucket cannot ask for a status",
            bucket("stat"),
            ["200 b", "b", "b", "b"],
        ),
        (
            "an empty body is no message of a streaming or WebSocket Route",
            json!({ "body": "{{#if 0}}x{{/if}}" }),
            ["200 ", "nothing ", "nothing ", ""],
        ),
        (
            "an empty file is a message of a WebSocket Route, but no chunk",
            file("empty.txt"),
            ["200 ", "nothing ", "", ""],
        ),
        (
            "a missing file is told in different words, and stops a Callback",
            file("none.txt"),
            [
                "200 Error while serving the file content: *",
                unread,
                unread,
                unattached,
            ],
        ),
        (
            "only HTTP gives the body with a 404 for a missing file",
            with(file("none.txt"), &json!({ "fallbackTo404": true })),
            ["404 GET", unread, unread, unattached],
        ),
        (
            "a fallback that cannot be filled in is an error of the body",
            with(
                file("none.txt"),
                &json!({ "fallbackTo404": true, "body": "{{#if}}" }),
            ),
            [
                "404 Error while serving the content: *",
                unread,
                unread,
                unattached,
            ],
        ),
        (
            "a path that leaves its folder is not a file error over HTTP, and has no fallback",
            with(
                file("{{method}}/../../none.txt"),
                &json!({ "fallbackTo404": true }),
            ),
            [
                "200 Error while serving the content: Access to relative path*",
                "Status: 500, File reading error! (Access to relative path*",
                "Status: 500, File reading error! (Access to relative path*",
                "Error while attaching file to callback request: Access to relative path*",
            ],
        ),
        (
            "only HTTP answers a broken Template, others report it",
            json!({ "body": "{{#if}}" }),
            [
                "200 Error while serving the content: *",
                "nothing Error while serving the content: *",
                "nothing Error while serving the content: *",
                "Error while executing callback: *",
            ],
        ),
        (
            "only HTTP says that a broken Template is in a file",
            file("broken.txt"),
            [
                "200 Error while serving the file content: *",
                "nothing Error while serving the content: *",
                "nothing Error while serving the content: *",
                "Error while executing callback: *",
            ],
        ),
    ]
}

#[tokio::test]
async fn each_way_of_delivery_sends_what_it_should() {
    let mut wrong = Vec::new();
    for (name, set, expected) in cases() {
        for (sent, expected) in sent(&set).await.iter().zip(expected) {
            let as_expected = match expected.strip_suffix('*') {
                Some(start) => sent.starts_with(start),
                None => sent == expected,
            };
            if !as_expected {
                let start: String = sent.chars().take(200).collect();
                wrong.push(format!("{name}: {start:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn only_an_http_route_that_does_not_stream_runs_crud_operations() {
    let mut list = route("get", "list", "");
    list["type"] = json!("crud");
    list["streamingMode"] = json!("UNICAST");
    let mut streaming = route("get", "streaming", "");
    streaming["streamingMode"] = json!("UNICAST");
    streaming["streamingInterval"] = json!(10);
    for route in [&mut list, &mut streaming] {
        route["responses"][0]["bodyType"] = json!("DATABUCKET");
        route["responses"][0]["databucketID"] = json!("list");
    }
    let data = json!([{ "uuid": uuid("list"), "id": "list", "name": "list", "value": "[1,2,3]" }]);
    let server = start_with(
        environment(&[list, streaming], json!({ "data": data })),
        Options::default(),
    )
    .await;

    assert_eq!(server.get("/list?limit=1").await.text(), "[1]");

    let mut client = Client::get(server.address(), "/streaming?limit=1").await;
    assert_eq!(client.chunks(1).await, ["[1,2,3]"]);
}
