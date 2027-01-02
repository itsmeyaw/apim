//! What a Mock Server records.

use std::sync::Arc;
use std::time::Duration;

use mockaw_server::{
    AS_WRITTEN, AdminApi, Event, MAX_STORED_BODY, MockServer, Options, Transaction, Transactions,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

use crate::support::{environment, route, send, start, start_with, uuid};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn entry(server: &crate::support::Server, request: &str) -> Value {
    send(server.address(), request).await;
    let kept = server.server.transactions().list();
    kept.last().expect("recorded").log_entry()
}

fn post(path: &str, headers: &str, body: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Length: {}\r\n\
         {headers}\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn a_transaction_has_mockoons_shape() {
    let routes = [route("post", "users/:id", "made")];
    let server = start(&routes, json!({ "endpointPrefix": "api" })).await;

    let mut entry = entry(
        &server,
        &post(
            "/api/users/a%20b?q=%2520&tag=one&tag=two&filter%5Bstate%5D=open&l[0]=x",
            "Content-Type: text/plain\r\nX-Twice: 1\r\nX-Twice: 2\r\n",
            "hello",
        ),
    )
    .await;

    let object = entry.as_object_mut().expect("object");
    assert!(object.remove("timestampMs").expect("time").as_u64() > Some(1_700_000_000_000));
    let id = object.remove("uuid").expect("uuid");
    assert_eq!(id.as_str().map(str::len), Some(36));
    let found = server.server.transactions().list()[0].uuid;
    assert!(server.server.transactions().get(found).is_some());
    assert_eq!(
        entry,
        json!({
            "request": {
                "method": "post",
                "urlPath": "/api/users/a%20b",
                "route": "/api/users/:id",
                "params": [{ "name": "id", "value": "a b" }],
                "query": "q=%2520&tag=one&tag=two&filter%5Bstate%5D=open&l[0]=x",
                "queryParams": {
                    "q": "%20", "tag": ["one", "two"], "filter": { "state": "open" }, "l": ["x"],
                },
                "body": "hello",
                "headers": [
                    { "key": "connection", "value": "close" },
                    { "key": "content-length", "value": "5" },
                    { "key": "content-type", "value": "text/plain" },
                    { "key": "host", "value": "test" },
                    { "key": "x-twice", "value": "1, 2" },
                ],
            },
            "response": {
                "statusCode": 200,
                "statusMessage": "OK",
                "headers": [
                    { "key": "content-length", "value": "4" },
                    { "key": "content-type", "value": "text/html; charset=utf-8" },
                ],
                "body": "made",
            },
            "routeResponseUUID": uuid("made"),
            "routeUUID": uuid("post users/:id made"),
            "proxied": false,
        })
    );
}

#[tokio::test]
async fn an_unanswered_request_has_no_route_or_response_body() {
    let server = start(&[], json!({})).await;

    let entry = entry(&server, &post("/none", "", "")).await;

    assert_eq!(entry["request"]["route"], Value::Null);
    assert_eq!(entry["request"]["body"], "");
    assert_eq!(entry["request"]["params"], json!([]));
    assert_eq!(entry["response"]["statusCode"], 404);
    assert_eq!(entry["response"].get("body"), None);
    assert_eq!(entry.get("routeUUID"), None);
}

#[tokio::test]
async fn secrets_are_redacted_only_in_the_log_entry() {
    let mut secret = route("get", "x", "");
    secret["responses"][0]["headers"] = json!([{ "key": "Set-Cookie", "value": "a=1" }]);
    let server = start(&[secret], json!({})).await;

    let entry = entry(
        &server,
        "GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\nAuthorization: Bearer secret\r\n\
         Proxy-Authorization: secret\r\nCookie: a=1\r\nCookie: b=2\r\nX-Api-Key: k\r\n\
         Api-Key: k\r\nX-Auth-Token: k\r\nX-Custom: not-secret\r\n\r\n",
    )
    .await;

    let value = |side: &str, key: &str| {
        let headers = entry[side]["headers"].as_array().expect("headers");
        let header = headers.iter().find(|header| header["key"] == key);
        header.expect("header")["value"].clone()
    };
    assert_eq!(value("request", "authorization"), "Bearer [REDACTED]");
    for key in [
        "proxy-authorization",
        "cookie",
        "x-api-key",
        "api-key",
        "x-auth-token",
    ] {
        assert_eq!(value("request", key), "[REDACTED]", "{key}");
    }
    assert_eq!(value("request", "x-custom"), "not-secret");
    assert_eq!(value("response", "set-cookie"), "[REDACTED]");
    let kept = &server.server.transactions().list()[0];
    let raw = kept.request_headers.list();
    assert!(raw.contains(&("cookie".to_owned(), "a=1; b=2".to_owned())));
}

#[tokio::test]
async fn large_bodies_are_cut() {
    let long = "a".repeat(MAX_STORED_BODY + 1);
    let server = start(&[route("post", "x", &long)], json!({})).await;

    let entry = entry(&server, &post("/x", "", &long)).await;

    for side in ["request", "response"] {
        assert_eq!(
            entry[side]["body"].as_str().map(str::len),
            Some(MAX_STORED_BODY)
        );
        assert_eq!(entry[side]["truncated"], true);
    }
}

const HELLO_GZIP: [u8; 25] = [
    31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 203, 72, 205, 201, 201, 7, 0, 134, 166, 16, 54, 5, 0, 0, 0,
];

/// An inline body that is sent as exactly these bytes.
fn compressed(encoding: &str, bytes: &[u8]) -> Value {
    let body: String = bytes.iter().map(|&b| char::from(b)).collect();
    let mut route = route("get", encoding, &body);
    route["responses"][0]["headers"] = json!([
        { "key": "Content-Encoding", "value": encoding },
        { "key": "Content-Type", "value": "text/plain; charset=latin1" },
    ]);
    route["responses"][0]["disableTemplating"] = json!(true);
    route
}

#[tokio::test]
async fn compressed_response_bodies_are_shown_decompressed() {
    // "hello", compressed with Python's gzip and zlib, `brotli` and `zstd`.
    let cases: [(&str, &[u8]); 4] = [
        ("gzip", &HELLO_GZIP),
        (
            "deflate",
            &[120, 156, 203, 72, 205, 201, 201, 7, 0, 6, 44, 2, 21],
        ),
        ("br", &[11, 2, 128, 104, 101, 108, 108, 111, 3]),
        (
            "zstd",
            &[40, 181, 47, 253, 32, 5, 41, 0, 0, 104, 101, 108, 108, 111],
        ),
    ];
    let routes: Vec<Value> = cases
        .iter()
        .map(|(name, bytes)| compressed(name, bytes))
        .chain([compressed("identity", b"plain")])
        .collect();
    let server = start(&routes, json!({})).await;

    for (encoding, _) in cases {
        server.get(&format!("/{encoding}")).await;
    }
    server.get("/identity").await;

    let bodies: Vec<String> = server
        .server
        .transactions()
        .list()
        .iter()
        .map(|t| {
            t.response_body
                .as_ref()
                .expect("body")
                .text()
                .0
                .into_owned()
        })
        .collect();
    assert_eq!(bodies, ["hello", "hello", "hello", "hello", "plain"]);
}

#[tokio::test]
async fn the_owner_is_told_of_each_transaction() {
    let server = start(&[route("get", "x", "y")], json!({})).await;

    server.get("/x").await;

    let events = server.events.lock().expect("lock");
    let Some(Event::Transaction(told)) = events.first() else {
        panic!("no Transaction: {events:?}");
    };
    let kept = server.server.transactions();
    assert_eq!(
        kept.get(told.uuid).map(|t| t.path.clone()),
        Some("/x".to_owned())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn the_limit_holds_under_load() {
    let server = start(&[route("get", "x", "y")], json!({})).await;
    let address = server.address();

    let mut clients = JoinSet::new();
    for _ in 0..50 {
        clients.spawn(async move {
            for _ in 0..50 {
                send(
                    address,
                    "GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
                )
                .await;
            }
        });
    }
    let transactions = server.server.transactions();
    while clients.join_next().await.is_some() {
        assert!(transactions.list().len() <= 1000);
    }

    let kept: Vec<_> = transactions.list();
    assert_eq!(kept.len(), 1000);
    transactions.clear();
    assert!(transactions.list().is_empty());
}

#[tokio::test]
async fn the_newest_are_kept() {
    for (limit, kept) in [(2, &["/b", "/c"][..]), (0, &[])] {
        let options = Options {
            max_transactions: limit,
            ..Options::default()
        };
        let server = start_with(environment(&[], json!({})), options).await;
        for path in ["/a", "/b", "/c"] {
            server.get(path).await;
        }

        let paths: Vec<String> = server
            .server
            .transactions()
            .list()
            .iter()
            .map(|t: &std::sync::Arc<Transaction>| t.path.clone())
            .collect();

        assert_eq!(paths, kept);
    }
}

/// A target that answers every request with a gzip body of `hello`, in two chunks.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn gzip_target() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).await.expect("reads") > 0);
            let head = "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nConnection: close\r\n\
                        Transfer-Encoding: chunked\r\n\r\n";
            stream.write_all(head.as_bytes()).await.expect("writes");
            for part in [&HELLO_GZIP[..10], &HELLO_GZIP[10..], &[]] {
                let size = format!("{:x}\r\n", part.len());
                for bytes in [size.as_bytes(), part, b"\r\n"] {
                    stream.write_all(bytes).await.expect("writes");
                }
            }
        }
    });
    format!("http://{address}")
}

#[tokio::test]
async fn forwarded_requests_are_recorded_with_their_bodies() {
    let target = gzip_target().await;
    let server = start(&[], json!({ "proxyMode": true, "proxyHost": target })).await;

    let entry = entry(&server, &post("/away", "", "sent")).await;

    assert_eq!(entry["proxied"], true);
    assert_eq!(entry["request"]["body"], "sent");
    assert_eq!(entry["request"].get("truncated"), None);
    assert_eq!(entry["response"]["body"], "hello");
    assert_eq!(entry["response"].get("truncated"), None);
    assert_eq!(entry.get("routeUUID"), None);
}

#[tokio::test]
async fn large_forwarded_bodies_are_cut() {
    let long = "a".repeat(MAX_STORED_BODY * 3);
    let target = start(&[route("post", "x", &long)], json!({})).await;
    let target = format!("http://{}", target.address());
    let server = start(&[], json!({ "proxyMode": true, "proxyHost": target })).await;

    let reply = send(server.address(), &post("/x", "", &long)).await;
    let entry = server.server.transactions().list()[0].log_entry();

    assert_eq!(reply.body.len(), long.len());
    for side in ["request", "response"] {
        assert_eq!(
            entry[side]["body"].as_str().map(str::len),
            Some(MAX_STORED_BODY)
        );
        assert_eq!(entry[side]["truncated"], true);
    }
}

#[tokio::test]
async fn an_admin_request_is_not_forwarded() {
    let target = gzip_target().await;
    let server = start(&[], json!({ "proxyMode": true, "proxyHost": target })).await;
    let token = server.server.admin_token().expect("token");
    let request = format!(
        "GET /mockoon-admin/unknown HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\n\r\n"
    );

    let reply = send(server.address(), &request).await;

    assert_eq!(reply.status, 404);
}

#[tokio::test]
async fn the_owners_list_outlives_the_mock_server() {
    let transactions = Arc::new(Transactions::new(2));
    let environment = environment(&[route("get", "x", "y")], json!({}));
    let options = Options::default();
    let server = MockServer::start_with(environment, options, |_| {}, Arc::clone(&transactions))
        .await
        .expect("starts");
    for path in ["/a", "/b", "/x"] {
        let request = format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
        send(server.address(), &request).await;
    }
    server.stop(Duration::from_secs(1)).await;

    let paths: Vec<String> = transactions.list().iter().map(|t| t.path.clone()).collect();
    assert_eq!(paths, ["/b", "/x"]);
}

#[tokio::test]
async fn a_transaction_says_how_long_the_answer_took() {
    let mut slow = route("get", "x", "y");
    slow["responses"][0]["latency"] = 60.into();
    let server = start(&[slow], json!({})).await;

    server.get("/x").await;

    let kept = server.server.transactions().list();
    // Timers are coarse on some systems.
    assert!(
        kept[0].duration >= Duration::from_millis(40),
        "{:?}",
        kept[0].duration
    );
}

#[tokio::test]
async fn a_purge_of_the_transactions_is_told() {
    let options = Options {
        admin_api: Some(AdminApi {
            token: Some("t".to_owned()),
            ..AdminApi::default()
        }),
        ..Options::default()
    };
    let server = start_with(environment(&[], json!({})), options).await;

    let request = "POST /mockoon-admin/logs/purge HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\
                   Authorization: Bearer t\r\nContent-Length: 0\r\n\r\n";
    assert_eq!(send(server.address(), request).await.status, 200);

    let events = server.events.lock().expect("lock");
    assert!(matches!(events[..], [Event::Cleared]), "{events:?}");
}

#[tokio::test]
async fn a_response_as_written_gets_neither_templates_nor_a_charset() {
    let mut written = route("get", "x", "{{now}}");
    written["responses"][0]["disableTemplating"] = true.into();
    written["responses"][0][AS_WRITTEN] = true.into();
    written["responses"][0]["headers"] = json!([
        { "key": "Content-Type", "value": "application/json" },
        { "key": "X-Braces", "value": "{{now}} \\{{x}}" },
        { "key": "X-Empty", "value": "" },
        { "key": "Set-Cookie", "value": "a=1" },
        { "key": "Set-Cookie", "value": "b=2" },
    ]);
    let mut bare = route("get", "bare", "plain");
    bare["responses"][0]["disableTemplating"] = true.into();
    bare["responses"][0][AS_WRITTEN] = true.into();
    // Without templating off the mark does nothing.
    let mut templated = route("get", "templated", "{{add 1 1}}");
    templated["responses"][0][AS_WRITTEN] = true.into();
    let server = start(&[written, bare, templated], json!({})).await;

    let reply = server.get("/x").await;
    assert_eq!(reply.text(), "{{now}}");
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(reply.header("x-braces"), Some("{{now}} \\{{x}}"));
    assert_eq!(reply.header("x-empty"), Some(""));
    assert_eq!(reply.all("set-cookie"), ["a=1", "b=2"]);
    assert_eq!(reply.header("content-length"), Some("7"));

    let reply = server.get("/bare").await;
    assert_eq!(
        (reply.text(), reply.header("content-type")),
        ("plain", None)
    );

    let reply = server.get("/templated").await;
    assert_eq!(reply.text(), "2");
    assert_eq!(
        reply.header("content-type"),
        Some("text/html; charset=utf-8")
    );
}

#[tokio::test]
async fn a_transaction_holds_the_query_parameters_the_helper_gives() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("template_cases.json")).expect("cases");
    let mut queries: Vec<&str> = cases
        .iter()
        .filter_map(|case| Some(case["path"].as_str()?.split_once('?')?.1))
        .chain(["a=1&a[b]=2", "a[][x]=1&a[][y]=2"])
        .collect();
    queries.sort_unstable();
    queries.dedup();
    let routes = [route("get", "t", "{{{stringify (queryParams)}}}")];
    let server = start(&routes, json!({})).await;
    let mut wrong = Vec::new();
    for query in &queries {
        let reply = send(
            server.address(),
            &format!("GET /t?{query} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n"),
        )
        .await;
        let seen: Value =
            serde_json::from_str(reply.text()).unwrap_or_else(|_| reply.text().into());
        let kept = server.server.transactions().list();
        let held = kept.last().expect("recorded").query_params();
        if seen != held {
            wrong.push(format!("{query}\n  helper {seen}\n  held   {held}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ:\n{}",
        wrong.len(),
        queries.len(),
        wrong.join("\n")
    );
}

#[tokio::test]
async fn a_query_is_read_up_to_its_limits() {
    let server = start(&[route("get", "t", "ok")], json!({})).await;
    let get = |pairs: Vec<String>| {
        let query = pairs.join("&");
        format!("GET /t?{query} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
    };

    let many = entry(&server, &get((0..1001).map(|i| format!("a{i}=")).collect())).await;
    let many = many["request"]["queryParams"].as_object().expect("object");
    assert_eq!(many.len(), 1000);

    let deep = entry(&server, &get(vec!["a[b][c][d][e][f][g][h]=1".to_owned()])).await;
    assert_eq!(
        deep["request"]["queryParams"],
        json!({ "a": { "b": { "c": { "d": { "e": { "f": { "[g][h]": "1" } } } } } } })
    );

    // Each turn could put one more list around what is there.
    let turns = (0..1000).map(|i| ["a[k]=", "a=", "a[0]="][i % 3].to_owned());
    let turns = entry(&server, &get(turns.collect())).await;
    let depth = depth(&turns["request"]["queryParams"]);
    assert!(depth < 20, "{depth} levels");
}

fn depth(value: &Value) -> usize {
    let deepest = match value {
        Value::Array(items) => items.iter().map(depth).max(),
        Value::Object(entries) => entries.values().map(depth).max(),
        _ => return 0,
    };
    1 + deepest.unwrap_or(0)
}

#[tokio::test]
async fn repeated_headers_are_the_same_for_the_helper_and_the_transaction() {
    let routes = [route("get", "t", "{{{stringify (headers)}}}")];
    let server = start(&routes, json!({})).await;
    let names = ["Age", "User-Agent", "Referer", "Cookie", "X-Twice"];
    let twice = names.map(|name| format!("{name}: a=1\r\n{name}: b=2\r\n"));
    let twice = twice.concat();
    let request = format!("GET /t HTTP/1.1\r\nHost: test\r\nConnection: close\r\n{twice}\r\n");
    let reply = send(server.address(), &request).await;
    let seen: Value = serde_json::from_str(reply.text()).expect("JSON");
    let kept = server.server.transactions().list();
    let held = kept.last().expect("recorded").request_headers.list();
    for (name, expected) in [
        ("age", "a=1"),
        ("user-agent", "a=1"),
        ("referer", "a=1"),
        ("cookie", "a=1; b=2"),
        ("x-twice", "a=1, b=2"),
    ] {
        assert_eq!(seen[name], expected, "{name}");
        assert!(
            held.contains(&(name.to_owned(), expected.to_owned())),
            "{name} in {held:?}"
        );
    }
}
