//! Starting, stopping and restarting Mock Servers.

use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::support::{Server, environment, exchange, restart, route, send, start, start_with};
use mockaw_server::{AdminApi, Event, MockServer, Options, StartError, fetch_text};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

const SOON: Duration = Duration::from_secs(5);

#[expect(clippy::panic, reason = "a test helper fails the test")]
async fn failure(changes: Value) -> StartError {
    let environment = environment(&[], changes);
    match MockServer::start(environment, Options::default(), |_| {}).await {
        Ok(server) => panic!("started on {}", server.address()),
        Err(error) => error,
    }
}

async fn refused(address: std::net::SocketAddr) -> bool {
    TcpStream::connect(address).await.is_err()
}

#[tokio::test]
async fn a_port_in_use_is_named() {
    let taken = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = taken.local_addr().expect("address").port();

    let error = failure(json!({ "port": port })).await;

    assert_eq!(error.to_string(), format!("Port {port} is already in use"));
    assert!(matches!(error, StartError::PortInUse(used) if used == port));
}

#[tokio::test]
async fn a_hostname_that_cannot_be_used_is_named() {
    let unknown = failure(json!({ "hostname": "no.such.host.invalid" })).await;
    // A documentation address, on no interface.
    let unavailable = failure(json!({ "hostname": "192.0.2.1" })).await;

    assert_eq!(
        unknown.to_string(),
        "Unknown hostname/address provided: no.such.host.invalid"
    );
    assert_eq!(
        unavailable.to_string(),
        "Provided hostname/address is not available: 192.0.2.1"
    );
}

#[tokio::test]
async fn an_empty_hostname_listens_on_ipv4_and_ipv6() {
    let server = start(&[route("get", "x", "here")], json!({ "hostname": "" })).await;
    let port = server.address().port();

    for host in ["127.0.0.1", "[::1]"] {
        let address = format!("{host}:{port}").parse().expect("address");
        let request = "GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n";

        assert_eq!(send(address, request).await.text(), "here", "{host}");
    }
}

#[tokio::test]
async fn several_mock_servers_run_at_once() {
    let one = start(&[route("get", "x", "one")], json!({})).await;
    let two = start(&[route("get", "x", "two")], json!({})).await;

    assert_eq!(one.get("/x").await.text(), "one");
    assert_eq!(two.get("/x").await.text(), "two");
}

#[tokio::test]
async fn stopping_finishes_requests_in_progress_and_frees_the_port() {
    let mut slow = route("get", "slow", "done");
    slow["responses"][0]["latency"] = json!(300);
    let server = start(&[slow], json!({})).await;
    let address = server.address();
    // An idle keep-alive connection does not hold up the stop.
    let mut idle = TcpStream::connect(address).await.expect("connects");
    let request = tokio::spawn(send(address, "GET /slow HTTP/1.1\r\nHost: t\r\n\r\n"));
    tokio::time::sleep(Duration::from_millis(100)).await;

    let started = Instant::now();
    server.server.stop(SOON).await;

    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(request.await.expect("joins").text(), "done");
    assert_eq!(idle.read(&mut [0]).await.expect("closed"), 0);
    assert!(refused(address).await);
}

#[tokio::test]
async fn stopping_cuts_off_what_outlasts_the_time_limit() {
    let mut slow = route("get", "slow", "done");
    slow["responses"][0]["latency"] = json!(60_000);
    let server = start(&[slow], json!({})).await;
    let mut client = TcpStream::connect(server.address())
        .await
        .expect("connects");
    client
        .write_all(b"GET /slow HTTP/1.1\r\nHost: t\r\n\r\n")
        .await
        .expect("sends");
    tokio::time::sleep(Duration::from_millis(100)).await;

    let started = Instant::now();
    server.server.stop(Duration::from_millis(200)).await;

    assert!(started.elapsed() < Duration::from_secs(5));
    let mut received = Vec::new();
    // Closed, or reset, without an answer.
    drop(client.read_to_end(&mut received).await);
    assert_eq!(received, b"");
}

#[tokio::test]
async fn a_dropped_mock_server_stops_listening() {
    let server = start(&[], json!({})).await;
    let address = server.address();

    drop(server);

    let gave_up = Instant::now() + SOON;
    while !refused(address).await {
        assert!(Instant::now() < gave_up, "still listening");
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn restarting_serves_the_new_environment_with_the_same_events() {
    // Below the ports the system hands out, so that no other test takes it during the restart.
    let first = 20_000 + u16::try_from(std::process::id() % 10_000).expect("below 10,000");
    let port = (first..=30_000)
        .find(|&port| TcpListener::bind(("127.0.0.1", port)).is_ok())
        .expect("a free port");
    let server = start(&[route("get", "x", "old")], json!({ "port": port })).await;
    let changed = environment(&[route("get", "x", "new")], json!({ "port": port }));

    let restarted = restart(server, changed, Options::default()).await;

    assert_eq!(restarted.address().port(), port);
    assert_eq!(restarted.get("/x").await.text(), "new");
    assert_eq!(restarted.events.lock().expect("lock").len(), 1);
}

#[tokio::test]
async fn text_is_fetched_over_http() {
    let mut moved = route("get", "moved", "");
    moved["responses"][0]["statusCode"] = json!(302);
    moved["responses"][0]["headers"] = json!([{ "key": "Location", "value": "file" }]);
    let server = start(&[moved, route("get", "file", "content")], json!({})).await;
    let url = |path: &str| format!("http://{}{path}", server.address());

    assert_eq!(
        fetch_text(&url("/moved"), None).await.expect("fetched"),
        "content"
    );
    let error = |path: &str, token| {
        let url = url(path);
        async move {
            fetch_text(&url, token)
                .await
                .expect_err("fails")
                .to_string()
        }
    };
    assert_eq!(
        error("/gone", None).await,
        "Data not found (404). Check the URL and your access to it."
    );
    // A token goes to this machine unencrypted, but not on to a redirect.
    assert_eq!(
        error("/moved", Some("secret")).await,
        "Authenticated data requests do not follow redirects. Use the final data URL."
    );
    assert_eq!(
        fetch_text("http://example.com/env.json", Some("secret"))
            .await
            .expect_err("refused")
            .to_string(),
        "A token requires an HTTPS data URL or a loopback HTTP URL."
    );
}

#[tokio::test]
async fn an_edited_environment_is_served_without_a_restart() {
    let server = start(&[route("get", "x", "old")], json!({})).await;
    let routes = [route("get", "x", "new"), route("get", "off", "never")];
    let off = routes[1]["uuid"].as_str().expect("a UUID").to_owned();

    // Another port in the file does not move the running server.
    let edited = environment(&routes, json!({ "port": 1 }));
    server.server.update(edited, vec![off]).expect("updated");

    assert_eq!(server.get("/x").await.text(), "new");
    assert_eq!(server.get("/off").await.status, 404);
}

/// A connection that stays open after its answer, or waits for one.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn asking(address: std::net::SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.expect("connects");
    let request = b"GET /a HTTP/1.1\r\nHost: t\r\n\r\n";
    stream.write_all(request).await.expect("sends");
    stream
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn answered(stream: &mut TcpStream, within: Duration) -> bool {
    let mut start = [0; 15];
    let read = timeout(within, stream.read_exact(&mut start)).await;
    read.is_ok_and(|read| read.expect("reads") > 0 && start == *b"HTTP/1.1 200 OK")
}

#[tokio::test]
async fn no_more_connections_are_open_than_the_limit() {
    let options = Options {
        max_connections: 2,
        ..Options::default()
    };
    let routes = [route("get", "a", "here")];
    let server = start_with(environment(&routes, json!({})), options).await;
    let mut first = asking(server.address()).await;
    let mut second = asking(server.address()).await;
    assert!(answered(&mut first, SOON).await);
    assert!(answered(&mut second, SOON).await);

    let mut third = asking(server.address()).await;
    assert!(!answered(&mut third, Duration::from_millis(300)).await);
    drop(first);
    assert!(answered(&mut third, SOON).await);
}

/// Sends `slow`, then `GET /fast`, to a server with one worker thread, and tells which of the two
/// was answered first, and the slow answer.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn answered_first(slow_route: Value, slow: String, changes: Value) -> (String, String) {
    let routes = [slow_route, route("get", "fast", "here")];
    let server = start_with(environment(&routes, changes), Options::default()).await;
    let address = server.address();
    let slow = tokio::spawn(async move { send(address, &slow).await });
    // Long enough for the slow request to have arrived, and much shorter than it takes.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let fast = send(
        address,
        "GET /fast HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(fast.text(), "here");
    let slow = slow.await.expect("answers");
    assert_eq!(slow.status, 200);
    let events = server.events.lock().expect("lock");
    let mut paths = events.iter().filter_map(|event| match event {
        Event::Transaction(transaction) => Some(transaction.path.clone()),
        _ => None,
    });
    (paths.next().expect("recorded"), slow.text().to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_slow_template_does_not_hold_up_other_requests() {
    let shuffle = "{{len (faker 'helpers.shuffle' (data 'numbers'))}}";
    let shuffles = format!("{{{{#repeat 40}}}}{shuffle}{{{{/repeat}}}}");
    let numbers = json!({
        "uuid": "1f0a6a0e-8f9b-4a53-9a55-0d8f7a6c1b2e", "id": "nums", "name": "numbers",
        "value": "[{{#repeat 100000}}1{{/repeat}}]",
    });
    let request = "GET /slow HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n".to_owned();

    let (first, answer) = answered_first(
        route("get", "slow", &shuffles),
        request,
        json!({ "data": [numbers] }),
    )
    .await;

    assert_eq!(first, "/fast");
    // `data` gives the numbers as JSON text, so its characters are shuffled.
    assert_eq!(answer.matches("200001").count(), 40, "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_loop_that_the_request_makes_long_does_not_hold_up_other_requests() {
    let names = "{{#repeat (queryParam 'times')}}{{faker 'person.fullName'}}{{/repeat}}";
    let request =
        "GET /slow?times=200000 HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n".to_owned();

    let (first, answer) = answered_first(route("get", "slow", names), request, json!({})).await;

    assert_eq!(first, "/fast");
    // An error is a short text with status 200 too.
    assert!(answer.len() > 1_000_000, "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn short_loops_that_add_up_do_not_hold_up_other_requests() {
    let name = "{{#repeat 5}}{{faker 'person.fullName'}}{{/repeat}}";
    let names = format!("{{{{#repeat 40000}}}}{name}{{{{/repeat}}}}");
    let request = "GET /slow HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n".to_owned();

    let (first, answer) = answered_first(route("get", "slow", &names), request, json!({})).await;

    assert_eq!(first, "/fast");
    // An error is a short text with status 200 too.
    assert!(answer.len() > 1_000_000, "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_slow_rule_does_not_hold_up_other_requests() {
    let mut slow = route("post", "slow", "unmatched");
    // It reads the whole body again from every place in it.
    let rule = json!({
        "target": "body", "modifier": "", "operator": "regex", "value": "(?=.*)(.)\\1x",
    });
    let matched = json!({
        "uuid": "2f0a6a0e-8f9b-4a53-9a55-0d8f7a6c1b2e", "body": "matched",
        "rules": [rule],
    });
    let responses = slow["responses"].as_array_mut().expect("responses");
    responses.push(matched);
    let body = "a".repeat(8 * 1024);
    let request = format!(
        "POST /slow HTTP/1.1\r\nHost: t\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );

    let (first, answer) = answered_first(slow, request, json!({})).await;

    assert_eq!(first, "/fast");
    assert_eq!(answer, "unmatched");
}

#[tokio::test]
async fn a_reset_starts_over_but_the_admin_api_purges_as_mockoon_does() {
    let routes = [
        route("get", "set", "{{setGlobalVar 'who' 'changed'}}"),
        route("get", "greeting", "{{data 'greeting'}}"),
        route(
            "get",
            "seeded",
            "{{#if (getGlobalVar 'seeded')}}{{getGlobalVar 'seeded'}}{{else}}no{{/if}}",
        ),
    ];
    let data = json!([
        { "id": "gree", "name": "greeting", "value": "{{#if (getGlobalVar 'who')}}{{getGlobalVar 'who'}}{{else}}start{{/if}}" },
        { "id": "seed", "name": "seeder", "value": "{{setGlobalVar 'seeded' 'yes'}}" },
    ]);
    let options = Options {
        admin_api: Some(AdminApi {
            token: Some("test-token".to_owned()),
            cors_origins: Vec::new(),
        }),
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({ "data": data })), options).await;
    server.get("/set").await;

    assert!(server.server.reset().is_ok());

    assert_eq!(server.get("/greeting").await.text(), "start");
    assert_eq!(server.get("/seeded").await.text(), "yes");

    // Mockoon builds the Data Buckets first and removes the global variables after.
    server.get("/set").await;
    let purge = "POST /mockoon-admin/state/purge HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
        Authorization: Bearer test-token\r\nContent-Length: 0\r\n\r\n";
    assert_eq!(send(server.address(), purge).await.status, 200);

    assert_eq!(server.get("/greeting").await.text(), "changed");
    assert_eq!(server.get("/seeded").await.text(), "no");
}

#[tokio::test]
async fn a_request_from_before_a_reset_leaves_nothing_after_it() {
    let target = TcpListener::bind("127.0.0.1:0").expect("bind");
    let host = format!("http://{}", target.local_addr().expect("address"));
    let routes = [route("get", "who", "{{getGlobalVar 'who'}}")];
    let server = start(
        &routes,
        json!({
            "proxyMode": true,
            "proxyHost": host,
            "proxyResHeaders": [{ "key": "X-Who", "value": "{{setGlobalVar 'who' 'late'}}x" }],
        }),
    )
    .await;
    let address = server.address();
    let request = "GET /slow HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n";
    let waiting = tokio::spawn(async move { send(address, request).await });
    let (mut forwarded, _) = spawn_blocking(move || target.accept())
        .await
        .expect("joins")
        .expect("forwarded");

    assert!(server.server.reset().is_ok());
    let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nslow";
    std::io::Write::write_all(&mut forwarded, answer).expect("answers");
    assert_eq!(waiting.await.expect("joins").text(), "slow");

    assert!(server.server.transactions().list().is_empty());
    assert_eq!(server.get("/who").await.text(), "");
    // What comes after the reset is kept.
    assert_eq!(server.server.transactions().list().len(), 1);
}

/// Sends requests to a Mock Server with one worker thread and tells how many threads were started.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn threads_started(body: &str) -> usize {
    let started = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&started);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .on_thread_start(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        })
        .build()
        .expect("builds");
    runtime.block_on(async {
        let routes = [route("get", "loop", body)];
        let server = start(&routes, json!({})).await;
        let address = server.address();
        let request = "GET /loop HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n";
        let requests: Vec<_> = (0..8)
            .map(|_| tokio::spawn(send(address, request)))
            .collect();
        for request in requests {
            request.await.expect("answers");
        }
    });
    started.load(Ordering::SeqCst)
}

#[test]
fn a_short_loop_stays_on_its_worker() {
    // On a busy machine the worker can stand still inside the loop, which then counts as long.
    let stayed = (0..20).any(|_| threads_started("{{#repeat 10}}x{{/repeat}}") == 1);

    assert!(stayed, "another thread is started each time");
}

/// Sends the head of a request, and gives the connection once the server waits for the body.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn begun(server: &Server) -> TcpStream {
    let mut client = TcpStream::connect(server.address())
        .await
        .expect("connects");
    let head = "POST /x HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Length: 4\r\n\
        Expect: 100-continue\r\n\r\n";
    client.write_all(head.as_bytes()).await.expect("sends");
    let mut asked = [0; 25];
    client.read_exact(&mut asked).await.expect("goes on");
    assert_eq!(&asked, b"HTTP/1.1 100 Continue\r\n\r\n");
    client
}

#[tokio::test]
async fn a_plain_request_from_before_a_reset_is_not_kept_but_one_from_before_a_purge_is() {
    let options = Options {
        admin_api: Some(AdminApi {
            token: Some("test-token".to_owned()),
            cors_origins: Vec::new(),
        }),
        ..Options::default()
    };
    let routes = [route("post", "x", "answer")];
    let server = start_with(environment(&routes, json!({})), options).await;

    let client = begun(&server).await;
    server.server.reset().expect("resets");
    assert_eq!(exchange(client, "body").await.text(), "answer");
    assert!(server.server.transactions().list().is_empty());

    for what in ["logs", "state"] {
        let client = begun(&server).await;
        let purge = format!(
            "POST /mockoon-admin/{what}/purge HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
             Authorization: Bearer test-token\r\nContent-Length: 0\r\n\r\n"
        );
        assert_eq!(send(server.address(), &purge).await.status, 200);
        assert_eq!(exchange(client, "body").await.text(), "answer");
        assert_eq!(server.server.transactions().list().len(), 1, "{what}");
    }
}
