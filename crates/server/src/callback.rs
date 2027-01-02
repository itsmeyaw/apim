//! Callbacks: the requests a Mock Server sends after it has answered with a Response that names
//! them. What is sent, the depth header and the record follow Mockoon, MIT licence, see
//! `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;
use std::fmt::Display;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::{Method, Request, StatusCode, Uri};
use mockaw_core::{BodyType, Callback, CallbackInvocation};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};

use crate::client::{HttpClient, causes, proxy_client, resolve_url};
use crate::data_bucket::body_text;
use crate::events::Event;
use crate::file;
use crate::handler::Shared;
use crate::proxy::set_headers;
use crate::query::parse_int;
use crate::request_data::RequestData;
use crate::response::encode_url;
use crate::server::Live;
use crate::template::Scope;
use crate::transaction::{self, Headers, MAX_STORED_BODY, Transaction};

/// How many Callbacks have led to a request. Mockoon's name, so that a loop through both is
/// seen by either.
const DEPTH_HEADER: HeaderName = HeaderName::from_static("x-mockoon-callback-depth");
/// Callbacks that wait or are being sent, of one Mock Server.
const MAX_PENDING: usize = 1024;
/// KiB of request data that they hold together.
const MAX_PENDING_KIB: u32 = 64 * 1024;
/// Callback files read at once, of up to 32 MiB each.
const MAX_READING: usize = 4;
/// From the start of sending to the end of the answer, redirects included.
const TIME_LIMIT: Duration = Duration::from_secs(60);
/// As in Node's `fetch`.
const MAX_REDIRECTS: usize = 20;

/// The Callbacks of a Response that was served, carried to where the request is at hand.
#[derive(Clone)]
pub(crate) struct Triggered {
    pub(crate) invocations: Vec<CallbackInvocation>,
    /// Whether the Response renders Templates, which decides it for the bodies too.
    pub(crate) templating: bool,
}

/// What the Callbacks of one Mock Server share.
pub(crate) struct Callbacks {
    slots: Arc<Semaphore>,
    memory: Arc<Semaphore>,
    reading: Semaphore,
    /// Made for the first Callback. It checks certificates, as Node's `fetch` does.
    client: OnceLock<HttpClient<Full<Bytes>>>,
}

impl Default for Callbacks {
    fn default() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(MAX_PENDING)),
            memory: Arc::new(Semaphore::new(
                usize::try_from(MAX_PENDING_KIB).unwrap_or(usize::MAX),
            )),
            reading: Semaphore::new(MAX_READING),
            client: OnceLock::new(),
        }
    }
}

impl Callbacks {
    /// Room for `bytes`, which counts as all of it at most. `None` if it is taken.
    fn hold(&self, bytes: usize) -> Option<OwnedSemaphorePermit> {
        let kib = u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX);
        let memory = Arc::clone(&self.memory);
        memory.try_acquire_many_owned(kib.min(MAX_PENDING_KIB)).ok()
    }

    fn client(&self) -> Result<&HttpClient<Full<Bytes>>, String> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let made = proxy_client(true).map_err(|error| error.to_string())?;
        Ok(self.client.get_or_init(|| made))
    }
}

/// One Callback on its way.
struct Job {
    live: Arc<Live>,
    shared: Arc<Shared>,
    /// Its place in the Environment.
    index: usize,
    templating: bool,
    /// Of the request it sends.
    depth: u32,
    latency: Duration,
}

/// A request that is ready to be sent.
struct Call {
    method: Method,
    /// As rendered; it may not be a URL at all.
    url: String,
    headers: HeaderMap,
    body: Option<Bytes>,
    /// What the record shows as the body.
    shown: Option<Bytes>,
}

/// What the target answered.
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    /// The start of the body, and one byte more than is kept.
    body: Bytes,
    /// How long all of it was.
    length: usize,
}

/// Starts the Callbacks of a Response. Nothing here waits for them.
pub(crate) fn send(
    live: &Arc<Live>,
    shared: &Arc<Shared>,
    triggered: &Triggered,
    request: &RequestData,
) {
    let depth = depth(&request.head.headers);
    let max = live.options.max_callback_depth;
    if depth >= max {
        report(
            shared,
            format!(
                "Error while executing callback: Max callback depth reached ({max}). Stopping \
                 callback execution to prevent infinite loops."
            ),
        );
        return;
    }
    let callbacks = &shared.environment.callbacks;
    for invocation in &triggered.invocations {
        let found = callbacks.iter().position(|one| one.uuid == invocation.uuid);
        let Some(index) = found else {
            continue;
        };
        let slot = Arc::clone(&live.callbacks.slots).try_acquire_owned().ok();
        let Some((slot, memory)) = slot.zip(live.callbacks.hold(request.raw().len())) else {
            report(shared, not_sent(&callbacks[index]));
            continue;
        };
        let job = Job {
            live: Arc::clone(live),
            shared: Arc::clone(shared),
            index,
            templating: triggered.templating,
            depth: depth.saturating_add(1),
            latency: Duration::from_millis(invocation.latency),
        };
        let request = request.clone();
        let mut stopping = live.stopping.clone();
        tokio::spawn(async move {
            let _slot = slot;
            tokio::select! {
                biased;
                // Also ends it when the server is dropped.
                () = async { drop(stopping.wait_for(|&stop| stop).await) } => {}
                () = job.run(request, memory) => {}
            }
        });
    }
}

/// The depth a request arrived with.
fn depth(headers: &HeaderMap) -> u32 {
    let value = headers
        .get(DEPTH_HEADER)
        .and_then(|value| value.to_str().ok());
    let depth = value.and_then(parse_int).unwrap_or(0).max(0);
    u32::try_from(depth).unwrap_or(u32::MAX)
}

fn report(shared: &Shared, message: String) {
    shared.report(Event::Error {
        message,
        route: None,
    });
}

fn not_sent(callback: &Callback) -> String {
    format!(
        "Error while executing callback: `{}` was not sent: too many Callbacks are waiting (at \
         most {MAX_PENDING}, holding {} MiB)",
        callback.name,
        MAX_PENDING_KIB / 1024
    )
}

fn too_large(callback: &Callback) -> String {
    format!(
        "Error while executing callback: `{}` was not sent: its body is larger than {} MiB",
        callback.name,
        MAX_PENDING_KIB / 1024
    )
}

impl Job {
    fn callback(&self) -> &Callback {
        &self.shared.environment.callbacks[self.index]
    }

    /// Renders, waits, sends and records. `held` is the room the request takes until then.
    async fn run(self, request: RequestData, held: OwnedSemaphorePermit) {
        let prepared = self.prepare(&request).await;
        drop(request);
        drop(held);
        let call = match prepared {
            Ok(call) => call,
            Err(message) => return report(&self.shared, message),
        };
        let body = call.body.as_ref().map_or(0, Bytes::len);
        // `hold` would count it as all the room there is, and no more.
        if body > MAX_PENDING_KIB as usize * 1024 {
            return report(&self.shared, too_large(self.callback()));
        }
        let Some(_held) = self.live.callbacks.hold(call.url.len() + body) else {
            return report(&self.shared, not_sent(self.callback()));
        };
        sleep(self.latency).await;
        let sent = Instant::now();
        let answered = match self.live.callbacks.client() {
            Ok(client) => {
                let exchanged = timeout(TIME_LIMIT, exchange(client, &call)).await;
                exchanged.unwrap_or_else(|_elapsed| {
                    let seconds = TIME_LIMIT.as_secs();
                    Err(format!("no answer within {seconds} seconds"))
                })
            }
            Err(error) => Err(error),
        };
        self.record(call, sent.elapsed(), answered);
    }

    fn failure(&self, problem: &dyn Display) -> String {
        let name = &self.callback().name;
        format!("Error while executing callback: {problem} (callback `{name}`)")
    }

    /// The URL, headers and body, their Templates rendered. A failure is what to report.
    async fn prepare(&self, request: &RequestData) -> Result<Call, String> {
        let callback = self.callback();
        let failed = |problem: &dyn Display| self.failure(&problem);
        let method = callback.method.as_str().to_ascii_uppercase();
        let method = Method::from_bytes(method.as_bytes()).map_err(|error| failed(&error))?;
        let url = self
            .render(&callback.uri, request)
            .map_err(|error| failed(&error))?;
        let url = if url.starts_with('/') {
            self.own_url(&url)
        } else {
            url.into_owned()
        };
        let mut headers = HeaderMap::new();
        set_headers(&mut headers, &callback.headers, &|value| {
            self.shared.parse_header(value, request)
        });
        let body = self.body(request, &mut headers).await?;
        // Only these methods have a body in Mockoon.
        let has_body = [Method::POST, Method::PUT, Method::PATCH].contains(&method);
        let (body, shown) = match body {
            _ if !has_body => (None, None),
            Sent::Form(form) => {
                let (content_type, body) = multipart(&form);
                headers.entry(header::CONTENT_TYPE).or_insert(content_type);
                let shown = format!("<buffer of {}>", callback.file_path);
                (Some(body), Some(shown.into()))
            }
            Sent::As(body) => {
                let text = HeaderValue::from_static("text/plain;charset=UTF-8");
                headers.entry(header::CONTENT_TYPE).or_insert(text);
                (Some(body.clone()), Some(body))
            }
        };
        if let Some(body) = &body {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
        }
        // What Mockoon's `fetch` adds, and our name for its.
        for (name, value) in [
            (header::ACCEPT, "*/*"),
            (header::ACCEPT_LANGUAGE, "*"),
            (header::CONNECTION, "keep-alive"),
            (HeaderName::from_static("sec-fetch-mode"), "cors"),
            (header::USER_AGENT, "mockaw"),
        ] {
            headers
                .entry(name)
                .or_insert(HeaderValue::from_static(value));
        }
        headers.insert(DEPTH_HEADER, HeaderValue::from(self.depth));
        Ok(Call {
            method,
            url,
            headers,
            body,
            shown,
        })
    }

    fn render<'a>(&self, source: &'a str, request: &RequestData) -> Result<Cow<'a, str>, String> {
        // `status` exists, as in Mockoon, but the answer is already made.
        let scope = Scope {
            request: Some(request),
            response: true,
        };
        let rendered = self.shared.templates.render(source, scope).text;
        rendered.map_err(|error| error.to_string())
    }

    /// Where a URL that starts with `/` leads: this server, or the public base URL.
    fn own_url(&self, path: &str) -> String {
        let base = self.live.options.public_base_url.clone();
        let base = base.unwrap_or_else(|| {
            let scheme = if self.shared.environment.tls_options.enabled {
                "https"
            } else {
                "http"
            };
            format!("{scheme}://{}", reachable(self.live.address))
        });
        let prefix = self.shared.environment.endpoint_prefix.trim_matches('/');
        if prefix.is_empty() {
            format!("{base}{path}")
        } else {
            format!("{base}/{prefix}{path}")
        }
    }

    /// The body as the Callback describes it. `headers` may get the file's content type.
    async fn body(&self, request: &RequestData, headers: &mut HeaderMap) -> Result<Sent, String> {
        let callback = self.callback();
        let templated = |source: &str| {
            if !self.templating {
                return Ok(Sent::As(Bytes::copy_from_slice(source.as_bytes())));
            }
            let text = self.render(source, request);
            let text = text.map_err(|error| self.failure(&error))?;
            Ok(Sent::As(Bytes::from(text.into_owned())))
        };
        match callback.body_type {
            BodyType::DataBucket if !callback.data_bucket_id.is_empty() => {
                let bucket = self
                    .shared
                    .templates
                    .data_bucket(&callback.data_bucket_id, request);
                let Some(content) = bucket.and_then(|bucket| bucket.content()) else {
                    // Without the Data Bucket, the body is sent as written.
                    return Ok(Sent::As(Bytes::copy_from_slice(callback.body.as_bytes())));
                };
                let text = body_text(&content.value).map_err(|error| self.failure(&error))?;
                Ok(Sent::As(Bytes::from(text.into_owned())))
            }
            BodyType::File if !callback.file_path.is_empty() => {
                // Never closed.
                let _reading = self.live.callbacks.reading.acquire().await;
                let (content, mime) = file::read(&self.shared, &callback.file_path, request)
                    .await
                    .map_err(|problem| {
                        format!(
                            "Error while attaching file to callback request: {problem} \
                             (callback `{}`)",
                            callback.name
                        )
                    })?;
                if !callback.send_file_as_body {
                    return Ok(Sent::Form(content.into()));
                }
                if let Some(mime) = mime.and_then(|mime| HeaderValue::from_str(mime).ok()) {
                    headers.entry(header::CONTENT_TYPE).or_insert(mime);
                }
                if self.templating && mime.is_some_and(file::is_templated) {
                    templated(&String::from_utf8_lossy(&content))
                } else {
                    Ok(Sent::As(content.into()))
                }
            }
            _ => templated(&callback.body),
        }
    }

    /// Keeps the Transaction and tells the owner.
    fn record(&self, call: Call, duration: Duration, answered: Result<Answer, String>) {
        let callback = self.callback();
        let url = redacted(&call.url);
        let (status, headers, body, length) = match answered {
            Ok(answer) => {
                let status = answer.status.as_u16();
                (status, answer.headers, answer.body, answer.length)
            }
            Err(error) => {
                report(&self.shared, self.failure(&error));
                let length = error.len();
                (0, HeaderMap::new(), Bytes::from(error), length)
            }
        };
        let encoding = headers.get(header::CONTENT_ENCODING).cloned();
        let query = url.split_once('?').map_or("", |(_, query)| query);
        let query = query.split('#').next().unwrap_or("").to_owned();
        let shown = call.shown;
        let transaction = Arc::new(Transaction {
            uuid: transaction::new_uuid(),
            time: SystemTime::now(),
            duration,
            method: call.method.as_str().to_owned(),
            path: url.into_owned(),
            query,
            request_headers: Headers::new(&call.headers),
            request_body: shown.map(|shown| {
                let length = shown.len();
                transaction::Body::new(shown, Some(length), None)
            }),
            status,
            response_headers: Headers::new(&headers),
            response_body: Some(transaction::Body::new(body, Some(length), encoding)),
            route: None,
            proxied: false,
            callback: Some(callback.name.clone()),
        });
        if self.live.options.keep_callbacks {
            self.live.transactions.push(Arc::clone(&transaction));
        }
        self.shared.report(Event::Transaction(transaction));
    }
}

/// The body of a Callback: the bytes, or a file to put into a form.
enum Sent {
    As(Bytes),
    Form(Bytes),
}

/// An address to connect to for a server that listens on `address`.
fn reachable(address: SocketAddr) -> SocketAddr {
    let ip = match address.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    SocketAddr::new(ip, address.port())
}

/// The form `fetch` makes of one file.
fn multipart(file: &[u8]) -> (HeaderValue, Bytes) {
    let boundary = format!("----formdata-mockaw-{:016x}", fastrand::u64(..));
    let head = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"blob\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    );
    let tail = format!("\r\n--{boundary}--\r\n");
    let body = [head.as_bytes(), file, tail.as_bytes()].concat();
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let content_type = HeaderValue::from_str(&content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("multipart/form-data"));
    (content_type, body.into())
}

/// The URL without a user name or password in it.
fn redacted(url: &str) -> Cow<'_, str> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return Cow::Borrowed(url);
    };
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => Cow::Owned(format!("{scheme}://[REDACTED]{}", &rest[at..])),
        None => Cow::Borrowed(url),
    }
}

/// The URL as `fetch` would request it: what may not stand in one is percent-encoded.
fn target(url: &str) -> Result<Uri, String> {
    let cleaned: String = url
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let sent = cleaned.split('#').next().unwrap_or("");
    let uri = encode_url(sent).parse::<Uri>().ok();
    let uri = uri.filter(|uri| matches!(uri.scheme_str(), Some("http" | "https")));
    let Some(uri) = uri else {
        return Err(format!("Invalid URL: {}", redacted(url)));
    };
    if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
        return Err(format!(
            "Request cannot be constructed from a URL that includes credentials: {}",
            redacted(url)
        ));
    }
    Ok(uri)
}

/// The path and query that a Callback to `url` asks for, unless it has no path or cannot be sent.
pub fn callback_path(url: &str) -> Option<String> {
    let uri = target(url).ok().filter(|uri| uri.path() != "/")?;
    uri.path_and_query().map(ToString::to_string)
}

/// Sends the request and follows redirects, as Node's `fetch` does.
async fn exchange(client: &HttpClient<Full<Bytes>>, call: &Call) -> Result<Answer, String> {
    let mut uri = target(&call.url)?;
    let mut method = call.method.clone();
    let mut headers = call.headers.clone();
    let mut body = call.body.clone();
    for _ in 0..=MAX_REDIRECTS {
        let mut request = Request::new(Full::new(body.clone().unwrap_or_default()));
        *request.method_mut() = method.clone();
        *request.uri_mut() = uri.clone();
        *request.headers_mut() = headers.clone();
        let response = client.request(request).await;
        let response = response.map_err(|error| causes(&error))?;
        let status = response.status();
        let Some(next) = redirected(&uri, status, response.headers()) else {
            return answer(status, response.into_parts()).await;
        };
        // These answers turn the request into one that only reads.
        let to_get = match status {
            StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND => method == Method::POST,
            StatusCode::SEE_OTHER => method != Method::GET && method != Method::HEAD,
            _ => false,
        };
        if to_get {
            method = Method::GET;
            body = None;
            headers.remove(header::CONTENT_TYPE);
            headers.remove(header::CONTENT_LENGTH);
        }
        if next.scheme() != uri.scheme() || next.authority() != uri.authority() {
            // Secrets stay with the server they were meant for.
            for secret in [header::AUTHORIZATION, header::COOKIE, header::HOST] {
                headers.remove(secret);
            }
        }
        uri = next;
    }
    Err("redirect count exceeded".to_owned())
}

/// Where an answer sends the request next.
fn redirected(from: &Uri, status: StatusCode, headers: &HeaderMap) -> Option<Uri> {
    if ![301, 302, 303, 307, 308].contains(&status.as_u16()) {
        return None;
    }
    let location = headers.get(header::LOCATION)?.to_str().ok()?;
    target(&resolve_url(&from.to_string(), location)?).ok()
}

/// Reads the answer to its end, keeping only the start.
async fn answer(
    status: StatusCode,
    (parts, mut incoming): (hyper::http::response::Parts, Incoming),
) -> Result<Answer, String> {
    let mut body = Vec::new();
    let mut length = 0;
    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(|error| causes(&error))?;
        if let Some(data) = frame.data_ref() {
            length += data.len();
            let room = (MAX_STORED_BODY + 1).saturating_sub(body.len());
            body.extend_from_slice(&data[..data.len().min(room)]);
        }
    }
    Ok(Answer {
        status,
        headers: parts.headers,
        body: body.into(),
        length,
    })
}
