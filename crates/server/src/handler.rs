//! From one request to its answer.

use std::borrow::Cow;
use std::convert::Infallible;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::{Body, Bytes};
use hyper::header::HeaderValue;
use hyper::{HeaderMap, Method, Request, StatusCode};
use mockaw_core::{BodyType, Environment, RouteResponse};
use tokio::time::sleep;

use crate::admin;
use crate::answerer::{Answerer, Otherwise, decide};
use crate::callback::{self, Triggered};
use crate::content::{Content, Contents, unservable};
use crate::cors;
use crate::crud;
use crate::data_bucket::body_text;
use crate::events::{Event, Events, RouteRef};
use crate::file::{self, FileAccess};
use crate::proxy::Proxy;
use crate::record::{Copied, Recorder, Tee, unrecorded};
use crate::request::{dedup_slashes, read_body, streamed_body};
use crate::request_data::RequestData;
use crate::response::{self, BoxError, Outgoing, Response};
use crate::routing::{Compiled, Hit, Routes};
use crate::rules::{Counters, Looked};
use crate::server::{Live, Options};
use crate::template::{Scope, Templates};
use crate::transaction::Matched;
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
    pub(crate) proxy: Option<Proxy>,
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

    /// What Responses and Callbacks send for `request`.
    pub(crate) fn contents<'a>(&'a self, request: &'a RequestData) -> Contents<'a> {
        Contents {
            templates: &self.templates,
            files: &self.files,
            request,
        }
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
        let bucket = self.contents(request).data_bucket(chosen)?;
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
            Err(error) => Err((StatusCode::INTERNAL_SERVER_ERROR, unservable(&error))),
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
) -> Result<Outgoing, Infallible>
where
    B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    let shared = live.current();
    let recorder = Recorder::start(live, shared);
    let (live, shared) = (&recorder.live, &recorder.shared);
    // Without a WebSocket Route an upgrade request is answered as any other.
    if shared.routes.has_web_sockets() && websocket::requested(request.headers()) {
        let response = websocket::accept(live, shared, peer, request, &socket);
        return Ok(unrecorded(response));
    }
    let (head, body) = request.into_parts();
    let head = Arc::new(head);
    let limit = shared.max_request_body_size;
    // Copies, as the head moves on with the request.
    let (method, uri) = (head.method.clone(), head.uri.clone());
    let path = dedup_slashes(uri.path());
    // A forwarded body is streamed; the others are given the whole of it.
    let (response, head, sent, proxied) = match decide(live, shared, &method, &uri, &path) {
        Answerer::Otherwise(Otherwise::Proxy(proxy)) => match streamed_body(body, limit) {
            Ok(body) => {
                let (body, sent) = Tee::new(body);
                let data = RequestData::new(head, Bytes::new(), peer);
                let response = forward(shared, proxy, &data, body).await;
                (response, data.head, Some(sent), true)
            }
            Err(error) => (response::refuse(&error), head, None, false),
        },
        answerer => match read_body(body, limit).await {
            Ok(body) => {
                let sent = Copied::whole(&body);
                let mut data = RequestData::new(head, body, peer);
                let (response, proxied) = serve(live, shared, answerer, &mut data).await;
                (response, data.head, Some(sent), proxied)
            }
            Err(error) => (response::refuse(&error), head, None, false),
        },
    };
    // Mockoon records nothing under the Admin API's path, even with the API disabled. It looks at
    // the path without doubled slashes, and at the case of its letters.
    if path.starts_with(admin::PREFIX) {
        return Ok(unrecorded(response));
    }
    Ok(recorder.received(&head, sent, response, proxied))
}

/// Answers a request that was read in full, and says whether it was forwarded after all.
async fn serve<'a, H: Iterator<Item = Hit<'a>>>(
    live: &Arc<Live>,
    shared: &Arc<Shared>,
    answerer: Answerer<'a, H>,
    request: &mut RequestData,
) -> (Response, bool) {
    let (own, routes, otherwise) = match answerer {
        Answerer::AdminApi(admin_api, routes, otherwise) => {
            let own = admin::answer(live, admin_api, request);
            (own, Some(routes), otherwise)
        }
        Answerer::Routes(routes, otherwise) => (None, Some(routes), otherwise),
        Answerer::Otherwise(otherwise) => (None, None, otherwise),
    };
    let outcome = match own {
        Some(response) => Ok(response),
        None => answer((live, shared), routes, otherwise, request).await,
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
    match outcome {
        Ok(mut response) => {
            if let Some(triggered) = response.body_mut().triggered.take() {
                callback::send(live, shared, &triggered, request);
            }
            (response, false)
        }
        // The `FALLBACK` Routes it matched passed it on.
        Err(proxy) => {
            let parse = |value| shared.parse_header(value, request);
            let (environment, head) = (&shared.environment, &request.head);
            let body = Full::new(request.bytes());
            (proxy.forward(environment, head, body, parse).await, true)
        }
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

/// The answer of the first Route that takes the request, or else of who comes after them. `Err`
/// if that is Proxy Mode.
async fn answer<'a>(
    (live, shared): (&Arc<Live>, &Shared),
    routes: Option<impl Iterator<Item = Hit<'a>>>,
    otherwise: Otherwise<'a>,
    request: &mut RequestData,
) -> Result<Response, &'a Proxy> {
    let environment = &shared.environment;
    shared.wait(environment.latency).await;
    let mut headers = HeaderMap::new();
    response::add_headers(&mut headers, &environment.headers, |value| {
        shared.parse_header(value, request)
    });

    for hit in routes.into_iter().flatten() {
        request.set_params(hit.template_params());
        match choose(shared, hit.route, request) {
            Ok(Some(chosen)) => {
                return Ok(serve_route((live, shared), hit, chosen, headers, request).await);
            }
            Ok(None) => {}
            Err(message) => {
                shared.report_route(hit.route, message.clone());
                let status = StatusCode::INTERNAL_SERVER_ERROR;
                return Ok(response::text(status, headers, &message));
            }
        }
    }
    match otherwise {
        Otherwise::Undecodable(segment) => {
            let message = format!("Failed to decode param '{segment}'");
            let status = StatusCode::INTERNAL_SERVER_ERROR;
            Ok(response::text(status, headers, &message))
        }
        Otherwise::Preflight => Ok(cors::preflight(headers, &environment.headers, |value| {
            shared.parse_header(value, request)
        })),
        Otherwise::Proxy(proxy) => Err(proxy),
        Otherwise::Nobody => {
            let head = &request.head;
            let (method, path) = (head.method.as_str(), head.uri.path());
            Ok(response::not_found(headers, method, path))
        }
    }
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
        response.body_mut().route = Some(Matched {
            route_uuid: route.uuid().to_owned(),
            response_uuid: chosen.uuid.clone(),
            path: route.path().to_owned(),
            params: hit.params(),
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
        Some(status) => match shared.crud(&hit, (number, chosen), request, &mut headers) {
            Some(answer) => answer.map(|(own, body)| {
                let (status, headers) = (own.unwrap_or(status), std::mem::take(&mut headers));
                send_body(written, &request.head.method, status, headers, &body)
            }),
            None => send_content(shared, chosen, request, (status, written), &mut headers).await,
        },
    };
    let (status, message) = match answered {
        Ok(mut response) => {
            let answer = response.body_mut();
            if !answer.unserved && !chosen.callbacks.is_empty() {
                answer.triggered = Some(Triggered {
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

/// Sends what the Response holds. `Err` is the status to answer with and why.
async fn send_content(
    shared: &Shared,
    chosen: &RouteResponse,
    request: &RequestData,
    (status, written): (StatusCode, bool),
    headers: &mut HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let answer = shared.contents(request).answer(chosen).await;
    if let Some(file) = &answer.file {
        file::describe(headers, chosen, file);
    }
    let status = answer.status.unwrap_or(status);
    match answer.content {
        Ok(Content::Text(body)) => {
            let headers = std::mem::take(headers);
            Ok(send_body(
                written,
                &request.head.method,
                status,
                headers,
                &body,
            ))
        }
        Ok(Content::File(file, size)) => {
            let mime = answer.file.and_then(|file| file.mime);
            Ok(file::stream((file, size), mime, request, status, headers))
        }
        Err(message) => Err((status, message)),
    }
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

/// Adds the headers of a Response. Returns whether it is sent exactly as written.
fn add_response_headers(
    shared: &Shared,
    chosen: &RouteResponse,
    request: &RequestData,
    headers: &mut HeaderMap,
) -> bool {
    let written = response::is_as_written(chosen);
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
