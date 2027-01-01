//! WebSocket Routes: the upgrade, and then one task for each connection. HTTP streaming Routes
//! share their streaming.
//!
//! Replies, streaming and broadcast follow Mockoon's `ws.ts` and the WebSocket parts of its
//! `server.ts`, MIT licence, see `THIRD_PARTY_NOTICES.md`.

mod broadcast;
mod handshake;
mod push;
mod session;
mod stream;

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use hyper::Request;
use hyper::http::request::Parts;
use mockaw_core::Route;
use serde_json::{Value, json};
use tokio::sync::watch;
use uuid::Uuid;

use self::broadcast::Broadcasts;
pub(crate) use self::handshake::requested;
use self::session::Session;
pub(crate) use self::stream::body as streaming_body;
use crate::handler::Shared;
use crate::query;
use crate::response::Response;
use crate::server::Live;
use crate::transaction::{Headers, redacted};

/// What the connections of one Mock Server share.
#[derive(Default)]
pub(crate) struct Sockets {
    broadcasts: Broadcasts,
    /// Told when the Environment is replaced.
    pub(crate) changed: watch::Sender<()>,
}

impl Sockets {
    /// `BROADCAST` Routes send their first Response next.
    pub(crate) fn start_over(&self) {
        self.broadcasts.start_over();
    }
}

/// Where the handler leaves the connection it has accepted, for the task that serves it.
pub(crate) type Slot = Arc<Mutex<Option<Session>>>;

pub(crate) fn take(slot: &Slot) -> Option<Session> {
    // Only a whole value is ever stored.
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// One client of a WebSocket Route.
#[derive(Clone, Debug)]
pub struct WebSocketConnection {
    pub uuid: Uuid,
    pub route_uuid: String,
    /// The Route's path as the Environment has it.
    pub route_path: String,
    /// Of the upgrade request, as received, without the query.
    pub path: String,
    /// Without the `?`.
    pub query: String,
    /// Of the upgrade request, secrets included.
    pub request_headers: Headers,
}

impl WebSocketConnection {
    fn new(head: &Parts, route: &Route) -> Self {
        Self {
            uuid: uuid::Builder::from_random_bytes(fastrand::u128(..).to_le_bytes()).into_uuid(),
            route_uuid: route.uuid.clone(),
            route_path: route.endpoint.clone(),
            path: head.uri.path().to_owned(),
            query: head.uri.query().unwrap_or("").to_owned(),
            request_headers: Headers::new(&head.headers),
        }
    }

    /// The connection as Mockoon writes it in its logs: secret headers redacted.
    pub fn log_entry(&self) -> Value {
        let parameters = query::parse(&self.query);
        let parameters: Vec<Value> = parameters
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
        let query = (!self.query.is_empty()).then(|| format!("?{}", self.query));
        json!({
            "uuid": self.uuid.to_string(),
            "routeUUID": self.route_uuid,
            "request": {
                "method": "GET",
                "urlPath": self.path,
                "route": self.route_path,
                "headers": redacted(&self.request_headers),
                "query": query,
                "params": [],
                "queryParams": parameters,
            },
            "completed": false,
        })
    }
}

/// Answers an upgrade request: 101 for one that a WebSocket Route takes, else why not.
pub(crate) fn accept<B>(
    live: &Arc<Live>,
    shared: &Shared,
    peer: IpAddr,
    mut request: Request<B>,
    slot: &Slot,
) -> Response {
    let Some(route) = shared.routes.web_socket_at(request.uri().path()) else {
        return handshake::no_route();
    };
    let response = match handshake::answer(request.method(), request.headers()) {
        Ok(response) => response,
        Err(refused) => return refused,
    };
    let upgrade = hyper::upgrade::on(&mut request);
    let (head, _) = request.into_parts();
    let session = Session::new(Arc::clone(live), upgrade, head, peer, route);
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
    response
}
