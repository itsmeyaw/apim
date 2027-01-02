//! What is told of a URL with a user name and password in it: by Proxy Mode, by a Callback's record
//! and by its HAR file.

use std::sync::Arc;
use std::time::Duration;

use mockaw_server::{Event, Options, Transaction, har, har_file_name};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::support::{Server, environment, route, send, start, start_with, uuid};

/// What a URL here hides, whole or in halves.
const SECRETS: [&str; 3] = ["zoe", "hunter", "s3cret"];
/// Where a Callback to `/path` goes. Nobody listens there.
const OWN: &str = "http://localhost:1";

/// A URL, and how it is shown: as a Callback's, as the `proxyHost`, and in a HAR file with
/// sensitive data, which leaves out a Callback to what is not an HTTP URL.
type Row = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

/// None may leave the machine: a name that would be looked up holds an escaped character, which no
/// host may, or stands in a path.
const URLS: &[Row] = &[
    (
        "http://zoe:hunter@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        " HTTP://zoe:hunter@localhost:1/x",
        "HTTP://[REDACTED]@localhost:1/x",
        "HTTP://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe:hunter@[::1]:1/x",
        "http://[REDACTED]@[::1]:1/x",
        "http://[REDACTED]@[::1]:1/x",
        Some("http://[::1]:1/x"),
    ),
    (
        "ftp://zoe:hunter@localhost:1/x",
        "ftp://[REDACTED]@localhost:1/x",
        "ftp://[REDACTED]@localhost:1/x",
        None,
    ),
    // A password that is not escaped.
    (
        "http://zoe:hunter@s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe:hunter@s3cret%21/s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe%40a:hunter/s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe%40a:hunter?s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe%40a:hunter#s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe:hunter\\s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    // Its start looks like a port.
    (
        "http://zoe%40a:12/s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe%40a:12?s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe%40a:12#s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe:12\\s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "http://zoe%40a.hunter:99999/s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "//[zoe:hunter]/s3cret@localhost:1/x",
        "http://localhost:1//[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1//[REDACTED]@localhost:1/x"),
    ),
    // No scheme.
    (
        "zoe:hunter@localhost:1",
        "[REDACTED]@localhost:1",
        "[REDACTED]@localhost:1",
        None,
    ),
    (
        "zoe:hunter/s3cret@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        None,
    ),
    (
        "zoe/s3cret@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        None,
    ),
    (
        "zoe:hunter://s3cret@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        None,
    ),
    // A Callback puts its own server in front of these.
    (
        "//zoe:hunter@localhost:1/x",
        "http://localhost:1//[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1//[REDACTED]@localhost:1/x"),
    ),
    (
        "//zoe:12/s3cret@localhost:1/x",
        "http://localhost:1//[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1//[REDACTED]@localhost:1/x"),
    ),
    (
        "/\t/zoe:hunter@localhost:1/x",
        "http://localhost:1//[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1//[REDACTED]@localhost:1/x"),
    ),
    (
        "/\\zoe:hunter@localhost:1/x",
        "http://localhost:1/\\[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1/\\[REDACTED]@localhost:1/x"),
    ),
    // Other ways to write `http://`.
    (
        "http:/zoe:hunter@localhost:1/x",
        "http:/[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        None,
    ),
    (
        "http:zoe:hunter@localhost:1/x",
        "http:[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        None,
    ),
    (
        "http:\\\\zoe:12/s3cret@localhost:1/x",
        "http:\\\\[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        None,
    ),
    (
        "http:/\t/zoe:hunter@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    (
        "ht\ttp://zoe%40a:hun\nter/s3cret@localhost:1/x",
        "http://[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1/x"),
    ),
    // An `@` that ends no password. The `proxyHost` needs none, so there all before it goes.
    (
        "https://127.0.0.1:1/?mail=a@b",
        "https://127.0.0.1:1/?mail=a@b",
        "https://[REDACTED]@b",
        Some("https://127.0.0.1:1/?mail=a@b"),
    ),
    (
        "http://localhost:1?mail=a@b",
        "http://localhost:1?mail=a@b",
        "http://[REDACTED]@b",
        Some("http://localhost:1/?mail=a@b"),
    ),
    (
        "http://localhost:1/users/a@b.com",
        "http://localhost:1/users/a@b.com",
        "http://[REDACTED]@b.com",
        Some("http://localhost:1/users/a@b.com"),
    ),
    (
        "http://localhost:1/#a@b",
        "http://localhost:1/#a@b",
        "http://[REDACTED]@b",
        Some("http://localhost:1/"),
    ),
    (
        "http://127.0.0.1:1/a@b",
        "http://127.0.0.1:1/a@b",
        "http://[REDACTED]@b",
        Some("http://127.0.0.1:1/a@b"),
    ),
    (
        "http://[::1]:1/a@b",
        "http://[::1]:1/a@b",
        "http://[REDACTED]@b",
        Some("http://[::1]:1/a@b"),
    ),
    (
        "//[::1]/a@b",
        "http://localhost:1//[::1]/a@b",
        "[REDACTED]@b",
        Some("http://localhost:1//[::1]/a@b"),
    ),
    (
        "/x?mail=a@b",
        "http://localhost:1/x?mail=a@b",
        "[REDACTED]@b",
        Some("http://localhost:1/x?mail=a@b"),
    ),
    (
        "//example.test/?mail=a@b",
        "http://localhost:1//example.test/?mail=a@b",
        "[REDACTED]@b",
        Some("http://localhost:1//example.test/?mail=a@b"),
    ),
    // One of each: it ends a password, and it is a part of the rest.
    (
        "http://zoe:hunter@localhost:1/private?mail=a@b",
        "http://[REDACTED]@localhost:1/private?mail=a@b",
        "http://[REDACTED]@b",
        Some("http://localhost:1/private?mail=a@b"),
    ),
    (
        "http://zoe:hunter@s3cret@127.0.0.1:1/a@b",
        "http://[REDACTED]@127.0.0.1:1/a@b",
        "http://[REDACTED]@b",
        Some("http://127.0.0.1:1/a@b"),
    ),
    (
        "http://zoe:hunter@[::1]:1/#a@b",
        "http://[REDACTED]@[::1]:1/#a@b",
        "http://[REDACTED]@b",
        Some("http://[::1]:1/"),
    ),
    (
        "//zoe:hunter@example.test?mail=a@b",
        "http://localhost:1//[REDACTED]@example.test?mail=a@b",
        "[REDACTED]@b",
        Some("http://localhost:1//[REDACTED]@example.test?mail=a@b"),
    ),
    // Not clearly a host after the first `@`.
    (
        "//zoe:hunter@localhost:99999/s3cret@localhost:1/x",
        "http://localhost:1//[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1//[REDACTED]@localhost:1/x"),
    ),
    (
        "//zoe:hunter@s3cret/s3cret@localhost:1/x",
        "http://localhost:1//[REDACTED]@localhost:1/x",
        "[REDACTED]@localhost:1/x",
        Some("http://localhost:1//[REDACTED]@localhost:1/x"),
    ),
];

fn assert_hidden(told: &str, url: &str) {
    for secret in SECRETS {
        assert!(!told.contains(secret), "{url:?}: {told}");
    }
}

/// Whether a request failed before it was sent or at a closed port, without an answer from anywhere.
fn stayed_here(error: &str) -> bool {
    let reasons = [
        "Invalid URL",
        "includes credentials",
        "Proxy Mode is off",
        "refused",
    ];
    reasons.iter().any(|reason| error.contains(reason))
}

/// The Admin API's list of what was kept.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn admin_logs(server: &Server) -> String {
    let token = server.server.admin_token().expect("a token");
    let asked = format!(
        "GET /mockoon-admin/logs?limit=1000 HTTP/1.1\r\nHost: test\r\n\
         Authorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    let reply = send(server.address(), &asked).await;
    assert_eq!(reply.status, 200);
    reply.text().to_owned()
}

/// Everything the owner was told.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn told(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock");
    let told = events.iter().filter_map(|event| match event {
        Event::Error { message, .. } => Some(message.clone()),
        Event::Transaction(transaction) => Some(transaction.log_entry().to_string()),
        _ => None,
    });
    told.collect()
}

/// A server that has sent a Callback to each of `urls`, and their records in that order.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn called(urls: &[&str], own: &str) -> (Server, Vec<Arc<Transaction>>) {
    let name = |index: usize| format!("call {index}");
    let callbacks: Vec<Value> = (0..)
        .zip(urls)
        .map(|(index, url)| {
            json!({
                "uuid": uuid(&name(index)), "id": "call", "name": name(index), "method": "get",
                "uri": url, "headers": [], "bodyType": "INLINE", "body": "",
            })
        })
        .collect();
    let mut go = route("get", "go", "going");
    go["responses"][0]["callbacks"] = (0..urls.len())
        .map(|index| json!({ "uuid": uuid(&name(index)), "latency": 0 }))
        .collect();
    let options = Options {
        public_base_url: Some(own.to_owned()),
        ..Options::default()
    };
    let server = start_with(
        environment(&[go], json!({ "callbacks": callbacks })),
        options,
    )
    .await;
    server.get("/go").await;
    let find = |index: usize| {
        let kept = server.server.transactions().list();
        kept.into_iter()
            .find(|one| one.callback.as_deref() == Some(&name(index)))
    };
    let all = async {
        loop {
            if let Some(records) = (0..urls.len()).map(find).collect() {
                return records;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    let records = timeout(Duration::from_secs(30), all).await;
    let records = records.expect("all are recorded");
    (server, records)
}

#[tokio::test]
async fn a_callback_tells_no_name_or_password() {
    let urls: Vec<_> = URLS.iter().map(|row| row.0).collect();

    let (server, records) = called(&urls, OWN).await;

    for (&(url, shown, ..), record) in URLS.iter().zip(&records) {
        assert_eq!(record.path, shown, "{url:?}");
        assert_hidden(&record.query, url);
        let entry = record.log_entry().to_string();
        assert!(stayed_here(&entry), "{url:?}: {entry}");
        assert_hidden(&entry, url);
    }
    let told = told(&server);
    assert!(told.iter().any(|one| one.contains("Invalid URL: ")));
    assert!(told.iter().any(|one| one.contains("includes credentials")));
    assert_hidden(&told.join("\n"), "an event");
    assert_hidden(&admin_logs(&server).await, "the Admin API");
}

#[tokio::test]
async fn a_har_file_tells_no_name_or_password() {
    let urls: Vec<_> = URLS.iter().map(|row| row.0).collect();
    let (_server, records) = called(&urls, OWN).await;

    for (&(url, _, _, shown), record) in URLS.iter().zip(&records) {
        assert_hidden(&har_file_name(record), url);
        for sensitive in [true, false] {
            let mut file = Vec::new();
            let only = [Arc::clone(record)];
            har(&only, "http://example.test", sensitive, 0, &mut file).expect("written");
            let file: Value = serde_json::from_slice(&file).expect("JSON");

            let entry = &file["log"]["entries"][0];
            let shown = if sensitive {
                shown
            } else {
                shown.and_then(|shown| shown.split('?').next())
            };
            assert_eq!(entry["request"]["url"].as_str(), shown, "{url:?}");
            assert_hidden(&file.to_string(), url);
        }
    }
}

#[tokio::test]
async fn proxy_mode_tells_no_name_or_password() {
    for &(url, _, shown, _) in URLS {
        let proxying = json!({ "proxyMode": true, "proxyHost": url });
        let server = start(&[], proxying).await;

        let reply = server.get("/test").await;

        let told = told(&server).join("\n");
        let failed = format!("trying to proxy to {shown} /test: ");
        let off = format!("Proxy Mode is off: {shown} is not");
        assert!(
            told.contains(&failed) || told.contains(&off),
            "{url:?}: {told}"
        );
        assert!(stayed_here(&told), "{url:?}: {told}");
        assert_hidden(&told, url);
        assert_hidden(reply.text(), url);
        assert_hidden(&admin_logs(&server).await, url);
    }
}

#[tokio::test]
async fn a_public_base_url_tells_no_name_or_password() {
    let (server, records) =
        called(&["/x?mail=a@b"], "http://zoe%40a:hunter/s3cret@localhost:1").await;

    assert_eq!(records[0].path, "http://[REDACTED]@localhost:1/x?mail=a@b");
    assert_hidden(&told(&server).join("\n"), "the public base URL");
}
