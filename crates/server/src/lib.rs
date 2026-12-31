//! The mock server engine. Must not depend on Rune.
//!
//! [`MockServer::start`] runs one Environment on the caller's tokio runtime.

mod client;
mod cors;
mod date;
mod events;
mod handler;
mod jmes_path;
mod json_path;
mod listener;
mod pattern;
mod proxy;
mod request;
mod request_data;
mod response;
mod routing;
mod server;
mod template;
mod tls;

pub use client::{FetchError, HttpClient, fetch_text, http_client, resolve_url};
pub use events::{Event, RouteRef};
pub use server::{MockServer, Options, StartError};
