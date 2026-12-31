//! Starting, stopping and restarting a Mock Server.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mockaw_core::{Environment, TlsOptions};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::events::{Event, Events};
use crate::handler::Shared;
use crate::listener;
use crate::proxy::Proxy;
use crate::template::{Scope, Settings, Templates};
use crate::tls;

/// Settings of a Mock Server that are not part of the Environment File.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of its own, as on the command line"
)]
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
    /// Serves plain HTTP even when the Environment enables TLS.
    pub disable_tls: bool,
    /// Where the self-signed certificate is kept: `~/.mockaw/tls`. Without a folder, each start
    /// makes a new one.
    pub certificate_folder: Option<PathBuf>,
    /// Checks the certificate of an HTTPS proxy host. Mockoon does not by default, so that
    /// targets with self-signed certificates work.
    pub proxy_verify_tls: bool,
    /// Templates read only the environment variables whose name starts with this.
    pub env_vars_prefix: String,
    /// What the `baseUrl` Helper gives instead of the address of this server.
    pub public_base_url: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: PathBuf::from("."),
            disabled_routes: Vec::new(),
            random_latency: false,
            route_metadata_headers: false,
            max_request_body_size: 100 * 1024 * 1024,
            disable_tls: false,
            certificate_folder: std::env::home_dir().map(|home| home.join(".mockaw").join("tls")),
            proxy_verify_tls: false,
            env_vars_prefix: "MOCKOON_".to_owned(),
            public_base_url: None,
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
    /// The whole message, which names the file at fault.
    #[error("{0}")]
    Tls(String),
    #[error("An unknown server error occurred: {0}")]
    Other(#[source] io::Error),
}

/// The TLS settings with the Templates in their paths and passphrase rendered.
fn parsed(templates: &Templates, options: &TlsOptions) -> Result<TlsOptions, String> {
    let parse = |setting: &str| match templates.render(setting, Scope::default()).text {
        Ok(text) => Ok(text.into_owned()),
        Err(error) => Err(format!("Cannot read a TLS setting: {error}")),
    };
    let mut parsed = options.clone();
    for setting in [
        &mut parsed.pfx_path,
        &mut parsed.cert_path,
        &mut parsed.key_path,
        &mut parsed.ca_path,
        &mut parsed.passphrase,
    ] {
        *setting = parse(setting)?;
    }
    Ok(parsed)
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
        mut environment: Environment,
        options: Options,
        events: Events,
    ) -> Result<Self, StartError> {
        // Everything after this asks the Environment whether it serves TLS.
        environment.tls_options.enabled &= !options.disable_tls;
        let settings = Settings {
            env_vars_prefix: options.env_vars_prefix.clone(),
            public_base_url: options.public_base_url.clone(),
            port: environment.port,
        };
        let mut templates = Templates::new(&environment, settings);
        let tls = environment
            .tls_options
            .enabled
            .then(|| {
                let certificates = options.certificate_folder.as_deref();
                let tls_options = parsed(&templates, &environment.tls_options)?;
                tls::load(&tls_options, &options.folder, certificates)
            })
            .transpose()
            .map_err(StartError::Tls)?;
        let proxy = Proxy::new(&environment, options.proxy_verify_tls, &events)
            .map_err(StartError::Other)?;
        let listener = listener::bind(&environment.hostname, environment.port).await?;
        let address = listener.local_addr().map_err(StartError::Other)?;
        // Port 0 has become a real one.
        templates.port = address.port();
        let shared = Shared::new(environment, &options, templates, proxy, Arc::clone(&events));
        let shared = Arc::new(shared);
        let acceptor = tls.map(|tls| {
            if let Some(message) = tls.warning {
                shared.report(Event::Error {
                    message,
                    route: None,
                });
            }
            tls.acceptor
        });
        let (stop, stopping) = watch::channel(false);
        let accepting = tokio::spawn(listener::run(listener, acceptor, shared, stopping));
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
