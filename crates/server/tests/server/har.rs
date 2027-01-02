//! Transactions as a HAR file. The expected values follow Mockoon's `har.test.ts`, MIT licence, see
//! `THIRD_PARTY_NOTICES.md`.

use std::io::Write as _;
use std::net::SocketAddr;
use std::time::Duration;

use flate2::Compression;
use flate2::write::GzEncoder;
use mockaw_server::{MAX_STORED_BODY, har, har_file_name};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use crate::support::{Server, route, send, start};

const ORIGIN: &str = "https://example.test";
const QUERY: &str = "token=fake-secret&token=another-value&filter%5Bstate%5D=open&q=%2520";

/// A HAR file as it was written, read back.
struct Exported {
    json: Value,
    entries: usize,
    cut: usize,
}

fn export(server: &Server, sensitive: bool) -> Exported {
    written(server, sensitive, 0)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn written(server: &Server, sensitive: bool, sockets: usize) -> Exported {
    let kept = server.server.transactions().list();
    let mut file = Vec::new();
    let said = har(&kept, ORIGIN, sensitive, sockets, &mut file).expect("written");
    Exported {
        json: serde_json::from_slice(&file).expect("JSON"),
        entries: said.entries,
        cut: said.cut,
    }
}

/// Waits until `count` Transactions are kept.
async fn kept(server: &Server, count: usize) {
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while server.server.transactions().list().len() < count {
        assert!(std::time::Instant::now() < until, "{count} Transactions");
        tokio::task::yield_now().await;
    }
}

/// The `response.content` of each entry.
fn contents(file: &Exported) -> Vec<&Value> {
    let entries = file.json["log"]["entries"].as_array().into_iter().flatten();
    entries.map(|e| &e["response"]["content"]).collect()
}

fn sizes(file: &Exported) -> Vec<i64> {
    let contents = contents(file).into_iter();
    contents.filter_map(|c| c["size"].as_i64()).collect()
}

fn request(method: &str, target: &str, headers: &str, body: &str) -> String {
    format!(
        "{method} {target} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
         Content-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
}

/// The headers of one side of an entry, without the ones every request here has.
fn headers(side: &Value) -> Vec<(String, String)> {
    let listed = side["headers"].as_array().into_iter().flatten();
    listed
        .map(|h| (string(&h["name"]), string(&h["value"])))
        .filter(|(name, _)| !["host", "connection", "content-length"].contains(&name.as_str()))
        .collect()
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |&(name, value): &(&str, &str)| (name.to_owned(), value.to_owned());
    expected.iter().map(owned).collect()
}

async fn exchanged() -> Server {
    let mut moved = route("post", "endpoint", "caf\u{e9}");
    moved["responses"][0]["statusCode"] = 302.into();
    moved["responses"][0]["headers"] = json!([
        { "key": "Content-Type", "value": "text/plain; charset=utf-8" },
        { "key": "Set-Cookie", "value": "session=fake-secret" },
        { "key": "Location", "value": "/next?code=fake-secret#fake-secret" },
    ]);
    let server = start(&[moved], json!({ "endpointPrefix": "mocks" })).await;
    let sent = "Authorization: Bearer fake-secret\r\nAccept: text/plain\r\n\
                X-API-Key: fake-secret\r\nX-Request-ID: example-request\r\n\
                Referer: https://example-user:fake-secret@example.test/?token=fake-secret\r\n\
                Content-Type: text/plain\r\n";
    let target = format!("/mocks/endpoint?{QUERY}");
    send(
        server.address(),
        &request("POST", &target, sent, "fake-secret"),
    )
    .await;
    server
}

#[tokio::test]
async fn secrets_bodies_and_queries_are_left_out_by_default() {
    let server = exchanged().await;

    let file = export(&server, false);

    let log = &file.json["log"];
    assert_eq!(log["version"], "1.2");
    assert_eq!(log["creator"]["name"], "Mockaw");
    assert_eq!(log["creator"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!((file.entries, file.cut), (1, 0));
    let entry = &log["entries"][0];
    assert_eq!(
        entry["request"]["url"],
        "https://example.test/mocks/endpoint"
    );
    assert_eq!(entry["request"]["method"], "POST");
    assert_eq!(entry["request"]["queryString"], json!([]));
    assert_eq!(entry["request"].get("postData"), None);
    assert_eq!(
        headers(&entry["request"]),
        pairs(&[
            ("authorization", "Bearer [REDACTED]"),
            ("accept", "text/plain"),
            ("x-api-key", "[REDACTED]"),
            ("x-request-id", "example-request"),
            ("referer", "https://example.test/"),
            ("content-type", "text/plain"),
        ])
    );
    assert_eq!(
        headers(&entry["response"]),
        pairs(&[
            ("content-type", "text/plain; charset=utf-8"),
            ("set-cookie", "[REDACTED]"),
            ("location", "/next"),
        ])
    );
    let content = &entry["response"]["content"];
    assert_eq!(content["mimeType"], "text/plain");
    assert_eq!(content.get("text"), None);
    assert_eq!(content["size"], 0);
    assert_eq!(entry["response"]["redirectURL"], "");
    let text = file.json.to_string();
    assert!(!text.contains("fake-secret"), "{text}");
    assert!(!text.contains("another-value"), "{text}");
}

#[tokio::test]
async fn bodies_queries_and_secrets_are_there_when_asked_for() {
    let server = exchanged().await;

    let file = export(&server, true);

    let entry = &file.json["log"]["entries"][0];
    let sent = &entry["request"];
    assert_eq!(
        sent["postData"],
        json!({ "mimeType": "text/plain", "text": "fake-secret" })
    );
    assert_eq!(
        sent["url"],
        format!("https://example.test/mocks/endpoint?{QUERY}")
    );
    assert_eq!(
        sent["queryString"],
        json!([
            { "name": "token", "value": "fake-secret" },
            { "name": "token", "value": "another-value" },
            { "name": "filter[state]", "value": "open" },
            { "name": "q", "value": "%20" },
        ])
    );
    let has = |side: &str, name: &str, value: &str| {
        headers(&entry[side]).contains(&(name.to_owned(), value.to_owned()))
    };
    assert!(has("request", "authorization", "Bearer fake-secret"));
    assert!(has(
        "request",
        "referer",
        "https://example-user:fake-secret@example.test/?token=fake-secret"
    ));
    assert!(has("response", "set-cookie", "session=fake-secret"));
    let answered = &entry["response"];
    assert_eq!(answered["status"], 302);
    assert_eq!(answered["statusText"], "Found");
    assert_eq!(
        answered["redirectURL"],
        "/next?code=fake-secret#fake-secret"
    );
    assert_eq!(
        answered["content"],
        json!({ "size": 5, "mimeType": "text/plain; charset=utf-8", "text": "caf\u{e9}" })
    );
    assert_eq!(answered["bodySize"], -1);
}

#[tokio::test]
async fn an_entry_says_when_its_request_began_and_how_long_it_took() {
    let mut slow = route("get", "slow", "ok");
    slow["responses"][0]["latency"] = 100.into();
    let server = start(&[slow], json!({})).await;
    server.get("/slow").await;

    let file = export(&server, false);

    let entry = &file.json["log"]["entries"][0];
    let kept = server.server.transactions().list();
    let time = entry["time"].as_f64().unwrap_or_default();
    assert!(time >= 100.0, "{time}");
    assert_eq!(
        entry["timings"],
        json!({ "send": 0, "wait": time, "receive": 0 })
    );
    let started = entry["startedDateTime"].as_str().unwrap_or_default();
    // Such as 2026-12-31T10:00:00.000Z.
    assert_eq!((started.len(), started.ends_with('Z')), (24, true));
    let began = kept[0].time - kept[0].duration;
    let began = jiff::Timestamp::try_from(began).expect("a time");
    let listed: jiff::Timestamp = started.parse().expect("a time");
    assert!(
        began.duration_since(listed).abs() < Duration::from_millis(1).try_into().expect("1 ms")
    );
}

#[tokio::test]
async fn references_in_headers_lose_their_credentials() {
    let server = start(&[], json!({})).await;
    let sent = "Referer: /\t\t/example-user:fake-secret@example.test/next?code=fake-secret\r\n\
                Referer: ftp://example-user:fake-secret@example.test/\r\n\
                Referer: http://example-user:fake/secret@example.test/\r\n\
                Referer: HTTP://u:fake-secret@[::1]:80/a?b=fake-secret\r\n";
    send(server.address(), &request("GET", "/x", sent, "")).await;

    let file = export(&server, false);

    let entry = &file.json["log"]["entries"][0];
    let values: Vec<String> = headers(&entry["request"])
        .into_iter()
        .map(|h| h.1)
        .collect();
    assert_eq!(
        values,
        [
            "//example.test/next",
            "[REDACTED]",
            "[REDACTED]",
            "http://[::1]:80/a",
        ]
    );
}

#[tokio::test]
async fn a_body_that_is_cut_or_binary_says_so() {
    let long = "x".repeat(MAX_STORED_BODY + 1);
    let server = start(&[route("post", "long", &long)], json!({})).await;
    send(server.address(), &request("POST", "/long", "", &long)).await;
    send(server.address(), &request("POST", "/long", "", "a\0b")).await;

    let file = export(&server, true);

    assert_eq!((file.entries, file.cut), (2, 3));
    let [cut, binary] = [0, 1].map(|i| &file.json["log"]["entries"][i]);
    let comment = "Cut: only the first 64 KiB of the body were kept.";
    for body in [&cut["request"]["postData"], &cut["response"]["content"]] {
        assert_eq!(body["comment"], comment);
        assert_eq!(body["text"].as_str().map(str::len), Some(MAX_STORED_BODY));
    }
    assert_eq!(cut["response"]["content"]["size"], MAX_STORED_BODY + 1);
    let sent = &binary["request"]["postData"];
    assert_eq!(sent["comment"], "A binary body is left out.");
    assert_eq!(sent.get("text"), None);
}

#[tokio::test]
async fn a_response_says_how_many_bytes_it_has() {
    let long = "x".repeat(MAX_STORED_BODY + 1);
    let routes = [route("get", "long", &long), route("get", "bin", "a\0b")];
    let server = start(&routes, json!({})).await;
    server.get("/long").await;
    server.get("/bin").await;
    let page = server.get("/nowhere").await.text().len();
    kept(&server, 3).await;

    let file = export(&server, true);
    let hidden = export(&server, false);

    let long = i64::try_from(long.len()).unwrap();
    let page = i64::try_from(page).unwrap();
    assert_eq!(sizes(&file), [long, 3, page]);
    assert_eq!(contents(&file)[2]["comment"], "The body was not kept.");
    assert_eq!(sizes(&hidden), [0, 0, 0]);
    let comment = hidden.json["log"]["comment"].as_str().unwrap_or_default();
    assert!(
        comment.contains("Bodies, their sizes and query strings are left out"),
        "{comment}"
    );
}

/// A proxy target that answers a path with what is listed for it, and closes.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn target(answers: Vec<(&'static str, Vec<u8>)>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let address = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0; 4096];
            let read = stream.read(&mut request).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]);
            let answer = answers
                .iter()
                .find(|(path, _)| request.contains(&format!(" {path} ")));
            if let Some((_, answer)) = answer {
                drop(stream.write_all(answer).await);
            }
        }
    });
    address
}

/// A 200 answer with `headers`, then `body`.
fn answer(headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\n{headers}\r\n\r\n");
    [head.as_bytes(), body].concat()
}

#[tokio::test]
async fn a_streamed_body_that_is_cut_has_its_full_length_if_that_is_known() {
    let body = vec![b'x'; 100_000];
    let chunk = [&b"186a0\r\n"[..], &body, b"\r\n"].concat();
    let complete = [&chunk[..], b"0\r\n\r\n"].concat();
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(&body).unwrap();
    let gzip = gzip.finish().unwrap();
    let compressed = format!("Content-Encoding: gzip\r\nContent-Length: {}", gzip.len());
    let chunked = "Transfer-Encoding: chunked";
    let answers = vec![
        // All of it passes.
        ("/chunked", answer(chunked, &complete)),
        // The target stops early: only what it said tells the length.
        ("/short", answer("Content-Length: 200000", &body)),
        ("/broken", answer(chunked, &chunk)),
        // Its length is that of the compressed bytes.
        ("/gzip", answer(&compressed, &gzip)),
    ];
    let target = format!("http://{}", target(answers).await);
    let server = start(&[], json!({ "proxyMode": true, "proxyHost": target })).await;
    for (count, path) in ["/chunked", "/short", "/broken", "/gzip"]
        .iter()
        .enumerate()
    {
        // A body that stops early can reset the connection.
        if let Ok(mut stream) = TcpStream::connect(server.address()).await {
            let sent = request("GET", path, "", "");
            drop(stream.write_all(sent.as_bytes()).await);
            drop(stream.read_to_end(&mut Vec::new()).await);
        }
        kept(&server, count + 1).await;
    }

    let file = export(&server, true);

    assert_eq!(sizes(&file), [100_000, 200_000, -1, -1]);
    let comment = "Cut: only the first 64 KiB of the body were kept.";
    for content in contents(&file) {
        assert_eq!(content["comment"], comment);
    }
}

#[tokio::test]
async fn a_file_that_is_only_marked_has_its_length() {
    let path = std::env::temp_dir().join(format!("mockaw-har-{}.png", std::process::id()));
    std::fs::write(&path, vec![0; 70_000]).unwrap();
    let mut file = route("get", "image", "");
    file["responses"][0]["bodyType"] = "FILE".into();
    file["responses"][0]["filePath"] = path.to_string_lossy().into_owned().into();
    file["responses"][0]["sendFileAsBody"] = true.into();
    let server = start(&[file], json!({})).await;
    server.get("/image").await;
    kept(&server, 1).await;

    let file = export(&server, true);
    std::fs::remove_file(&path).unwrap();

    assert_eq!(sizes(&file), [70_000]);
    assert_eq!(contents(&file)[0]["comment"], "A binary body is left out.");
}

#[tokio::test]
async fn an_answer_to_a_callback_has_its_full_length() {
    let long = "x".repeat(MAX_STORED_BODY + 10);
    let mut go = route("get", "go", "going");
    go["responses"][0]["callbacks"] =
        json!([{ "uuid": crate::support::uuid("call"), "latency": 0 }]);
    let callback = json!({
        "uuid": crate::support::uuid("call"), "id": "call", "name": "call", "method": "get",
        "uri": "/long", "headers": [], "bodyType": "INLINE", "body": "",
    });
    let routes = [go, route("get", "long", &long)];
    let server = start(&routes, json!({ "callbacks": [callback] })).await;
    server.get("/go").await;
    kept(&server, 3).await;

    let file = export(&server, true);

    let long = i64::try_from(long.len()).unwrap();
    // The request, the Callback's own request to this server and the Callback.
    let longer = sizes(&file).iter().filter(|size| **size == long).count();
    assert_eq!(longer, 2, "{:?}", sizes(&file));
}

#[tokio::test]
async fn a_callback_keeps_its_url_without_credentials() {
    let callback = |name: &str, uri: &str| {
        json!({
            "uuid": crate::support::uuid(name), "id": name, "name": name, "method": "get",
            "uri": uri, "headers": [], "bodyType": "INLINE", "body": "",
        })
    };
    let mut go = route("get", "go", "going");
    go["responses"][0]["callbacks"] = ["fake-name", "b"]
        .map(|name| json!({ "uuid": crate::support::uuid(name), "latency": 0 }))
        .into_iter()
        .collect();
    let callbacks = json!([
        callback(
            "fake-name",
            "http://user:fake-secret@example.test:1/callback?id=1#fragment"
        ),
        callback("b", "invalid"),
    ]);
    let server = start(&[go], json!({ "callbacks": callbacks })).await;
    server.get("/go").await;
    kept(&server, 3).await;

    let file = export(&server, true);
    let hidden = export(&server, false);

    // The one without a usable URL is left out, and the file says so.
    assert_eq!(file.entries, 2);
    let comment = file.json["log"]["comment"].as_str().unwrap_or_default();
    assert!(
        comment.contains("1 request without a usable URL is left out."),
        "{comment}"
    );
    let comments = |file: &Exported| {
        let entries = file.json["log"]["entries"].as_array().into_iter().flatten();
        entries
            .filter_map(|e| e["comment"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert_eq!(comments(&file), ["Sent by the Callback fake-name"]);
    assert_eq!(comments(&hidden), ["Sent by a Callback"]);
    assert!(!hidden.json.to_string().contains("fake-name"));
    let url = |file: &Exported| {
        let entries = file.json["log"]["entries"].as_array().into_iter().flatten();
        entries
            .map(|e| string(&e["request"]["url"]))
            .find(|url| url.contains("callback"))
    };
    assert_eq!(
        url(&file).as_deref(),
        Some("http://example.test:1/callback?id=1")
    );
    assert_eq!(
        url(&hidden).as_deref(),
        Some("http://example.test:1/callback")
    );
    assert!(!file.json.to_string().contains("fake-secret"));
}

#[tokio::test]
async fn the_file_says_how_many_web_socket_connections_are_left_out() {
    let server = start(&[], json!({})).await;
    server.get("/x").await;

    let file = written(&server, false, 2);

    let comment = file.json["log"]["comment"].as_str().unwrap_or_default();
    assert!(
        comment.contains("2 WebSocket connections are left out."),
        "{comment}"
    );
}

#[tokio::test]
async fn one_request_is_named_after_its_method_and_path() {
    let server = start(&[], json!({})).await;
    server.get("/api/orders/42?token=fake-secret").await;
    server.request("POST", "/").await;
    server
        .get(&format!("/api:orders/{}", "x".repeat(200)))
        .await;

    let kept = server.server.transactions().list();
    let names: Vec<String> = kept.iter().map(|t| har_file_name(t)).collect();

    assert_eq!(names[0], "get-api-orders-42.har");
    assert_eq!(names[1], "post-root.har");
    // 80 characters of the path, with its first `-`.
    assert_eq!(
        names[2],
        format!("get-api-orders-{}.har", "x".repeat(80 - 12))
    );
}

#[tokio::test]
async fn a_body_that_reads_like_the_file_marker_is_exported_as_its_text() {
    let marker = "#######BINARY-CONTENT#######";
    let server = start(&[route("post", "marker", marker)], json!({})).await;
    send(server.address(), &request("POST", "/marker", "", marker)).await;
    kept(&server, 1).await;
    // The Transaction itself shows the text.
    let logged = server.server.transactions().list()[0].log_entry();
    assert_eq!(logged["request"]["body"], marker);
    assert_eq!(logged["response"]["body"], marker);

    let file = export(&server, true);

    let entry = &file.json["log"]["entries"][0];
    assert_eq!(entry["response"]["content"]["text"], marker, "{entry}");
    assert_eq!(entry["request"]["postData"]["text"], marker, "{entry}");
}
