//! Starting, stopping and updating the Mock Servers.

use std::mem;
use std::sync::Arc;

use mockaw_core::{Method, RouteType};

use super::environment::Started;
use super::preferences::{Served, Settings};
use super::{
    Action, Content, Effect, EnvironmentId, OpenEnvironment, SLOW_RESTART, Server, Workspace,
};

impl OpenEnvironment {
    /// Whether a Mock Server is running or about to.
    pub(super) fn serving(&self) -> bool {
        self.server.is_up() || self.server.is_starting()
    }

    /// Whether the certificate of the proxy target is checked: as the running Mock Server was
    /// started, or else as `settings` would start it.
    pub fn verifies_proxy_tls(&self, settings: &Settings) -> bool {
        let started = self.started.as_ref().filter(|_| self.serving());
        started.map_or(settings.proxy_verify_tls, |started| {
            let (_, _, [_, verify, _]) = started.settings;
            verify
        })
    }

    /// Sets `needs_restart` from what the Mock Server was started with and what it would be
    /// started with now.
    pub(super) fn check_restart(&mut self, settings: &Served) {
        let current = self.started.as_ref().is_some_and(|started| {
            started.settings == *settings && self.listens_on().as_ref() == Some(&started.listening)
        });
        // What asked for a restart stays until the restart is over, so that nothing moves.
        let held = self.needs_restart && matches!(self.server, Server::Restarting { .. });
        self.needs_restart = held || self.serving() && !current;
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
    pub fn route_closed(&self) -> Option<&'static str> {
        let environment = self.selected_environment()?;
        let route = environment.document()?.selected_route()?;
        match route.kind {
            RouteType::Ws => Some("A browser cannot open a WebSocket."),
            RouteType::Http if !matches!(route.method, Method::Get | Method::All) => {
                Some("A browser opens only what answers GET.")
            }
            _ => (!environment.server.is_up()).then_some("Start the Mock Server first."),
        }
    }

    /// Where clients reach the selected Route while its Mock Server runs.
    pub fn route_address(&self) -> Option<String> {
        let environment = self.selected_environment()?;
        let route = environment.document()?.selected_route()?;
        // Nobody can ask the address that means every interface.
        let address = environment.address()?.replace("//0.0.0.0:", "//localhost:");
        let address = match route.kind {
            RouteType::Ws => address.replacen("http", "ws", 1),
            RouteType::Http | RouteType::Crud => address,
        };
        let base = address.trim_end_matches('/');
        Some(format!("{base}/{}", route.endpoint))
    }

    pub(super) fn server(&mut self, action: &Action) -> Vec<Effect> {
        match *action {
            Action::Start(id) => self.start(id, false),
            Action::Restart(id) => self.start(id, true),
            Action::RestartSlow(id) => {
                if let Some(entry) = self.environment_mut(id)
                    && let Server::Restarting { slow, .. } = &mut entry.server
                {
                    *slow = true;
                }
                Vec::new()
            }
            Action::Stop(id) => self.stop(id),
            Action::Started(id, ref result) => self.started(id, result.clone()),
            Action::Stopped(id) => self.stopped(id),
            _ => Vec::new(),
        }
    }

    pub(super) fn start(&mut self, id: EnvironmentId, restart: bool) -> Vec<Effect> {
        let settings = self.settings.served();
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let next = match entry.server {
            Server::Running { port } if restart => Server::Restarting { port, slow: false },
            Server::Stopped | Server::Failed(_) if !restart => Server::Starting,
            _ => return Vec::new(),
        };
        let Content::Loaded(document) = &entry.content else {
            return Vec::new();
        };
        let folder = entry.folder();
        let listening = entry.listens_on();
        let transactions = Arc::clone(&entry.logs.store);
        let environment = Box::new(document.environment.clone());
        let disabled: Vec<String> = document.disabled.iter().cloned().collect();
        entry.server = next;
        entry.stale = false;
        entry.problems.clear();
        entry.started = listening.map(|listening| Started {
            listening,
            settings,
        });
        let options = Box::new(self.server_options(folder, disabled));
        transactions.set_limit(options.max_transactions);
        let mut effects = vec![Effect::Start {
            id,
            environment,
            options,
            transactions,
        }];
        if restart {
            let slow = Box::new(Action::RestartSlow(id));
            effects.push(Effect::Later(SLOW_RESTART, slow));
        }
        effects
    }

    fn stop(&mut self, id: EnvironmentId) -> Vec<Effect> {
        match self.environment_mut(id) {
            Some(entry) if matches!(entry.server, Server::Running { .. }) => {
                entry.server = Server::Stopping;
                vec![Effect::Stop(id)]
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
        let name = entry.name();
        let (server, said) = match result {
            Ok(port) => (
                Server::Running { port },
                format!("{name} is running on port {port}"),
            ),
            Err(reason) => {
                let said = format!("{name} did not start: {reason}");
                (Server::Failed(reason), said)
            }
        };
        entry.server = server;
        let stale = mem::take(&mut entry.stale);
        let update = stale.then(|| self.update_server(id)).flatten();
        let mut effects: Vec<Effect> = update.into_iter().collect();
        effects.push(Effect::Announce(said));
        effects
    }

    fn stopped(&mut self, id: EnvironmentId) -> Vec<Effect> {
        match self.environment_mut(id) {
            Some(entry) if entry.server == Server::Stopping => {
                entry.server = Server::Stopped;
                vec![Effect::Announce(format!("{} stopped", entry.name()))]
            }
            _ => Vec::new(),
        }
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
        Some(Effect::Update {
            id,
            environment: Box::new(document.environment.clone()),
            disabled_routes: document.disabled.iter().cloned().collect(),
        })
    }
}
