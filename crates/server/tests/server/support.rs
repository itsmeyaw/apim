//! A Mock Server started from a small Environment, and a client that sends bytes as they are.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mockaw_core::Environment;
use mockaw_server::{Event, MockServer, Options, STOP_LIMIT};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::task::yield_now;
use tokio::time::timeout;

/// A UUID that is the same for the same name. Opening a file replaces anything else.
pub(crate) fn uuid(name: &str) -> String {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    let hash = hasher.finish() & 0xffff_ffff_ffff;
    format!("00000000-0000-4000-8000-{hash:012x}")
}

/// An HTTP Route with one Response whose body is `body`.
pub(crate) fn route(method: &str, endpoint: &str, body: &str) -> Value {
    json!({
        "uuid": uuid(&format!("{method} {endpoint} {body}")),
        "type": "http",
        "method": method,
        "endpoint": endpoint,
        "responses": [response(body)],
    })
}

pub(crate) fn response(body: &str) -> Value {
    json!({ "uuid": uuid(body), "body": body, "statusCode": 200, "default": true })
}

/// The count of the messages made since the global variables were last removed.
const COUNT: &str = "{{setGlobalVar 'n' (add (getGlobalVar 'n') 1)}}{{getGlobalVar 'n'}}";

/// Two kinds of Responses that send `first`, `second` and then `later` for a long time, each with
/// the count: by `responseMode` in sequence, and by Rules on `request_number`.
pub(crate) fn positions() -> [(Value, Vec<Value>); 2] {
    let counted = |place: &str| response(&format!("{place} {COUNT}"));
    let numbered = |place: &str, number: u32| {
        let mut response = counted(place);
        response["default"] = json!(false);
        response["rules"] = json!([{
            "target": "request_number", "modifier": "", "value": number.to_string(),
            "operator": "equals",
        }]);
        response
    };
    let mut sequence = vec![counted("first"), counted("second")];
    sequence.resize(100, counted("later"));
    let ruled = vec![
        counted("later"),
        numbered("first", 1),
        numbered("second", 2),
    ];
    [(json!("SEQUENTIAL"), sequence), (Value::Null, ruled)]
}

/// Whether `message` is the one of the first Response after a reset. Its count is then low;
/// without a reset it would be far higher.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) fn is_first_again(message: &str) -> bool {
    let (place, count) = message.split_once(' ').expect("two words");
    let count: u32 = count.parse().expect("a count");
    assert!(count < 200, "no first Response: {message}");
    let first = place == "first";
    assert!(!first || count <= 2, "not after a reset: {message}");
    first
}

/// An Environment on a free loopback port, listing `routes` in order. `changes` replaces
/// properties.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) fn environment(routes: &[Value], changes: Value) -> Environment {
    let children: Vec<Value> = routes
        .iter()
        .map(|route| json!({ "type": "route", "uuid": route["uuid"] }))
        .collect();
    let mut environment = json!({
        "uuid": uuid("environment"), "lastMigration": 33, "name": "test", "hostname": "127.0.0.1",
        "port": 0, "cors": false, "headers": [], "routes": routes, "rootChildren": children,
    });
    if let (Some(target), Value::Object(changes)) = (environment.as_object_mut(), changes) {
        target.extend(changes);
    }
    let mut environment = Environment::parse(&environment.to_string())
        .expect("environment")
        .environment;
    // Repair replaces 0 with Mockoon's default port.
    if environment.port == 3000 {
        environment.port = 0;
    }
    environment
}

pub(crate) type Events = Arc<Mutex<Vec<Event>>>;

pub(crate) struct Server {
    pub(crate) server: MockServer,
    pub(crate) events: Events,
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn start_with(environment: Environment, options: Options) -> Server {
    let events = Events::default();
    let server = MockServer::start(environment, options, adding_to(&events))
        .await
        .expect("starts");
    Server { server, events }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn adding_to(events: &Events) -> impl Fn(Event) + Send + Sync + 'static {
    let events = Arc::clone(events);
    move |event| events.lock().expect("lock").push(event)
}

/// Stops `server` and starts `environment` as the apps do: with the token, the events and the
/// Transactions of before.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn restart(
    server: Server,
    environment: Environment,
    mut options: Options,
) -> Server {
    let Server { server, events } = server;
    if let Some(admin) = &mut options.admin_api {
        admin.token = server.admin_token().map(str::to_owned);
    }
    let transactions = Arc::clone(server.transactions());
    server.stop(STOP_LIMIT).await;
    let server = MockServer::start_with(environment, options, adding_to(&events), transactions)
        .await
        .expect("restarts");
    Server { server, events }
}

pub(crate) async fn start(routes: &[Value], changes: Value) -> Server {
    start_with(environment(routes, changes), Options::default()).await
}

impl Server {
    pub(crate) fn address(&self) -> SocketAddr {
        self.server.address()
    }

    pub(crate) async fn get(&self, path: &str) -> Reply {
        self.request("GET", path).await
    }

    pub(crate) async fn request(&self, method: &str, path: &str) -> Reply {
        send(
            self.address(),
            &format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n"),
        )
        .await
    }
}

#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    /// Names in lower case, in the order received.
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Reply {
    pub(crate) fn text(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap_or("<not UTF-8>")
    }

    /// Every value of the header `name`.
    pub(crate) fn all(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.all(name).first().copied()
    }
}

/// Sends `request` as written and reads until the server closes the connection.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn send(address: SocketAddr, request: &str) -> Reply {
    let stream = TcpStream::connect(address).await.expect("connects");
    exchange(stream, request).await
}

/// [`send`] over a stream that is already open.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    request: &str,
) -> Reply {
    stream.write_all(request.as_bytes()).await.expect("sends");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.expect("reads");
    let end = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a complete head");
    let head: String = bytes[..end].iter().map(|&byte| char::from(byte)).collect();
    let mut lines = head.split("\r\n");
    let status = lines.next().expect("status line");
    Reply {
        status: status[9..12].parse().expect("status"),
        headers: lines
            .filter_map(|line| line.split_once(": "))
            .map(|(key, value)| (key.to_ascii_lowercase(), value.to_owned()))
            .collect(),
        body: bytes[end + 4..].to_vec(),
    }
}

/// The tasks of the runtime, which the Mock Server shares with the test.
pub(crate) fn tasks() -> usize {
    Handle::current().metrics().num_alive_tasks()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub(crate) async fn until_tasks(count: usize) {
    let reached = async {
        while tasks() > count {
            yield_now().await;
        }
    };
    timeout(Duration::from_secs(10), reached)
        .await
        .expect("tasks end");
}
