//! The record of one request and its answer, and the Transactions a Mock Server keeps.
//!
//! The JSON shape and the redaction are Mockoon's, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::http::request::Parts;
use serde_json::{Map, Value, json};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::request_data::query_params;
use crate::response::{BINARY_BODY, Logged, Response};

/// How many Transactions a Mock Server keeps unless told otherwise.
pub const MAX_TRANSACTIONS: usize = 1000;

/// How many bytes of each body a Transaction keeps.
pub const MAX_STORED_BODY: usize = 64 * 1024;

/// How far a slow reader of the event stream may fall behind before it misses Transactions.
const BACKLOG: usize = 1024;

/// One request received by a Mock Server and the answer it gave. Secrets are as received; see
/// [`Transaction::log_entry`] for the redacted form.
#[derive(Clone, Debug)]
pub struct Transaction {
    pub uuid: Uuid,
    /// When the answer was ready.
    pub time: SystemTime,
    /// From the request's head to the answer: to its last byte for a streamed one.
    pub duration: Duration,
    /// As received.
    pub method: String,
    /// As received, without the query. For a Callback, the whole URL it was sent to.
    pub path: String,
    /// Without the `?`.
    pub query: String,
    pub request_headers: Headers,
    /// `None` if it was refused before it was read.
    pub request_body: Option<Body>,
    pub status: u16,
    pub response_headers: Headers,
    /// `None` where Mockoon records none: its 404 page and CORS preflights.
    pub response_body: Option<Body>,
    /// `None` if no Route answered.
    pub route: Option<Matched>,
    /// Answered by the server that Proxy Mode forwards to.
    pub proxied: bool,
    /// The name of the Callback, if this is a request the Mock Server sent. `status` is 0 when
    /// it was not answered, and `response_body` then says why.
    pub callback: Option<String>,
}

/// The Route and Response that answered.
#[derive(Clone, Debug)]
pub struct Matched {
    pub route_uuid: String,
    pub response_uuid: String,
    /// With the Environment's prefix.
    pub path: String,
    /// The path's parameters, decoded.
    pub params: Vec<(String, String)>,
}

/// Headers packed into one allocation, as hundreds of requests are kept.
#[derive(Clone, Debug)]
pub struct Headers(Box<[u8]>);

impl Headers {
    pub(crate) fn new(headers: &HeaderMap) -> Self {
        let size = headers
            .iter()
            .map(|(name, value)| name.as_str().len() + value.len() + 2);
        let mut packed = Vec::with_capacity(size.sum());
        for (name, value) in headers {
            // Neither byte can be part of a name or a value.
            for part in [name.as_str().as_bytes(), b"\0", value.as_bytes(), b"\n"] {
                packed.extend_from_slice(part);
            }
        }
        Self(packed.into())
    }

    /// Each header as it was sent, repeats apart. Names are in lower case.
    pub fn pairs(&self) -> impl Iterator<Item = (String, String)> {
        let latin1 = |bytes: &[u8]| bytes.iter().map(|&b| char::from(b)).collect::<String>();
        self.0.split(|&b| b == b'\n').filter_map(move |line| {
            let mut parts = line.splitn(2, |&b| b == 0);
            Some((latin1(parts.next()?), latin1(parts.next()?)))
        })
    }

    /// Names in lower case and their values, sorted by name. Repeats are joined as Node does.
    pub fn list(&self) -> Vec<(String, String)> {
        let mut listed = BTreeMap::<String, String>::new();
        for (name, value) in self.pairs() {
            match listed.get_mut(&name) {
                Some(joined) => {
                    if let Some(separator) = separator(&name) {
                        joined.push_str(separator);
                        joined.push_str(&value);
                    }
                }
                None => _ = listed.insert(name, value),
            }
        }
        listed.into_iter().collect()
    }
}

/// What Node puts between the values of a repeated header; `None` if it keeps only the first.
fn separator(name: &str) -> Option<&'static str> {
    match name {
        "cookie" => Some("; "),
        "set-cookie" => Some(","),
        "age"
        | "authorization"
        | "content-length"
        | "content-type"
        | "etag"
        | "expires"
        | "from"
        | "host"
        | "if-modified-since"
        | "if-unmodified-since"
        | "last-modified"
        | "location"
        | "max-forwards"
        | "proxy-authorization"
        | "referer"
        | "retry-after"
        | "server"
        | "user-agent" => None,
        _ => Some(", "),
    }
}

/// A stored body: at most [`MAX_STORED_BODY`] bytes of it.
#[derive(Clone, Debug)]
pub struct Body {
    bytes: Bytes,
    /// How long all of it was, if that is known.
    length: Option<usize>,
    /// Its `Content-Encoding`.
    encoding: Option<HeaderValue>,
}

impl Body {
    /// `bytes` may be only the start of a body that was `length` long, `None` if it was not read
    /// to its end.
    pub(crate) fn new(
        mut bytes: Bytes,
        length: Option<usize>,
        encoding: Option<HeaderValue>,
    ) -> Self {
        if bytes.len() > MAX_STORED_BODY {
            // A copy, so that the rest is freed.
            bytes = Bytes::copy_from_slice(&bytes[..MAX_STORED_BODY]);
        }
        Self {
            bytes,
            length,
            encoding,
        }
    }

    /// How long the body was before any decompression, if that is known.
    pub(crate) fn length(&self) -> Option<usize> {
        self.length
    }

    fn cut(&self) -> bool {
        self.length != Some(self.bytes.len())
    }

    /// The body as Mockoon shows it, decompressed and read as UTF-8, and whether it was cut to
    /// [`MAX_STORED_BODY`] bytes.
    pub fn text(&self) -> (Cow<'_, str>, bool) {
        let decoded = self.decode(MAX_STORED_BODY);
        let text = match decoded.bytes {
            Cow::Borrowed(bytes) => String::from_utf8_lossy(bytes),
            Cow::Owned(bytes) => String::from_utf8_lossy(&bytes).into_owned().into(),
        };
        (text, decoded.cut)
    }

    /// The bytes of the body, decompressed up to `limit` bytes. A compressed body that was stored
    /// whole can give more than [`MAX_STORED_BODY`] bytes.
    pub fn decode(&self, limit: usize) -> Decoded<'_> {
        let encoding = self.encoding.as_ref().and_then(|e| e.to_str().ok());
        match encoding.and_then(|encoding| decompress(encoding, &self.bytes, limit)) {
            Some((bytes, cut)) => Decoded {
                bytes: bytes.into(),
                cut: cut || self.cut(),
                decompressed: true,
            },
            None => Decoded {
                bytes: self.bytes.as_ref().into(),
                cut: self.cut(),
                decompressed: false,
            },
        }
    }
}

/// A [`Body`] without its `Content-Encoding`.
#[derive(Debug)]
pub struct Decoded<'a> {
    pub bytes: Cow<'a, [u8]>,
    /// Only the start of the body.
    pub cut: bool,
    /// The bytes are not as they were sent.
    pub decompressed: bool,
}

/// The start of the decompressed bytes and whether there is more. `None` if `bytes` are not in
/// that encoding.
fn decompress(encoding: &str, bytes: &[u8], limit: usize) -> Option<(Vec<u8>, bool)> {
    let reader: Box<dyn Read + '_> = match encoding {
        "gzip" => Box::new(flate2::read::GzDecoder::new(bytes)),
        "deflate" => Box::new(flate2::read::ZlibDecoder::new(bytes)),
        "br" => Box::new(brotli_decompressor::Decompressor::new(bytes, 4096)),
        "zstd" => Box::new(ruzstd::decoding::StreamingDecoder::new(bytes).ok()?),
        _ => return None,
    };
    let mut text = Vec::new();
    let most = u64::try_from(limit).unwrap_or(u64::MAX);
    // One byte more, to see that there is more.
    let read = reader.take(most.saturating_add(1)).read_to_end(&mut text);
    if read.is_err() && text.is_empty() {
        return None;
    }
    let cut = read.is_err() || text.len() > limit;
    text.truncate(limit);
    Some((text, cut))
}

/// Not a secret, so it need not come from the system's random numbers.
pub(crate) fn new_uuid() -> Uuid {
    uuid::Builder::from_random_bytes(fastrand::u128(..).to_le_bytes()).into_uuid()
}

impl Transaction {
    /// Takes what `response` carries for it. The bodies not known yet are left to the caller,
    /// and so is the response, which is handed back.
    pub(crate) fn new(head: &Parts, mut response: Response, proxied: bool) -> (Self, Response) {
        let logged = response.extensions_mut().remove::<Logged>();
        let route = response.extensions_mut().remove::<Matched>();
        let encoding = response.headers().get(header::CONTENT_ENCODING);
        let response_body = logged
            .map(|Logged(bytes)| Body::new(bytes.clone(), Some(bytes.len()), encoding.cloned()));
        let transaction = Self {
            uuid: new_uuid(),
            time: SystemTime::now(),
            duration: Duration::ZERO,
            method: head.method.as_str().to_owned(),
            path: head.uri.path().to_owned(),
            query: head.uri.query().unwrap_or("").to_owned(),
            request_headers: Headers::new(&head.headers),
            request_body: None,
            status: response.status().as_u16(),
            response_headers: Headers::new(response.headers()),
            response_body,
            route,
            proxied,
            callback: None,
        };
        (transaction, response)
    }

    /// The status in words, such as `Not Found`.
    pub fn status_message(&self) -> &'static str {
        if self.callback.is_some() && self.status == 0 {
            return "Callback failed";
        }
        let status = StatusCode::from_u16(self.status).ok();
        let message = status.and_then(|status| status.canonical_reason());
        message.unwrap_or("")
    }

    /// The query as Mockoon's `queryParams` object.
    pub fn query_params(&self) -> Value {
        query_params(&self.query)
    }

    /// The Transaction as Mockoon writes it in its Admin API and logs: secret headers redacted.
    /// A body that was cut adds `"truncated": true`.
    pub fn log_entry(&self) -> Value {
        let route = self.route.as_ref();
        let params = route.map_or(&[][..], |route| &route.params);
        let params: Vec<Value> = params
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
        let mut request = object([
            ("method", self.method.to_ascii_lowercase().into()),
            ("urlPath", self.path.as_str().into()),
            ("route", route.map(|route| route.path.as_str()).into()),
            ("params", params.into()),
            ("query", self.query.as_str().into()),
            ("queryParams", self.query_params()),
        ]);
        add_body(&mut request, self.request_body.as_ref());
        request.insert("headers".to_owned(), redacted(&self.request_headers));

        let mut response = object([
            ("statusCode", self.status.into()),
            ("statusMessage", self.status_message().into()),
            ("headers", redacted(&self.response_headers)),
        ]);
        add_body(&mut response, self.response_body.as_ref());

        let mut entry = object([("request", request.into()), ("response", response.into())]);
        if self.callback.is_some() {
            for (key, value) in [
                ("type", "callback"),
                ("routeUUID", ""),
                ("routeResponseUUID", ""),
            ] {
                entry.insert(key.to_owned(), value.into());
            }
        }
        if let Some(route) = route {
            let response_uuid = route.response_uuid.as_str().into();
            entry.insert("routeResponseUUID".to_owned(), response_uuid);
            entry.insert("routeUUID".to_owned(), route.route_uuid.as_str().into());
        }
        let since = self.time.duration_since(UNIX_EPOCH);
        let millis = since.map_or(0, |since| since.as_millis());
        let millis = u64::try_from(millis).unwrap_or(u64::MAX);
        entry.insert("proxied".to_owned(), self.proxied.into());
        entry.insert("timestampMs".to_owned(), millis.into());
        entry.insert("uuid".to_owned(), self.uuid.to_string().into());
        entry.into()
    }
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Map<String, Value> {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

fn add_body(target: &mut Map<String, Value>, body: Option<&Body>) {
    let Some(body) = body else {
        return;
    };
    let (text, cut) = body.text();
    target.insert("body".to_owned(), text.into());
    if cut {
        target.insert("truncated".to_owned(), true.into());
    }
}

/// Mockoon's list of headers that hold secrets: a value as it may be shown.
pub(crate) fn redact_header(name: &str, value: String) -> String {
    match name {
        "authorization" | "proxy-authorization" => match value.split_once(' ') {
            Some((scheme, _)) => format!("{scheme} [REDACTED]"),
            None => "[REDACTED]".to_owned(),
        },
        "cookie" | "set-cookie" | "x-api-key" | "api-key" | "x-auth-token" => {
            "[REDACTED]".to_owned()
        }
        _ => value,
    }
}

/// The headers as Mockoon writes them in its logs, secrets redacted.
pub(crate) fn redacted(headers: &Headers) -> Value {
    let headers = headers.list().into_iter().map(|(key, value)| {
        let value = redact_header(&key, value);
        json!({ "key": key, "value": value })
    });
    headers.collect()
}

/// The bytes of a body as text. `None` for a binary one. A body that was `cut` may end inside a
/// character.
pub fn readable(bytes: &[u8], cut: bool) -> Option<&str> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) if cut && error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    (text != BINARY_BODY && !text.contains('\0')).then_some(text)
}

/// The newest Transactions of one Mock Server, oldest first.
#[derive(Debug)]
pub struct Transactions {
    kept: Mutex<VecDeque<Arc<Transaction>>>,
    limit: AtomicUsize,
    added: broadcast::Sender<Arc<Transaction>>,
}

impl Transactions {
    /// An empty list that keeps at most `limit`; 0 keeps none.
    pub fn new(limit: usize) -> Self {
        Self {
            kept: Mutex::default(),
            limit: AtomicUsize::new(limit),
            added: broadcast::Sender::new(BACKLOG),
        }
    }

    fn kept(&self) -> MutexGuard<'_, VecDeque<Arc<Transaction>>> {
        // No step under the lock can leave the list half changed.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn limit(&self) -> usize {
        self.limit.load(Ordering::Relaxed)
    }

    /// Keeps at most `limit` from now on, and drops the oldest over it.
    pub fn set_limit(&self, limit: usize) {
        let mut kept = self.kept();
        self.limit.store(limit, Ordering::Relaxed);
        let over = kept.len().saturating_sub(limit);
        let evicted: Vec<_> = kept.drain(..over).collect();
        drop(kept);
        // Freed only now, as in `push`.
        drop(evicted);
    }

    pub fn list(&self) -> Vec<Arc<Transaction>> {
        self.kept().iter().cloned().collect()
    }

    pub fn get(&self, uuid: Uuid) -> Option<Arc<Transaction>> {
        self.kept().iter().find(|kept| kept.uuid == uuid).cloned()
    }

    pub fn clear(&self) {
        self.kept().clear();
    }

    pub(crate) fn push(&self, transaction: Arc<Transaction>) {
        self.push_if(transaction, || true);
    }

    /// Adds `transaction` if `wanted`, which is asked while nothing else can change the list.
    pub(crate) fn push_if(&self, transaction: Arc<Transaction>, wanted: impl FnOnce() -> bool) {
        let mut kept = self.kept();
        if !wanted() {
            return;
        }
        let limit = self.limit();
        let evicted = (limit > 0 && kept.len() >= limit)
            .then(|| kept.pop_front())
            .flatten();
        if limit > 0 {
            kept.push_back(Arc::clone(&transaction));
        }
        // An error means that nobody is listening.
        drop(self.added.send(transaction));
        drop(kept);
        // Freed only now: freeing under the lock would hold up every other request.
        drop(evicted);
    }

    /// What is kept now, and then every new Transaction, without a gap between them.
    pub(crate) fn follow(&self) -> (Vec<Arc<Transaction>>, broadcast::Receiver<Arc<Transaction>>) {
        let kept = self.kept();
        (kept.iter().cloned().collect(), self.added.subscribe())
    }
}
