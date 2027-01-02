//! What a Mock Server tells its owner while it runs.

use std::sync::Arc;

use crate::transaction::Transaction;
use crate::websocket::WebSocketConnection;

#[derive(Clone, Debug)]
pub enum Event {
    /// A request was answered. Requests under the Admin API's path are not reported.
    Transaction(Arc<Transaction>),
    /// The Admin API emptied the Transactions.
    Cleared,
    /// A WebSocket Route accepted a connection.
    WebSocketOpened(Arc<WebSocketConnection>),
    /// A WebSocket client sent a message that a Route replies to. Streaming Routes do not read
    /// messages.
    WebSocketMessage {
        connection: Arc<WebSocketConnection>,
        /// At most [`crate::MAX_STORED_BODY`] bytes of it.
        message: String,
        truncated: bool,
    },
    /// A WebSocket connection is over. Not told of one cut off by a stop that ran out of time.
    WebSocketClosed {
        connection: Arc<WebSocketConnection>,
        /// 1005: closed without a code. 1006: lost.
        code: u16,
        reason: String,
    },
    /// Something went wrong. The Mock Server keeps running.
    Error {
        message: String,
        route: Option<RouteRef>,
    },
}

/// The Route an [`Event`] is about.
#[derive(Clone, Debug)]
pub struct RouteRef {
    pub uuid: String,
    /// With the Environment's prefix.
    pub path: String,
}

/// Where events go. Called from the runtime's threads, so it must not block for long.
pub(crate) type Events = Arc<dyn Fn(Event) + Send + Sync>;
