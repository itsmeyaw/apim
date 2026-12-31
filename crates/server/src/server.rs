//! Starting, stopping and restarting a Mock Server.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use mockaw_core::Environment;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::admin::{self, AdminApi};
use crate::events::{Event, Events};
use crate::handler::Shared;
use crate::listener;
use crate::proxy::Proxy;
use crate::transaction::{MAX_TRANSACTIONS, Transactions};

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
    /// `None` disables the Admin API.
    pub admin_api: Option<AdminApi>,
    /// How many Transactions are kept. 0 keeps none.
    pub max_transactions: usize,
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
            admin_api: Some(AdminApi::default()),
            max_transactions: MAX_TRANSACTIONS,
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

/// What the connections of one Mock Server share. The Admin API can replace the Environment.
pub(crate) struct Live {
    current: RwLock<Arc<Shared>>,
    pub(crate) options: Options,
    events: Events,
    pub(crate) transactions: Arc<Transactions>,
    pub(crate) stopping: watch::Receiver<bool>,
}

impl Live {
    pub(crate) fn current(&self) -> Arc<Shared> {
        // Only a whole value is ever stored, so a poisoned lock still holds a good one.
        Arc::clone(&self.current.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Serves `environment` from the next request on, on the same port.
    pub(crate) fn update(&self, environment: Environment) -> io::Result<()> {
        let proxy = Proxy::new(&environment, self.options.proxy_verify_tls, &self.events)?;
        let shared = Shared::new(environment, &self.options, proxy, Arc::clone(&self.events));
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(shared);
        Ok(())
    }
}

/// A running Mock Server. Dropping it closes every connection at once.
pub struct MockServer {
    address: SocketAddr,
    live: Arc<Live>,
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
        let transactions = Arc::new(Transactions::new(options.max_transactions));
        Self::spawn(environment, options, Arc::new(events), transactions).await
    }

    async fn spawn(
        environment: Environment,
        mut options: Options,
        events: Events,
        transactions: Arc<Transactions>,
    ) -> Result<Self, StartError> {
        if environment.tls_options.enabled {
            return Err(StartError::Tls);
        }
        let proxy = Proxy::new(&environment, options.proxy_verify_tls, &events)
            .map_err(StartError::Other)?;
        let listener = listener::bind(&environment.hostname, environment.port).await?;
        let address = listener.local_addr().map_err(StartError::Other)?;
        if let Some(admin) = &mut options.admin_api {
            admin.ensure_token().map_err(StartError::Other)?;
        }
        let shared = Shared::new(environment, &options, proxy, Arc::clone(&events));
        let shared = Arc::new(shared);
        let (stop, stopping) = watch::channel(false);
        let live = Arc::new(Live {
            current: RwLock::new(shared),
            options,
            events,
            transactions,
            stopping: stopping.clone(),
        });
        let accepting = tokio::spawn(listener::run(listener, Arc::clone(&live), stopping));
        Ok(Self {
            address,
            live,
            stop,
            accepting,
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The bearer token of the Admin API, given or generated. `None` if the API is disabled.
    pub fn admin_token(&self) -> Option<&str> {
        self.live.options.admin_api.as_ref().and_then(admin::token)
    }

    /// The requests received and their answers. Kept across [`MockServer::restart`].
    pub fn transactions(&self) -> &Arc<Transactions> {
        &self.live.transactions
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

    /// Stops, then starts `environment` with the same options, events, token and Transactions.
    pub async fn restart(
        self,
        environment: Environment,
        limit: Duration,
    ) -> Result<Self, StartError> {
        let options = self.live.options.clone();
        let events = Arc::clone(&self.live.events);
        let transactions = Arc::clone(&self.live.transactions);
        self.stop(limit).await;
        Self::spawn(environment, options, events, transactions).await
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}
