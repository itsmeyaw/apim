//! The Admin API, with Mockoon's paths and answers.
//!
//! Ported from Mockoon's `admin-api.ts`, MIT licence, see `THIRD_PARTY_NOTICES.md`.

mod data_buckets;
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
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc;
use tokio::time::{Instant, interval_at};

use crate::query;
use crate::request::percent_decode;
use crate::request_data::{RequestData, query_params};
use crate::response::{self, BoxError, Response, Shown};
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
    path.strip_prefix('/').is_some_and(named)
}

/// Whether a path whose first segment starts like this is the Admin API's.
fn named(start: &str) -> bool {
    let name = &PREFIX.as_bytes()[1..];
    let start = start.as_bytes().get(..name.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(name))
}

/// Whether some server could read this path as one [`under`] the Admin API's. Servers differ in
/// what they make of `%2F`, `\`, `;` and empty segments, so the reading that comes closest counts.
pub(crate) fn may_be_read_as_under(path: &str) -> bool {
    // How many segments come before the next one, at least.
    let mut depth = 0_usize;
    for segment in path.split(['/', '\\']) {
        let as_one = depth + 1;
        let encoded = segment.contains('%');
        let decoded = encoded.then(|| percent_decode(segment)).flatten();
        let decoded = decoded.as_deref().unwrap_or(segment);
        for part in decoded.split(['/', '\\']) {
            // Java servers take what follows a `;` off.
            match part.split(';').next().unwrap_or(part) {
                "" | "." => {}
                ".." => depth = depth.saturating_sub(1),
                name if depth == 0 && named(name) => return true,
                _ => depth += 1,
            }
        }
        // `a%2Fb` is one segment to most servers, which one `..` takes away.
        depth = depth.min(as_one);
    }
    false
}

/// The answer to a request whose path is [`under`] the Admin API's, or `None` to leave it to the
/// Routes.
pub(crate) fn answer(
    live: &Arc<Live>,
    admin: &AdminApi,
    request: &RequestData,
) -> Option<Response> {
    let head = &request.head;
    // Express ignores case and a trailing slash. As sent, a variable's name keeps its case.
    let sent = head.uri.path().get(PREFIX.len()..)?;
    let sent = sent.strip_suffix('/').unwrap_or(sent);
    let rest = sent.to_ascii_lowercase();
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
    let parameters = query_params(head.uri.query().unwrap_or(""));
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
    let response = match (method, rest.as_str()) {
        ("GET", "") => ok(
            headers,
            json!({ "response": "Welcome to Mockoon's admin API. Check the documentation at \
                    https://mockoon.com/docs/latest/admin-api/overview/ for more information." }),
        ),
        ("GET", "/events") => events(live, headers, &parameters),
        ("PURGE", "/state") | ("POST", "/state/purge") => reset(live, headers),
        ("GET", "/logs") => ok(headers, logs(live, &parameters)),
        ("PURGE", "/logs") | ("POST", "/logs/purge") => {
            live.clear_transactions();
            ok(headers, json!({ "message": "Logs have been purged" }))
        }
        ("PUT", "/environment") => update(live, headers, &head.headers, request.raw()),
        _ => {
            let (status, json) = data_buckets::answer(live, method, sent)
                .or_else(|| variables::answer(live, request, method, sent))?;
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
    let (status, message) = match live.purge_state() {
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

/// A page of the Transactions, cut as Mockoon's `slice` cuts them: `NaN` counts as 0.
fn logs(live: &Live, parameters: &Value) -> Value {
    let number = |name: &str, default| match parameters[name].as_str() {
        Some(text) => query::parse_int(text),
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
    let page = query::slice(&kept, start.unwrap_or(0), end.unwrap_or(0));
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
    let name = match transaction.callback {
        Some(_) => "callback-transaction-complete",
        None => "transaction-complete",
    };
    let event = json!({ "event": name, "transaction": transaction.log_entry() });
    format!("data: {event}\n\n").into()
}

/// What the event stream sends, until the reader leaves or the Mock Server stops: the state of
/// the Data Buckets and the kept Transactions, then each change and each new Transaction.
async fn follow(
    live: Arc<Live>,
    kept: Vec<Arc<Transaction>>,
    mut added: broadcast::Receiver<Arc<Transaction>>,
    sender: mpsc::Sender<Bytes>,
) {
    // Before the state is read, so that no change is missed.
    let mut processed = live.processed.subscribe();
    let history = data_buckets::message(&live).into_iter();
    for one in history.chain(kept.iter().map(|one| message(one))) {
        if sender.send(one).await.is_err() {
            return;
        }
    }
    let mut stopping = live.stopping.clone();
    let mut keep_alive = interval_at(Instant::now() + KEEP_ALIVE, KEEP_ALIVE);
    loop {
        let next = tokio::select! {
            added = added.recv() => match added {
                Ok(transaction) => message(&transaction),
                // A reader this slow misses some.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            },
            Ok(()) = processed.changed() => match data_buckets::message(&live) {
                Some(state) => state,
                None => continue,
            },
            _ = keep_alive.tick() => Bytes::from_static(b":\n\n"),
            () = sender.closed() => return,
            () = async { drop(stopping.wait_for(|&stop| stop).await) } => return,
        };
        if sender.send(next).await.is_err() {
            return;
        }
    }
}

/// Server-sent events, of the newest `maxlogs` kept Transactions.
fn events(live: &Arc<Live>, mut headers: HeaderMap, parameters: &Value) -> Response {
    let max = parameters["maxlogs"].as_str().and_then(query::parse_int);
    let max = max.and_then(|max| usize::try_from(max).ok());
    let (mut kept, added) = live.transactions.follow();
    let skipped = max
        .filter(|&max| max > 0)
        .map_or(0, |max| kept.len().saturating_sub(max));
    kept.drain(..skipped);
    let (sender, receiver) = mpsc::channel(16);
    tokio::spawn(follow(Arc::clone(live), kept, added, sender));
    for (name, value) in [
        (header::CONTENT_TYPE, "text/event-stream"),
        (header::CACHE_CONTROL, "no-cache"),
        (header::CONNECTION, "keep-alive"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    let body = Stream(receiver).boxed();
    response::boxed(StatusCode::OK, headers, body, Shown::Nothing)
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

#[cfg(test)]
mod tests {
    use super::may_be_read_as_under;

    /// Here and not with the requests, as most of these need no server.
    #[test]
    fn a_path_is_read_as_any_server_could() {
        for (path, expected) in [
            ("/mockoon-admin", true),
            ("/Mockoon-Admin/logs", true),
            ("/mockoon-adminx", true),
            ("//mockoon-admin/logs", true),
            ("/mockoon-admin/../other", true),
            ("/%6d%6Fckoon%2dadmin/logs", true),
            ("/./mockoon-admin", true),
            ("/../../mockoon-admin", true),
            ("/x/y/../../mockoon-admin", true),
            ("/x/.%2E/mockoon-admin", true),
            ("/%2Fmockoon-admin", true),
            ("/x%2F..%2Fmockoon-admin%2Flogs", true),
            // `x%2Fy` is one segment or two.
            ("/x%2Fy/../mockoon-admin", true),
            ("/x%2Fy/../../mockoon-admin", true),
            ("/x\\..\\mockoon-admin", true),
            ("/x/..%5Cmockoon-admin", true),
            ("/;a=b/mockoon-admin", true),
            ("/x/..;a=b/mockoon-admin", true),
            ("", false),
            ("/", false),
            ("*", false),
            ("/mockoon", false),
            ("/mockoon_admin", false),
            ("/mockoon-%61dmi", false),
            ("/x/mockoon-admin", false),
            ("/x%2Fmockoon-admin", false),
            ("/x/y/../mockoon-admin", false),
            ("/x/.../mockoon-admin", false),
            ("/../x/mockoon-admin", false),
            // Decoded once, as a server does.
            ("/%256dockoon-admin", false),
        ] {
            assert_eq!(may_be_read_as_under(path), expected, "{path}");
        }
    }
}
