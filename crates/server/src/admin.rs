//! The Admin API, with Mockoon's paths and answers.
//!
//! Ported from Mockoon's `admin-api.ts`, MIT licence, see `THIRD_PARTY_NOTICES.md`.

mod variables;

use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::BodyExt as _;
use hyper::body::{Body, Bytes, Frame};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, StatusCode};
use mockaw_core::Environment;
use serde_json::{Value, json};
use subtle::ConstantTimeEq as _;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::{Instant, interval_at};

use crate::query;
use crate::request_data::RequestData;
use crate::response::{self, BoxError, Response};
use crate::server::Live;
use crate::transaction::Transaction;

pub(crate) const PREFIX: &str = "/mockoon-admin";

/// How often an idle event stream says that it is alive.
const KEEP_ALIVE: Duration = Duration::from_secs(60);

/// Settings of the Admin API.
#[derive(Clone, Default)]
pub struct AdminApi {
    /// The bearer token. `None` or empty makes the Mock Server generate one.
    pub token: Option<String>,
    /// Origins whose pages may call it from a browser; `*` allows all. Empty allows none.
    pub cors_origins: Vec<String>,
}

/// Leaves the token out, so that it does not end up in a log.
impl fmt::Debug for AdminApi {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let debug = &mut formatter.debug_struct("AdminApi");
        debug.field("cors_origins", &self.cors_origins);
        debug.finish_non_exhaustive()
    }
}

impl AdminApi {
    /// Fills in Mockoon's generated token, 32 random bytes in hex, unless there is one.
    pub fn ensure_token(&mut self) -> io::Result<()> {
        if token(self).is_some() {
            return Ok(());
        }
        let mut random = [[0; 16]; 2];
        getrandom::fill(random.as_flattened_mut()).map_err(io::Error::other)?;
        self.token = Some(format!(
            "{:032x}{:032x}",
            u128::from_le_bytes(random[0]),
            u128::from_le_bytes(random[1])
        ));
        Ok(())
    }

    fn allows(&self, provided: &str) -> bool {
        token(self).is_some_and(|token| token.as_bytes().ct_eq(provided.as_bytes()).into())
    }
}

pub(crate) fn token(admin: &AdminApi) -> Option<&str> {
    admin.token.as_deref().filter(|token| !token.is_empty())
}

/// Whether the Admin API's checks apply to this path.
pub(crate) fn under(path: &str) -> bool {
    let start = path.as_bytes().get(..PREFIX.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(PREFIX.as_bytes()))
}

/// The answer to a request under the Admin API's path, or `None` to leave it to the Routes.
pub(crate) fn answer(live: &Arc<Live>, request: &RequestData) -> Option<Response> {
    let head = &request.head;
    // Express ignores case and a trailing slash.
    let path = head.uri.path().to_ascii_lowercase();
    let rest = path.strip_prefix(PREFIX)?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let admin = live.options.admin_api.as_ref()?;
    let mut headers = HeaderMap::new();
    let allowed = cors(&mut headers, &admin.cors_origins, &head.headers);
    if head.method == Method::OPTIONS {
        // Preflights end here, so that they never reach a Route.
        return Some(if allowed {
            response::send(StatusCode::NO_CONTENT, headers, "")
        } else {
            response::empty(StatusCode::FORBIDDEN, headers)
        });
    }
    let parameters = query::parse(head.uri.query().unwrap_or(""));
    let provided = bearer(&head.headers).or_else(|| {
        // Browsers cannot set headers on an event stream.
        let events = head.method == Method::GET && head.uri.path() == "/mockoon-admin/events";
        parameters["token"]
            .as_str()
            .filter(|_| events)
            .map(str::trim)
    });
    if !provided.is_some_and(|provided| admin.allows(provided)) {
        let message = json!({ "message": "Unauthorized" });
        return Some(send_json(StatusCode::UNAUTHORIZED, headers, &message));
    }
    let method = match head.method.as_str() {
        "HEAD" => "GET",
        method => method,
    };
    let ok = |headers, value: Value| send_json(StatusCode::OK, headers, &value);
    // As sent, so that a variable's name keeps its case.
    let sent = head.uri.path().get(PREFIX.len()..)?;
    let sent = sent.strip_suffix('/').unwrap_or(sent);
    let response = match (method, rest) {
        ("GET", "") => ok(
            headers,
            json!({ "response": "Welcome to Mockoon's admin API. Check the documentation at \
                    https://mockoon.com/docs/latest/admin-api/overview/ for more information." }),
        ),
        ("GET", "/events") => events(live, headers, &parameters),
        ("PURGE", "/state") | ("POST", "/state/purge") => reset(live, headers),
        ("GET", "/logs") => ok(headers, logs(live, &parameters)),
        ("PURGE", "/logs") | ("POST", "/logs/purge") => {
            live.transactions.clear();
            ok(headers, json!({ "message": "Logs have been purged" }))
        }
        ("PUT", "/environment") => update(live, headers, &head.headers, request.raw()),
        _ if rest.starts_with("/data-buckets") => {
            let message = json!({ "message": "Not supported yet" });
            send_json(StatusCode::NOT_IMPLEMENTED, headers, &message)
        }
        _ => {
            let (status, json) = variables::answer(live, request, method, sent)?;
            send_text(status, headers, &json)
        }
    };
    Some(response)
}

fn send_json(status: StatusCode, headers: HeaderMap, value: &Value) -> Response {
    send_text(status, headers, &value.to_string())
}

/// Sends what is already written as JSON.
fn send_text(status: StatusCode, mut headers: HeaderMap, json: &str) -> Response {
    let content_type = HeaderValue::from_static("application/json; charset=utf-8");
    headers.insert(header::CONTENT_TYPE, content_type);
    response::send(status, headers, json)
}

fn reset(live: &Live, headers: HeaderMap) -> Response {
    let (status, message) = match live.reset() {
        Ok(()) => (
            StatusCode::OK,
            json!({ "response": "Server has been reset to its initial state" }),
        ),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "message": error.to_string() }),
        ),
    };
    send_json(status, headers, &message)
}

/// Adds the CORS headers if the request's origin is allowed, and says whether it is.
fn cors(headers: &mut HeaderMap, origins: &[String], request: &HeaderMap) -> bool {
    let origin = request.get(header::ORIGIN);
    let allowed = if origins.iter().any(|allowed| allowed == "*") {
        HeaderValue::from_static("*")
    } else {
        let listed = |origin: &&HeaderValue| origins.iter().any(|o| o.as_bytes() == *origin);
        let Some(origin) = origin.filter(listed) else {
            return false;
        };
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        origin.clone()
    };
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed);
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET,POST,PUT,PATCH,DELETE,HEAD,OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "Content-Type, Origin, Accept, Authorization, Content-Length, X-Requested-With",
        ),
    );
    true
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = std::str::from_utf8(headers.get(header::AUTHORIZATION)?.as_bytes()).ok()?;
    let (scheme, token) = value.split_once(char::is_whitespace)?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// JavaScript's `parseInt`, `None` for `NaN`.
fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let digits = &digits[..end.unwrap_or(digits.len())];
    // Only too many digits can fail once there is one.
    (!digits.is_empty()).then(|| sign * digits.parse().unwrap_or(i64::MAX))
}

/// A page of the Transactions, cut as Mockoon's `slice` cuts them: `NaN` counts as 0 and a
/// negative position from the end.
fn logs(live: &Live, parameters: &Value) -> Value {
    let number = |name: &str, default| match parameters[name].as_str() {
        Some(text) => parse_int(text),
        None => Some(default),
    };
    let (page, limit) = (number("page", 1), number("limit", 10));
    let start = page
        .zip(limit)
        .map(|(page, limit)| page.saturating_sub(1).saturating_mul(limit));
    let end = start
        .zip(limit)
        .map(|(start, limit)| start.saturating_add(limit));
    let kept = live.transactions.list();
    let position = |at: Option<i64>| {
        let at = at.unwrap_or(0);
        let from_end = usize::try_from(at.unsigned_abs()).unwrap_or(usize::MAX);
        if at < 0 {
            kept.len().saturating_sub(from_end)
        } else {
            from_end.min(kept.len())
        }
    };
    let (start, end) = (position(start), position(end));
    let page = kept.get(start..end).unwrap_or_default();
    page.iter().map(|one| one.log_entry()).collect()
}

/// Replaces the Environment with the one in the body, if it is one.
fn update(live: &Live, headers: HeaderMap, request: &HeaderMap, body: &[u8]) -> Response {
    let content_type = request.get(header::CONTENT_TYPE);
    let is_json = content_type
        .and_then(|value| value.to_str().ok())
        .map(str::to_ascii_lowercase)
        .is_some_and(|value| {
            value.contains("application/json")
                || (value.contains("application/") && value.contains("+json"))
        });
    let json = std::str::from_utf8(body).ok().filter(|_| is_json);
    let Some(opened) = json.and_then(|json| Environment::parse_or_repair(json).ok()) else {
        let message = json!({ "message": "Invalid environment format" });
        return send_json(StatusCode::BAD_REQUEST, headers, &message);
    };
    if let Err(error) = live.update(opened.environment) {
        let message = json!({ "message": error.to_string() });
        return send_json(StatusCode::INTERNAL_SERVER_ERROR, headers, &message);
    }
    let message = json!({ "message": "Environment updated" });
    send_json(StatusCode::OK, headers, &message)
}

/// One Transaction as a message of the event stream.
fn message(transaction: &Transaction) -> Bytes {
    let event = json!({ "event": "transaction-complete", "transaction": transaction.log_entry() });
    format!("data: {event}\n\n").into()
}

/// Server-sent events: the kept Transactions, the newest `maxlogs` of them, then each new one.
fn events(live: &Live, mut headers: HeaderMap, parameters: &Value) -> Response {
    let (kept, mut added) = live.transactions.follow();
    let max = parameters["maxlogs"].as_str().and_then(parse_int);
    let max = max.and_then(|max| usize::try_from(max).ok());
    let skipped = max
        .filter(|&max| max > 0)
        .map_or(0, |max| kept.len().saturating_sub(max));
    let (sender, receiver) = mpsc::channel(16);
    let mut stopping = live.stopping.clone();
    tokio::spawn(async move {
        for transaction in kept.into_iter().skip(skipped) {
            if sender.send(message(&transaction)).await.is_err() {
                return;
            }
        }
        let mut keep_alive = interval_at(Instant::now() + KEEP_ALIVE, KEEP_ALIVE);
        loop {
            let next = tokio::select! {
                added = added.recv() => match added {
                    Ok(transaction) => message(&transaction),
                    // A reader this slow misses some.
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                },
                _ = keep_alive.tick() => Bytes::from_static(b":\n\n"),
                () = sender.closed() => return,
                () = async { drop(stopping.wait_for(|&stop| stop).await) } => return,
            };
            if sender.send(next).await.is_err() {
                return;
            }
        }
    });
    for (name, value) in [
        (header::CONTENT_TYPE, "text/event-stream"),
        (header::CACHE_CONTROL, "no-cache"),
        (header::CONNECTION, "keep-alive"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    let mut response = hyper::Response::new(Stream(receiver).boxed());
    *response.headers_mut() = headers;
    response
}

/// A response body that is sent as it is produced.
struct Stream(mpsc::Receiver<Bytes>);

impl Body for Stream {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let next = self.0.poll_recv(context);
        next.map(|chunk| chunk.map(|chunk| Ok(Frame::data(chunk))))
    }
}
