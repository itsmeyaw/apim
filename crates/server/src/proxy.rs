//! Proxy Mode: requests that match no Route go to another server.
//!
//! Header changes and prefix removal follow Mockoon, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use http_body_util::BodyExt as _;
use http_body_util::combinators::BoxBody;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::http::request::Parts;
use hyper::http::uri::{Authority, Scheme};
use hyper::{Request, StatusCode, Uri};
use mockaw_core::{Environment, Header};
use tokio::sync::oneshot;

use crate::client::{HttpClient, causes, proxy_client};
use crate::events::{Event, Events};
use crate::request::{BodyError, dedup_slashes};
use crate::response::{self, BoxError, Response};

pub(crate) struct Proxy {
    /// As configured but [without its credentials](without_credentials), for messages.
    host: String,
    /// Whether `host` had credentials to leave out.
    redacted: bool,
    scheme: Scheme,
    authority: Authority,
    /// The path of the target URL. Every forwarded path starts with it.
    base: String,
    /// The Environment's prefix, when it is to be taken off the path.
    prefix: Option<String>,
    client: HttpClient<BoxBody<Bytes, BoxError>>,
    events: Events,
}

impl Proxy {
    /// `None` when the Environment does not forward. A host that cannot be used is reported.
    pub(crate) fn new(
        environment: &Environment,
        verify_tls: bool,
        events: &Events,
    ) -> io::Result<Option<Self>> {
        let host = environment.proxy_host.trim();
        if !environment.proxy_mode || host.is_empty() {
            return Ok(None);
        }
        let target = host.parse::<Uri>().ok().and_then(|url| {
            let scheme = url.scheme().cloned()?;
            let known = scheme == Scheme::HTTP || scheme == Scheme::HTTPS;
            let authority = url.authority().cloned()?;
            known.then(|| (scheme, authority, url.path().to_owned()))
        });
        let shown = without_credentials(host);
        let Some((scheme, authority, base)) = target else {
            events(Event::Error {
                message: format!("Proxy Mode is off: {shown} is not an http or https URL"),
                route: None,
            });
            return Ok(None);
        };
        let prefix = environment.endpoint_prefix.trim_matches('/');
        let remove = environment.proxy_remove_prefix && !prefix.is_empty();
        Ok(Some(Self {
            redacted: matches!(shown, Cow::Owned(_)),
            host: shown.into_owned(),
            scheme,
            authority,
            base,
            prefix: remove.then(|| format!("/{prefix}")),
            client: proxy_client(verify_tls)?,
            events: events.clone(),
        }))
    }

    /// The path and query to ask the target for.
    fn target_path(&self, url: &Uri) -> String {
        let path = dedup_slashes(url.path());
        let rest = self
            .prefix
            .as_deref()
            .and_then(|prefix| path.strip_prefix(prefix))
            // Only whole segments: `/apiary` does not start with `/api`.
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
            .unwrap_or(&path);
        let mut target = if rest.is_empty() {
            self.base.clone()
        } else {
            format!("{}{rest}", self.base.trim_end_matches('/'))
        };
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        target
    }

    /// Sends the request on and streams the target's answer back, with the Environment's headers
    /// under the target's own.
    pub(crate) async fn forward<'a, B>(
        &self,
        environment: &'a Environment,
        head: &Parts,
        body: B,
        parse: impl Fn(&'a str) -> Cow<'a, str>,
    ) -> Response
    where
        B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
        B::Error: Into<BoxError>,
    {
        let path = self.target_path(&head.uri);
        let failure = self.failure(&head.uri, &path);
        let mut headers = HeaderMap::new();
        response::add_headers(&mut headers, &environment.headers, &parse);
        let (body, unsent) = lend(body);
        let request = self.request(head, path, body);
        let answered = match request {
            Ok(mut request) => {
                let headers = request.headers_mut();
                set_headers(headers, &environment.proxy_req_headers, &parse);
                self.client.request(request).await.map_err(BoxError::from)
            }
            Err(error) => Err(error),
        };
        let response = match answered {
            Ok(response) => response,
            Err(error) => {
                if let Some(refused) = body_error(error.as_ref()) {
                    return response::refuse(refused);
                }
                // A client that is still sending would lose an answer given now.
                if let Ok(mut rest) = unsent.await {
                    while let Some(Ok(_)) = rest.frame().await {}
                }
                let message = failure + &causes(error.as_ref());
                (self.events)(Event::Error {
                    message: message.clone(),
                    route: None,
                });
                return response::text(StatusCode::GATEWAY_TIMEOUT, headers, &message);
            }
        };
        let (mut parts, body) = response.into_parts();
        remove_hop_by_hop(&mut parts.headers);
        set_headers(&mut parts.headers, &environment.proxy_res_headers, &parse);
        clean_cookies(&mut parts.headers, environment.tls_options.enabled);
        // The body is the target's, and so is its length.
        headers.remove(header::CONTENT_LENGTH);
        headers.remove(header::TRANSFER_ENCODING);
        // Replaces the Environment's headers of the same name.
        headers.extend(parts.headers);

        let events = self.events.clone();
        let body = body.map_err(move |error| {
            events(Event::Error {
                message: failure.clone() + &causes(&error),
                route: None,
            });
            BoxError::from(error)
        });
        let mut response = hyper::Response::new(body.boxed());
        *response.status_mut() = parts.status;
        *response.headers_mut() = headers;
        // Holds the target's reason phrase.
        *response.extensions_mut() = parts.extensions;
        response
    }

    /// How the message about a request that could not be forwarded starts.
    fn failure(&self, asked: &Uri, path: &str) -> String {
        // The target's path starts with the URL's, which may hold the end of a password that is
        // not escaped: a URL with credentials is followed by the path asked for.
        let named = if self.redacted {
            asked.path_and_query().map_or("", |asked| asked.as_str())
        } else {
            path
        };
        format!(
            "An error occurred while trying to proxy to {} {named}: ",
            self.host
        )
    }

    fn request<B>(
        &self,
        head: &Parts,
        path: String,
        body: B,
    ) -> Result<Request<BoxBody<Bytes, BoxError>>, BoxError>
    where
        B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
        B::Error: Into<BoxError>,
    {
        let url = Uri::builder()
            .scheme(self.scheme.clone())
            .authority(self.authority.clone())
            .path_and_query(path)
            .build()?;
        let mut headers = head.headers.clone();
        remove_hop_by_hop(&mut headers);
        // The client names the target's host, and `100 Continue` is answered here.
        headers.remove(header::HOST);
        headers.remove(header::EXPECT);
        if head.headers.contains_key(header::TRANSFER_ENCODING) {
            // A length beside chunks would let the target read a second request out of the body.
            headers.remove(header::CONTENT_LENGTH);
            if body.size_hint().exact().is_none() {
                // Without this a body of a GET or HEAD request is not sent.
                let chunked = HeaderValue::from_static("chunked");
                headers.insert(header::TRANSFER_ENCODING, chunked);
            }
        }
        let mut request = Request::new(body.map_err(Into::into).boxed());
        *request.method_mut() = head.method.clone();
        *request.uri_mut() = url;
        *request.headers_mut() = headers;
        Ok(request)
    }
}

/// A `proxyHost` as it may be shown: without the user name and password in it.
///
/// Everything up to the last `@` goes, and not only what a URL parser takes for them, as a password
/// that is not escaped may hold `/`, `?`, `#` or `@`, and the scheme may be missing.
pub fn without_credentials(url: &str) -> Cow<'_, str> {
    let start = url.find("://").map_or(0, |at| at + 3);
    match url.rfind('@').filter(|&at| at >= start) {
        Some(at) => Cow::Owned(format!("{}[REDACTED]{}", &url[..start], &url[at..])),
        None => Cow::Borrowed(url),
    }
}

/// A body lent to the client, which gives it back when it drops it.
struct Lent<B> {
    body: Option<B>,
    back: Option<oneshot::Sender<B>>,
}

fn lend<B>(body: B) -> (Lent<B>, oneshot::Receiver<B>) {
    let (back, returned) = oneshot::channel();
    let lent = Lent {
        body: Some(body),
        back: Some(back),
    };
    (lent, returned)
}

impl<B: Body + Unpin> Body for Lent<B> {
    type Data = B::Data;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<B::Data>, B::Error>>> {
        match &mut self.body {
            Some(body) => Pin::new(body).poll_frame(context),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.body.as_ref().is_none_or(Body::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.body
            .as_ref()
            .map_or_else(SizeHint::default, Body::size_hint)
    }
}

impl<B> Drop for Lent<B> {
    fn drop(&mut self) {
        if let (Some(back), Some(body)) = (self.back.take(), self.body.take()) {
            // Nobody waits for it once an answer is on its way.
            drop(back.send(body));
        }
    }
}

/// The failure of the client's own body, if that is why the request failed.
fn body_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a BodyError> {
    std::iter::successors(Some(error), |error| (*error).source())
        .find_map(|error| error.downcast_ref())
}

/// Removes the headers that belong to one connection (RFC 9110, section 7.6.1).
fn remove_hop_by_hop(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| name.trim().parse().ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

/// Adds the Environment's proxy headers, their Templates rendered. Each replaces an earlier one,
/// except `Set-Cookie`. The framing of a body is not theirs to change.
pub(crate) fn set_headers<'a>(
    headers: &mut HeaderMap,
    added: &'a [Header],
    parse: &impl Fn(&'a str) -> Cow<'a, str>,
) {
    let added = added.iter();
    for (name, value) in added.filter_map(|added| response::header(added, parse)) {
        if name == header::SET_COOKIE {
            headers.append(name, value);
        } else if name != header::CONTENT_LENGTH && name != header::TRANSFER_ENCODING {
            headers.insert(name, value);
        }
    }
}

/// Cookies must work on this server's address: any `Domain` is removed, and `Secure` too unless
/// this server uses TLS.
fn clean_cookies(headers: &mut HeaderMap, tls: bool) {
    let header::Entry::Occupied(mut cookies) = headers.entry(header::SET_COOKIE) else {
        return;
    };
    for cookie in cookies.iter_mut() {
        let attributes = cookie.as_bytes().split(|&byte| byte == b';');
        let kept: Vec<&[u8]> = attributes
            .enumerate()
            .filter(|&(index, attribute)| {
                let attribute = attribute.trim_ascii();
                let domain = attribute
                    .split_at_checked(7)
                    .is_some_and(|(name, _)| name.eq_ignore_ascii_case(b"domain="));
                let secure = !tls && attribute.eq_ignore_ascii_case(b"secure");
                index == 0 || !(domain || secure)
            })
            .map(|(_, attribute)| attribute)
            .collect();
        if let Ok(cleaned) = HeaderValue::from_bytes(&kept.join(&b';')) {
            *cookie = cleaned;
        }
    }
}
