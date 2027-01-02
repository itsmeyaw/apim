//! HTTP streaming Routes: an HTTP Route with a `streamingMode`.

use std::net::SocketAddr;
use std::time::Duration;

use mockaw_server::{Event, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::task::yield_now;
use tokio::time::{self, timeout};

use crate::callbacks::until;
use crate::support::{
    Server, environment, is_first_again, positions, response, route, start, start_with, tasks,
    until_tasks,
};

const PATIENCE: Duration = Duration::from_secs(10);

/// A `GET` Route that streams one of `bodies` every 10 ms, in their order.
fn stream(endpoint: &str, mode: &str, bodies: &[&str]) -> Value {
    let mut route = route("get", endpoint, "");
    let responses: Vec<Value> = bodies.iter().map(|body| response(body)).collect();
    route["responses"] = json!(responses);
    route["streamingMode"] = json!(mode);
    route["streamingInterval"] = json!(10);
    route["responseMode"] = json!("SEQUENTIAL");
    route
}

pub(crate) struct Client {
    stream: TcpStream,
    received: Vec<u8>,
}

#[expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test helper fails the test"
)]
impl Client {
    pub(crate) async fn get(address: SocketAddr, path: &str) -> Self {
        Self::ask(address, path, "").await
    }

    async fn ask(address: SocketAddr, path: &str, headers: &str) -> Self {
        let mut stream = TcpStream::connect(address).await.expect("connects");
        let request = format!("GET {path} HTTP/1.1\r\nHost: test\r\n{headers}\r\n");
        stream.write_all(request.as_bytes()).await.expect("sends");
        Self {
            stream,
            received: Vec::new(),
        }
    }

    /// Asks with a body that [`Client::finish`] sends. Returns when the Mock Server waits for it,
    /// so what is changed from then on is changed during this request.
    async fn begin(address: SocketAddr, path: &str) -> Self {
        let headers = "Expect: 100-continue\r\nContent-Length: 1\r\n";
        let mut client = Self::ask(address, path, headers).await;
        while !client.text().ends_with("\r\n\r\n") {
            assert!(client.read().await, "ended early: {}", client.text());
        }
        assert_eq!(client.text(), "HTTP/1.1 100 Continue\r\n\r\n");
        client.received.clear();
        client
    }

    /// Lets `latency` pass at once for a request that waits for it, however late its wait starts.
    async fn skip(&mut self, latency: Duration) {
        let mut first = [0];
        time::pause();
        let passing = async {
            for _ in 0..10_000 {
                time::advance(latency).await;
                yield_now().await;
            }
        };
        tokio::select! {
            answered = self.stream.peek(&mut first) => assert_eq!(answered.expect("reads"), 1),
            () = passing => panic!("no answer after the latency"),
        }
        time::resume();
    }

    async fn finish(&mut self) {
        self.stream.write_all(b"x").await.expect("sends");
    }

    /// Reads on; `false` at the end of the connection.
    async fn read(&mut self) -> bool {
        let mut chunk = [0; 4096];
        let read = timeout(PATIENCE, self.stream.read(&mut chunk)).await;
        let read = read.expect("answers in time").expect("reads");
        self.received.extend_from_slice(&chunk[..read]);
        read > 0
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.received).into_owned()
    }

    /// The head, and the chunks of the body that are complete.
    pub(crate) fn parts(&self) -> (String, Vec<String>) {
        let text = self.text();
        let Some((head, mut body)) = text.split_once("\r\n\r\n") else {
            return (String::new(), Vec::new());
        };
        let mut chunks = Vec::new();
        while let Some((size, rest)) = body.split_once("\r\n") {
            let size = usize::from_str_radix(size, 16).expect("a chunk size");
            let Some(chunk) = rest.get(..size).filter(|_| rest.len() >= size + 2) else {
                break;
            };
            chunks.push(chunk.to_owned());
            body = &rest[size + 2..];
        }
        (head.to_ascii_lowercase(), chunks)
    }

    pub(crate) async fn chunks(&mut self, count: usize) -> Vec<String> {
        while self.parts().1.len() < count {
            assert!(self.read().await, "ended early: {}", self.text());
        }
        let mut chunks = self.parts().1;
        chunks.truncate(count);
        chunks
    }

    /// Reads to the end of a chunked body.
    async fn end(&mut self) {
        while !self.text().ends_with("0\r\n\r\n") {
            assert!(self.read().await, "cut off: {}", self.text());
        }
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn until_transactions(server: &Server, count: usize) {
    let kept = async {
        while server.server.transactions().list().len() < count {
            yield_now().await;
        }
    };
    timeout(PATIENCE, kept).await.expect("is kept");
}

#[tokio::test]
async fn unicast_sends_the_head_and_then_a_chunk_for_each_interval() {
    let mut events = stream(
        "events",
        "UNICAST",
        &["data: {{queryParam 'x'}}\n\n", "", "c"],
    );
    events["responses"][0]["headers"] = json!([
        { "key": "Content-Type", "value": "text/event-stream" },
        { "key": "Content-Length", "value": "3" },
    ]);
    events["responses"][0]["statusCode"] = json!(201);
    let headers = json!({ "headers": [{ "key": "X-Env", "value": "yes" }] });
    let server = start(&[events], headers).await;

    let mut client = Client::get(server.address(), "/events?x=1").await;
    // An empty body sends nothing.
    assert_eq!(client.chunks(3).await, ["data: 1\n\n", "c", "data: 1\n\n"]);
    let (head, _) = client.parts();
    assert!(head.starts_with("http/1.1 201 created"), "{head}");
    assert!(
        head.contains("content-type: text/event-stream; charset=utf-8"),
        "{head}"
    );
    assert!(head.contains("x-env: yes"), "{head}");
    assert!(head.contains("transfer-encoding: chunked"), "{head}");
    assert!(!head.contains("content-length"), "{head}");
}

#[tokio::test]
async fn broadcast_renders_once_for_all_clients() {
    let body =
        "{{setGlobalVar 'n' (add (getGlobalVar 'n') 1)}}{{getGlobalVar 'n'}} {{queryParam 'x'}};";
    let server = start(&[stream("br", "BROADCAST", &[body])], json!({})).await;
    let mut first = Client::get(server.address(), "/br?x=A").await;
    assert_eq!(first.chunks(2).await, ["1 A;", "2 A;"]);
    let mut second = Client::get(server.address(), "/br?x=B").await;
    let later = second.chunks(3).await;
    assert!(
        later.iter().all(|chunk| chunk.ends_with(" A;")),
        "{later:?}"
    );
    let count = first.parts().1.len();
    let mut seen = first.chunks(count).await;
    while !seen.ends_with(&later) {
        let count = seen.len() + 1;
        seen = first.chunks(count).await;
    }
}

/// A `BROADCAST` Route with the Responses of [`positions`].
fn positioned(mode: Value, responses: &[Value]) -> Value {
    let mut route = stream("br", "BROADCAST", &[]);
    route["responses"] = json!(responses);
    route["responseMode"] = mode;
    route
}

#[tokio::test]
async fn a_reset_restarts_a_broadcast_for_the_clients_that_stay() {
    for (mode, responses) in positions() {
        let server = start(&[positioned(mode, &responses)], json!({})).await;
        let mut client = Client::get(server.address(), "/br").await;
        assert_eq!(client.chunks(3).await, ["first 1", "second 2", "later 3"]);
        let mut count = client.parts().1.len();

        server.server.reset().expect("resets");

        loop {
            count += 1;
            if is_first_again(&client.chunks(count).await[count - 1]) {
                break;
            }
        }
        let next = client.chunks(count + 1).await.remove(count);
        assert!(next.starts_with("second "), "{next}");
    }
}

#[tokio::test]
async fn a_reset_restarts_a_broadcast_that_nobody_hears() {
    for (mode, responses) in positions() {
        // Tasks of the last round would be counted as idle ones.
        until_tasks(0).await;
        let server = start(&[positioned(mode, &responses)], json!({})).await;
        let idle = tasks();
        let mut first = Client::get(server.address(), "/br").await;
        first.chunks(2).await;
        drop(first);
        until_tasks(idle).await;

        server.server.reset().expect("resets");

        let mut second = Client::get(server.address(), "/br").await;
        assert_eq!(second.chunks(3).await, ["first 1", "second 2", "later 3"]);
    }
}

#[tokio::test]
async fn a_client_that_leaves_ends_its_stream_and_its_transaction_is_kept() {
    let routes = [
        stream("uni", "UNICAST", &["u;"]),
        stream("br", "BROADCAST", &["b;"]),
    ];
    let server = start(&routes, json!({})).await;
    let idle = tasks();
    let mut clients = Vec::new();
    for path in ["/uni", "/uni", "/br", "/br"] {
        let mut client = Client::get(server.address(), path).await;
        client.chunks(2).await;
        clients.push(client);
    }
    assert!(tasks() > idle);
    drop(clients);
    until_tasks(idle).await;
    until_transactions(&server, 4).await;
    let transaction = &server.server.transactions().list()[0];
    let body = transaction.response_body.as_ref().expect("a body");
    let (sent, _) = body.text();
    assert!(
        sent.starts_with("u;u;") || sent.starts_with("b;b;"),
        "{sent}"
    );
    assert_eq!(transaction.status, 200);
}

#[tokio::test]
async fn a_stream_from_before_a_reset_is_not_kept_after_it() {
    let server = start(&[stream("uni", "UNICAST", &["u;"])], json!({})).await;
    let mut client = Client::get(server.address(), "/uni").await;
    client.chunks(1).await;

    server.server.reset().expect("resets");
    let count = client.parts().1.len();
    client.chunks(count + 1).await;
    drop(client);
    // The owner is told after the Transaction is kept or dropped.
    until(|| {
        let events = server.events.lock().expect("lock");
        let told = |event: &Event| matches!(event, Event::Transaction(_));
        events.iter().any(told).then_some(())
    })
    .await;

    assert!(server.server.transactions().list().is_empty());
}

#[tokio::test]
async fn a_stop_or_a_change_of_the_route_ends_the_stream_properly() {
    let edited = stream("edited", "UNICAST", &["e;"]);
    let kept = stream("kept", "BROADCAST", &["k;"]);
    let server = start(&[edited.clone(), kept.clone()], json!({})).await;
    let mut first = Client::get(server.address(), "/edited").await;
    let mut second = Client::get(server.address(), "/kept").await;
    first.chunks(1).await;
    second.chunks(1).await;
    let mut changed = edited;
    changed["streamingInterval"] = json!(20);
    server
        .server
        .update(environment(&[changed, kept], json!({})), Vec::new())
        .expect("updates");
    first.end().await;
    let count = second.parts().1.len();
    second.chunks(count + 2).await;
    tokio::join!(server.server.stop(PATIENCE), second.end());
    until_tasks(0).await;
}

#[tokio::test]
async fn a_client_that_reads_nothing_does_not_pile_chunks_up() {
    let large = "x".repeat(1 << 20);
    let body = format!("{{{{setGlobalVar 'n' (add (getGlobalVar 'n') 1)}}}}{large}");
    let routes = [
        stream("uni", "UNICAST", &[&body]),
        route("get", "n", "{{getGlobalVar 'n'}}"),
    ];
    let server = start(&routes, json!({})).await;
    let slow = Client::get(server.address(), "/uni").await;
    // Long enough for a hundred ticks: there is no event for what must not happen.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut client = Client::get(server.address(), "/n").await;
    while !client.text().contains("\r\n\r\n") || client.text().ends_with("\r\n\r\n") {
        client.read().await;
    }
    let text = client.text();
    let made: u32 = text
        .rsplit("\r\n\r\n")
        .next()
        .expect("a body")
        .parse()
        .expect("a number");
    assert!((1..40).contains(&made), "{made} chunks were made");
    drop(slow);
}

#[tokio::test]
async fn a_head_request_gets_the_head_and_no_stream() {
    let mut events = stream("events", "BROADCAST", &["e"]);
    events["method"] = json!("all");
    let options = Options::default();
    let server = start_with(environment(&[events], json!({})), options).await;
    let idle = tasks();
    let mut stream = TcpStream::connect(server.address())
        .await
        .expect("connects");
    let request = "HEAD /events HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n";
    stream.write_all(request.as_bytes()).await.expect("sends");
    let mut answer = String::new();
    timeout(PATIENCE, stream.read_to_string(&mut answer))
        .await
        .expect("ends")
        .expect("reads");
    assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
    assert!(answer.ends_with("\r\n\r\n"), "{answer}");
    until_tasks(idle).await;
    let events = server.events.lock().expect("lock");
    assert!(
        events
            .iter()
            .all(|event| matches!(event, Event::Transaction(_)))
    );
}

#[tokio::test]
async fn callbacks_are_sent_when_the_stream_starts() {
    let callback = "5b0e6a1d-3c40-4f2b-9a53-1f0f6c6d2a11";
    let mut events = stream("events", "UNICAST", &["e"]);
    events["responses"][0]["callbacks"] = json!([{ "uuid": callback, "latency": 0 }]);
    let callbacks = json!({ "callbacks": [{
        "uuid": callback, "id": "abcd", "name": "hit", "method": "get", "uri": "/hit",
        "headers": [], "bodyType": "INLINE", "body": "",
    }] });
    let server = start(&[events, route("get", "hit", "h")], callbacks).await;
    let mut client = Client::get(server.address(), "/events").await;
    client.chunks(1).await;
    // The request the Callback makes, and the Callback itself; the stream is not over.
    until_transactions(&server, 2).await;
    let kept = server.server.transactions().list();
    assert!(kept.iter().any(|t| t.callback.as_deref() == Some("hit")));
}

#[tokio::test]
async fn a_request_from_before_a_change_leaves_the_broadcast_of_the_changed_route_alone() {
    let broadcast = |latency: u64| {
        let mut route = stream("br", "BROADCAST", &["{{queryParam 'x'}};"]);
        route["responses"][0]["latency"] = json!(latency);
        route
    };
    // Far longer than the change takes, and skipped once it is made.
    let wait = 30_000;
    for (what, latencies, body_first) in [
        ("slow body", (0, 0), false),
        ("latency of the Response", (wait, 0), true),
        ("latency of the Environment", (0, wait), true),
    ] {
        let (of_response, of_environment) = latencies;
        let latency = json!({ "latency": of_environment });
        let server = start(&[broadcast(of_response)], latency).await;
        let mut early = Client::begin(server.address(), "/br?x=A").await;
        if body_first {
            early.finish().await;
        }
        let changed = environment(&[broadcast(1)], json!({}));
        server.server.update(changed, Vec::new()).expect("updates");
        let mut second = Client::get(server.address(), "/br?x=B").await;
        assert_eq!(second.chunks(2).await, ["B;", "B;"], "{what}");

        if body_first {
            early.skip(Duration::from_millis(wait)).await;
        } else {
            early.finish().await;
        }
        early.end().await;

        // `second` still listens, so a third client gets what is made for it.
        let mut third = Client::get(server.address(), "/br?x=C").await;
        assert_eq!(third.chunks(2).await, ["B;", "B;"], "{what}");
    }
}

#[tokio::test]
async fn a_stop_or_a_change_before_the_stream_starts_gives_the_head_and_no_chunk() {
    for mode in ["UNICAST", "BROADCAST"] {
        let server = start(&[stream("s", mode, &["old;"])], json!({})).await;
        let idle = tasks();
        let mut client = Client::begin(server.address(), "/s").await;
        let changed = environment(&[stream("s", mode, &["new;"])], json!({}));
        server.server.update(changed, Vec::new()).expect("updates");
        client.finish().await;
        client.end().await;
        let (head, chunks) = client.parts();
        assert!(head.starts_with("http/1.1 200 ok"), "{mode}: {head}");
        assert_eq!(chunks, [""], "{mode}");
        drop(client);
        until_tasks(idle).await;

        let mut client = Client::begin(server.address(), "/s").await;
        let rest = async {
            client.finish().await;
            client.end().await;
        };
        // The stop comes first: it is polled first, and tells of itself before it waits.
        tokio::join!(server.server.stop(PATIENCE), rest);
        let (head, chunks) = client.parts();
        assert!(head.starts_with("http/1.1 200 ok"), "{mode}: {head}");
        assert_eq!(chunks, [""], "{mode}");
        drop(client);
        until_tasks(0).await;
    }
}
