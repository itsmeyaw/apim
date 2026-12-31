//! From one request to its answer, in the order of Mockoon's middleware.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::{Body, Bytes};
use hyper::http::request::Parts;
use hyper::{HeaderMap, Method, Request, StatusCode};
use mockaw_core::{BodyType, Environment};
use tokio::time::sleep;

use crate::admin;
use crate::cors;
use crate::events::{Event, Events, RouteRef};
use crate::proxy::Proxy;
use crate::record::{Copied, Tee, record};
use crate::request::{dedup_slashes, read_body, streamed_body, undecodable_segment};
use crate::response::{self, BoxError, Response};
use crate::routing::{Compiled, Routes};
use crate::server::{Live, Options};
use crate::transaction::{Matched, Transaction};

/// What every request of one Mock Server reads.
pub(crate) struct Shared {
    environment: Environment,
    routes: Routes,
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
        proxy: Option<Proxy>,
        events: Events,
    ) -> Self {
        let routes = Routes::new(&environment, &options.disabled_routes, |event| {
            events(event);
        });
        Self {
            environment,
            routes,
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

pub(crate) async fn handle<B>(live: Arc<Live>, request: Request<B>) -> Result<Response, Infallible>
where
    B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    let shared = live.current();
    let (head, body) = request.into_parts();
    let limit = shared.max_request_body_size;
    let path = head.uri.path();
    // What the Admin API answers or protects never leaves this server.
    let own = live.options.admin_api.is_some() && admin::under(path);
    // A forwarded body is streamed; a Route is given the whole of it.
    let (response, sent, proxied) = match shared.forwarding(&head.method, path).filter(|_| !own) {
        Some(proxy) => match streamed_body(body, limit) {
            Ok(body) => {
                let (body, sent) = Tee::new(body);
                let response = forward(&shared, proxy, &head, body).await;
                (response, Some(sent), true)
            }
            Err(error) => (response::refuse(&error), None, false),
        },
        None => match read_body(body, limit).await {
            Ok(body) => {
                let response = match admin::answer(&live, &head, &body) {
                    Some(response) => response,
                    None => answer(&shared, &head.method, path).await,
                };
                (response, Some(Copied::whole(&body)), false)
            }
            Err(error) => (response::refuse(&error), None, false),
        },
    };
    // Mockoon records nothing under the Admin API's path, even with the API disabled.
    if path.starts_with(admin::PREFIX) {
        return Ok(response);
    }
    let (transaction, response) = Transaction::new(&head, response, proxied);
    Ok(record(live, shared, transaction, sent, response))
}

async fn forward<B>(shared: &Shared, proxy: &Proxy, head: &Parts, body: B) -> Response
where
    B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    let environment = &shared.environment;
    shared.wait(environment.latency).await;
    proxy.forward(environment, &shared.events, head, body).await
}

async fn answer(shared: &Shared, method: &Method, original_path: &str) -> Response {
    let environment = &shared.environment;
    shared.wait(environment.latency).await;
    let path = dedup_slashes(original_path);
    let mut headers = HeaderMap::new();
    response::add_headers(&mut headers, &environment.headers);

    if let Some(segment) = undecodable_segment(&path) {
        let message = format!("Failed to decode param '{segment}'");
        return response::text(StatusCode::INTERNAL_SERVER_ERROR, headers, &message);
    }
    if let Some(route) = shared.routes.find(method.as_str(), &path) {
        return serve_route(shared, route, &path, headers).await;
    }
    if environment.cors && method == Method::OPTIONS {
        return cors::preflight(headers, &environment.headers);
    }
    response::not_found(headers, method.as_str(), original_path)
}

async fn serve_route(
    shared: &Shared,
    route: &Compiled,
    path: &str,
    mut headers: HeaderMap,
) -> Response {
    let (number, chosen) = route.default_response();
    shared.wait(chosen.latency).await;
    response::add_headers(&mut headers, &chosen.headers);
    if shared.route_metadata_headers {
        response::add_route_metadata(&mut headers, route.uuid(), number, &chosen.uuid);
    }
    let matched = |mut response: Response| {
        response.extensions_mut().insert(Matched {
            route_uuid: route.uuid().to_owned(),
            response_uuid: chosen.uuid.clone(),
            path: route.path().to_owned(),
            params: route.params(path),
        });
        response
    };
    let problem = match response::status(chosen.status_code) {
        Some(status) if chosen.body_type == BodyType::Inline => {
            return matched(response::send(status, headers, &chosen.body));
        }
        Some(_) => "file and Data Bucket bodies are not supported yet".to_owned(),
        None => format!("status {} cannot be sent", chosen.status_code),
    };
    let message = format!("Error while serving the content: {problem}");
    shared.report(Event::Error {
        message: message.clone(),
        route: Some(RouteRef {
            uuid: route.uuid().to_owned(),
            path: route.path().to_owned(),
        }),
    });
    matched(response::text(
        StatusCode::INTERNAL_SERVER_ERROR,
        headers,
        &message,
    ))
}
