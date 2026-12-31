//! From one request to its answer, in the order of Mockoon's middleware.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::Body;
use hyper::{HeaderMap, Method, Request, StatusCode};
use mockaw_core::{BodyType, Environment};
use tokio::time::sleep;

use crate::cors;
use crate::events::{Event, Events, RouteRef};
use crate::request::{BodyError, dedup_slashes, read_body, undecodable_segment};
use crate::response::{self, BoxError, Response};
use crate::routing::{Found, Routes};
use crate::server::Options;

/// What every request of one Mock Server reads.
pub(crate) struct Shared {
    environment: Environment,
    routes: Routes,
    random_latency: bool,
    route_metadata_headers: bool,
    max_request_body_size: u64,
    events: Events,
}

impl Shared {
    pub(crate) fn new(environment: Environment, options: &Options, events: Events) -> Self {
        let routes = Routes::new(&environment, &options.disabled_routes, |event| {
            events(event);
        });
        Self {
            environment,
            routes,
            random_latency: options.random_latency,
            route_metadata_headers: options.route_metadata_headers,
            max_request_body_size: options.max_request_body_size,
            events,
        }
    }

    pub(crate) fn report(&self, event: Event) {
        (self.events)(event);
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
    request: Request<B>,
) -> Result<Response, Infallible>
where
    B: Body,
    B::Error: Into<BoxError>,
{
    let (head, body) = request.into_parts();
    let path = head.uri.path();
    let response = match read_body(body, shared.max_request_body_size).await {
        Ok(_) => answer(&shared, &head.method, path).await,
        Err(error) => refuse(&error),
    };
    shared.report(Event::Request {
        method: head.method.as_str().to_owned(),
        path: path.to_owned(),
        status: response.status().as_u16(),
    });
    Ok(response)
}

/// The answer to a request whose body was not read. Mockoon adds no headers of its own here.
fn refuse(error: &BodyError) -> Response {
    let status = match error {
        BodyError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        BodyError::TooSlow => StatusCode::REQUEST_TIMEOUT,
        BodyError::Broken(_) => StatusCode::BAD_REQUEST,
    };
    let mut response = response::text(status, HeaderMap::new(), &error.to_string());
    response::close(&mut response);
    response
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
    if let Some(found) = shared.routes.find(method.as_str(), &path) {
        return serve_route(shared, &found, headers).await;
    }
    if environment.cors && method == Method::OPTIONS {
        return cors::preflight(headers, &environment.headers);
    }
    response::not_found(headers, method.as_str(), original_path)
}

async fn serve_route(shared: &Shared, found: &Found<'_>, mut headers: HeaderMap) -> Response {
    let (number, chosen) = found.route.default_response();
    shared.wait(chosen.latency).await;
    response::add_headers(&mut headers, &chosen.headers);
    if shared.route_metadata_headers {
        response::add_route_metadata(&mut headers, found.route.uuid(), number, &chosen.uuid);
    }
    let problem = match response::status(chosen.status_code) {
        Some(status) if chosen.body_type == BodyType::Inline => {
            return response::send(status, headers, &chosen.body);
        }
        Some(_) => "file and Data Bucket bodies are not supported yet".to_owned(),
        None => format!("status {} cannot be sent", chosen.status_code),
    };
    let message = format!("Error while serving the content: {problem}");
    shared.report(Event::Error {
        message: message.clone(),
        route: Some(RouteRef {
            uuid: found.route.uuid().to_owned(),
            path: found.route.path().to_owned(),
        }),
    });
    response::text(StatusCode::INTERNAL_SERVER_ERROR, headers, &message)
}
