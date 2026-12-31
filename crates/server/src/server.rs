//! Starting, stopping and restarting a Mock Server.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mockaw_core::Environment;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::events::{Event, Events};
use crate::handler::Shared;
use crate::listener;
use crate::proxy::Proxy;

/// Settings of a Mock Server that are not part of the Environment File.
#[derive(Clone, Debug)]
pub struct Options {
    /// The folder of the Environment File. Relative paths in the Environment start here.
    pub folder: PathBuf,
    /// UUIDs of Routes, parts of Route paths or parts of Folder names. `*` disables every Route.
    pub disabled_routes: Vec<String>,
    /// Waits a random time up to each latency instead of the whole of it.
    pub random_latency: bool,
    /// Adds Mockoon's `x-mockoon-route-*` headers to Route responses.
    pub route_metadata_headers: bool,
    /// Bytes. 0 means no limit.
    pub max_request_body_size: u64,
    /// Checks the certificate of an HTTPS proxy host. Mockoon does not by default, so that
    /// targets with self-signed certificates work.
    pub proxy_verify_tls: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: PathBuf::from("."),
            disabled_routes: Vec::new(),
            random_latency: false,
            route_metadata_headers: false,
            max_request_body_size: 100 * 1024 * 1024,
            proxy_verify_tls: false,
        }
    }
}

/// Why a Mock Server did not start, in Mockoon's words.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("Port {0} is already in use")]
    PortInUse(u16),
    #[error("Port {0} is invalid or access is denied")]
    PortDenied(u16),
    #[error("Unknown hostname/address provided: {0}")]
    UnknownHostname(String),
    #[error("Provided hostname/address is not available: {0}")]
    UnavailableHostname(String),
    #[error("TLS is not supported yet")]
    Tls,
    #[error("An unknown server error occurred: {0}")]
    Other(#[source] io::Error),
}

/// A running Mock Server. Dropping it closes every connection at once.
pub struct MockServer {
    address: SocketAddr,
    options: Options,
    events: Events,
    stop: watch::Sender<bool>,
    accepting: JoinHandle<()>,
}

impl MockServer {
    /// Listens on the Environment's hostname and port (0 takes a free one) and serves it on the
    /// current tokio runtime. Invalid Routes are reported to `events` and left out.
    pub async fn start(
        environment: Environment,
        options: Options,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, StartError> {
        Self::spawn(environment, options, Arc::new(events)).await
    }

    async fn spawn(
        environment: Environment,
        options: Options,
        events: Events,
    ) -> Result<Self, StartError> {
        if environment.tls_options.enabled {
            return Err(StartError::Tls);
        }
        let proxy = Proxy::new(&environment, options.proxy_verify_tls, &events)
            .map_err(StartError::Other)?;
        let listener = listener::bind(&environment.hostname, environment.port).await?;
        let address = listener.local_addr().map_err(StartError::Other)?;
        let shared = Shared::new(environment, &options, proxy, Arc::clone(&events));
        let shared = Arc::new(shared);
        let (stop, stopping) = watch::channel(false);
        let accepting = tokio::spawn(listener::run(listener, shared, stopping));
        Ok(Self {
            address,
            options,
            events,
            stop,
            accepting,
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Stops accepting, waits up to `limit` for requests in progress, then closes what is left.
    pub async fn stop(mut self, limit: Duration) {
        self.stop.send_replace(true);
        if timeout(limit, &mut self.accepting).await.is_err() {
            self.accepting.abort();
            // Waits until the listener and the connections are dropped.
            drop((&mut self.accepting).await);
        }
    }

    /// Stops, then starts `environment` with the same options and events.
    pub async fn restart(
        self,
        environment: Environment,
        limit: Duration,
    ) -> Result<Self, StartError> {
        let options = self.options.clone();
        let events = Arc::clone(&self.events);
        self.stop(limit).await;
        Self::spawn(environment, options, events).await
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}
