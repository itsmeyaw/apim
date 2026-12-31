//! What a Mock Server tells its owner while it runs.

use std::sync::Arc;

use crate::transaction::Transaction;

#[derive(Clone, Debug)]
pub enum Event {
    /// A request was answered. Requests under the Admin API's path are not reported.
    Transaction(Arc<Transaction>),
    /// The Admin API emptied the Transactions.
    Cleared,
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
