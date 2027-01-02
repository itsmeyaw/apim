//! Rules and response modes: which Response a Route gives.
//!
//! `rule_cases.json` holds the cases of Mockoon's response rules tests, with more of our own, and
//! what Mockoon 9.12.0 answers for each. The tests of Mockoon are MIT licensed, see
//! `THIRD_PARTY_NOTICES.md`.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use mockaw_server::{Event, Options};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::timeout;

use crate::support::{Reply, Server, environment, response, route, send, start, start_with, uuid};

/// A Response that is given when `rules` are fulfilled.
fn when(body: &str, rules: &[Value]) -> Value {
    let mut response = response(body);
    response["default"] = false.into();
    response["rules"] = rules.into();
    response
}

fn rule(target: &str, modifier: &str, operator: &str, value: &str) -> Value {
    json!({ "target": target, "modifier": modifier, "operator": operator, "value": value,
        "invert": false })
}

/// A Route at `endpoint` for every method.
fn choosing(endpoint: &str, mode: Option<&str>, responses: &[Value]) -> Value {
    let mut route = route("all", endpoint, &json!(responses).to_string());
    route["responses"] = responses.into();
    route["responseMode"] = mode.into();
    route
}

async fn post(server: &Server, path: &str, content_type: &str, body: &str) -> Reply {
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
         Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(server.address(), &request).await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn errors(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock").clone();
    events
        .into_iter()
        .filter_map(|event| match event {
            Event::Error { message, .. } => Some(message),
            _ => None,
        })
        .collect()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn admin(server: &Server, request: &str, body: &str) -> Reply {
    let token = server.server.admin_token().expect("token");
    let request = format!(
        "{request} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(server.address(), &request).await
}

/// A server for one case of `rule_cases.json`.
async fn serving(case: &Value) -> Server {
    let routes: Vec<Value> = case["routes"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(number, route)| {
            let mut route = route.clone();
            route["uuid"] = uuid(&format!("route {number}")).into();
            route["type"] = "http".into();
            let responses = route["responses"].as_array_mut().into_iter().flatten();
            for (position, response) in responses.enumerate() {
                response["uuid"] = uuid(&format!("response {number} {position}")).into();
            }
            route
        })
        .collect();
    let mut data = case["data"].clone();
    for (number, bucket) in data.as_array_mut().into_iter().flatten().enumerate() {
        bucket["uuid"] = uuid(&format!("bucket {number}")).into();
    }
    let server = start(&routes, json!({ "data": data })).await;
    for (key, value) in case["globals"].as_object().into_iter().flatten() {
        let body = json!({ "key": key, "value": value }).to_string();
        admin(&server, "POST /mockoon-admin/global-vars", &body).await;
    }
    server
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn answer_to(server: &Server, request: &Value) -> Reply {
    let text = |name: &str| request[name].as_str().expect("text");
    let mut head = format!("{} {} HTTP/1.1\r\n", text("method"), text("path"));
    head.push_str("Host: test\r\nConnection: close\r\n");
    for header in request["headers"].as_array().into_iter().flatten() {
        let part = |index: usize| header[index].as_str().expect("a header");
        head = format!("{head}{}: {}\r\n", part(0), part(1));
    }
    let body = text("body");
    if !body.is_empty() || text("method") == "POST" {
        head = format!("{head}Content-Length: {}\r\n", body.len());
    }
    send(server.address(), &format!("{head}\r\n{body}")).await
}

#[tokio::test]
async fn answers_as_mockoon_does() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("rule_cases.json")).expect("cases");
    let mut different = Vec::new();
    for case in &cases {
        let server = serving(case).await;
        let requests = case["requests"].as_array().expect("requests");
        for (number, request) in requests.iter().enumerate() {
            let reply = answer_to(&server, request).await;
            let status = case["expected"][number][0].as_u64().expect("status");
            let body = case["expected"][number][1].as_str().expect("body");
            // Error pages have wording of their own; 403 and 204 are chosen Responses.
            let same = u64::from(reply.status) == status
                && (status >= 400 && status != 403 || status == 204 || reply.text() == body);
            if !same {
                different.push(format!(
                    "{} #{number}: {status} {body:?}, not {} {:?}",
                    case["name"],
                    reply.status,
                    reply.text()
                ));
                break;
            }
        }
    }
    assert!(
        different.is_empty(),
        "{} of {} cases differ:\n{}",
        different.len(),
        cases.len(),
        different.join("\n")
    );
}

#[tokio::test]
async fn random_mode_gives_every_response() {
    let responses = [response("a"), when("b", &[]), when("c", &[])];
    let server = start(&[choosing("r", Some("RANDOM"), &responses)], json!({})).await;

    let mut seen = BTreeSet::new();
    for _ in 0..200 {
        seen.insert(server.get("/r").await.text().to_owned());
    }

    assert_eq!(Vec::from_iter(seen), ["a", "b", "c"]);
}

#[tokio::test]
async fn a_seed_repeats_the_choices_of_random_mode() {
    let responses = [response("a"), when("b", &[]), when("c", &[])];
    let routes = [choosing("r", Some("RANDOM"), &responses)];
    let choices = async |seed| {
        let options = Options {
            faker_seed: Some(seed),
            ..Options::default()
        };
        let server = start_with(environment(&routes, json!({})), options).await;
        let mut seen = String::new();
        for _ in 0..20 {
            seen += server.get("/r").await.text();
        }
        seen
    };

    let first = choices(1).await;

    assert_eq!(choices(1).await, first);
    assert_ne!(choices(2).await, first);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sequential_mode_gives_each_request_its_own_turn() {
    let responses = [response("0"), when("1", &[]), when("2", &[])];
    let server = start(&[choosing("s", Some("SEQUENTIAL"), &responses)], json!({})).await;
    let address = server.address();

    let requests = (0..60).map(|_| {
        tokio::spawn(async move {
            let request = "GET /s HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n";
            send(address, request).await.text().to_owned()
        })
    });
    let mut answers = Vec::new();
    for request in Vec::from_iter(requests) {
        answers.push(request.await.expect("answered"));
    }

    for turn in ["0", "1", "2"] {
        assert_eq!(answers.iter().filter(|answer| *answer == turn).count(), 20);
    }
}

#[tokio::test]
async fn the_counters_start_again_on_a_purge_and_a_restart() {
    let responses = [response("first"), when("second", &[]), when("third", &[])];
    let routes = [choosing("s", Some("SEQUENTIAL"), &responses)];
    let server = start(&routes, json!({})).await;
    assert_eq!(server.get("/s").await.text(), "first");
    assert_eq!(server.get("/s").await.text(), "second");

    // Replacing the Environment keeps the counters, as in Mockoon.
    let same = serde_json::to_string(&environment(&routes, json!({}))).expect("JSON");
    let replaced = admin(&server, "PUT /mockoon-admin/environment", &same).await;
    assert_eq!(replaced.status, 200);
    assert_eq!(server.get("/s").await.text(), "third");
    assert_eq!(server.get("/s").await.text(), "first");

    admin(&server, "PURGE /mockoon-admin/state", "").await;
    assert_eq!(server.get("/s").await.text(), "first");
    assert_eq!(server.get("/s").await.text(), "second");

    let restarted = server
        .server
        .restart(environment(&routes, json!({})), Duration::from_secs(5))
        .await
        .expect("restarts");
    let request = "GET /s HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n";
    assert_eq!(send(restarted.address(), request).await.text(), "first");
}

/// Forwards one connection to a target that answers with the request body it received.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn echoing_target() -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut received = Vec::new();
        let mut buffer = [0; 1024];
        while !received.ends_with(b"a=2") {
            let read = stream.read(&mut buffer).await.expect("read");
            assert!(read > 0, "the whole body arrives");
            received.extend_from_slice(&buffer[..read]);
        }
        let reply = "HTTP/1.1 201 Created\r\nContent-Length: 6\r\n\r\ntarget";
        stream.write_all(reply.as_bytes()).await.expect("answer");
    });
    address
}

#[tokio::test]
async fn a_request_that_no_fallback_route_takes_is_forwarded_with_its_body() {
    let target = echoing_target().await;
    let responses = [when("mocked", &[rule("body", "a", "equals", "1")])];
    let routes = [
        choosing("f", Some("FALLBACK"), &responses),
        choosing("f", Some("FALLBACK"), &responses),
    ];
    let changes = json!({ "proxyMode": true, "proxyHost": format!("http://{target}") });
    let server = start(&routes, changes).await;
    let form = "application/x-www-form-urlencoded";

    assert_eq!(post(&server, "/f", form, "a=1").await.text(), "mocked");
    let forwarded = post(&server, "/f", form, "a=2").await;

    assert_eq!((forwarded.status, forwarded.text()), (201, "target"));
    let transactions = server.server.transactions().list();
    let proxied: Vec<bool> = transactions.iter().map(|one| one.proxied).collect();
    assert_eq!(proxied, [false, true]);
    let kept = transactions[1].log_entry();
    assert_eq!(kept["request"]["body"], "a=2");
    assert_eq!(kept["response"]["body"], "target");
    assert!(errors(&server).is_empty(), "{:?}", errors(&server));
}

/// Catastrophic backtracking is given up on, whether the input or the pattern is at fault.
#[tokio::test]
async fn a_malicious_regular_expression_does_not_hang() {
    let responses = [
        response("no"),
        when("yes", &[rule("query", "a", "regex", "^(a+)+$")]),
        when("yes", &[rule("query", "b", "regex", "{{queryParam 'p'}}")]),
    ];
    let mut inverted = rule("query", "a", "regex", "^(a+)+$");
    inverted["invert"] = true.into();
    let filter = rule("body", "$[?(@.match(/^(a+)+$/))]", "null", "");
    // Reads the rest of the text from every `b`, without one backtrack.
    let rereading = rule("body", "", "regex", "b(?=[ab]*$)c");
    let reread = "ab".repeat(400_000);
    let routes = [
        choosing("r", None, &responses),
        choosing("i", None, &[response("no"), when("yes", &[inverted])]),
        choosing("j", None, &[response("no"), when("yes", &[filter])]),
        choosing("k", None, &[response("no"), when("yes", &[rereading])]),
    ];
    let server = start(&routes, json!({})).await;
    let long = "a".repeat(40);
    let many = format!("a={long}!&").repeat(200);
    let list = json!(vec![format!("{long}!"); 500]).to_string();
    let started = Instant::now();

    let replies = timeout(Duration::from_secs(20), async {
        [
            server.get(&format!("/r?a={long}!")).await,
            server.get(&format!("/r?{many}")).await,
            server.get(&format!("/r?b={long}!&p=%5E(a%2B)%2B%24")).await,
            server.get(&format!("/i?a={long}!")).await,
            post(&server, "/j", "application/json", &list).await,
            post(&server, "/k", "text/plain", &reread).await,
            server.get(&format!("/r?b=x&p={}", "(".repeat(1900))).await,
        ]
    })
    .await;

    let replies = replies.expect("answered in time");
    // A Rule that could not be checked is not fulfilled, inverted or not.
    for reply in &replies[..6] {
        assert_eq!(reply.text(), "no");
    }
    // Unterminated groups: an invalid expression, which Mockoon answers with 500.
    assert_eq!(replies[6].status, 500);
    assert!(started.elapsed() < Duration::from_secs(15));
    let errors = errors(&server);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("regular expression")),
        "{errors:?}"
    );
}

#[tokio::test]
async fn an_invalid_regular_expression_is_reported() {
    let responses = [
        response("no"),
        when("yes", &[rule("method", "", "regex", "(")]),
    ];
    let server = start(&[choosing("r", None, &responses)], json!({})).await;

    let reply = server.get("/r").await;

    assert_eq!(reply.status, 500);
    assert!(
        reply.text().starts_with("Invalid regular expression: /(/:"),
        "{}",
        reply.text()
    );
    assert_eq!(errors(&server).len(), 1);
}

#[tokio::test]
async fn options_are_checked_before_the_preflight() {
    let responses = [when("ruled", &[rule("query", "a", "equals", "1")])];
    let changes = json!({ "cors": true });
    let server = start(&[choosing("o", Some("FALLBACK"), &responses)], changes).await;

    assert_eq!(server.request("OPTIONS", "/o?a=1").await.text(), "ruled");
    let preflight = server.request("OPTIONS", "/o").await;
    assert_eq!((preflight.status, preflight.text()), (200, ""));
}
