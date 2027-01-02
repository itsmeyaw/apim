//! Who answers a request: the Admin API, a Route, the CORS preflight, Proxy Mode or nobody. And
//! whether a Transaction is made of it.

use std::net::SocketAddr;

use mockaw_server::{AdminApi, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use crate::support::{Server, environment, response, route, start_with, uuid};

/// The server under test: as it is, with CORS, in Proxy Mode, and with both.
const SERVERS: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

/// What each of [`SERVERS`] does with a request. "unrecorded" if it makes no Transaction.
type Expected = [&'static str; 4];

const fn always(who: &'static str) -> Expected {
    [who; 4]
}
/// No Route takes it.
const UNMATCHED: Expected = ["nobody", "nobody", "proxy", "proxy"];
const UNMATCHED_OPTIONS: Expected = ["nobody", "preflight", "proxy", "preflight"];
const ADMIN: Expected = always("admin, unrecorded");
const NOBODY_UNRECORDED: Expected = always("nobody, unrecorded");

const TOKEN: &str = "Authorization: Bearer token\r\n";
const WEB_SOCKET: &str = "Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
    Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";

/// A request line without the version, more headers, and who answers.
type Row = (&'static str, &'static str, Expected);

const ROUTES: &[Row] = &[
    ("GET /hit", "", always("hit")),
    ("GET //hit", "", always("hit")),
    ("GET /HIT?a=1", "", always("hit")),
    ("GET /any", "", always("any")),
    ("OPTIONS /any", "", always("any")),
    ("OPTIONS /options", "", always("options")),
    ("POST /hit", "", UNMATCHED),
    ("HEAD /hit", "", UNMATCHED),
    ("GET /none", "", UNMATCHED),
    ("OPTIONS /none", "", UNMATCHED_OPTIONS),
    ("OPTIONS /hit", "", UNMATCHED_OPTIONS),
    // Disabled.
    ("GET /off", "", UNMATCHED),
    ("OPTIONS /off", "", UNMATCHED_OPTIONS),
    // Express cannot decode it, whether a Route has the path or not.
    ("GET /one/a", "", always("one")),
    ("GET /one/%zz", "", always("undecodable")),
    ("GET /none/%zz", "", always("undecodable")),
    ("OPTIONS /none/%zz", "", always("undecodable")),
    // Never forwarded.
    ("CONNECT /refusing", "", always("refusing")),
    ("CONNECT /hit", "", always("nobody")),
    ("CONNECT test:80", "", always("nobody")),
    ("GET /items", "", always("items")),
    ("POST /items", "", always("items")),
    ("GET /items/1", "", always("items")),
    ("DELETE /items/1", "", always("items")),
    ("POST /items/1", "", UNMATCHED),
    ("HEAD /items", "", UNMATCHED),
    ("OPTIONS /items", "", UNMATCHED_OPTIONS),
];

const FALLBACK: &[Row] = &[
    ("GET /maybe?a=1", "", always("maybe")),
    ("OPTIONS /maybe?a=1", "", always("maybe")),
    ("GET /maybe", "", UNMATCHED),
    ("OPTIONS /maybe", "", UNMATCHED_OPTIONS),
    ("CONNECT /maybe", "", always("nobody")),
    ("GET /twice?a=1", "", always("first")),
    ("GET /twice", "", always("second")),
    ("OPTIONS /twice", "", always("second")),
];

const UPGRADES: &[Row] = &[
    ("GET /socket", WEB_SOCKET, always("socket, unrecorded")),
    ("GET /hit", WEB_SOCKET, always("no socket, unrecorded")),
    ("GET /none", WEB_SOCKET, always("no socket, unrecorded")),
    (
        "GET /mockoon-admin",
        WEB_SOCKET,
        always("no socket, unrecorded"),
    ),
    (
        "GET //mockoon-admin/logs",
        WEB_SOCKET,
        always("no socket, unrecorded"),
    ),
    ("GET /socket", "", UNMATCHED),
    ("GET /hit", "Upgrade: h2c\r\n", always("hit")),
];

const ADMIN_API: &[Row] = &[
    ("GET /mockoon-admin", TOKEN, ADMIN),
    ("GET /mockoon-admin/logs/", TOKEN, ADMIN),
    ("HEAD /mockoon-admin/logs", TOKEN, ADMIN),
    ("GET /mockoon-admin/logs", "", ADMIN),
    ("GET /mockoon-admin/own", "", ADMIN),
    ("GET /mockoon-adminx", "", ADMIN),
    ("OPTIONS /mockoon-admin/own", TOKEN, ADMIN),
    ("GET /Mockoon-Admin/logs", TOKEN, always("admin")),
    ("GET /Mockoon-Admin/logs", "", always("admin")),
    // Another spelling is no path of the Admin API, but it is not forwarded either.
    ("GET //mockoon-admin/logs", TOKEN, NOBODY_UNRECORDED),
    ("GET //mockoon-admin/own", "", always("own, unrecorded")),
    ("GET //mockoon-admin/maybe", TOKEN, NOBODY_UNRECORDED),
    (
        "OPTIONS //mockoon-admin/logs",
        TOKEN,
        [
            "nobody, unrecorded",
            "preflight, unrecorded",
            "nobody, unrecorded",
            "preflight, unrecorded",
        ],
    ),
    ("GET //Mockoon-Admin/logs", TOKEN, always("nobody")),
    ("GET /%6dockoon-admin/logs", TOKEN, always("nobody")),
    ("GET /x/../mockoon-admin/logs", TOKEN, always("nobody")),
    // What it does not know is left to the Routes, but not to Proxy Mode.
    ("GET /mockoon-admin/own", TOKEN, always("own, unrecorded")),
    ("GET /Mockoon-Admin/own", TOKEN, always("own")),
    ("GET /mockoon-admin/none", TOKEN, NOBODY_UNRECORDED),
    ("GET /mockoon-admin/maybe", TOKEN, NOBODY_UNRECORDED),
    ("GET /mockoon-adminx", TOKEN, NOBODY_UNRECORDED),
    ("CONNECT /mockoon-admin/logs", TOKEN, NOBODY_UNRECORDED),
    ("GET /Mockoon-Admin/none", TOKEN, always("nobody")),
    (
        "GET /mockoon-admin/%zz",
        TOKEN,
        always("undecodable, unrecorded"),
    ),
];

const WITHOUT_ADMIN_API: &[Row] = &[
    (
        "GET /mockoon-admin/logs",
        TOKEN,
        [
            "nobody, unrecorded",
            "nobody, unrecorded",
            "proxy, unrecorded",
            "proxy, unrecorded",
        ],
    ),
    (
        "GET //mockoon-admin/logs",
        TOKEN,
        [
            "nobody, unrecorded",
            "nobody, unrecorded",
            "proxy, unrecorded",
            "proxy, unrecorded",
        ],
    ),
    (
        "OPTIONS /mockoon-admin/logs",
        TOKEN,
        [
            "nobody, unrecorded",
            "preflight, unrecorded",
            "proxy, unrecorded",
            "preflight, unrecorded",
        ],
    ),
    ("GET /mockoon-admin/own", "", always("own, unrecorded")),
    ("GET /Mockoon-Admin/logs", TOKEN, UNMATCHED),
];

const PREFIXED: &[Row] = &[
    ("GET /api/hit", "", always("hit")),
    ("GET /API//hit", "", always("hit")),
    ("GET /api/items/1", "", always("items")),
    ("GET /hit", "", UNMATCHED),
    ("GET /api", "", UNMATCHED),
    ("OPTIONS /hit", "", UNMATCHED_OPTIONS),
    ("OPTIONS /api/hit", "", UNMATCHED_OPTIONS),
    ("GET /api/maybe", "", UNMATCHED),
    ("GET /api/socket", WEB_SOCKET, always("socket, unrecorded")),
    ("GET /socket", WEB_SOCKET, always("no socket, unrecorded")),
    ("GET /mockoon-admin/logs", TOKEN, ADMIN),
    ("GET /mockoon-admin/own", TOKEN, NOBODY_UNRECORDED),
    ("GET /api/mockoon-admin/own", TOKEN, always("own")),
];

/// A `FALLBACK` Route that only takes requests with `a=1` in the query.
fn fallback(endpoint: &str, body: &str) -> Value {
    let mut route = route("all", endpoint, body);
    route["responseMode"] = "FALLBACK".into();
    route["responses"][0]["default"] = false.into();
    route["responses"][0]["rules"] = json!([
        { "target": "query", "modifier": "a", "operator": "equals", "value": "1" },
    ]);
    route
}

/// The body of each Response names it in the tables.
fn routes() -> Vec<Value> {
    let mut items = route("", "items", "items");
    items["type"] = "crud".into();
    items["responses"][0]["bodyType"] = "DATABUCKET".into();
    items["responses"][0]["databucketID"] = "list".into();
    // hyper sends nothing for a `CONNECT` that is answered with 200.
    let mut refusing = route("all", "refusing", "refusing");
    refusing["responses"][0]["statusCode"] = 409.into();
    let socket = json!({
        "uuid": uuid("socket"), "type": "ws", "endpoint": "socket",
        "responses": [response("socket")],
    });
    vec![
        route("get", "hit", "hit"),
        route("all", "any", "any"),
        route("options", "options", "options"),
        route("all", "off", "off"),
        route("get", "one/:id", "one"),
        items,
        refusing,
        fallback("maybe", "maybe"),
        fallback("twice", "first"),
        route("all", "twice", "second"),
        route("get", "mockoon-admin/own", "own"),
        fallback("mockoon-admin/maybe", "admin maybe"),
        socket,
    ]
}

/// A server to forward to. It answers every request with 204.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn target() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut head = [0; 1024];
            assert_ne!(stream.read(&mut head).await.expect("reads"), 0);
            let answer = b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n";
            stream.write_all(answer).await.expect("answers");
        }
    });
    address
}

/// The answer in lower case, up to its head if it opens a WebSocket connection.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn ask(address: SocketAddr, line: &str, headers: &str) -> String {
    let request =
        format!("{line} HTTP/1.1\r\nHost: test\r\nConnection: close, Upgrade\r\n{headers}\r\n");
    let mut stream = TcpStream::connect(address).await.expect("connects");
    stream.write_all(request.as_bytes()).await.expect("sends");
    let mut answer = Vec::new();
    while stream.read_buf(&mut answer).await.expect("reads") > 0 {
        if answer.starts_with(b"HTTP/1.1 101 ") && answer.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8_lossy(&answer).to_ascii_lowercase()
}

/// Who gave this answer, which was not forwarded.
fn who(answer: &str, routes: &[Value]) -> String {
    let (head, _) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    let header = |name: &str| {
        let mut lines = head.lines().filter_map(|line| line.split_once(": "));
        lines.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    if let Some(chosen) = header("x-mockoon-route-response-uuid") {
        let mut responses = routes.iter().map(|route| &route["responses"][0]);
        let found = responses.find(|response| response["uuid"] == chosen);
        return found
            .map_or("?", |one| one["body"].as_str().unwrap_or("?"))
            .to_owned();
    }
    let status = head.get(9..12).unwrap_or("");
    let json = header("content-type").is_some_and(|kind| kind.starts_with("application/json"));
    let page = header("content-security-policy").is_some();
    let cors = header("access-control-allow-origin").is_some();
    match status {
        "101" => "socket",
        "200" if cors => "preflight",
        "200" | "401" if json => "admin",
        // Its preflight, as no origin is allowed.
        "403" => "admin",
        "404" if page => "nobody",
        "404" => "no socket",
        "500" if answer.contains("failed to decode param") => "undecodable",
        _ => answer,
    }
    .to_owned()
}

async fn asked(server: &Server, routes: &[Value], line: &str, headers: &str) -> String {
    let before = server.server.transactions().list().len();
    let answer = ask(server.address(), line, headers).await;
    let kept = server.server.transactions().list();
    let recorded = kept.get(before);
    // Only the target answers 204.
    let forwarded = answer.starts_with("http/1.1 204 ");
    if let Some(recorded) = recorded {
        assert_eq!(recorded.proxied, forwarded, "{line}");
    }
    let who = if forwarded {
        "proxy".to_owned()
    } else {
        who(&answer, routes)
    };
    match recorded {
        Some(_) => who,
        None => who + ", unrecorded",
    }
}

async fn check(rows: &[&[Row]], prefix: &str, admin_api: Option<AdminApi>) {
    let target = target().await;
    let routes = routes();
    let mut wrong = Vec::new();
    for (index, (cors, proxy)) in SERVERS.into_iter().enumerate() {
        let changes = json!({
            "cors": cors, "proxyMode": proxy, "proxyHost": format!("http://{target}"),
            "endpointPrefix": prefix,
            "data": [{ "uuid": uuid("list"), "id": "list", "name": "list",
                "value": "[{\"id\":1}]" }],
        });
        let options = Options {
            admin_api: admin_api.clone(),
            disabled_routes: vec!["off".to_owned()],
            route_metadata_headers: true,
            ..Options::default()
        };
        let server = start_with(environment(&routes, changes), options).await;
        for (line, headers, expected) in rows.iter().copied().flatten() {
            let found = asked(&server, &routes, line, headers).await;
            if found != expected[index] {
                let expected = expected[index];
                wrong.push(format!(
                    "{line} {headers:?}, CORS {cors}, Proxy Mode {proxy}: {found}, not {expected}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn admin_api() -> AdminApi {
    AdminApi {
        token: Some("token".to_owned()),
        cors_origins: Vec::new(),
    }
}

#[tokio::test]
async fn each_request_is_answered_by_the_first_that_takes_it() {
    let rows = [ROUTES, FALLBACK, UPGRADES, ADMIN_API];
    check(&rows, "", Some(admin_api())).await;
}

#[tokio::test]
async fn without_the_admin_api_its_paths_are_as_any_other_but_not_recorded() {
    check(&[ROUTES, FALLBACK, WITHOUT_ADMIN_API], "", None).await;
}

#[tokio::test]
async fn the_endpoint_prefix_is_that_of_the_routes_only() {
    check(&[PREFIXED], "api", Some(admin_api())).await;
}
