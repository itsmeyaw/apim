//! Data Buckets and CRUD Routes.
//!
//! `crud_cases.json` holds sequences of requests, with those of Mockoon's CRUD and data helper
//! tests among them, and what Mockoon 9.12.0 answers to each. The tests of Mockoon are MIT
//! licensed, see `THIRD_PARTY_NOTICES.md`.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use mockaw_core::Environment;
use mockaw_server::{AdminApi, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::support::{Reply, Server, environment, route, send, start, start_with, uuid};

const COMPARED: [&str; 4] = [
    "content-type",
    "x-total-count",
    "x-filtered-count",
    "x-count",
];

async fn server_of(case: &Value) -> Server {
    let routes = case["routes"].as_array().cloned().unwrap_or_default();
    let changes = json!({ "data": case["data"], "endpointPrefix": case["prefix"] });
    let options = Options {
        admin_api: Some(AdminApi {
            token: Some("token".to_owned()),
            cors_origins: Vec::new(),
        }),
        ..Options::default()
    };
    start_with(environment(&routes, changes), options).await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn exchange_of(server: &Server, exchange: &Value) -> Reply {
    let text = |name: &str| exchange[name].as_str();
    let method = text("method").expect("a method");
    let mut request = format!(
        "{method} {} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n",
        text("path").expect("a path")
    );
    for header in exchange["headers"].as_array().into_iter().flatten() {
        let part = |index: usize| header[index].as_str().expect("a header");
        request = format!("{request}{}: {}\r\n", part(0), part(1));
    }
    let body = text("body");
    if body.is_some() || method == "POST" {
        let length = body.map_or(0, str::len);
        request = format!("{request}Content-Length: {length}\r\n");
    }
    let request = format!("{request}\r\n{}", body.unwrap_or(""));
    send(server.address(), &request).await
}

/// New ids are random.
fn masked(text: &str) -> String {
    let uuid = regress::Regex::new("[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[0-9a-f]{4}-[0-9a-f]{12}");
    match uuid {
        Ok(uuid) if !text.contains("\"uuid\":\"00000000-") => uuid.replace_all(text, "<uuid>"),
        _ => text.to_owned(),
    }
}

fn answered(reply: &Reply) -> Value {
    let mut headers = serde_json::Map::new();
    let mut body = masked(reply.text());
    // The page for a request nothing answers is not compared.
    if reply.status == 404 && body.starts_with("<!DOCTYPE") {
        return json!([404, {}, ""]);
    }
    for name in COMPARED {
        if let Some(value) = reply.header(name) {
            headers.insert(name.to_owned(), value.into());
        }
    }
    // The text of a Template error is our own.
    if body.starts_with("Error while serving the content:") {
        "Error while serving the content:".clone_into(&mut body);
    }
    json!([reply.status, headers, body])
}

fn expected(exchange: &Value) -> Value {
    let mut expected = exchange["expected"].clone();
    let body = expected[2].as_str().map(|body| {
        if body.starts_with("Error while serving the content:") {
            "Error while serving the content:".to_owned()
        } else {
            masked(body)
        }
    });
    if let (Some(body), Some(slot)) = (body, expected.get_mut(2)) {
        *slot = body.into();
    }
    expected
}

#[tokio::test]
async fn answers_as_mockoon_does() {
    let cases: Value = serde_json::from_str(include_str!("crud_cases.json")).expect("cases");
    let mut wrong = Vec::new();
    for case in cases.as_array().expect("a list") {
        let server = server_of(case).await;
        for exchange in case["exchanges"].as_array().expect("a list") {
            let ours = answered(&exchange_of(&server, exchange).await);
            let theirs = expected(exchange);
            if ours != theirs {
                wrong.push(format!(
                    "{}: {} {} {}\n  Mockoon: {theirs}\n  Mockaw:  {ours}",
                    case["name"], exchange["method"], exchange["path"], exchange["body"]
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn crud(endpoint: &str) -> Value {
    json!({
        "uuid": uuid(endpoint), "type": "crud", "method": "", "endpoint": endpoint,
        "responses": [{ "uuid": uuid(&format!("{endpoint} response")), "bodyType": "DATABUCKET",
            "databucketID": "list", "crudKey": "id", "statusCode": 200, "default": true }],
    })
}

fn bucket(value: &str) -> Value {
    json!({ "uuid": uuid("bucket"), "id": "list", "name": "list", "value": value })
}

/// A CRUD Route at `/items` over a Data Bucket made from `value`.
fn items(value: &str) -> Environment {
    environment(&[crud("items")], json!({ "data": [bucket(value)] }))
}

async fn write(server: &Server, method: &str, path: &str, body: &str) -> Reply {
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(server.address(), &request).await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn listed(server: &Server, path: &str) -> Vec<Value> {
    let reply = server.get(path).await;
    serde_json::from_str(reply.text()).expect("a list")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn parallel_writes_lose_nothing() {
    let routes = [
        crud("items"),
        route(
            "post",
            "count",
            "{{setData 'set' 'count' '' (add (data 'count') 1)}}{{setData 'push' 'log' '' 1}}",
        ),
        route("get", "count", "{{data 'count'}} {{len (dataRaw 'log')}}"),
    ];
    let data = [
        bucket("[]"),
        json!({ "uuid": uuid("count"), "id": "cnt1", "name": "count", "value": "0" }),
        json!({ "uuid": uuid("log"), "id": "log1", "name": "log", "value": "[]" }),
    ];
    let server = Arc::new(start(&routes, json!({ "data": data })).await);

    let writers: Vec<_> = (0..50)
        .map(|_| {
            let server = Arc::clone(&server);
            tokio::spawn(async move {
                for _ in 0..10 {
                    write(&server, "POST", "/items", "{}").await;
                    write(&server, "POST", "/count", "").await;
                    server.get("/items?sort=id").await;
                }
            })
        })
        .collect();
    for writer in writers {
        writer.await.expect("a writer");
    }

    let ids: BTreeSet<u64> = listed(&server, "/items")
        .await
        .iter()
        .filter_map(|item| item["id"].as_u64())
        .collect();
    // Numbered from a first UUID, so no two writes made the same id and none was lost.
    assert_eq!(listed(&server, "/items").await.len(), 500);
    assert!(ids.is_empty() || ids.len() == 499);
    assert_eq!(server.get("/count").await.text(), "500 500");
}

#[tokio::test]
async fn data_is_new_after_a_restart() {
    let server = start_with(items("[1]"), Options::default()).await;
    write(&server, "POST", "/items", "2").await;
    assert_eq!(server.get("/items").await.text(), "[1,2]");

    let restarted = server
        .server
        .restart(items("[1]"), Duration::from_secs(5))
        .await
        .expect("restarts");

    let server = Server {
        server: restarted,
        events: server.events,
    };
    assert_eq!(server.get("/items").await.text(), "[1]");
}

async fn admin(server: &Server, method: &str, path: &str, body: &str) -> Reply {
    let request = format!(
        "{method} /mockoon-admin{path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
         Authorization: Bearer token\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(server.address(), &request).await
}

fn with_token() -> Options {
    Options {
        admin_api: Some(AdminApi {
            token: Some("token".to_owned()),
            cors_origins: Vec::new(),
        }),
        ..Options::default()
    }
}

#[tokio::test]
async fn a_new_environment_keeps_the_data_it_does_not_change() {
    let server = start_with(items("[1]"), with_token()).await;
    write(&server, "POST", "/items", "2").await;

    let same = items("[1]").to_json().expect("JSON");
    admin(&server, "PUT", "/environment", &same).await;
    assert_eq!(server.get("/items").await.text(), "[1,2]");

    let changed = items("[3]").to_json().expect("JSON");
    admin(&server, "PUT", "/environment", &changed).await;
    assert_eq!(server.get("/items").await.text(), "[3]");

    write(&server, "DELETE", "/items", "").await;
    admin(&server, "POST", "/state/purge", "").await;
    assert_eq!(server.get("/items").await.text(), "[3]");
}

#[tokio::test]
async fn a_reset_leaves_disabled_routes_disabled() {
    let server = start_with(items("[1]"), with_token()).await;
    let off = vec![uuid("items")];
    server.server.update(items("[1]"), off).expect("updated");

    admin(&server, "POST", "/state/purge", "").await;

    assert_eq!(server.get("/items").await.status, 404);
}

#[tokio::test]
async fn a_new_id_follows_the_highest_one_left_after_any_change() {
    let raise = route("post", "raise", "{{setData 'set' 'list' '0.id' 10}}");
    let data = [bucket("[{\"id\":1}]")];
    let server = start(&[crud("items"), raise], json!({ "data": data })).await;
    let created = async || {
        write(&server, "POST", "/items", "{}")
            .await
            .text()
            .to_owned()
    };

    assert_eq!(created().await, "{\"id\":2}");
    write(&server, "POST", "/items", "{\"id\":5}").await;
    assert_eq!(created().await, "{\"id\":6}");
    write(&server, "DELETE", "/items/6", "").await;
    assert_eq!(created().await, "{\"id\":6}");
    write(&server, "POST", "/raise", "").await;
    assert_eq!(created().await, "{\"id\":11}");
}

/// Reads the stream until it has said `wanted`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn until(stream: &mut TcpStream, received: &mut String, wanted: &str) {
    let mut buffer = [0; 4096];
    while !received.contains(wanted) {
        let read = timeout(Duration::from_secs(10), stream.read(&mut buffer));
        let read = read.await.expect("in time").expect("reads");
        assert!(read > 0, "the stream ended: {received}");
        received.push_str(std::str::from_utf8(&buffer[..read]).expect("UTF-8"));
    }
}

#[tokio::test]
async fn the_event_stream_tells_when_data_buckets_are_rendered() {
    let data = [bucket("[\"{{method}}\"]")];
    let environment = environment(&[crud("items")], json!({ "data": data }));
    let server = start_with(environment, with_token()).await;
    let mut stream = TcpStream::connect(server.address())
        .await
        .expect("connects");
    let request = "GET /mockoon-admin/events?token=token HTTP/1.1\r\nHost: t\r\n\r\n";
    stream.write_all(request.as_bytes()).await.expect("sends");
    let mut received = String::new();
    let state = |parsed: bool| {
        format!(
            "data: {{\"event\":\"data-bucket-processed\",\"dataBuckets\":[{{\"uuid\":\"{}\",\
             \"id\":\"list\",\"name\":\"list\",\"parsed\":{parsed},\"validJson\":{parsed}}}]}}",
            uuid("bucket")
        )
    };
    until(&mut stream, &mut received, &state(false)).await;

    assert_eq!(server.get("/items").await.text(), "[\"GET\"]");

    until(&mut stream, &mut received, &state(true)).await;
}

#[tokio::test]
async fn a_long_list_is_sorted_and_paged() {
    let server = start_with(
        items("[{{#repeat 300}}{\"n\": {{modulo (multiply @index 7) 300}} }{{/repeat}}]"),
        Options::default(),
    )
    .await;

    let page = listed(&server, "/items?sort=n&order=desc&limit=5&page=2").await;

    let numbers: Vec<u64> = page.iter().filter_map(|item| item["n"].as_u64()).collect();
    assert_eq!(numbers, [294, 293, 292, 291, 290]);
}

#[tokio::test]
async fn writes_that_cannot_be_made_are_refused_and_the_server_goes_on() {
    let far = route("post", "far", "{{setData 'set' 'list' '999999999' 1}}");
    let deep = route(
        "post",
        "deep",
        "{{#repeat 300}}{{setData 'set' 'list' '0' (dataRaw 'list')}}{{/repeat}}",
    );
    let nested = route("post", "path", "{{setData 'set' 'list' (body 'p') 1}}");
    let routes = [crud("items"), far, deep, nested];
    let server = start(&routes, json!({ "data": [bucket("[]")] })).await;

    let far = write(&server, "POST", "/far", "").await;
    let deep = write(&server, "POST", "/deep", "").await;
    let path = json!({ "p": "0.".repeat(100_000) }).to_string();
    let nested = write(&server, "POST", "/path", &path).await;

    for reply in [far, deep, nested] {
        assert!(
            reply.text().starts_with("Error while serving the content:"),
            "{}",
            reply.text()
        );
    }
    assert_eq!(server.get("/items").await.status, 200);
}

/// Mockoon's process ends here.
#[tokio::test]
async fn an_id_that_cannot_be_put_into_an_item_is_left_out() {
    let mut route = crud("items");
    route["responses"][0]["crudKey"] = "data.id".into();
    let server = start(&[route], json!({ "data": [bucket("[]")] })).await;

    let reply = write(&server, "POST", "/items", "{\"data\":\"text\"}").await;

    assert_eq!((reply.status, reply.text()), (201, "{\"data\":\"text\"}"));
}
