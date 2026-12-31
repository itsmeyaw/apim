//! From one request to its answer, in the order of Mockoon's middleware.

use std::borrow::Cow;
use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::{Body, Bytes};
use hyper::{HeaderMap, Method, Request, StatusCode};
use mockaw_core::{BodyType, Environment, RouteResponse};
use tokio::time::sleep;

use crate::cors;
use crate::events::{Event, Events, RouteRef};
use crate::proxy::Proxy;
use crate::request::{dedup_slashes, read_body, streamed_body, undecodable_segment};
use crate::request_data::RequestData;
use crate::response::{self, BoxError, Response};
use crate::routing::{Compiled, Routes};
use crate::server::Options;
use crate::template::{Rendered, Scope, Templates};

/// What a header whose Template fails is given instead, as in Mockoon.
const HEADER_ERROR: &str = "-- Header parsing error, see logs for more details --";

/// What every request of one Mock Server reads.
pub(crate) struct Shared {
    environment: Environment,
    routes: Routes,
    templates: Templates,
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
        templates: Templates,
        proxy: Option<Proxy>,
        events: Events,
    ) -> Self {
        let routes = Routes::new(&environment, &options.disabled_routes, |event| {
            events(event);
        });
        Self {
            environment,
            routes,
            templates,
            random_latency: options.random_latency,
            route_metadata_headers: options.route_metadata_headers,
            max_request_body_size: options.max_request_body_size,
            proxy,
            events,
        }
    }

    pub(crate) fn report(&self, event: Event) {
        (self.events)(event);
    }

    /// The proxy, if it takes this request: no Route does, and nothing else answers it here.
    fn forwarding(&self, method: &Method, path: &str) -> Option<&Proxy> {
        let proxy = self.proxy.as_ref()?;
        let path = dedup_slashes(path);
        // Node does not forward `CONNECT`.
        let own = method == Method::CONNECT
            || (self.environment.cors && method == Method::OPTIONS)
            || undecodable_segment(&path).is_some()
            || self.routes.find(method.as_str(), &path).is_some();
        (!own).then_some(proxy)
    }

    /// A header's value with its Template rendered. A failure is reported and said in its place.
    fn parse_header<'a>(&self, value: &'a str, request: &RequestData) -> Cow<'a, str> {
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

pub(crate) async fn handle<B>(
    shared: Arc<Shared>,
    peer: IpAddr,
    request: Request<B>,
) -> Result<Response, Infallible>
where
    B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    let (head, body) = request.into_parts();
    let limit = shared.max_request_body_size;
    // A forwarded body is streamed; a Route is given the whole of it.
    let (response, head, proxied) = match shared.forwarding(&head.method, head.uri.path()) {
        Some(proxy) => match streamed_body(body, limit) {
            Ok(body) => {
                let data = RequestData::new(head, Bytes::new(), peer);
                let response = forward(&shared, proxy, &data, body).await;
                (response, data.head, true)
            }
            Err(error) => (response::refuse(&error), head, false),
        },
        None => match read_body(body, limit).await {
            Ok(body) => {
                let mut data = RequestData::new(head, body, peer);
                let response = answer(&shared, &mut data).await;
                if let Some(error) = data.body_error() {
                    shared.report(Event::Error {
                        message: format!(
                            "Error while trying to parse request body with compatible \
                             Content-Type (JSON, XML, form-data): {error}"
                        ),
                        route: None,
                    });
                }
                (response, data.head, false)
            }
            Err(error) => (response::refuse(&error), head, false),
        },
    };
    shared.report(Event::Request {
        method: head.method.as_str().to_owned(),
        path: head.uri.path().to_owned(),
        status: response.status().as_u16(),
        proxied,
    });
    Ok(response)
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

async fn answer(shared: &Shared, request: &mut RequestData) -> Response {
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
        return response::text(StatusCode::INTERNAL_SERVER_ERROR, headers, &message);
    }
    if let Some(route) = shared.routes.find(method.as_str(), &path) {
        request.set_params(route.params(&path));
        return serve_route(shared, route, headers, request).await;
    }
    if environment.cors && method == Method::OPTIONS {
        return cors::preflight(headers, &environment.headers, |value| {
            shared.parse_header(value, request)
        });
    }
    response::not_found(headers, method.as_str(), uri.path())
}

async fn serve_route(
    shared: &Shared,
    route: &Compiled,
    mut headers: HeaderMap,
    request: &RequestData,
) -> Response {
    let (number, chosen) = route.default_response();
    shared.wait(chosen.latency).await;
    response::add_headers(&mut headers, &chosen.headers, |value| {
        shared.parse_header(value, request)
    });
    if shared.route_metadata_headers {
        response::add_route_metadata(&mut headers, route.uuid(), number, &chosen.uuid);
    }
    // A Template that fails is answered with the Response's status, as Mockoon does.
    let (status, problem) = match response::status(chosen.status_code) {
        Some(status) if chosen.body_type == BodyType::Inline => {
            let rendered = shared.render_body(chosen, request);
            let set = rendered.status.map(|code| (code, response::status(code)));
            match (rendered.text, set) {
                (_, Some((code, None))) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("status {code} cannot be sent"),
                ),
                (Ok(body), set) => {
                    let status = set.and_then(|(_, status)| status).unwrap_or(status);
                    return response::send(status, headers, &body);
                }
                (Err(error), set) => {
                    let status = set.and_then(|(_, status)| status).unwrap_or(status);
                    (status, error.to_string())
                }
            }
        }
        Some(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "file and Data Bucket bodies are not supported yet".to_owned(),
        ),
        None => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("status {} cannot be sent", chosen.status_code),
        ),
    };
    let message = format!("Error while serving the content: {problem}");
    shared.report(Event::Error {
        message: message.clone(),
        route: Some(RouteRef {
            uuid: route.uuid().to_owned(),
            path: route.path().to_owned(),
        }),
    });
    response::text(status, headers, &message)
}
