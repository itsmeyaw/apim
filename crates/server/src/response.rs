//! Building answers as Express does for Mockoon.

use std::borrow::Cow;
use std::error::Error;

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt as _, Full};
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use mockaw_core::{Header, RouteResponse};

use crate::request::BodyError;

/// A property of a Response in an Environment File. With it, and templating off, the headers are
/// sent as written and no `Content-Type` or charset is added, so that a Route made from a
/// Transaction gives the answer that was recorded.
pub const AS_WRITTEN: &str = "mockawAsWritten";

/// What a Transaction shows as the body of a file that was sent as it is.
pub const BINARY_BODY: &str = "#######BINARY-CONTENT#######";

pub(crate) type BoxError = Box<dyn Error + Send + Sync>;
/// Boxed, so that a body can also be streamed.
pub(crate) type Response = hyper::Response<BoxBody<Bytes, BoxError>>;

/// What a Transaction shows as the body of a [`Response`]. A response without it has none.
#[derive(Clone)]
pub(crate) struct Logged(pub(crate) Bytes);

/// An answer exactly as given.
pub(crate) fn full(status: StatusCode, headers: HeaderMap, body: Bytes) -> Response {
    let body = Full::new(body).map_err(|never| match never {}).boxed();
    boxed(status, headers, body)
}

fn boxed(status: StatusCode, headers: HeaderMap, body: BoxBody<Bytes, BoxError>) -> Response {
    let mut response = hyper::Response::new(body);
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// Marks a body that is made while it is sent.
#[derive(Clone)]
pub(crate) struct Streamed;

/// The answer of a streaming Route, sent in chunks as they are made.
pub(crate) fn streamed(
    status: StatusCode,
    mut headers: HeaderMap,
    body: BoxBody<Bytes, BoxError>,
) -> Response {
    headers.remove(header::CONTENT_LENGTH);
    headers.remove(header::TRANSFER_ENCODING);
    let mut response = boxed(status, headers, body);
    response.extensions_mut().insert(Streamed);
    response
}

/// A file sent as it is, which a Transaction only marks.
pub(crate) fn binary(
    status: StatusCode,
    headers: HeaderMap,
    body: BoxBody<Bytes, BoxError>,
) -> Response {
    let mut response = boxed(status, headers, body);
    let marker = Bytes::from_static(BINARY_BODY.as_bytes());
    response.extensions_mut().insert(Logged(marker));
    response
}

/// The status a Response asks for, if it can be sent. hyper cannot send 1xx.
pub(crate) fn status(code: u16) -> Option<StatusCode> {
    StatusCode::from_u16(code)
        .ok()
        .filter(|status| !status.is_informational())
}

/// Whether a Mock Server can send this status.
pub fn sendable_status(code: u16) -> bool {
    status(code).is_some()
}

/// Whether the headers of a Response are sent [as written](AS_WRITTEN). Templating has to be off
/// too, so that switching it on gives the usual Response again.
pub(crate) fn is_as_written(response: &RouteResponse) -> bool {
    let marked = response.extra.get(AS_WRITTEN);
    response.disable_templating && marked.and_then(serde_json::Value::as_bool) == Some(true)
}

/// Whether a Mock Server can send this header of `response`, rather than leaving it out. A
/// Template's result is only known at a request, so its text is what is checked.
pub fn sendable_header(response: &RouteResponse, added: &Header) -> bool {
    if is_as_written(response) {
        as_written(added).is_some()
    } else {
        header(added, Cow::Borrowed).is_some()
    }
}

/// A header value holds one byte for each character, as Node writes it.
fn latin1(value: &str) -> Option<Vec<u8>> {
    value.chars().map(|c| u8::try_from(c).ok()).collect()
}

/// Where `; charset=` ends in a Content-Type.
fn charset_value(content_type: &[u8]) -> Option<&[u8]> {
    content_type
        .split(|&byte| byte == b';')
        .skip(1)
        .find_map(|parameter| {
            let parameter = parameter.trim_ascii_start();
            let (name, rest) = parameter.split_at_checked(7)?;
            let value = rest.trim_ascii_start().strip_prefix(b"=")?;
            name.eq_ignore_ascii_case(b"charset")
                .then(|| value.trim_ascii())
        })
}

fn with_utf8_charset(content_type: &HeaderValue) -> Option<HeaderValue> {
    let value = [content_type.as_bytes(), b"; charset=utf-8"].concat();
    HeaderValue::from_bytes(&value).ok()
}

/// Express's `res.set` adds a charset to the types that are text.
fn is_text_type(content_type: &[u8]) -> bool {
    let essence = content_type.split(|&byte| byte == b';').next();
    let essence = essence.map_or_else(Vec::new, <[u8]>::to_ascii_lowercase);
    essence.starts_with(b"text/")
        || essence == b"application/json"
        || essence == b"application/javascript"
}

/// A header from an Environment File as HTTP carries it, its value's Template rendered by `parse`.
/// `None` for one without a key or value, or that HTTP cannot carry.
pub(crate) fn header<'a>(
    Header { key, value, .. }: &'a Header,
    parse: impl FnOnce(&'a str) -> Cow<'a, str>,
) -> Option<(HeaderName, HeaderValue)> {
    if key.is_empty() || value.is_empty() {
        return None;
    }
    let name = HeaderName::from_bytes(key.as_bytes()).ok()?;
    let value = latin1(&parse(value)).and_then(|bytes| HeaderValue::from_bytes(&bytes).ok())?;
    Some((name, value))
}

/// A header as written, `None` for one that HTTP cannot carry.
fn as_written(Header { key, value, .. }: &Header) -> Option<(HeaderName, HeaderValue)> {
    let name = HeaderName::from_bytes(key.as_bytes()).ok()?;
    let value = latin1(value).and_then(|bytes| HeaderValue::from_bytes(&bytes).ok())?;
    Some((name, value))
}

/// Adds headers from an Environment or Response, leaving out those [`header`] refuses. Each
/// replaces an earlier one, except `Set-Cookie`.
pub(crate) fn add_headers<'a>(
    headers: &mut HeaderMap,
    added: &'a [Header],
    mut parse: impl FnMut(&'a str) -> Cow<'a, str>,
) {
    for (name, value) in added.iter().filter_map(|added| header(added, &mut parse)) {
        if name == header::SET_COOKIE {
            headers.append(name, value);
        } else if name == header::CONTENT_TYPE {
            headers.insert(name, typed(value));
        } else {
            headers.insert(name, value);
        }
    }
}

/// The headers of a Response that is sent [as written](AS_WRITTEN): neither Templates nor a
/// charset. Those HTTP cannot carry are left out.
pub(crate) fn add_as_written(headers: &mut HeaderMap, added: &[Header]) {
    for (name, value) in added.iter().filter_map(as_written) {
        if name == header::SET_COOKIE {
            headers.append(name, value);
        } else {
            headers.insert(name, value);
        }
    }
}

/// Sends the body of a Response [as written](AS_WRITTEN). Only the length is added: for `head`
/// the one in the headers stays, as it is that of a body that is not sent.
pub(crate) fn written(
    status: StatusCode,
    mut headers: HeaderMap,
    text: &str,
    head: bool,
) -> Response {
    headers.remove(header::TRANSFER_ENCODING);
    let bodiless = matches!(
        status,
        StatusCode::NO_CONTENT | StatusCode::RESET_CONTENT | StatusCode::NOT_MODIFIED
    );
    let body = if bodiless {
        headers.remove(header::CONTENT_LENGTH);
        Bytes::new()
    } else {
        Bytes::copy_from_slice(text.as_bytes())
    };
    if !(bodiless || head && body.is_empty() && headers.contains_key(header::CONTENT_LENGTH)) {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
    }
    let logged = Logged(body.clone());
    let mut response = full(status, headers, body);
    response.extensions_mut().insert(logged);
    response
}

/// A Content-Type as Express sets it: text gets a charset.
fn typed(content_type: HeaderValue) -> HeaderValue {
    let bytes = content_type.as_bytes();
    if is_text_type(bytes) && charset_value(bytes).is_none() {
        with_utf8_charset(&content_type).unwrap_or(content_type)
    } else {
        content_type
    }
}

pub(crate) fn set_content_type(headers: &mut HeaderMap, content_type: &str) {
    if let Ok(content_type) = HeaderValue::from_str(content_type) {
        headers.insert(header::CONTENT_TYPE, typed(content_type));
    }
}

pub(crate) fn add_route_metadata(
    headers: &mut HeaderMap,
    route: &str,
    number: usize,
    response: &str,
) {
    for (name, value) in [
        ("x-mockoon-route-uuid", route),
        ("x-mockoon-route-response-no", &number.to_string()),
        ("x-mockoon-route-response-uuid", response),
    ] {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(HeaderName::from_static(name), value);
        }
    }
}

/// The bytes of a body in the charset its Content-Type names.
fn encode(text: &str, charset: &[u8]) -> Vec<u8> {
    let charset = charset
        .split(|&byte| byte == b'"')
        .find(|part| !part.is_empty())
        .map(<[u8]>::to_ascii_lowercase);
    match charset.as_deref() {
        // Node keeps the low byte of each UTF-16 unit.
        Some(
            b"iso-8859-1" | b"latin1" | b"binary" | b"windows-1252" | b"iso88591" | b"iso_8859_1"
            | b"iso_8859-1" | b"ascii" | b"us-ascii",
        ) => text
            .encode_utf16()
            .map(|unit| unit.to_le_bytes()[0])
            .collect(),
        Some(b"utf-16le" | b"utf16le" | b"ucs-2" | b"ucs2" | b"utf-16" | b"utf16") => {
            text.encode_utf16().flat_map(u16::to_le_bytes).collect()
        }
        _ => text.as_bytes().to_vec(),
    }
}

/// Sends text: UTF-8 and `text/html` unless the headers say otherwise.
pub(crate) fn send(status: StatusCode, mut headers: HeaderMap, text: &str) -> Response {
    headers.remove(header::TRANSFER_ENCODING);
    if matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED) {
        headers.remove(header::CONTENT_TYPE);
        headers.remove(header::CONTENT_LENGTH);
        let mut response = full(status, headers, Bytes::new());
        let logged = Logged(Bytes::copy_from_slice(text.as_bytes()));
        response.extensions_mut().insert(logged);
        return response;
    }
    let content_type = headers.get(header::CONTENT_TYPE);
    let mut body = if let Some(charset) = content_type.and_then(|t| charset_value(t.as_bytes())) {
        encode(text, charset)
    } else {
        let utf8 = match content_type {
            Some(content_type) => with_utf8_charset(content_type),
            None => Some(HeaderValue::from_static("text/html; charset=utf-8")),
        };
        if let Some(utf8) = utf8 {
            headers.insert(header::CONTENT_TYPE, utf8);
        }
        text.as_bytes().to_vec()
    };
    if status == StatusCode::RESET_CONTENT {
        body.clear();
    }
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
    let sent = Bytes::from(body);
    // A Transaction shows the text, but the bytes of a compressed body.
    let compressed = !sent.is_empty() && headers.contains_key(header::CONTENT_ENCODING);
    let logged = if compressed || sent == text.as_bytes() {
        sent.clone()
    } else {
        Bytes::copy_from_slice(text.as_bytes())
    };
    let mut response = full(status, headers, sent);
    response.extensions_mut().insert(Logged(logged));
    response
}

/// An answer with no body and no Content-Type of its own.
pub(crate) fn empty(status: StatusCode, mut headers: HeaderMap) -> Response {
    headers.remove(header::TRANSFER_ENCODING);
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(0));
    full(status, headers, Bytes::new())
}

/// Mockoon's error answers are plain text.
pub(crate) fn text(status: StatusCode, mut headers: HeaderMap, message: &str) -> Response {
    let plain = HeaderValue::from_static("text/plain");
    headers.insert(header::CONTENT_TYPE, plain);
    send(status, headers, message)
}

/// Tells the client that the connection ends with this answer.
pub(crate) fn close(response: &mut Response) {
    let close = HeaderValue::from_static("close");
    response.headers_mut().insert(header::CONNECTION, close);
}

/// The answer to a request whose body was not read. Mockoon adds no headers of its own here.
pub(crate) fn refuse(error: &BodyError) -> Response {
    let status = match error {
        BodyError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        BodyError::TooSlow => StatusCode::REQUEST_TIMEOUT,
        BodyError::Broken(_) => StatusCode::BAD_REQUEST,
    };
    let mut response = text(status, HeaderMap::new(), &error.to_string());
    close(&mut response);
    response
}

/// The page Express shows when nothing answers a request.
pub(crate) fn not_found(mut headers: HeaderMap, method: &str, path: &str) -> Response {
    for name in [
        header::CONTENT_ENCODING,
        header::CONTENT_LANGUAGE,
        header::CONTENT_RANGE,
    ] {
        headers.remove(name);
    }
    let page = not_found_page(method, path);
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    let html = HeaderValue::from_static("text/html; charset=utf-8");
    headers.insert(header::CONTENT_TYPE, html);
    let mut response = send(StatusCode::NOT_FOUND, headers, &page);
    // Express writes this page itself, so Mockoon records no body for it.
    response.extensions_mut().remove::<Logged>();
    response
}

/// The body of Express's 404 page, which a Transaction does not keep.
pub fn not_found_page(method: &str, path: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>Error</title>\n</head>\n<body>\n<pre>Cannot {} {}</pre>\n</body>\n</html>\n",
        escape_html(method),
        escape_html(&encode_url(path)),
    )
}

/// Percent-encodes what may not stand in a URL, keeping what is already encoded.
pub(crate) fn encode_url(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut encoded = String::with_capacity(path.len());
    for (index, &byte) in bytes.iter().enumerate() {
        let keep = match byte {
            b'%' => bytes
                .get(index + 1..index + 3)
                .is_some_and(|next| next.iter().all(u8::is_ascii_hexdigit)),
            b'!' | b'#'..=b';' | b'=' | b'?'..=b'_' | b'a'..=b'z' | b'|' | b'~' => true,
            _ => false,
        };
        if keep {
            encoded.push(char::from(byte));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    encoded
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
