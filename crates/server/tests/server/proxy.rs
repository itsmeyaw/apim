//! Proxy Mode: requests that match no Route go to another server.
//!
//! Cases from Mockoon's `server-proxy.test.ts` and `proxy.spec.ts`, MIT licence, see
//! `THIRD_PARTY_NOTICES.md`.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use mockaw_server::{AdminApi, Event, Options, http_client};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::{ServerConfig, crypto};

use crate::support::{Server, environment, route, send, start, start_with};

const SOON: Duration = Duration::from_secs(10);

type Answer = Response<BoxBody<Bytes, hyper::Error>>;
type Respond = fn(Request<Incoming>) -> Answer;

fn full(body: impl Into<Bytes>) -> BoxBody<Bytes, hyper::Error> {
    Full::new(body.into())
        .map_err(|never| match never {})
        .boxed()
}

/// Answers with what it received: the method, the target and the headers.
#[expect(
    clippy::needless_pass_by_value,
    reason = "every `Respond` takes the request"
)]
fn describe(request: Request<Incoming>) -> Answer {
    let headers: Vec<(&str, &str)> = request
        .headers()
        .iter()
        .map(|(name, value)| (name.as_str(), value.to_str().unwrap_or("?")))
        .collect();
    let seen = json!({
        "method": request.method().as_str(),
        "target": request.uri().to_string(),
        "headers": headers,
    });
    Response::new(full(seen.to_string()))
}

fn echo(request: Request<Incoming>) -> Answer {
    Response::new(request.into_body().boxed())
}

async fn serve<S>(stream: S, respond: Respond)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let service = service_fn(move |request| async move { Ok::<_, Infallible>(respond(request)) });
    let connection = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
    drop(connection.await);
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// A server to forward to.
async fn target(respond: Respond) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, respond));
        }
    });
    address
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// A server to forward to over TLS, with a certificate that nothing trusts.
async fn tls_target(respond: Respond) -> SocketAddr {
    #[expect(deprecated, reason = "the same provider as the server under test")]
    let provider = crypto::ring::default_provider();
    let signed = rcgen::generate_simple_self_signed(["127.0.0.1".to_owned()]).expect("certificate");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(signed.signing_key.serialize_der()));
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![signed.cert.der().clone()], key)
        .expect("config");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                if let Ok(stream) = acceptor.accept(stream).await {
                    serve(stream, respond).await;
                }
            });
        }
    });
    address
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// An address that refuses connections while the socket is kept, so that no other test takes it.
fn nowhere() -> (SocketAddr, TcpSocket) {
    let socket = TcpSocket::new_v4().expect("socket");
    socket
        .bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .expect("bind");
    (socket.local_addr().expect("address"), socket)
}

fn proxying(host: &str) -> Value {
    json!({ "proxyMode": true, "proxyHost": host })
}

/// A Mock Server with no Routes that forwards to `address`.
async fn proxy_to(address: SocketAddr) -> Server {
    start(&[], proxying(&format!("http://{address}"))).await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn seen(body: &[u8]) -> Value {
    serde_json::from_slice(body).expect("a description of the forwarded request")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn values<'a>(seen: &'a Value, name: &str) -> Vec<&'a str> {
    let headers = seen["headers"].as_array().expect("headers");
    headers
        .iter()
        .filter(|header| header[0] == name)
        .filter_map(|header| header[1].as_str())
        .collect()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn errors(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock");
    events
        .iter()
        .filter_map(|event| match event {
            Event::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// Whether each request was forwarded.
fn forwarded(server: &Server) -> Vec<bool> {
    let events = server.events.lock().expect("lock");
    events
        .iter()
        .filter_map(|event| match event {
            Event::Transaction(t) => Some(t.proxied),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn only_requests_that_match_no_route_are_forwarded() {
    let address = target(describe).await;
    let routes = [route("get", "hard-route", "hard")];
    let server = start(&routes, proxying(&format!("http://{address}"))).await;

    let own = server.get("/hard-route").await;
    let other = server.request("PUT", "/test?a=1&b=%20").await;

    assert_eq!(own.text(), "hard");
    assert_eq!(other.status, 200);
    let seen = seen(&other.body);
    assert_eq!(seen["method"], "PUT");
    assert_eq!(seen["target"], "/test?a=1&b=%20");
    assert_eq!(forwarded(&server), [false, true]);
}

/// Spellings of a path of the Admin API, and what a target is asked for when it is off.
const ADMIN_API_SPELLINGS: &[(&str, &str)] = &[
    ("//mockoon-admin/logs", "/mockoon-admin/logs"),
    ("///Mockoon-ADMIN//logs", "/Mockoon-ADMIN/logs"),
    ("http://test//mockoon-admin/logs", "/mockoon-admin/logs"),
    ("/%6dockoon-admin/logs", "/%6dockoon-admin/logs"),
    ("/%4Dockoon%2Dadmin/logs", "/%4Dockoon%2Dadmin/logs"),
    ("/./mockoon-admin/logs", "/./mockoon-admin/logs"),
    ("/x/../mockoon-admin/logs", "/x/../mockoon-admin/logs"),
    ("/../mockoon-admin/logs", "/../mockoon-admin/logs"),
    (
        "/x/%2e%2E/%6Dockoon-admin/logs",
        "/x/%2e%2E/%6Dockoon-admin/logs",
    ),
    ("/%2Fmockoon-admin%2flogs", "/%2Fmockoon-admin%2flogs"),
    ("/\\mockoon-admin\\logs", "/\\mockoon-admin\\logs"),
    ("/x/..;/mockoon-admin/logs", "/x/..;/mockoon-admin/logs"),
];

/// Every way to send the token: in a header, in the query, and with a request to open a WebSocket
/// connection.
fn with_token(path: &str) -> [String; 3] {
    let bearer = "Authorization: Bearer token\r\n";
    let web_socket = "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
        Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
    [
        (path.to_owned(), bearer.to_owned()),
        (format!("{path}?token=token"), String::new()),
        (path.to_owned(), format!("{bearer}{web_socket}")),
    ]
    .map(|(path, headers)| {
        format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n{headers}\r\n")
    })
}

/// Mock Servers that forward to `address`: without Routes, and with one that takes every path and
/// passes every request on.
async fn proxies_to(address: SocketAddr, admin_api: bool) -> [Server; 2] {
    let mut passing = route("all", "*", "never");
    passing["responseMode"] = "FALLBACK".into();
    passing["responses"][0]["default"] = false.into();
    let start = async |routes: &[Value]| {
        let options = Options {
            admin_api: admin_api.then(|| AdminApi {
                token: Some("token".to_owned()),
                cors_origins: Vec::new(),
            }),
            ..Options::default()
        };
        let changes = proxying(&format!("http://{address}"));
        start_with(environment(routes, changes), options).await
    };
    [start(&[]).await, start(&[passing]).await]
}

#[tokio::test]
async fn no_spelling_of_an_admin_api_path_is_forwarded() {
    let address = target(describe).await;
    let mut wrong = Vec::new();
    for server in proxies_to(address, true).await {
        for request in ADMIN_API_SPELLINGS
            .iter()
            .flat_map(|(path, _)| with_token(path))
        {
            let reply = send(server.address(), &request).await;
            if reply.status != 404 {
                wrong.push(format!("{request}{} {}", reply.status, reply.text()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[tokio::test]
async fn paths_that_only_resemble_the_admin_apis_are_forwarded() {
    let address = target(describe).await;
    let others = [
        ("//other//logs", "/other/logs"),
        ("//x//mockoon-admin/logs", "/x/mockoon-admin/logs"),
        ("/x/../other/logs", "/x/../other/logs"),
        ("/x/y/../mockoon-admin", "/x/y/../mockoon-admin"),
        ("/mockoon%20admin", "/mockoon%20admin"),
        ("/?/../mockoon-admin", "/?/../mockoon-admin"),
    ];
    let without = ADMIN_API_SPELLINGS
        .iter()
        .chain([&("/mockoon-admin/logs", "/mockoon-admin/logs")]);
    let cases = [
        (true, others.iter().collect::<Vec<_>>()),
        (false, others.iter().chain(without).collect()),
    ];
    for (admin_api, paths) in cases {
        for server in proxies_to(address, admin_api).await {
            for (path, expected) in &paths {
                let reply = server.get(path).await;
                assert_eq!(seen(&reply.body)["target"], *expected, "{path}");
            }
        }
    }
}

#[tokio::test]
async fn nothing_is_forwarded_unless_proxy_mode_is_on() {
    let address = target(describe).await;
    let host = format!("http://{address}");
    let server = start(&[], json!({ "proxyMode": false, "proxyHost": host })).await;

    assert_eq!(server.get("/test").await.status, 404);
}

#[tokio::test]
async fn a_proxy_host_that_is_not_a_url_is_reported_and_not_used() {
    let server = start(&[], proxying("example")).await;

    assert_eq!(server.get("/test").await.status, 404);
    assert_eq!(
        errors(&server),
        ["Proxy Mode is off: example is not an http or https URL"]
    );
}

#[tokio::test]
async fn cors_preflight_requests_are_not_forwarded() {
    let address = target(describe).await;
    let mut changes = proxying(&format!("http://{address}"));
    changes["cors"] = json!(true);
    let server = start(&[], changes).await;

    let reply = server.request("OPTIONS", "/test").await;

    assert_eq!(reply.header("access-control-allow-origin"), Some("*"));
    assert_eq!(reply.body, [0; 0]);
}

#[tokio::test]
async fn request_headers_are_forwarded_with_the_proxy_headers() {
    let address = target(describe).await;
    let mut changes = proxying(&format!("http://{address}"));
    changes["headers"] = json!([{ "key": "x-environment", "value": "not sent" }]);
    changes["proxyReqHeaders"] = json!([
        { "key": "X-Added", "value": "added" },
        { "key": "X-Replaced", "value": "configured" },
    ]);
    let server = start(&[], changes).await;

    let request = "GET /headers HTTP/1.1\r\nHost: test\r\nConnection: close, x-hop\r\n\
        X-Hop: 1\r\nKeep-Alive: timeout=5\r\nTE: trailers\r\nUpgrade: h2c\r\n\
        Proxy-Authorization: Basic eDp5\r\nAuthorization: Bearer kept\r\n\
        X-Client: yes\r\nX-Replaced: client\r\n\r\n";
    let seen = seen(&send(server.address(), request).await.body);

    assert_eq!(values(&seen, "host"), [address.to_string()]);
    assert_eq!(values(&seen, "x-client"), ["yes"]);
    assert_eq!(values(&seen, "authorization"), ["Bearer kept"]);
    assert_eq!(values(&seen, "x-added"), ["added"]);
    assert_eq!(values(&seen, "x-replaced"), ["configured"]);
    for name in [
        "connection",
        "x-hop",
        "keep-alive",
        "te",
        "upgrade",
        "proxy-authorization",
        "x-environment",
    ] {
        assert_eq!(values(&seen, name), [""; 0], "{name}");
    }
}

#[tokio::test]
async fn templates_in_the_proxy_headers_are_rendered() {
    let address = target(describe).await;
    let mut changes = proxying(&format!("http://{address}"));
    changes["proxyReqHeaders"] = json!([
        { "key": "X-Asked", "value": "{{method}} {{header 'x-client'}} {{queryParam 'q'}}" },
        { "key": "X-Broken", "value": "{{#if}}" },
    ]);
    changes["proxyResHeaders"] = json!([
        { "key": "X-Answered", "value": "{{uppercase (queryParam 'q')}}" },
    ]);
    let server = start(&[], changes).await;

    let request = "GET /x?q=abc HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
        X-Client: me\r\n\r\n";
    let reply = send(server.address(), request).await;

    let seen = seen(&reply.body);
    let error = "-- Header parsing error, see logs for more details --";
    assert_eq!(values(&seen, "x-asked"), ["GET me abc"]);
    assert_eq!(values(&seen, "x-broken"), [error]);
    assert_eq!(reply.header("x-answered"), Some("ABC"));
    let errors = errors(&server);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("Header parsing error: "),
        "{errors:?}"
    );
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn with_cookies(_: Request<Incoming>) -> Answer {
    Response::builder()
        .status(201)
        .header("x-both", "target")
        .header("content-type", "application/json")
        .header("set-cookie", "a=1; Secure; Domain=example.com; Path=/")
        .header("set-cookie", "b=secure; path=/secure; secure")
        .header("connection", "x-hop")
        .header("x-hop", "1")
        .header("keep-alive", "timeout=5")
        .header("proxy-authenticate", "Basic")
        .body(full("{}"))
        .expect("a response")
}

#[tokio::test]
async fn response_headers_come_from_the_environment_the_target_and_the_proxy_headers() {
    let address = target(with_cookies).await;
    let mut changes = proxying(&format!("http://{address}"));
    changes["headers"] = json!([
        { "key": "x-environment", "value": "environment" },
        { "key": "x-both", "value": "environment" },
        { "key": "x-all", "value": "environment" },
        { "key": "Content-Length", "value": "9999" },
    ]);
    changes["proxyResHeaders"] = json!([
        { "key": "x-all", "value": "proxy" },
        { "key": "Set-Cookie", "value": "c=3; Secure" },
    ]);
    let server = start(&[], changes).await;

    let reply = server.get("/cookies").await;

    assert_eq!(reply.status, 201);
    assert_eq!(reply.text(), "{}");
    assert_eq!(reply.header("x-environment"), Some("environment"));
    assert_eq!(reply.all("x-both"), ["target"]);
    assert_eq!(reply.all("x-all"), ["proxy"]);
    // Sent as the target sent it: no charset is added.
    assert_eq!(reply.all("content-type"), ["application/json"]);
    assert_eq!(reply.all("content-length"), ["2"]);
    assert_eq!(
        reply.all("set-cookie"),
        ["a=1; Path=/", "b=secure; path=/secure", "c=3"]
    );
    for name in ["x-hop", "keep-alive", "proxy-authenticate"] {
        assert_eq!(reply.header(name), None, "{name}");
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn with_repeats(_: Request<Incoming>) -> Answer {
    Response::builder()
        .header("age", "1")
        .header("age", "2")
        .header("set-cookie", "a=1")
        .header("set-cookie", "b=2")
        .header("x-twice", "1")
        .header("x-twice", "2")
        .body(full(""))
        .expect("a response")
}

#[tokio::test]
async fn repeated_response_headers_are_recorded_as_node_reads_them() {
    let address = target(with_repeats).await;
    let server = start(&[], proxying(&format!("http://{address}"))).await;

    server.get("/repeats").await;

    let kept = server.server.transactions().list();
    let held = kept[0].response_headers.list();
    for (name, expected) in [("age", "1"), ("set-cookie", "a=1,b=2"), ("x-twice", "1, 2")] {
        let values: Vec<&str> = held
            .iter()
            .filter(|(held, _)| held == name)
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(values, [expected], "{name}");
    }
}

#[tokio::test]
async fn the_endpoint_prefix_is_removed_only_when_asked() {
    let address = target(describe).await;
    let cases = [
        (false, "/api/users?q=1", "/base/api/users?q=1"),
        (true, "/api/users?q=1", "/base/users?q=1"),
        (true, "/api//users", "/base/users"),
        (true, "/api", "/base/"),
        (true, "/api?q=//", "/base/?q=//"),
        (true, "/apiary", "/base/apiary"),
        (true, "/other/api", "/base/other/api"),
        // Forwarded with its token, as it is the target's Admin API that was asked for.
        (
            true,
            "/api/mockoon-admin/logs?token=token",
            "/base/mockoon-admin/logs?token=token",
        ),
    ];
    for (remove, path, expected) in cases {
        let mut changes = proxying(&format!("http://{address}/base/"));
        changes["endpointPrefix"] = json!("api");
        changes["proxyRemovePrefix"] = json!(remove);
        let options = Options {
            admin_api: Some(AdminApi::default()),
            ..Options::default()
        };
        let server = start_with(environment(&[], changes), options).await;

        let reply = server.get(path).await;

        assert_eq!(seen(&reply.body)["target"], expected, "{remove} {path}");
    }
}

#[tokio::test]
async fn a_head_request_gets_the_length_of_the_targets_answer_and_no_body() {
    let server = proxy_to(target(describe).await).await;

    let reply = server.request("HEAD", "/head").await;

    assert_eq!(reply.status, 200);
    let length = reply.header("content-length").expect("a length");
    assert_ne!(length, "0");
    assert_eq!(reply.body, [0; 0]);
}

/// Reads until what was read contains `text`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn read_until(stream: &mut TcpStream, read: &mut Vec<u8>, text: &str) {
    let mut chunk = [0; 1024];
    while !String::from_utf8_lossy(read).contains(text) {
        let got = timeout(SOON, stream.read(&mut chunk));
        let got = got.await.expect("in time").expect("reads");
        assert_ne!(got, 0, "closed before {text}");
        read.extend_from_slice(&chunk[..got]);
    }
}

#[tokio::test]
async fn bodies_are_streamed_both_ways() {
    let server = proxy_to(target(echo).await).await;
    let mut stream = TcpStream::connect(server.address())
        .await
        .expect("connects");
    let mut read = Vec::new();

    let head = "POST /echo HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n";
    stream.write_all(head.as_bytes()).await.expect("sends");
    stream.write_all(b"5\r\nfirst\r\n").await.expect("sends");
    // The echo of the first part arrives while the request is still unfinished.
    read_until(&mut stream, &mut read, "first").await;
    stream.write_all(b"6\r\nsecond\r\n").await.expect("sends");
    read_until(&mut stream, &mut read, "second").await;
    stream.write_all(b"0\r\n\r\n").await.expect("sends");
    read_until(&mut stream, &mut read, "0\r\n\r\n").await;
}

#[tokio::test]
async fn a_chunked_body_is_forwarded_whatever_the_method() {
    let server = proxy_to(target(echo).await).await;

    let request = "GET /echo HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
        Transfer-Encoding: chunked\r\n\r\n4\r\nbody\r\n0\r\n\r\n";
    let reply = send(server.address(), request).await;

    assert!(reply.text().contains("body"), "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_body_arrives_whole() {
    let server = proxy_to(target(echo).await).await;
    let body: Vec<u8> = (0..32 * 1024 * 1024_u32)
        .map(|index| (index % 251).to_le_bytes()[0])
        .collect();
    let body = Bytes::from(body);
    let client = http_client::<Full<Bytes>>().expect("client");
    let request = Request::post(format!("http://{}/large", server.address()))
        .body(Full::new(body.clone()))
        .expect("request");

    let response = client.request(request).await.expect("answers");
    let echoed = response.into_body().collect().await.expect("reads");

    assert!(echoed.to_bytes() == body, "the body changed on the way");
}

#[tokio::test]
async fn expect_100_continue_is_answered_here() {
    let server = proxy_to(target(echo).await).await;
    let mut stream = TcpStream::connect(server.address())
        .await
        .expect("connects");
    let mut read = Vec::new();

    let head = "POST /echo HTTP/1.1\r\nHost: test\r\nContent-Length: 4\r\n\
        Expect: 100-continue\r\n\r\n";
    stream.write_all(head.as_bytes()).await.expect("sends");
    read_until(&mut stream, &mut read, "100 Continue").await;
    stream.write_all(b"body").await.expect("sends");

    read_until(&mut stream, &mut read, "\r\n\r\nbody").await;
}

#[tokio::test]
async fn an_unreachable_target_is_a_gateway_error_and_the_server_goes_on() {
    let (address, _kept) = nowhere();
    let routes = [route("get", "own", "own")];
    let server = start(&routes, proxying(&format!("http://{address}"))).await;

    let reply = server.get("/away?q=1").await;

    assert_eq!(reply.status, 504);
    assert_eq!(
        reply.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    let message =
        format!("An error occurred while trying to proxy to http://{address} /away?q=1: ");
    assert!(reply.text().starts_with(&message), "{}", reply.text());
    assert!(reply.text().contains("refused"), "{}", reply.text());
    assert_eq!(errors(&server), [reply.text()]);
    assert_eq!(server.get("/own").await.text(), "own");
    assert_eq!(forwarded(&server), [true, false]);
}

/// The client is still sending when the target turns out to be unreachable.
#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_target_is_a_gateway_error_for_a_large_request_too() {
    let (address, _kept) = nowhere();
    let server = proxy_to(address).await;
    let mut request = b"POST /away HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
        Content-Length: 8388608\r\n\r\n"
        .to_vec();
    request.resize(request.len() + 8 * 1024 * 1024, b'a');

    let mut stream = TcpStream::connect(server.address())
        .await
        .expect("connects");
    stream.write_all(&request).await.expect("sends it all");
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.expect("reads");

    assert!(reply.starts_with(b"HTTP/1.1 504 "));
}

#[tokio::test]
async fn a_request_body_over_the_limit_is_refused() {
    let options = Options {
        max_request_body_size: 8,
        ..Options::default()
    };
    let address = target(echo).await;
    let changes = proxying(&format!("http://{address}"));
    let server = start_with(environment(&[], changes), options).await;

    let declared = "POST /a HTTP/1.1\r\nHost: test\r\nContent-Length: 9\r\n\r\n123456789";
    let chunked = "POST /a HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n\
        9\r\n123456789\r\n0\r\n\r\n";

    assert_eq!(send(server.address(), declared).await.status, 413);
    assert_eq!(send(server.address(), chunked).await.status, 413);
}

#[tokio::test]
async fn tls_certificates_are_checked_only_when_asked() {
    let address = tls_target(describe).await;
    let changes = || proxying(&format!("https://{address}"));

    let trusting = start(&[], changes()).await;
    let options = Options {
        proxy_verify_tls: true,
        ..Options::default()
    };
    let checking = start_with(environment(&[], changes()), options).await;

    assert_eq!(trusting.get("/tls").await.status, 200);
    let refused = checking.get("/tls").await;
    assert_eq!(refused.status, 504);
    assert!(refused.text().contains("certificate"), "{}", refused.text());
}

#[tokio::test]
async fn a_target_that_stops_mid_body_cuts_the_answer_short_and_is_reported() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accepts");
        let mut head = [0; 1024];
        assert_ne!(stream.read(&mut head).await.expect("reads"), 0);
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc";
        stream.write_all(answer).await.expect("sends");
    });
    let server = proxy_to(address).await;

    let reply = server.get("/cut").await;

    assert_eq!(reply.text(), "abc");
    let errors = errors(&server);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("An error occurred while trying to proxy to "));
}

#[tokio::test]
async fn no_name_or_password_of_the_proxy_host_is_told() {
    let (nowhere, _kept) = nowhere();
    let plain = target(describe).await;
    for host in [
        format!("http://alice:proxysecret@{nowhere}"),
        // The target does not speak TLS.
        format!("https://alice:proxysecret@{plain}/base"),
        // A password that is not escaped.
        format!("http://alice:proxy/secret@{nowhere}"),
        "ftp://alice:proxysecret@example.test".to_owned(),
        "alice:proxysecret@example.test".to_owned(),
    ] {
        let server = start(&[], proxying(&host)).await;
        let upgrade = "GET /socket HTTP/1.1\r\nHost: test\r\nConnection: Upgrade\r\n\
            Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
            Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";

        let plainly = server.get("/test").await;
        let upgraded = server.request("GET", "/socket").await;
        let asked = send(
            server.address(),
            &upgrade.replace("Upgrade\r\nUpgrade", "close, Upgrade\r\nUpgrade"),
        )
        .await;

        let mut told = errors(&server);
        for reply in [plainly, upgraded, asked] {
            told.push(reply.text().to_owned());
        }
        for kept in server.server.transactions().list() {
            told.push(kept.log_entry().to_string());
        }
        let told = told.join("\n");
        assert!(
            !told.contains("alice") && !told.contains("secret"),
            "{host}: {told}"
        );
        assert!(told.contains("[REDACTED]@"), "{host}: {told}");
    }
}
