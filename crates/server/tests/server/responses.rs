//! What a Route answers: status, headers, body, CORS, latency and limits.
//!
//! The expected values were recorded from Mockoon 9.12.0 (MIT licence, see
//! `THIRD_PARTY_NOTICES.md`).

use std::time::{Duration, Instant};

use crate::support::{environment, response, route, send, start, start_with, uuid};
use mockaw_server::{Event, Options};
use serde_json::{Value, json};

/// A GET Route whose Response has these properties.
fn answering(endpoint: &str, changes: Value) -> Value {
    let mut route = route("get", endpoint, "body");
    if let (Some(target), Value::Object(changes)) = (route["responses"][0].as_object_mut(), changes)
    {
        target.extend(changes);
    }
    route
}

fn headers(pairs: &[(&str, &str)]) -> Value {
    pairs
        .iter()
        .map(|(key, value)| json!({ "key": key, "value": value }))
        .collect()
}

#[tokio::test]
async fn environment_headers_come_first_and_response_headers_replace_them() {
    let route = answering(
        "x",
        json!({ "headers": headers(&[
            ("content-type", "application/json"),
            ("Set-Cookie", "a=1"),
            ("set-cookie", "b=2"),
            ("x-a", "route"),
            ("", "no key"),
            ("x-empty", ""),
            ("bad header", "v"),
            ("x-broken", "a\r\nb"),
            ("x-latin", "é"),
            ("x-wide", "€"),
        ]) }),
    );
    let server = start(
        &[route],
        json!({ "headers": headers(&[("X-A", "env"), ("X-B", "env")]) }),
    )
    .await;

    let reply = server.get("/x").await;

    assert_eq!(reply.all("x-a"), ["route"]);
    assert_eq!(reply.all("x-b"), ["env"]);
    assert_eq!(
        reply.all("content-type"),
        ["application/json; charset=utf-8"]
    );
    assert_eq!(reply.all("set-cookie"), ["a=1", "b=2"]);
    // One byte, as Node writes it; the test client reads bytes as characters.
    assert_eq!(reply.header("x-latin"), Some("é"));
    for name in [
        "x-empty",
        "bad header",
        "x-broken",
        "x-wide",
        "x-mockoon-route-uuid",
    ] {
        assert_eq!(reply.header(name), None, "{name}");
    }
}

#[tokio::test]
async fn text_is_utf8_html_unless_the_headers_say_otherwise() {
    let cases = [
        (None, "text/html; charset=utf-8", "é".as_bytes()),
        (
            Some("application/xml"),
            "application/xml; charset=utf-8",
            "é".as_bytes(),
        ),
        (
            Some("application/octet-stream"),
            "application/octet-stream; charset=utf-8",
            "é".as_bytes(),
        ),
        (
            Some("text/plain; charset=ISO-8859-1"),
            "text/plain; charset=ISO-8859-1",
            &[0xe9],
        ),
        (
            Some("application/x; Charset=\"utf-16le\""),
            "application/x; Charset=\"utf-16le\"",
            &[0xe9, 0],
        ),
    ];
    for (content_type, sent_type, sent) in cases {
        // A header with an empty value is left out.
        let value = headers(&[("Content-Type", content_type.map_or("", |text| text))]);
        let server = start(
            &[answering("x", json!({ "body": "é", "headers": value }))],
            json!({}),
        )
        .await;

        let reply = server.get("/x").await;

        assert_eq!(reply.header("content-type"), Some(sent_type));
        assert_eq!(reply.body, sent, "{sent_type}");
        assert_eq!(
            reply.header("content-length"),
            Some(sent.len().to_string().as_str())
        );
    }
}

#[tokio::test]
async fn the_status_of_the_response_is_sent() {
    let routes: Vec<Value> = [201, 204, 205, 304, 299, 999]
        .iter()
        .map(|status| answering(&status.to_string(), json!({ "statusCode": status })))
        .chain([answering("101", json!({ "statusCode": 101 }))])
        .collect();
    let server = start(&routes, json!({})).await;

    for (status, body, length) in [
        (201, "body", Some("4")),
        (204, "", None),
        (205, "", Some("0")),
        (304, "", None),
        (299, "body", Some("4")),
        (999, "body", Some("4")),
    ] {
        let reply = server.get(&format!("/{status}")).await;

        assert_eq!(reply.status, status);
        assert_eq!(reply.text(), body, "{status}");
        assert_eq!(reply.header("content-length"), length, "{status}");
    }
    let reply = server.get("/101").await;
    assert_eq!(reply.status, 500);
    assert_eq!(
        reply.text(),
        "Error while serving the content: status 101 cannot be sent"
    );
}

#[tokio::test]
async fn the_default_response_is_served() {
    let mut first = route("get", "x", "first");
    let mut second = response("second");
    second["default"] = json!(true);
    first["responses"][0]["default"] = json!(false);
    first["responses"]
        .as_array_mut()
        .expect("responses")
        .push(second);
    let options = Options {
        route_metadata_headers: true,
        ..Options::default()
    };
    let server = start_with(environment(&[first.clone()], json!({})), options).await;

    let reply = server.get("/x").await;

    assert_eq!(reply.text(), "second");
    assert_eq!(reply.header("x-mockoon-route-uuid"), first["uuid"].as_str());
    assert_eq!(reply.header("x-mockoon-route-response-no"), Some("2"));
    assert_eq!(
        reply.header("x-mockoon-route-response-uuid"),
        Some(uuid("second").as_str())
    );
}

#[tokio::test]
async fn an_unmatched_request_gets_expresss_page() {
    let environment_headers = headers(&[
        ("X-A", "env"),
        ("Content-Type", "application/json"),
        ("Content-Encoding", "gzip"),
    ]);
    let server = start(&[], json!({ "headers": environment_headers })).await;

    let reply = server.request("POST", "//nope/%zz").await;
    assert_eq!(reply.status, 500, "bad encoding comes first");

    let reply = server.request("POST", "//nope/\"a%20&'?q=1").await;

    assert_eq!(reply.status, 404);
    assert_eq!(
        reply.text(),
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>Error</title>\n</head>\n<body>\n\
         <pre>Cannot POST //nope/%22a%20&amp;&#39;</pre>\n</body>\n</html>\n"
    );
    assert_eq!(reply.header("x-a"), Some("env"));
    assert_eq!(
        reply.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        reply.header("content-security-policy"),
        Some("default-src 'none'")
    );
    assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(reply.header("content-encoding"), None);
}

#[tokio::test]
async fn cors_answers_preflight_requests_that_no_route_takes() {
    let mut taken = route("options", "taken", "mine");
    taken["responses"][0]["statusCode"] = json!(202);
    let env_headers = headers(&[
        ("Content-Type", "application/json"),
        ("Access-Control-Allow-Origin", "https://example.com"),
    ]);
    let changes = json!({ "cors": true, "headers": env_headers });
    let server = start(&[taken, route("get", "x", "got")], changes).await;

    for path in ["/", "/x", "/unknown/nested"] {
        let reply = server.request("OPTIONS", path).await;

        assert_eq!(reply.status, 200, "{path}");
        assert_eq!(reply.body, b"");
        assert_eq!(
            reply.all("access-control-allow-origin"),
            ["https://example.com"]
        );
        assert_eq!(
            reply.header("access-control-allow-methods"),
            Some("GET,POST,PUT,PATCH,DELETE,HEAD,OPTIONS")
        );
        assert_eq!(
            reply.header("access-control-allow-headers"),
            Some("Content-Type, Origin, Accept, Authorization, Content-Length, X-Requested-With")
        );
        assert_eq!(
            reply.header("content-type"),
            Some("application/json; charset=utf-8")
        );
    }
    assert_eq!(server.request("OPTIONS", "/taken").await.status, 202);
    assert_eq!(server.get("/unknown").await.status, 404);

    let server = start(&[], json!({ "cors": false })).await;
    assert_eq!(server.request("OPTIONS", "/").await.status, 404);
}

#[tokio::test]
async fn environment_and_response_latency_add_up() {
    let mut slow = route("get", "slow", "done");
    slow["responses"][0]["latency"] = json!(150);
    let server = start(
        &[slow, route("get", "x", "done")],
        json!({ "latency": 100 }),
    )
    .await;

    for (path, least) in [("/slow", 250), ("/x", 100), ("/unknown", 100)] {
        let started = Instant::now();
        server.get(path).await;

        assert!(started.elapsed() >= Duration::from_millis(least), "{path}");
    }
}

#[tokio::test]
async fn random_latency_stays_below_the_set_one() {
    let options = Options {
        random_latency: true,
        ..Options::default()
    };
    let changes = json!({ "latency": 40 });
    let server = start_with(environment(&[], changes), options).await;

    let mut total = Duration::ZERO;
    for _ in 0..20 {
        let started = Instant::now();
        server.get("/").await;
        total += started.elapsed();
    }

    // The whole latency would take 800 ms; a random part of it takes about half.
    assert!(total < Duration::from_millis(700), "{total:?}");
}

#[tokio::test]
async fn a_body_over_the_limit_is_refused() {
    let options = Options {
        max_request_body_size: 8,
        ..Options::default()
    };
    let routes = [route("post", "x", "taken")];
    let changes = json!({ "headers": headers(&[("X-A", "env")]) });
    let server = start_with(environment(&routes, changes), options).await;
    let chunked = "POST /x HTTP/1.1\r\nHost: t\r\nTransfer-Encoding: chunked\r\n\r\n\
                   9\r\n123456789\r\n0\r\n\r\n";
    // Refused on the declared length, before the body arrives.
    let declared = "POST /x HTTP/1.1\r\nHost: t\r\nContent-Length: 9\r\n\r\n";

    for request in [chunked, declared] {
        let reply = send(server.address(), request).await;

        assert_eq!(reply.status, 413);
        assert_eq!(reply.text(), "Payload too large");
        assert_eq!(
            reply.header("content-type"),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(reply.header("connection"), Some("close"));
        assert_eq!(reply.header("x-a"), None);
    }
    let within = "POST /x HTTP/1.1\r\nHost: t\r\nContent-Length: 8\r\n\
                  Connection: close\r\n\r\n12345678";
    assert_eq!(send(server.address(), within).await.text(), "taken");
}

#[tokio::test]
async fn a_request_head_over_16_kib_is_refused() {
    let server = start(&[route("get", "x", "found")], json!({})).await;
    // Exactly the limit and unfinished: closing with bytes left unread would reset the connection.
    let request = format!(
        "{:a<1$}",
        "GET /x HTTP/1.1\r\nHost: t\r\nX-Big: ",
        16 * 1024
    );

    assert_eq!(send(server.address(), &request).await.status, 431);
}

#[tokio::test]
async fn file_and_data_bucket_bodies_are_refused_for_now() {
    let routes = [answering(
        "file",
        json!({ "bodyType": "FILE", "filePath": "x" }),
    )];
    let server = start(&routes, json!({})).await;

    let reply = server.get("/file").await;

    assert_eq!(reply.status, 500);
    assert_eq!(
        reply.text(),
        "Error while serving the content: file and Data Bucket bodies are not supported yet"
    );
}

#[tokio::test]
async fn every_request_and_failure_is_reported() {
    let routes = [answering("bad", json!({ "statusCode": 100 }))];
    let server = start(&routes, json!({})).await;

    server.get("/bad?x=1").await;
    server.request("PUT", "/none").await;

    let events = server.events.lock().expect("lock");
    let seen: Vec<String> = events
        .iter()
        .map(|event| match event {
            Event::Request {
                method,
                path,
                status,
                ..
            } => format!("{method} {path} {status}"),
            Event::Error { message, route } => {
                format!("{message} @ {}", route.as_ref().expect("route").path)
            }
        })
        .collect();
    assert_eq!(
        seen,
        [
            "Error while serving the content: status 100 cannot be sent @ /bad",
            "GET /bad 500",
            "PUT /none 404",
        ]
    );
}
