//! The Admin API.
//!
//! The expected answers are those of Mockoon's tests, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::time::Duration;

use mockaw_server::{AdminApi, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::support::{Reply, Server, environment, route, send, start_with};

const TOKEN: &str = "test-token";

fn with_admin(cors_origins: &[&str]) -> Options {
    Options {
        admin_api: Some(AdminApi {
            token: Some(TOKEN.to_owned()),
            cors_origins: cors_origins.iter().map(|&o| o.to_owned()).collect(),
        }),
        ..Options::default()
    }
}

async fn server() -> Server {
    let routes = [route("get", "test", "answer"), route("all", "*", "caught")];
    start_with(environment(&routes, json!({})), with_admin(&[])).await
}

async fn call(server: &Server, method: &str, path: &str, headers: &str, body: &str) -> Reply {
    let length = body.len();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
         Content-Length: {length}\r\n{headers}\r\n{body}"
    );
    send(server.address(), &request).await
}

fn authorization() -> String {
    format!("Authorization: Bearer {TOKEN}\r\n")
}

async fn admin(server: &Server, method: &str, path: &str) -> Reply {
    call(server, method, path, &authorization(), "").await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn logs(server: &Server, query: &str) -> Vec<Value> {
    let reply = admin(server, "GET", &format!("/mockoon-admin/logs{query}")).await;
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    serde_json::from_str(reply.text()).expect("JSON")
}

#[tokio::test]
async fn logs_are_listed_in_pages() {
    let server = server().await;
    for _ in 0..3 {
        server.get("/test").await;
    }

    for (query, length) in [
        ("", 3),
        ("?page=1&limit=2", 2),
        ("?page=2&limit=2", 1),
        ("?page=3&limit=2", 0),
        ("?page=0", 0),
        ("?page=x", 0),
        ("?limit=-1", 2),
    ] {
        assert_eq!(logs(&server, query).await.len(), length, "{query}");
    }
}

#[tokio::test]
async fn logs_are_purged() {
    let server = server().await;
    for (method, path) in [
        ("PURGE", "/mockoon-admin/logs"),
        ("POST", "/mockoon-admin/logs/purge"),
    ] {
        server.get("/test").await;

        let reply = admin(&server, method, path).await;

        assert_eq!(reply.text(), r#"{"message":"Logs have been purged"}"#);
        assert_eq!(logs(&server, "").await, Vec::<Value>::new());
    }
}

#[tokio::test]
async fn the_state_is_reset() {
    let server = server().await;
    for (method, path) in [
        ("PURGE", "/mockoon-admin/state"),
        ("POST", "/mockoon-admin/state/purge"),
    ] {
        server.get("/test").await;

        let reply = admin(&server, method, path).await;

        assert_eq!(
            reply.text(),
            r#"{"response":"Server has been reset to its initial state"}"#
        );
        assert_eq!(logs(&server, "").await, Vec::<Value>::new());
    }
}

#[tokio::test]
async fn a_token_is_required() {
    let server = server().await;
    for headers in [
        "",
        "Authorization: Bearer wrong-token\r\n",
        "Authorization: Bearer test-token2\r\n",
        "Authorization: test-token\r\n",
        "Authorization: Basic test-token\r\n",
    ] {
        for path in ["/mockoon-admin", "/Mockoon-Admin/logs", "/mockoon-adminx"] {
            let reply = call(&server, "GET", path, headers, "").await;

            assert_eq!(reply.status, 401, "{path} {headers}");
            assert_eq!(reply.text(), r#"{"message":"Unauthorized"}"#);
        }
    }
    // Only the event stream takes the token in its address.
    let reply = server.get("/mockoon-admin/logs?token=test-token").await;
    assert_eq!(reply.status, 401);
    let welcome = call(
        &server,
        "GET",
        "/mockoon-admin/",
        "Authorization: bearer  test-token \r\n",
        "",
    )
    .await;
    assert!(
        welcome
            .text()
            .starts_with(r#"{"response":"Welcome to Mockoon's"#)
    );
}

#[tokio::test]
async fn a_token_is_generated_when_none_is_given() {
    let first = start_with(environment(&[], json!({})), Options::default()).await;
    let second = start_with(environment(&[], json!({})), Options::default()).await;

    let token = first.server.admin_token().expect("token").to_owned();

    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(Some(token.as_str()), second.server.admin_token());
    let header = format!("Authorization: Bearer {token}\r\n");
    let reply = call(&first, "GET", "/mockoon-admin", &header, "").await;
    assert_eq!(reply.status, 200);
}

#[tokio::test]
async fn a_restart_keeps_the_token_and_the_logs() {
    let routes = [route("get", "test", "answer")];
    let server = start_with(environment(&routes, json!({})), Options::default()).await;
    server.get("/test").await;
    let token = server.server.admin_token().expect("token").to_owned();

    let restarted = server
        .server
        .restart(environment(&routes, json!({})), Duration::from_secs(5))
        .await
        .expect("restarts");

    assert_eq!(restarted.admin_token(), Some(token.as_str()));
    assert_eq!(restarted.transactions().list().len(), 1);
}

#[tokio::test]
async fn a_disabled_api_leaves_its_paths_to_the_routes() {
    let options = Options {
        admin_api: None,
        ..Options::default()
    };
    let server = start_with(environment(&[], json!({})), options).await;

    let reply = server.request("PURGE", "/mockoon-admin/state").await;

    assert_eq!(reply.status, 404);
    assert!(reply.text().contains("Cannot PURGE /mockoon-admin/state"));
    assert_eq!(server.server.admin_token(), None);
    assert!(server.server.transactions().list().is_empty());
}

#[tokio::test]
async fn admin_requests_are_not_recorded_and_unknown_ones_reach_the_routes() {
    let server = server().await;

    admin(&server, "GET", "/mockoon-admin").await;
    let unknown = admin(&server, "GET", "/mockoon-admin/unknown").await;

    assert_eq!(unknown.text(), "caught");
    assert!(server.server.transactions().list().is_empty());
}

#[tokio::test]
async fn parts_that_are_not_built_yet_say_so() {
    let server = server().await;
    for path in ["env-vars/x", "global-vars/x", "data-buckets"] {
        let reply = admin(&server, "GET", &format!("/mockoon-admin/{path}")).await;

        assert_eq!(reply.status, 501, "{path}");
        assert_eq!(reply.text(), r#"{"message":"Not supported yet"}"#);
    }
}

#[tokio::test]
async fn no_cors_headers_unless_an_origin_is_allowed() {
    let server = server().await;
    let origin = "Origin: https://malicious.example.com\r\n";

    let reply = call(
        &server,
        "GET",
        "/mockoon-admin",
        &format!("{origin}{}", authorization()),
        "",
    )
    .await;
    let preflight = call(&server, "OPTIONS", "/mockoon-admin/env-vars", origin, "").await;

    assert_eq!(reply.header("access-control-allow-origin"), None);
    assert_eq!(reply.header("access-control-allow-methods"), None);
    assert_eq!(preflight.status, 403);
    assert_eq!(preflight.header("access-control-allow-origin"), None);
}

#[tokio::test]
async fn allowed_origins_get_cors_headers() {
    let allowed = "https://app.example.com";
    for (origins, sent, expected, vary) in [
        (allowed, allowed, Some(allowed), Some("Origin")),
        (allowed, "https://other.example.com", None, None),
        ("*", "https://any.example.com", Some("*"), None),
    ] {
        let server = start_with(environment(&[], json!({})), with_admin(&[origins])).await;
        let origin = format!("Origin: {sent}\r\n");

        let headers = format!("{origin}{}", authorization());
        let reply = call(&server, "GET", "/mockoon-admin", &headers, "").await;
        let preflight = call(&server, "OPTIONS", "/mockoon-admin/logs", &origin, "").await;

        assert_eq!(reply.status, 200);
        assert_eq!(reply.header("access-control-allow-origin"), expected);
        assert_eq!(reply.header("vary"), vary);
        let status = if expected.is_some() { 204 } else { 403 };
        assert_eq!(preflight.status, status);
        assert_eq!(preflight.header("access-control-allow-origin"), expected);
    }
}

#[tokio::test]
async fn the_environment_is_replaced_while_running() {
    let server = server().await;
    let json = environment(&[route("get", "test", "changed")], json!({}))
        .to_json()
        .expect("JSON");
    let headers = format!("{}Content-Type: application/json\r\n", authorization());
    let path = "/mockoon-admin/environment";

    for bad in ["[1]", "not json"] {
        let reply = call(&server, "PUT", path, &headers, bad).await;
        assert_eq!(reply.status, 400);
        assert_eq!(reply.text(), r#"{"message":"Invalid environment format"}"#);
    }
    let untyped = call(&server, "PUT", path, &authorization(), &json).await;
    assert_eq!(untyped.status, 400);
    assert_eq!(server.get("/test").await.text(), "answer");

    let reply = call(&server, "PUT", path, &headers, &json).await;

    assert_eq!(reply.text(), r#"{"message":"Environment updated"}"#);
    assert_eq!(server.get("/test").await.text(), "changed");
}

/// Reads the event stream until it holds `count` messages, and returns them.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn messages(stream: &mut TcpStream, received: &mut String, count: usize) -> Vec<Value> {
    let mut buffer = [0; 4096];
    loop {
        let found: Vec<Value> = received
            .split('\n')
            .filter_map(|line| line.strip_prefix("data: "))
            .filter_map(|data| serde_json::from_str(data).ok())
            .collect();
        if found.len() >= count {
            return found;
        }
        let read = timeout(Duration::from_secs(10), stream.read(&mut buffer));
        let read = read.await.expect("in time").expect("reads");
        assert!(read > 0, "the stream ended: {received}");
        received.push_str(std::str::from_utf8(&buffer[..read]).expect("UTF-8"));
    }
}

#[tokio::test]
async fn events_stream_the_logs_and_then_new_transactions() {
    let server = server().await;
    server.get("/first").await;
    server.get("/second").await;

    let mut stream = TcpStream::connect(server.address())
        .await
        .expect("connects");
    let request =
        format!("GET /mockoon-admin/events?token={TOKEN}&maxlogs=1 HTTP/1.1\r\nHost: t\r\n\r\n");
    stream.write_all(request.as_bytes()).await.expect("sends");
    let mut received = String::new();
    let kept = messages(&mut stream, &mut received, 1).await;
    server.get("/third").await;
    let all = messages(&mut stream, &mut received, 2).await;

    assert!(received.starts_with("HTTP/1.1 200"));
    let head = received.to_ascii_lowercase();
    assert!(head.contains("content-type: text/event-stream"));
    assert!(head.contains("cache-control: no-cache"));
    assert_eq!(kept[0]["event"], "transaction-complete");
    let paths: Vec<&Value> = all
        .iter()
        .map(|m| &m["transaction"]["request"]["urlPath"])
        .collect();
    assert_eq!(paths, ["/second", "/third"]);
    // An open stream does not delay a stop.
    timeout(
        Duration::from_secs(5),
        server.server.stop(Duration::from_secs(30)),
    )
    .await
    .expect("stops");
}
