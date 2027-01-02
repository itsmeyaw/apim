//! Starting, stopping and restarting a Mock Server.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use mockaw_core::{Environment, TlsOptions, file_within};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use crate::admin::{self, AdminApi};
use crate::callback::Callbacks;
use crate::events::{Event, Events};
use crate::handler::Shared;
use crate::listener;
use crate::rules::Counters;
use crate::template::{Globals, Scope, Seeds, Settings, Templates};
use crate::tls;
use crate::transaction::{MAX_TRANSACTIONS, Transactions};
use crate::websocket::Sockets;

/// What the apps give [`MockServer::stop`]. Mockoon gives a server no time; requests in progress get
/// a moment here.
pub const STOP_LIMIT: Duration = Duration::from_secs(1);

/// Settings of a Mock Server that are not part of the Environment File.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of its own, as on the command line"
)]
pub struct Options {
    /// The folder of the Environment File. Relative paths in the Environment start here.
    pub folder: PathBuf,
    /// Folders outside of which no file is read for the Environment: file bodies and TLS files.
    /// Links and `..` are followed first. `None` reads any file.
    pub allowed_folders: Option<Vec<PathBuf>>,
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
    /// Connections open at once, so that other Mock Servers, and the app that runs them, keep file
    /// handles. Further clients wait until one closes. At least one is taken.
    pub max_connections: usize,
    /// How many Transactions are kept. 0 keeps none.
    pub max_transactions: usize,
    /// Whether the Callbacks it sends are kept as Transactions, beside the requests it received.
    /// Events tell of them either way.
    pub keep_callbacks: bool,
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
    /// Makes random values repeat: the same requests, one after another, get the same values
    /// after every start. Dates relative to now still move.
    pub faker_seed: Option<u64>,
    /// Fake data is English; another locale is reported once when the server starts.
    pub faker_locale: String,
    /// How often a WebSocket is pinged. A client that sends nothing from one ping to the next is
    /// gone, and one that takes no message for twice this long is too.
    pub web_socket_ping: Duration,
    /// How many Callbacks may lead to one another, so that a Mock Server that calls itself
    /// stops. 0 sends none.
    pub max_callback_depth: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: PathBuf::from("."),
            allowed_folders: None,
            disabled_routes: Vec::new(),
            random_latency: false,
            route_metadata_headers: false,
            max_request_body_size: 100 * 1024 * 1024,
            admin_api: Some(AdminApi::default()),
            max_connections: 1024,
            max_transactions: MAX_TRANSACTIONS,
            keep_callbacks: true,
            disable_tls: false,
            certificate_folder: std::env::home_dir().map(|home| home.join(".mockaw").join("tls")),
            proxy_verify_tls: false,
            env_vars_prefix: "MOCKOON_".to_owned(),
            public_base_url: None,
            faker_seed: None,
            faker_locale: "en".to_owned(),
            web_socket_ping: Duration::from_secs(30),
            max_callback_depth: 100,
        }
    }
}

impl Options {
    /// The file to trust for Environments without a certificate of their own. It is there once a
    /// Mock Server has used it.
    pub fn self_signed_certificate(&self) -> Option<PathBuf> {
        let folder = self.certificate_folder.as_ref()?;
        Some(folder.join(crate::tls::CERTIFICATE))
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

fn settings(
    options: &Options,
    port: u16,
    globals: Arc<Globals>,
    seeds: Arc<Seeds>,
    processed: Arc<watch::Sender<()>>,
) -> Settings {
    Settings {
        processed,
        env_vars_prefix: options.env_vars_prefix.clone(),
        public_base_url: options.public_base_url.clone(),
        port,
        globals,
        seeds,
    }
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

/// Only English fake data is here, so another locale is mentioned at the start.
fn report_locale(shared: &Shared, locale: &str) {
    if locale != "en" {
        shared.report(Event::Error {
            message: format!(
                "Faker locale `{locale}` is not available, so fake data is in English"
            ),
            route: None,
        });
    }
}

/// What accepts TLS connections, after saying what is wrong with its setup.
fn accepting_tls(shared: &Shared, tls: tls::Tls) -> TlsAcceptor {
    if let Some(message) = tls.warning {
        shared.report(Event::Error {
            message,
            route: None,
        });
    }
    tls.acceptor
}

/// Refuses a TLS file outside the allowed folders.
fn check_allowed(tls: &TlsOptions, options: &Options) -> Result<(), String> {
    let Some(folders) = &options.allowed_folders else {
        return Ok(());
    };
    let named = [&tls.pfx_path, &tls.cert_path, &tls.key_path, &tls.ca_path];
    let outside = named.into_iter().find(|named| {
        !named.is_empty() && file_within(folders, &options.folder.join(named)).is_none()
    });
    match outside {
        Some(named) => Err(format!(
            "its TLS file {named} is missing or outside the allowed folders"
        )),
        None => Ok(()),
    }
}

/// The TLS setup, if the Environment serves TLS.
fn load_tls(
    environment: &Environment,
    options: &Options,
    templates: &Templates,
) -> Result<Option<tls::Tls>, String> {
    if !environment.tls_options.enabled {
        return Ok(None);
    }
    let certificates = options.certificate_folder.as_deref();
    let tls_options = parsed(templates, &environment.tls_options)?;
    check_allowed(&tls_options, options)?;
    tls::load(&tls_options, &options.folder, certificates).map(Some)
}

/// What the connections of one Mock Server share. The Admin API can replace the Environment.
pub(crate) struct Live {
    current: RwLock<Arc<Shared>>,
    /// Held from reading `current` to writing it, so that one replacement cannot undo another.
    /// Requests read `current` without it.
    replacing: Mutex<()>,
    /// Whether the port is served over TLS.
    tls: bool,
    counters: Counters,
    pub(crate) callbacks: Callbacks,
    /// Where it listens.
    pub(crate) address: SocketAddr,
    /// Told when a Data Bucket is rendered, or all of them again.
    pub(crate) processed: Arc<watch::Sender<()>>,
    pub(crate) sockets: Sockets,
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

    /// Keeps other replacements of the Environment waiting. Never held over an `await`, and never
    /// taken twice.
    fn replacing(&self) -> MutexGuard<'_, ()> {
        crate::lock_off_worker(&self.replacing)
    }

    /// What it was started with, except for the Routes that are disabled now.
    fn options(&self) -> Options {
        Options {
            disabled_routes: self.current().disabled_routes.clone(),
            ..self.options.clone()
        }
    }

    /// Serves `environment` from the next request on, on the same port. Data Buckets that it
    /// does not change keep what they hold.
    pub(crate) fn update(&self, environment: Environment) -> io::Result<()> {
        let _replacing = self.replacing();
        self.replace(environment, &self.options(), true, self.globals())
    }

    /// Renders every Data Bucket again.
    pub(crate) fn reset_data_buckets(&self) -> io::Result<()> {
        let _replacing = self.replacing();
        self.rebuild(self.globals())
    }

    fn globals(&self) -> Arc<Globals> {
        Arc::clone(&self.current().templates.globals)
    }

    /// The caller holds `replacing`, as for [`Live::replace`].
    fn rebuild(&self, globals: Arc<Globals>) -> io::Result<()> {
        let environment = self.current().environment.clone();
        self.replace(environment, &self.options(), false, globals)
    }

    /// The caller holds `replacing`, and has held it since it read what it passes from `current`.
    fn replace(
        &self,
        mut environment: Environment,
        options: &Options,
        keep_buckets: bool,
        globals: Arc<Globals>,
    ) -> io::Result<()> {
        // The listener stays as it is.
        environment.tls_options.enabled = self.tls;
        let old = self.current();
        let seeds = Arc::clone(&old.templates.seeds);
        let processed = Arc::clone(&self.processed);
        let settings = settings(options, old.templates.port, globals, seeds, processed);
        let previous = keep_buckets.then_some(&old.templates);
        let templates = Templates::new(&environment, settings, previous);
        let events = Arc::clone(&self.events);
        let counters = &self.counters;
        let shared = Shared::new(environment, options, counters, templates, events)?;
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(shared);
        self.processed.send_replace(());
        self.sockets.changed.send_replace(());
        Ok(())
    }

    /// Everything as after a start. The Data Buckets are built with no global variables, so that
    /// they see none of the old ones and keep those they set. A request still being answered
    /// keeps the old variables, so what it writes does not come back.
    pub(crate) fn start_over(&self) -> io::Result<()> {
        let _replacing = self.replacing();
        self.counters.clear();
        self.rebuild(Arc::default())?;
        self.clear_transactions();
        Ok(())
    }

    /// Mockoon's state purge: no Transactions or global variables, new Data Buckets, and Routes
    /// that count from the start. As in Mockoon, the Data Buckets are built while the global
    /// variables are still there.
    pub(crate) fn purge_state(&self) -> io::Result<()> {
        let _replacing = self.replacing();
        let current = self.current();
        self.counters.clear();
        self.rebuild(self.globals())?;
        // After the Data Buckets, as they may set some.
        current.templates.globals.clear();
        self.clear_transactions();
        Ok(())
    }

    pub(crate) fn clear_transactions(&self) {
        self.transactions.clear();
        self.current().report(Event::Cleared);
    }

    /// Runs `then` unless a reset has replaced `globals`, and lets no reset happen meanwhile.
    /// `then` must not read `current`: a second read deadlocks if a writer waits in between.
    pub(crate) fn unless_reset(&self, globals: &Arc<Globals>, then: impl FnOnce()) {
        let current = self.current.read().unwrap_or_else(PoisonError::into_inner);
        if Arc::ptr_eq(globals, &current.templates.globals) {
            then();
        }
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
    ///
    /// `events` must not change this Mock Server or wait for something that does, be it
    /// [`MockServer::update`], [`MockServer::reset`] or a request to its Admin API: it may be
    /// called during such a change, and a second change waits for the first to end.
    ///
    /// Use a runtime of several threads. On one thread, a slow change made there holds up every
    /// request.
    pub async fn start(
        environment: Environment,
        options: Options,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, StartError> {
        let transactions = Arc::new(Transactions::new(options.max_transactions));
        Self::start_with(environment, options, events, transactions).await
    }

    /// [`MockServer::start`], keeping the Transactions in a list of the owner's, which can be read
    /// after the Mock Server has stopped. `options.max_transactions` is not used.
    pub async fn start_with(
        environment: Environment,
        options: Options,
        events: impl Fn(Event) + Send + Sync + 'static,
        transactions: Arc<Transactions>,
    ) -> Result<Self, StartError> {
        Self::spawn(environment, options, Arc::new(events), transactions).await
    }

    async fn spawn(
        mut environment: Environment,
        mut options: Options,
        events: Events,
        transactions: Arc<Transactions>,
    ) -> Result<Self, StartError> {
        // Everything after this asks the Environment whether it serves TLS.
        environment.tls_options.enabled &= !options.disable_tls;
        let seeds = Arc::new(Seeds::new(options.faker_seed));
        let processed = Arc::new(watch::Sender::new(()));
        let settings = settings(
            &options,
            environment.port,
            Arc::default(),
            seeds,
            Arc::clone(&processed),
        );
        let mut templates = Templates::new(&environment, settings, None);
        let tls = load_tls(&environment, &options, &templates).map_err(StartError::Tls)?;
        let listener = listener::bind(&environment.hostname, environment.port).await?;
        let address = listener.local_addr().map_err(StartError::Other)?;
        // Port 0 has become a real one.
        templates.port = address.port();
        if let Some(admin) = &mut options.admin_api {
            admin.ensure_token().map_err(StartError::Other)?;
        }
        let counters = Counters::default();
        let shared = Shared::new(
            environment,
            &options,
            &counters,
            templates,
            Arc::clone(&events),
        )
        .map_err(StartError::Other)?;
        let shared = Arc::new(shared);
        report_locale(&shared, &options.faker_locale);
        let acceptor = tls.map(|tls| accepting_tls(&shared, tls));
        let (stop, stopping) = watch::channel(false);
        let live = Arc::new(Live {
            tls: acceptor.is_some(),
            current: RwLock::new(shared),
            replacing: Mutex::default(),
            counters,
            callbacks: Callbacks::default(),
            address,
            processed,
            sockets: Sockets::default(),
            options,
            events,
            transactions,
            stopping: stopping.clone(),
        });
        let running = listener::run(listener, acceptor, Arc::clone(&live), stopping);
        let accepting = tokio::spawn(running);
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

    /// Serves an edited Environment from the next request on, without restarting. The address and
    /// TLS stay as they were at the start, whatever the Environment now says.
    pub fn update(&self, environment: Environment, disabled_routes: Vec<String>) -> io::Result<()> {
        let options = Options {
            disabled_routes,
            ..self.live.options.clone()
        };
        let _replacing = self.live.replacing();
        self.live
            .replace(environment, &options, true, self.live.globals())
    }

    /// Puts everything back to how it was at the start: no Transactions or global variables, new
    /// Data Buckets and Routes that count from the start. The Environment stays as it was last
    /// given. Clients stay connected: a `BROADCAST` Route counts from the start again, while the
    /// count of the messages of one connection (`UNICAST`, replies) stays.
    pub fn reset(&self) -> io::Result<()> {
        self.live.start_over()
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
    /// What [`MockServer::start`] says of `events` still holds.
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
