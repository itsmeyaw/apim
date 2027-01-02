//! Starting, stopping and updating the Mock Servers.

use std::mem;
use std::sync::Arc;

use mockaw_core::{Method, RouteType};

use super::environment::Started;
use super::preferences::{Served, Settings};
use super::{
    Action, BackgroundEffect, Content, Effect, EnvironmentId, OpenEnvironment, SLOW_RESTART,
    Server, ServerEffect, WindowEffect, Workspace,
};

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
        let starts = entry.starts;
        entry.server = next;
        entry.stale = false;
        entry.problems.clear();
        entry.started = listening.map(|listening| Started {
            listening,
            settings,
        });
        let options = Box::new(self.server_options(folder, disabled));
        transactions.set_limit(options.max_transactions);
        let start = ServerEffect::Start {
            environment,
            options,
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
