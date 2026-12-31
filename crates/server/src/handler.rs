//! From one request to its answer, in the order of Mockoon's middleware.

use std::borrow::Cow;
use std::convert::Infallible;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use http_body_util::Full;
use hyper::body::{Body, Bytes};
use hyper::header::HeaderValue;
use hyper::http::request::Parts;
use hyper::{HeaderMap, Method, Request, StatusCode};
use mockaw_core::{BodyType, Environment, RouteResponse};
use tokio::time::sleep;

use crate::admin;
use crate::callback::{self, Triggered};
use crate::cors;
use crate::crud;
use crate::data_bucket::{Bucket, body_text};
use crate::events::{Event, Events, RouteRef};
use crate::file::{self, FileAccess, Unserved};
use crate::proxy::Proxy;
use crate::record::{Copied, Tee, record};
use crate::request::{dedup_slashes, read_body, streamed_body, undecodable_segment};
use crate::request_data::RequestData;
use crate::response::{self, AS_WRITTEN, BoxError, Response};
use crate::routing::{Compiled, Hit, Routes};
use crate::rules::{Counters, Looked};
use crate::server::{Live, Options};
use crate::template::{Rendered, Scope, Templates};
use crate::transaction::{Matched, Transaction};
use crate::websocket;

/// What a header whose Template fails is given instead, as in Mockoon.
const HEADER_ERROR: &str = "-- Header parsing error, see logs for more details --";

/// What every request of one Mock Server reads.
pub(crate) struct Shared {
    pub(crate) environment: Environment,
    pub(crate) routes: Routes,
    pub(crate) disabled_routes: Vec<String>,
    pub(crate) templates: Templates,
    pub(crate) files: FileAccess,
    random_latency: bool,
    route_metadata_headers: bool,
    max_request_body_size: u64,
    proxy: Option<Proxy>,
    events: Events,
}

impl Shared {
    pub(crate) fn new(
        environment: Environment,
        options: &Options,
        counters: &Counters,
        templates: Templates,
        events: Events,
    ) -> io::Result<Self> {
        let proxy = Proxy::new(&environment, options.proxy_verify_tls, &events)?;
        let disabled = &options.disabled_routes;
        let routes = Routes::new(&environment, disabled, counters, |event| {
            events(event);
        });
        Ok(Self {
            environment,
            routes,
            disabled_routes: options.disabled_routes.clone(),
            templates,
            files: FileAccess {
                folder: options.folder.clone(),
                allowed: options.allowed_folders.clone(),
            },
            random_latency: options.random_latency,
            route_metadata_headers: options.route_metadata_headers,
            max_request_body_size: options.max_request_body_size,
            proxy,
            events,
        })
    }

    pub(crate) fn report(&self, event: Event) {
        (self.events)(event);
    }

    pub(crate) fn report_route(&self, route: &Compiled, message: String) {
        self.report(Event::Error {
            message,
            route: Some(RouteRef {
                uuid: route.uuid().to_owned(),
                path: route.path().to_owned(),
            }),
        });
    }

    /// The proxy, if it takes this request: no Route does, and nothing else answers it here.
    fn forwarding(&self, method: &Method, path: &str) -> Option<&Proxy> {
        let proxy = self.proxy.as_ref()?;
        let path = dedup_slashes(path);
        // Node does not forward `CONNECT`.
        let own = method == Method::CONNECT
            || (self.environment.cors && method == Method::OPTIONS)
            || undecodable_segment(&path).is_some()
            || self
                .routes
                .matching(method.as_str(), &path)
                .next()
                .is_some();
        (!own).then_some(proxy)
    }

    /// A header's value with its Template rendered. A failure is reported and said in its place.
    pub(crate) fn parse_header<'a>(&self, value: &'a str, request: &RequestData) -> Cow<'a, str> {
        let scope = Scope {
            request: Some(request),
            response: false,
        };
        match self.templates.render(value, scope).text {
            Ok(text) => text,
            Err(error) => {
                self.report(Event::Error {
                    message: format!("Header parsing error: {error}"),
                    route: None,
                });
                Cow::Borrowed(HEADER_ERROR)
            }
        }
    }

    /// A Response's body, its Template rendered unless the Response says not to.
    fn render_body<'a>(&self, response: &'a RouteResponse, request: &RequestData) -> Rendered<'a> {
        if response.disable_templating {
            return Rendered {
                text: Ok(Cow::Borrowed(&response.body)),
                status: None,
            };
        }
        let scope = Scope {
            request: Some(request),
            response: true,
        };
        self.templates.render(&response.body, scope)
    }

    /// What a CRUD Route does with its Data Bucket: the status if the operation has one of its
    /// own, and the body. `None` if the Response is served as any other.
    fn crud(
        &self,
        hit: &Hit<'_>,
        (number, chosen): (usize, &RouteResponse),
        request: &RequestData,
        headers: &mut HeaderMap,
    ) -> Option<Result<CrudAnswer, (StatusCode, String)>> {
        let operation = hit.operation?;
        let bucket = data_bucket_of(&self.templates, chosen, request)?;
        response::set_content_type(headers, "application/json");
        let call = crud::Call {
            templates: &self.templates,
            request,
            bucket: &bucket,
            key: hit.route.crud_key(),
            id_template: hit.id_template(number),
        };
        let answer = call.answer(operation);
        if let Some((total, filtered)) = answer.counts {
            headers.insert("x-total-count", HeaderValue::from(total));
            headers.insert("x-filtered-count", HeaderValue::from(filtered));
        }
        Some(match body_text(&answer.body) {
            Ok(body) => Ok((answer.status, Cow::Owned(body.into_owned()))),
            Err(error) => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                unservable(&error.to_string()),
            )),
        })
    }

    async fn wait(&self, latency: u64) {
        let latency = if self.random_latency {
            fastrand::u64(0..=latency)
        } else {
            latency
        };
        if latency > 0 {
            sleep(Duration::from_millis(latency)).await;
        }
    }
}

/// `socket` is given the WebSocket connection that the answer opens, if it does.
pub(crate) async fn handle<B>(
    live: Arc<Live>,
    peer: IpAddr,
    socket: websocket::Slot,
    request: Request<B>,
) -> Result<Response, Infallible>
where
    B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    let started = Instant::now();
    // Before the state is taken, so that a reset in between counts.
    let resets = live.transactions.resets();
    let shared = live.current();
    // Without a WebSocket Route an upgrade request is answered as any other.
    if shared.routes.has_web_sockets() && websocket::requested(request.headers()) {
        return Ok(websocket::accept(&live, &shared, peer, request, &socket));
    }
    let (head, body) = request.into_parts();
    let limit = shared.max_request_body_size;
    let path = head.uri.path();
    // What the Admin API answers or protects never leaves this server.
    let own = live.options.admin_api.is_some() && admin::under(path);
    // A forwarded body is streamed; a Route is given the whole of it.
    let (response, head, sent, proxied) =
        match shared.forwarding(&head.method, path).filter(|_| !own) {
            Some(proxy) => match streamed_body(body, limit) {
                Ok(body) => {
                    let (body, sent) = Tee::new(body);
                    let data = RequestData::new(head, Bytes::new(), peer);
                    let response = forward(&shared, proxy, &data, body).await;
                    (response, data.head, Some(sent), true)
                }
                Err(error) => (response::refuse(&error), head, None, false),
            },
            None => match read_body(body, limit).await {
                Ok(body) => {
                    let sent = Copied::whole(&body);
                    let mut data = RequestData::new(head, body, peer);
                    let (response, proxied) = serve(&live, &shared, &mut data, own).await;
                    (response, data.head, Some(sent), proxied)
                }
                Err(error) => (response::refuse(&error), head, None, false),
            },
        };
    // Mockoon records nothing under the Admin API's path, even with the API disabled.
    if head.uri.path().starts_with(admin::PREFIX) {
        return Ok(response);
    }
    let (mut transaction, response) = Transaction::new(&head, response, proxied);
    transaction.duration = started.elapsed();
    Ok(record(live, shared, resets, transaction, sent, response))
}

/// Answers a request that was read in full, and says whether it was forwarded after all.
async fn serve(
    live: &Arc<Live>,
    shared: &Arc<Shared>,
    request: &mut RequestData,
    own: bool,
) -> (Response, bool) {
    // Node does not forward `CONNECT`.
    let forwards = !own && request.head.method != Method::CONNECT;
    let proxy = shared.proxy.as_ref().filter(|_| forwards);
    let answered = match admin::answer(live, request) {
        Some(response) => Some(response),
        None => answer(live, shared, proxy.is_some(), request).await,
    };
    if let Some(error) = request.body_error() {
        shared.report(Event::Error {
            message: format!(
                "Error while trying to parse request body with compatible Content-Type (JSON, \
                 XML, form-data): {error}"
            ),
            route: None,
        });
    }
    match (answered, proxy) {
        (Some(mut response), _) => {
            if let Some(triggered) = response.extensions_mut().remove::<Triggered>() {
                callback::send(live, shared, &triggered, request);
            }
            (response, false)
        }
        // The `FALLBACK` Routes it matched passed it on.
        (None, Some(proxy)) => {
            let parse = |value| shared.parse_header(value, request);
            let (environment, head) = (&shared.environment, &request.head);
            let body = Full::new(request.bytes());
            (proxy.forward(environment, head, body, parse).await, true)
        }
        (None, None) => (not_found(&request.head, HeaderMap::new()), false),
    }
}

async fn forward<B>(shared: &Shared, proxy: &Proxy, request: &RequestData, body: B) -> Response
where
    B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    let environment = &shared.environment;
    shared.wait(environment.latency).await;
    let parse = |value| shared.parse_header(value, request);
    proxy.forward(environment, &request.head, body, parse).await
}

/// The answer of this Mock Server. `None` if it has none and Proxy Mode takes the request.
async fn answer(
    live: &Arc<Live>,
    shared: &Shared,
    forwards: bool,
    request: &mut RequestData,
) -> Option<Response> {
    let environment = &shared.environment;
    shared.wait(environment.latency).await;
    let (method, uri) = (request.head.method.clone(), request.head.uri.clone());
    let path = dedup_slashes(uri.path());
    let mut headers = HeaderMap::new();
    response::add_headers(&mut headers, &environment.headers, |value| {
        shared.parse_header(value, request)
    });

    if let Some(segment) = undecodable_segment(&path) {
        let message = format!("Failed to decode param '{segment}'");
        let status = StatusCode::INTERNAL_SERVER_ERROR;
        return Some(response::text(status, headers, &message));
    }
    for hit in shared.routes.matching(method.as_str(), &path) {
        request.set_params(hit.template_params(&path));
        match choose(shared, hit.route, request) {
            Ok(Some(chosen)) => {
                return Some(serve_route((live, shared), hit, chosen, headers, request).await);
            }
            Ok(None) => {}
            Err(message) => {
                shared.report_route(hit.route, message.clone());
                let status = StatusCode::INTERNAL_SERVER_ERROR;
                return Some(response::text(status, headers, &message));
            }
        }
    }
    if environment.cors && method == Method::OPTIONS {
        return Some(cors::preflight(headers, &environment.headers, |value| {
            shared.parse_header(value, request)
        }));
    }
    (!forwards).then(|| not_found(&request.head, headers))
}

fn not_found(head: &Parts, headers: HeaderMap) -> Response {
    response::not_found(headers, head.method.as_str(), head.uri.path())
}

/// The Response of a Route for this request and its number, if the Route takes it.
fn choose<'a>(
    shared: &Shared,
    route: &'a Compiled,
    request: &RequestData,
) -> Result<Option<(usize, &'a RouteResponse)>, String> {
    let report = |why: &str| {
        shared.report_route(route, format!("A Rule was not fulfilled: {why}"));
    };
    route.choose(&Looked {
        templates: &shared.templates,
        request,
        report: &report,
    })
}

async fn serve_route(
    (live, shared): (&Arc<Live>, &Shared),
    hit: Hit<'_>,
    (number, chosen): (usize, &RouteResponse),
    mut headers: HeaderMap,
    request: &RequestData,
) -> Response {
    let route = hit.route;
    shared.wait(chosen.latency).await;
    // Only an inline body is sent as written here; a file is sent as it is anyway.
    let written = add_response_headers(shared, chosen, request, &mut headers)
        && chosen.body_type == BodyType::Inline;
    if shared.route_metadata_headers {
        response::add_route_metadata(&mut headers, route.uuid(), number, &chosen.uuid);
    }
    let matched = |mut response: Response| {
        response.extensions_mut().insert(Matched {
            route_uuid: route.uuid().to_owned(),
            response_uuid: chosen.uuid.clone(),
            path: route.path().to_owned(),
            params: hit.params(&dedup_slashes(request.head.uri.path())),
        });
        response
    };
    let answered = match response::status(chosen.status_code) {
        None => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            unservable(&format!("status {} cannot be sent", chosen.status_code)),
        )),
        // The Response of a streaming Route gives the head; its body follows in chunks.
        Some(status) if hit.operation.is_none() && route.route().streaming_mode.is_some() => {
            let body = websocket::streaming_body(live, route, request);
            Ok(response::streamed(
                status,
                std::mem::take(&mut headers),
                body,
            ))
        }
        // A file Response without a path gives its inline body, as in Mockoon.
        Some(status) if chosen.body_type == BodyType::File && !chosen.file_path.is_empty() => {
            file::respond(shared, chosen, request, status, &mut headers).await
        }
        Some(status) => shared
            .crud(&hit, (number, chosen), request, &mut headers)
            .map_or_else(
                || inline(shared, chosen, request, status),
                |answer| answer.map(|(own, body)| (own.unwrap_or(status), body)),
            )
            .map(|(status, body)| {
                let headers = std::mem::take(&mut headers);
                send_body(written, &request.head.method, status, headers, &body)
            }),
    };
    let (status, message) = match answered {
        Ok(mut response) => {
            let served = response.extensions().get::<Unserved>().is_none();
            if served && !chosen.callbacks.is_empty() {
                response.extensions_mut().insert(Triggered {
                    invocations: chosen.callbacks.clone(),
                    templating: !chosen.disable_templating,
                });
            }
            return matched(response);
        }
        Err(failed) => failed,
    };
    shared.report_route(route, message.clone());
    matched(response::text(status, headers, &message))
}

fn send_body(
    written: bool,
    method: &Method,
    status: StatusCode,
    headers: HeaderMap,
    body: &str,
) -> Response {
    if written {
        response::written(status, headers, body, method == Method::HEAD)
    } else {
        response::send(status, headers, body)
    }
}

/// Adds the headers of a Response. Returns whether it is sent exactly as written: templating has to
/// be off too, so that switching it on gives the usual Response again.
fn add_response_headers(
    shared: &Shared,
    chosen: &RouteResponse,
    request: &RequestData,
    headers: &mut HeaderMap,
) -> bool {
    let marked = chosen.extra.get(AS_WRITTEN);
    let written =
        chosen.disable_templating && marked.and_then(serde_json::Value::as_bool) == Some(true);
    if written {
        response::add_as_written(headers, &chosen.headers);
    } else {
        response::add_headers(headers, &chosen.headers, |value| {
            shared.parse_header(value, request)
        });
    }
    written
}

/// The status a CRUD operation sets, if any, and the body.
type CrudAnswer = (Option<StatusCode>, Cow<'static, str>);

/// The Data Bucket a Response takes its body from.
fn data_bucket_of(
    templates: &Templates,
    chosen: &RouteResponse,
    request: &RequestData,
) -> Option<Arc<Bucket>> {
    let named = chosen.body_type == BodyType::DataBucket && !chosen.data_bucket_id.is_empty();
    named
        .then(|| templates.data_bucket(&chosen.data_bucket_id, request))
        .flatten()
}

fn unservable(problem: &str) -> String {
    format!("Error while serving the content: {problem}")
}

/// The status and rendered inline body of a Response, or the status to answer with and why it
/// cannot be served.
pub(crate) fn inline<'a>(
    shared: &Shared,
    chosen: &'a RouteResponse,
    request: &RequestData,
    status: StatusCode,
) -> Result<(StatusCode, Cow<'a, str>), (StatusCode, String)> {
    let failed = |problem: &str| (StatusCode::INTERNAL_SERVER_ERROR, unservable(problem));
    if chosen.body_type == BodyType::DataBucket && !chosen.data_bucket_id.is_empty() {
        // Without the Data Bucket, the body is sent as written.
        let content =
            data_bucket_of(&shared.templates, chosen, request).and_then(|bucket| bucket.content());
        let Some(content) = content else {
            return Ok((status, Cow::Borrowed(&chosen.body)));
        };
        let body = body_text(&content.value).map_err(|error| failed(&error.to_string()))?;
        return Ok((status, Cow::Owned(body.into_owned())));
    }
    let rendered = shared.render_body(chosen, request);
    let status = match rendered.status {
        Some(code) => response::status(code)
            .ok_or_else(|| failed(&format!("status {code} cannot be sent")))?,
        None => status,
    };
    // A Template that fails is answered with the Response's status, as Mockoon does.
    match rendered.text {
        Ok(body) => Ok((status, body)),
        Err(error) => Err((status, unservable(&error.to_string()))),
    }
}
