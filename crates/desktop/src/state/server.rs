//! Starting, stopping and updating the Mock Servers.

use std::mem;
use std::sync::Arc;

use super::{Action, Content, Effect, EnvironmentId, OpenEnvironment, Server, Workspace};

impl OpenEnvironment {
    /// Whether a Mock Server is running or about to.
    pub(super) fn serving(&self) -> bool {
        matches!(self.server, Server::Starting | Server::Running { .. })
    }
}

impl Workspace {
    pub(super) fn server(&mut self, action: &Action) -> Vec<Effect> {
        match *action {
            Action::Start(id) => self.start(id, false),
            Action::Restart(id) => self.start(id, true),
            Action::Stop(id) => self.stop(id),
            Action::Started(id, ref result) => self.started(id, result.clone()),
            Action::Stopped(id) => self.stopped(id),
            _ => Vec::new(),
        }
    }

    pub(super) fn start(&mut self, id: EnvironmentId, restart: bool) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let allowed = match entry.server {
            Server::Running { .. } => restart,
            Server::Stopped | Server::Failed(_) => !restart,
            Server::Starting | Server::Stopping => false,
        };
        let Content::Loaded(document) = &entry.content else {
            return Vec::new();
        };
        if !allowed {
            return Vec::new();
        }
        let folder = entry.folder();
        let transactions = Arc::clone(&entry.logs.store);
        let environment = Box::new(document.environment.clone());
        let disabled: Vec<String> = document.disabled.iter().cloned().collect();
        entry.started_on = (
            document.environment.hostname.clone(),
            document.environment.tls_options.enabled,
        );
        entry.server = Server::Starting;
        entry.needs_restart = false;
        entry.stale = false;
        entry.problems.clear();
        let options = Box::new(self.server_options(folder, disabled));
        transactions.set_limit(options.max_transactions);
        vec![Effect::Start {
            id,
            environment,
            options,
            transactions,
        }]
    }

    fn stop(&mut self, id: EnvironmentId) -> Vec<Effect> {
        match self.environment_mut(id) {
            Some(entry) if matches!(entry.server, Server::Running { .. }) => {
                entry.server = Server::Stopping;
                entry.needs_restart = false;
                vec![Effect::Stop(id)]
            }
            _ => Vec::new(),
        }
    }

    fn started(&mut self, id: EnvironmentId, result: Result<u16, String>) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if entry.server != Server::Starting {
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
                entry.needs_restart = false;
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
        entry.stale |= entry.server == Server::Starting;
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
