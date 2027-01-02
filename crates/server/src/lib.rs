//! The mock server engine. Must not depend on Rune.
//!
//! [`MockServer::start`] runs one Environment on the caller's tokio runtime.

mod admin;
mod answerer;
mod callback;
mod client;
mod content;
mod cors;
mod crud;
mod data_bucket;
mod date;
mod env_vars;
mod events;
mod file;
mod handler;
mod har;
mod jmes_path;
mod json_path;
mod json_schema;
mod listener;
mod open;
mod pattern;
mod proxy;
mod query;
mod record;
mod regexp;
mod request;
mod request_data;
mod response;
mod routing;
mod rules;
mod server;
mod shown_url;
mod specification;
mod template;
mod tls;
mod transaction;
mod websocket;

use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

pub use admin::AdminApi;
pub use callback::callback_path;
pub use client::{FetchError, HttpClient, fetch_text, http_client, resolve_url};
pub use events::{Event, RouteRef};
pub use har::{Har, har, har_file_name};
/// Set on a Route made from a Transaction, so that it gives the answer that was recorded.
pub use mockaw_core::AS_WRITTEN;
pub use open::{OpenFailure, OpenedFile, References, open, open_text, read_text, recognize};
pub use response::{not_found_page, sendable_header, sendable_status};
pub use routing::{first_route, path_problem, route_path};
pub use server::{MockServer, Options, STOP_LIMIT, StartError};
pub use shown_url::without_credentials;
pub use specification::{is_url, reference_loader};
pub use template::{
    HELPER_NAMES, TagRole, Unknown, reads_request, template_tags, unknown_in_template,
};
pub use transaction::{
    Body, Decoded, Headers, MAX_STORED_BODY, MAX_TRANSACTIONS, Matched, Transaction, Transactions,
    readable,
};
pub use websocket::WebSocketConnection;

/// Runs what can take seconds, such as a Template or a hostile regular expression, once the
/// worker's other connections have moved to another thread. A runtime of one thread cannot do that.
pub(crate) fn off_worker<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};

    let many = Handle::try_current()
        .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
    if many {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

/// Locks a lock that guards no data of its own. What holds it can take seconds, so a worker waits
/// [`off_worker`].
pub(crate) fn lock_off_worker(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    match lock.try_lock() {
        Ok(free) => free,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            off_worker(|| lock.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }
}

/// Lets the process hold up to 10,240 files and connections open, if the system allows that many.
/// macOS starts an app with 256.
pub fn raise_open_file_limit() {
    // Without it, the limit the process started with stays.
    #[cfg(unix)]
    drop(rlimit::increase_nofile_limit(10_240));
}
