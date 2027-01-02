//! What every view says of an Environment's Mock Server, and what its controls do.

use super::{Content, EnvironmentId, OpenEnvironment, Server, ServerAction, Workspace};

/// The state of an Environment, as it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    /// Its file cannot be opened.
    Unread,
    Stopped,
    Starting,
    Running,
    NeedsRestart,
    /// Only a restart that takes long is said to be one.
    Restarting,
    Stopping,
    Failed,
}

impl Status {
    pub const fn words(self) -> &'static str {
        match self {
            Self::Loading => "Loading",
            Self::Unread => "Cannot open",
            Self::Stopped => "Stopped",
            Self::Starting => "Starting",
            Self::Running => "Running",
            Self::NeedsRestart => "Needs restart",
            Self::Restarting => "Restarting",
            Self::Stopping => "Stopping",
            Self::Failed => "Did not start",
        }
    }

    /// What a Mock Server is doing, as a sentence.
    pub fn sentence(self) -> String {
        format!("The Mock Server is {}.", self.words().to_lowercase())
    }
}

/// What the main control of a Mock Server is for. Of several Mock Servers, the first of these that
/// one needs is what the control for all is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Press {
    Start,
    Restart,
    Stop,
}

impl Press {
    pub fn words(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Restart => "Restart",
            Self::Stop => "Stop",
        }
    }

    /// What it does, in full.
    pub fn help(self) -> &'static str {
        match self {
            Self::Start => "Start the Mock Server",
            Self::Restart => "Restart to apply the changes",
            Self::Stop => "Stop the Mock Server",
        }
    }

    pub fn action(self, id: EnvironmentId) -> ServerAction {
        match self {
            Self::Start => ServerAction::Start(id),
            Self::Restart => ServerAction::Restart(id),
            Self::Stop => ServerAction::Stop(id),
        }
    }
}

/// The main control of a Mock Server, which has the shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub press: Press,
    /// What goes on, if the control is off until that is over.
    pub doing: Option<Status>,
}

impl Control {
    /// What goes on, or else what a press does.
    pub fn words(self) -> &'static str {
        self.doing.map_or(self.press.words(), Status::words)
    }

    pub fn why_off(self) -> Option<String> {
        self.doing.map(Status::sentence)
    }

    /// What a press does now.
    pub fn ready(self) -> Option<Press> {
        self.doing.is_none().then_some(self.press)
    }
}

impl OpenEnvironment {
    pub fn status(&self) -> Status {
        match (&self.content, &self.server) {
            (Content::Loading, _) => Status::Loading,
            (Content::Failed(_), _) => Status::Unread,
            (_, Server::Stopped) => Status::Stopped,
            (_, Server::Starting) => Status::Starting,
            (_, Server::Restarting { slow: true, .. }) => Status::Restarting,
            (_, Server::Running { .. } | Server::Restarting { .. }) if self.needs_restart => {
                Status::NeedsRestart
            }
            (_, Server::Running { .. } | Server::Restarting { .. }) => Status::Running,
            (_, Server::Stopping) => Status::Stopping,
            (_, Server::Failed(_)) => Status::Failed,
        }
    }

    /// The main control of its Mock Server: none while there is no Environment to serve.
    pub fn control(&self) -> Option<Control> {
        self.document()?;
        let running = if self.needs_restart {
            Press::Restart
        } else {
            Press::Stop
        };
        let (press, doing) = match self.server {
            Server::Stopped | Server::Failed(_) => (Press::Start, None),
            Server::Starting => (Press::Start, Some(Status::Starting)),
            Server::Running { .. } => (running, None),
            Server::Restarting { .. } => (running, Some(Status::Restarting)),
            Server::Stopping => (Press::Stop, Some(Status::Stopping)),
        };
        Some(Control { press, doing })
    }
}

impl Workspace {
    /// The control for all Mock Servers, and what it does now: it starts or restarts every one that
    /// is not running as it should, or stops all if each is. Nothing is left to do while all of
    /// them are on their way.
    pub fn control_all(&self) -> (Press, Vec<ServerAction>) {
        let ready = |e: &OpenEnvironment| Some((e.control()?.ready()?, e.id));
        let ready: Vec<_> = self.environments.iter().filter_map(ready).collect();
        let first = ready.iter().map(|(press, _)| *press).min();
        let press = first.unwrap_or_else(|| {
            let up = self.environments.iter().any(|e| e.server.is_up());
            if up { Press::Stop } else { Press::Start }
        });
        let wanted = ready
            .into_iter()
            .filter(|(each, _)| (*each == Press::Stop) == (press == Press::Stop));
        (press, wanted.map(|(each, id)| each.action(id)).collect())
    }
}
