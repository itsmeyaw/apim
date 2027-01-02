//! One entry of the list of open Environments.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use mockaw_core::{Route, RouteType, TlsOptions};

use super::preferences::Served;
use super::told::callback_failure;
use super::{Disk, Document, EnvironmentId, Logs, MAX_PROBLEMS, Save, Told, curl};

#[derive(Debug)]
pub struct OpenEnvironment {
    pub id: EnvironmentId,
    pub path: PathBuf,
    pub content: Content,
    pub server: Server,
    /// What was shown of it last.
    pub(super) view: View,
    /// The page of Setup that was shown last.
    pub setup: View,
    pub save: Save,
    /// What the file holds instead of what is shown, until the user decides.
    pub disk: Option<Disk>,
    /// The running Mock Server listens differently from what the Environment now says.
    pub needs_restart: bool,
    /// What the Mock Server was last started with.
    pub(super) started: Option<Started>,
    /// How many of its starts are over, so that what was set to follow one is not taken for
    /// another.
    pub starts: u64,
    /// Something changed that the Mock Server being started does not have.
    pub(super) stale: bool,
    /// The user asked to close it, and it has edits that are not in its file.
    pub closing: bool,
    /// What was selected when this was opened.
    pub(super) before: Option<EnvironmentId>,
    /// What was replaced by a default when the file was opened.
    pub repairs: Vec<Told>,
    /// What the last import of a specification into it left out.
    pub left_out: Vec<String>,
    /// What the Mock Server reported since it was last started.
    pub problems: Vec<String>,
    pub logs: Logs,
}

/// Where a Mock Server listens: host, port and TLS.
pub(super) type Listening = (String, u16, TlsOptions);

/// What a Mock Server only reads when it starts.
#[derive(Debug)]
pub(super) struct Started {
    pub(super) listening: Listening,
    pub(super) settings: Served,
}

#[derive(Debug)]
pub enum Content {
    Loading,
    Loaded(Box<Document>),
    /// Why the file cannot be opened.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Server {
    Stopped,
    Starting,
    Running {
        port: u16,
    },
    /// Running, while it is stopped and started again.
    Restarting {
        port: u16,
        /// It has taken long enough to be said.
        slow: bool,
    },
    Stopping,
    /// Why it did not start.
    Failed(String),
}

impl Server {
    /// Whether it serves: a restart shows as running, so that nothing comes and goes for it.
    pub fn is_up(&self) -> bool {
        matches!(self, Self::Running { .. } | Self::Restarting { .. })
    }

    /// Whether an answer to a start is waited for.
    pub(super) fn is_starting(&self) -> bool {
        matches!(self, Self::Starting | Self::Restarting { .. })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum View {
    #[default]
    Routes,
    Data,
    Headers,
    Callbacks,
    Logs,
    Proxy,
    Settings,
}

impl View {
    pub const ALL: [Self; 7] = [
        Self::Routes,
        Self::Data,
        Self::Headers,
        Self::Callbacks,
        Self::Logs,
        Self::Proxy,
        Self::Settings,
    ];

    /// Whether it is a page of the tab Setup.
    pub fn is_setup(self) -> bool {
        !matches!(self, Self::Routes | Self::Logs)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Routes => "Routes",
            Self::Data => "Data",
            Self::Headers => "Headers",
            Self::Callbacks => "Callbacks",
            Self::Logs => "Logs",
            Self::Proxy => "Proxy",
            Self::Settings => "Settings",
        }
    }
}

impl OpenEnvironment {
    pub(super) fn new(id: EnvironmentId, path: PathBuf) -> Self {
        Self {
            id,
            path,
            content: Content::Loading,
            server: Server::Stopped,
            view: View::Routes,
            setup: View::Settings,
            save: Save::default(),
            disk: None,
            needs_restart: false,
            started: None,
            starts: 0,
            stale: false,
            closing: false,
            before: None,
            repairs: Vec::new(),
            left_out: Vec::new(),
            problems: Vec::new(),
            logs: Logs::default(),
        }
    }

    /// Whether `problem` is not listed yet.
    pub(super) fn takes_problem(&self, problem: &str) -> bool {
        !self.problems.iter().any(|listed| listed == problem)
    }

    /// Lists `problem` as the newest. The oldest makes room for it.
    pub(super) fn add_problem(&mut self, problem: String) {
        if self.takes_problem(&problem) {
            if self.problems.len() >= MAX_PROBLEMS {
                self.problems.remove(0);
            }
            self.problems.push(problem);
        }
    }

    /// The problems that Logs do not hold as failed Callbacks, also if their filter hides those.
    pub fn problems_not_in_logs(&self) -> Vec<&String> {
        let kept = self.logs.store.list();
        let failed: HashSet<String> = kept
            .iter()
            .filter(|transaction| transaction.status == 0)
            .filter_map(|transaction| {
                let reason = transaction.response_body.as_ref()?.text().0;
                Some(callback_failure(transaction.callback.as_ref()?, &reason))
            })
            .collect();
        let missing = self.problems.iter().filter(|told| !failed.contains(*told));
        missing.collect()
    }

    /// The Environment's name, or the file's while there is none to show.
    pub fn name(&self) -> String {
        match &self.content {
            Content::Loaded(document) if !document.environment.name.is_empty() => {
                document.environment.name.clone()
            }
            _ => self.path.file_name().map_or_else(
                || self.path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
        }
    }

    /// Whether its Mock Server could run and does not. One that did not start says why instead.
    pub(super) fn is_stopped(&self) -> bool {
        self.document().is_some() && self.server == Server::Stopped
    }

    pub fn document(&self) -> Option<&Document> {
        match &self.content {
            Content::Loaded(document) => Some(document),
            Content::Loading | Content::Failed(_) => None,
        }
    }

    pub(super) fn document_mut(&mut self) -> Option<&mut Document> {
        match &mut self.content {
            Content::Loaded(document) => Some(document),
            Content::Loading | Content::Failed(_) => None,
        }
    }

    pub(super) fn listens_on(&self) -> Option<Listening> {
        let environment = &self.document()?.environment;
        Some((
            environment.hostname.clone(),
            environment.port,
            environment.tls_options.clone(),
        ))
    }

    /// The folder of the Environment File, where its relative paths start.
    pub fn folder(&self) -> PathBuf {
        self.path
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf)
    }

    /// Where clients reach the Mock Server.
    pub fn address(&self) -> Option<String> {
        let origin = self.origin()?;
        let prefix = self
            .document()?
            .environment
            .endpoint_prefix
            .trim_matches('/');
        Some(format!("{origin}/{prefix}"))
    }

    /// Where a client on this computer reaches `route`.
    pub fn url_of(&self, route: &Route) -> Option<String> {
        // No client can ask the address that means every interface.
        let address = self.address()?.replace("//0.0.0.0:", "//localhost:");
        let address = match route.kind {
            RouteType::Ws => address.replacen("http", "ws", 1),
            RouteType::Http | RouteType::Crud => address,
        };
        Some(format!(
            "{}/{}",
            address.trim_end_matches('/'),
            route.endpoint
        ))
    }

    /// A command that sends the Mock Server a first request: to the first Route that is on and
    /// whose path stands for itself, else to the address alone.
    pub fn sample_command(&self) -> Option<String> {
        let address = self.address()?;
        let document = self.document()?;
        let plain = |c: char| c.is_ascii_alphanumeric() || "/._-~%".contains(c);
        let route = document.environment.routes.iter().find(|route| {
            route.kind != RouteType::Ws
                && !document.disabled.contains(&route.uuid)
                && route.endpoint.chars().all(plain)
        });
        Some(curl::sample(&address, route))
    }

    /// The scheme, host and port of the Mock Server.
    pub fn origin(&self) -> Option<String> {
        let environment = &self.document()?.environment;
        // A running Mock Server listens where it was started, whatever the settings now say.
        let (hostname, tls, port) = match (&self.server, &self.started) {
            (&Server::Running { port } | &Server::Restarting { port, .. }, Some(started)) => {
                let (hostname, _, tls) = &started.listening;
                (hostname, tls.enabled, port)
            }
            _ => (
                &environment.hostname,
                environment.tls_options.enabled,
                environment.port,
            ),
        };
        let scheme = if tls { "https" } else { "http" };
        let host = match hostname.as_str() {
            "" => "localhost".to_owned(),
            host if host.contains(':') => format!("[{host}]"),
            host => host.to_owned(),
        };
        Some(format!("{scheme}://{host}:{port}"))
    }
}
