//! The upgrade request and its answer, with the refusals of the `ws` library that Mockoon uses.

use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, StatusCode};
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;

use crate::response::{self, Response};

/// Whether this asks for a WebSocket. Other upgrades are ordinary requests.
pub(crate) fn requested(headers: &HeaderMap) -> bool {
    let websocket = headers
        .get(header::UPGRADE)
        .is_some_and(|upgrade| upgrade.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let upgrade = |value: &HeaderValue| {
        let value = value.as_bytes().to_ascii_lowercase();
        value.windows(7).any(|word| word == b"upgrade")
    };
    websocket && headers.get_all(header::CONNECTION).iter().any(upgrade)
}

/// Refuses and ends the connection.
fn refusal(status: StatusCode, mut headers: HeaderMap, message: &'static str) -> Response {
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(message.len()));
    let body = Bytes::from_static(message.as_bytes());
    let mut response = response::full(status, headers, body);
    response::close(&mut response);
    response
}

pub(crate) fn no_route() -> Response {
    let message = "No WebSocket route found for this path";
    refusal(StatusCode::NOT_FOUND, HeaderMap::new(), message)
}

/// Sixteen bytes in base64.
fn is_key(key: &[u8]) -> bool {
    let digit = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
    key.len() == 24 && key.ends_with(b"==") && key.iter().take(22).all(digit)
}

/// The 101 answer, or the refusal of a request that is not a handshake.
pub(crate) fn answer(method: &Method, request: &HeaderMap) -> Result<Response, Response> {
    let mut headers = HeaderMap::new();
    let bad = StatusCode::BAD_REQUEST;
    if method != Method::GET {
        headers.insert(header::ALLOW, HeaderValue::from_static("GET"));
        let status = StatusCode::METHOD_NOT_ALLOWED;
        return Err(refusal(status, headers, "Invalid HTTP method"));
    }
    let key = request.get(header::SEC_WEBSOCKET_KEY);
    let Some(key) = key.filter(|key| is_key(key.as_bytes())) else {
        let message = "Missing or invalid Sec-WebSocket-Key header";
        return Err(refusal(bad, headers, message));
    };
    let version = request.get(header::SEC_WEBSOCKET_VERSION);
    if !version.is_some_and(|version| version == "13" || version == "8") {
        let versions = HeaderValue::from_static("13, 8");
        headers.insert(header::SEC_WEBSOCKET_VERSION, versions);
        let message = "Missing or invalid Sec-WebSocket-Version header";
        return Err(refusal(bad, headers, message));
    }
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    if let Ok(accept) = HeaderValue::from_str(&derive_accept_key(key.as_bytes())) {
        headers.insert(header::SEC_WEBSOCKET_ACCEPT, accept);
    }
    // The first subprotocol the client offers.
    let offered = request.get(header::SEC_WEBSOCKET_PROTOCOL);
    let first = offered.and_then(|offered| {
        let first = offered.as_bytes().split(|&byte| byte == b',').next()?;
        HeaderValue::from_bytes(first.trim_ascii()).ok()
    });
    if let Some(protocol) = first.filter(|protocol| !protocol.is_empty()) {
        headers.insert(header::SEC_WEBSOCKET_PROTOCOL, protocol);
    }
    let status = StatusCode::SWITCHING_PROTOCOLS;
    Ok(response::full(status, headers, Bytes::new()))
}
