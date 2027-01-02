//! Starting, stopping and updating the Mock Servers.

use std::mem;
use std::path::PathBuf;
use std::sync::Arc;

use mockaw_core::{Method, RouteType, TlsOptions};
use mockaw_server::{AdminApi, Options};

use super::{
    Action, BackgroundEffect, Effect, EnvironmentId, OpenEnvironment, SLOW_RESTART, Server,
    ServerEffect, Settings, WindowEffect, Workspace,
};

/// What a Mock Server reads only when it starts: once one of these differs, it needs a restart.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Started {
    pub(super) hostname: String,
    pub(super) port: u16,
    pub(super) tls: TlsOptions,
    faker_seed: Option<u64>,
    env_vars_prefix: String,
    admin_api: bool,
    proxy_verify_tls: bool,
    random_latency: bool,
}

impl Started {
    /// The options to start with. The settings are not given here, so that one that a Mock Server
    /// reads has to be a field above, or a parameter if it applies without a restart.
    fn options(
        &self,
        folder: PathBuf,
        disabled_routes: Vec<String>,
        max_transactions: usize,
        admin_token: Option<String>,
    ) -> Options {
        // In full, so that a new field is not forgotten. The first three are in the Environment.
        let Self {
            hostname: _,
            port: _,
            tls: _,
            faker_seed,
            env_vars_prefix,
            admin_api,
            proxy_verify_tls,
            random_latency,
        } = self;
        Options {
            folder,
            disabled_routes,
            max_transactions,
            faker_seed: *faker_seed,
            env_vars_prefix: env_vars_prefix.clone(),
            admin_api: admin_api.then(|| AdminApi {
                token: admin_token,
                ..AdminApi::default()
            }),
            proxy_verify_tls: *proxy_verify_tls,
            random_latency: *random_latency,
            // What the app has no setting for stays as the server has it.
            ..Options::default()
        }
    }
}

/// Something done to a Mock Server, or that it reports about its run.
#[derive(Debug)]
pub enum ServerAction {
    Start(EnvironmentId),
    Stop(EnvironmentId),
    Restart(EnvironmentId),
    /// The restart that came after so many `starts` was asked for [`SLOW_RESTART`] ago.
    RestartSlow(EnvironmentId, u64),
    /// The port the Mock Server listens on, or why it did not start.
    Started(EnvironmentId, Result<u16, String>),
    Stopped(EnvironmentId),
}

impl OpenEnvironment {
    /// Whether a Mock Server is running or about to.
    pub fn serving(&self) -> bool {
        self.server.is_up() || self.server.is_starting()
    }

    /// Whether the certificate of the proxy target is checked: as the running Mock Server was
    /// started, or else as `settings` would start it.
    pub fn verifies_proxy_tls(&self, settings: &Settings) -> bool {
        let started = self.started.as_ref().filter(|_| self.serving());
        started.map_or(settings.proxy_verify_tls, |started| {
            started.proxy_verify_tls
        })
    }

    /// What its Mock Server would be started with now.
    fn to_start(&self, settings: &Settings) -> Option<Started> {
        let environment = &self.document()?.environment;
        // In full, so that for a new setting somebody has to say whether it belongs to a start.
        let Settings {
            faker_seed,
            env_vars_prefix,
            admin_api,
            proxy_verify_tls,
            random_latency,
            // A running Mock Server shares the list that this limits.
            max_transactions: _,
            theme: _,
            watch: _,
            storage_folder: _,
            check_for_updates: _,
            mockoon_offered: _,
        } = settings;
        Some(Started {
            hostname: environment.hostname.clone(),
            port: environment.port,
            tls: environment.tls_options.clone(),
            faker_seed: *faker_seed,
            env_vars_prefix: env_vars_prefix.clone(),
            admin_api: *admin_api,
            proxy_verify_tls: *proxy_verify_tls,
            random_latency: *random_latency,
        })
    }

    /// Sets `needs_restart` from what the Mock Server was started with and what it would be
    /// started with now.
    pub(super) fn check_restart(&mut self, settings: &Settings) {
        // What asked for a restart stays until the restart is over, so that nothing moves.
        let held = self.needs_restart && matches!(self.server, Server::Restarting { .. });
        self.needs_restart = held || self.serving() && self.started != self.to_start(settings);
    }
}

impl Workspace {
    /// Where a browser reaches the selected Route, if it answers a `GET` and its Mock Server runs.
    pub fn route_url(&self) -> Option<String> {
        self.route_closed()
            .is_none()
            .then(|| self.route_address())?
    }

    /// Why a browser cannot open the selected Route now.
    pub fn route_closed(&self) -> Option<String> {
        let environment = self.selected_environment()?;
        let route = environment.document()?.selected_route()?;
        match route.kind {
            RouteType::Ws => Some("A browser cannot open a WebSocket.".to_owned()),
            RouteType::Http if !matches!(route.method, Method::Get | Method::All) => {
                Some("A browser opens only what answers GET.".to_owned())
            }
            _ if environment.server.is_up() => None,
            _ => {
                let off = environment.control()?.why_off();
                Some(off.unwrap_or_else(|| "Start the Mock Server first.".to_owned()))
            }
        }
    }

    /// Where clients reach the selected Route while its Mock Server runs.
    pub fn route_address(&self) -> Option<String> {
        let environment = self.selected_environment()?;
        let route = environment.document()?.selected_route()?;
        environment.url_of(route)
    }

    pub(super) fn server(&mut self, action: ServerAction) -> Vec<Effect> {
        match action {
            ServerAction::Start(id) => self.start(id, false),
            ServerAction::Restart(id) => self.start(id, true),
            ServerAction::RestartSlow(id, starts) => {
                if let Some(entry) = self.environment_mut(id)
                    && entry.starts == starts
                    && let Server::Restarting { slow, .. } = &mut entry.server
                {
                    *slow = true;
                }
                Vec::new()
            }
            ServerAction::Stop(id) => self.stop(id),
            ServerAction::Started(id, result) => self.started(id, result),
            ServerAction::Stopped(id) => self.stopped(id),
        }
    }

    pub(super) fn start(&mut self, id: EnvironmentId, restart: bool) -> Vec<Effect> {
        let max_transactions = self.settings.max_transactions;
        let admin_token = self.admin_token.clone();
        let started = self
            .environment(id)
            .and_then(|e| e.to_start(&self.settings));
        let (Some(started), Some(entry)) = (started, self.environment_mut(id)) else {
            return Vec::new();
        };
        let next = match entry.server {
            Server::Running { port } if restart => Server::Restarting { port, slow: false },
            Server::Stopped | Server::Failed(_) if !restart => Server::Starting,
            _ => return Vec::new(),
        };
        let Some(document) = entry.document() else {
            return Vec::new();
        };
        let transactions = Arc::clone(&entry.logs.store);
        let environment = Box::new(document.environment.clone());
        let disabled = document.disabled.iter().cloned().collect();
        let options = started.options(entry.folder(), disabled, max_transactions, admin_token);
        transactions.set_limit(max_transactions);
        let starts = entry.starts;
        entry.server = next;
        entry.stale = false;
        entry.problems.clear();
        entry.started = Some(started);
        let start = ServerEffect::Start {
            environment,
            options: Box::new(options),
            transactions,
        };
        let mut effects = vec![BackgroundEffect::Server(id, start).into()];
        if restart {
            let slow = Box::new(Action::Server(ServerAction::RestartSlow(id, starts)));
            effects.push(BackgroundEffect::Later(SLOW_RESTART, slow).into());
        }
        effects
    }

    fn stop(&mut self, id: EnvironmentId) -> Vec<Effect> {
        match self.environment_mut(id) {
            Some(entry) if matches!(entry.server, Server::Running { .. }) => {
                entry.server = Server::Stopping;
                vec![BackgroundEffect::Server(id, ServerEffect::Stop).into()]
            }
            _ => Vec::new(),
        }
    }

    fn started(&mut self, id: EnvironmentId, result: Result<u16, String>) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if !entry.server.is_starting() {
            return Vec::new();
        }
        entry.starts += 1;
        let name = entry.name();
        let (server, said) = match result {
            Ok(port) => (
                Server::Running { port },
                format!("{name} is running on port {port}"),
            ),
            Err(reason) => {
                entry.logs.recording &= !entry.logs.needs_start;
                let said = format!("{name} did not start: {reason}");
                (Server::Failed(reason), said)
            }
        };
        entry.server = server;
        entry.logs.needs_start = false;
        let stale = mem::take(&mut entry.stale);
        let update = stale.then(|| self.update_server(id)).flatten();
        let mut effects: Vec<Effect> = update.into_iter().collect();
        effects.push(WindowEffect::Announce(said).into());
        effects
    }

    fn stopped(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if entry.server != Server::Stopping {
            return Vec::new();
        }
        entry.server = Server::Stopped;
        let said = format!("{} stopped", entry.name());
        let mut effects = if entry.logs.needs_start {
            self.start(id, false)
        } else {
            Vec::new()
        };
        effects.push(WindowEffect::Announce(said).into());
        effects
    }

    /// Gives a running Mock Server the Environment as it is now. One that is starting gets it
    /// once it runs.
    pub(super) fn update_server(&mut self, id: EnvironmentId) -> Option<Effect> {
        let entry = self.environment_mut(id)?;
        entry.stale |= entry.server.is_starting();
        if !matches!(entry.server, Server::Running { .. }) {
            return None;
        }
        let document = entry.document()?;
        let update = ServerEffect::Update {
            environment: Box::new(document.environment.clone()),
            disabled_routes: document.disabled.iter().cloned().collect(),
        };
        Some(BackgroundEffect::Server(id, update).into())
    }
}
