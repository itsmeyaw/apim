//! From one request to its answer, in the order of Mockoon's middleware.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::Body;
use hyper::{HeaderMap, Method, Request, StatusCode};
use mockaw_core::{BodyType, Environment};
use tokio::time::sleep;

use crate::admin;
use crate::cors;
use crate::events::{Event, Events, RouteRef};
use crate::request::{BodyError, dedup_slashes, read_body, undecodable_segment};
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

pub(crate) async fn handle<B>(live: Arc<Live>, request: Request<B>) -> Result<Response, Infallible>
where
    B: Body,
    B::Error: Into<BoxError>,
{
    let shared = live.current();
    let (head, body) = request.into_parts();
    let path = head.uri.path();
    let body = read_body(body, shared.max_request_body_size).await;
    let mut response = match &body {
        Ok(body) => match admin::answer(&live, &head, body) {
            Some(response) => response,
            None => answer(&shared, &head.method, path).await,
        },
        Err(error) => refuse(error),
    };
    // Mockoon records nothing under the Admin API's path, even with the API disabled.
    if !path.starts_with(admin::PREFIX) {
        let body = body.as_deref().ok();
        let transaction = Arc::new(Transaction::new(&head, body, &mut response));
        live.transactions.push(Arc::clone(&transaction));
        shared.report(Event::Transaction(transaction));
    }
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
