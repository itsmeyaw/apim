//! What the app knows: the open Environments, the selection, the state of their Mock Servers and
//! the messages for the user. No UI here: an [`Action`] goes in and the [`Effect`]s that have to be
//! carried out come back.

use std::collections::HashSet;
use std::mem;
use std::path::{Path, PathBuf};

use mockaw_core::{ChildType, Environment, Folder, FolderChild, Opened, Route, RouteResponse};

/// How many server problems one Environment keeps.
pub const MAX_PROBLEMS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EnvironmentId(u64);

/// One entry of the list of open Environments.
#[derive(Debug)]
pub struct OpenEnvironment {
    pub id: EnvironmentId,
    pub path: PathBuf,
    pub content: Content,
    pub server: Server,
    /// What was replaced by a default when the file was opened.
    pub repairs: Vec<String>,
    /// What the Mock Server reported since it was last started.
    pub problems: Vec<String>,
}

#[derive(Debug)]
pub enum Content {
    Loading,
    Loaded(Box<Document>),
    /// Why the file cannot be opened.
    Failed(String),
}

/// An Environment read from its file, and what is selected in it.
#[derive(Debug)]
pub struct Document {
    pub environment: Environment,
    /// UUID of the selected Route.
    pub route: Option<String>,
    /// UUID of the selected Response.
    pub response: Option<String>,
    /// UUIDs of closed Folders.
    pub collapsed: HashSet<String>,
    /// UUIDs of Routes an old file had switched off.
    pub disabled_routes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Server {
    Stopped,
    Starting,
    Running {
        port: u16,
    },
    Stopping,
    /// Why it did not start.
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

/// A line of the Route list.
#[derive(Clone, Copy, Debug)]
pub struct TreeRow<'a> {
    pub depth: usize,
    pub item: TreeItem<'a>,
}

#[derive(Clone, Copy, Debug)]
pub enum TreeItem<'a> {
    Folder { folder: &'a Folder, open: bool },
    Route(&'a Route),
}

impl Document {
    fn new(opened: Opened) -> Self {
        let mut document = Self {
            environment: opened.environment,
            route: None,
            response: None,
            collapsed: opened.collapsed_folders.into_iter().collect(),
            disabled_routes: opened.disabled_routes,
        };
        let first = rows_of(&document.environment, &HashSet::new())
            .into_iter()
            .find_map(|row| match row.item {
                TreeItem::Route(route) => Some(route.uuid.clone()),
                TreeItem::Folder { .. } => None,
            });
        if let Some(uuid) = first {
            document.select_route(&uuid);
        }
        document
    }

    fn select_route(&mut self, uuid: &str) {
        let route = self.environment.routes.iter().find(|r| r.uuid == uuid);
        self.response = route
            .and_then(|r| r.responses.first())
            .map(|r| r.uuid.clone());
        self.route = route.map(|r| r.uuid.clone());
    }

    /// The Route list in the order it is shown, without what closed Folders hide.
    pub fn rows(&self) -> Vec<TreeRow<'_>> {
        rows_of(&self.environment, &self.collapsed)
    }

    pub fn selected_route(&self) -> Option<&Route> {
        let uuid = self.route.as_ref()?;
        self.environment.routes.iter().find(|r| &r.uuid == uuid)
    }

    pub fn selected_response(&self) -> Option<&RouteResponse> {
        let uuid = self.response.as_ref()?;
        let responses = &self.selected_route()?.responses;
        responses.iter().find(|r| &r.uuid == uuid)
    }
}

/// Walks `root_children` and the Folders, without recursion so that deep nesting cannot overflow.
/// Opening a file leaves every Route and Folder with one reference at most, so this ends.
fn rows_of<'a>(environment: &'a Environment, collapsed: &HashSet<String>) -> Vec<TreeRow<'a>> {
    let mut rows = Vec::new();
    let level = |children: &'a [FolderChild], depth| children.iter().rev().map(move |c| (c, depth));
    let mut next: Vec<(&FolderChild, usize)> = level(&environment.root_children, 0).collect();
    while let Some((child, depth)) = next.pop() {
        match child.kind {
            ChildType::Route => {
                let route = environment.routes.iter().find(|r| r.uuid == child.uuid);
                rows.extend(route.map(|route| TreeRow {
                    depth,
                    item: TreeItem::Route(route),
                }));
            }
            ChildType::Folder => {
                let folder = environment.folders.iter().find(|f| f.uuid == child.uuid);
                let Some(folder) = folder else { continue };
                let open = !collapsed.contains(&folder.uuid);
                rows.push(TreeRow {
                    depth,
                    item: TreeItem::Folder { folder, open },
                });
                if open {
                    next.extend(level(&folder.children, depth + 1));
                }
            }
        }
    }
    rows
}

impl OpenEnvironment {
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

    pub fn document(&self) -> Option<&Document> {
        match &self.content {
            Content::Loaded(document) => Some(document),
            Content::Loading | Content::Failed(_) => None,
        }
    }

    /// Where clients reach the Mock Server.
    pub fn address(&self) -> Option<String> {
        let environment = &self.document()?.environment;
        let scheme = if environment.tls_options.enabled {
            "https"
        } else {
            "http"
        };
        let host = match environment.hostname.as_str() {
            "" => "localhost".to_owned(),
            host if host.contains(':') => format!("[{host}]"),
            host => host.to_owned(),
        };
        let port = match self.server {
            Server::Running { port } => port,
            _ => environment.port,
        };
        let prefix = environment.endpoint_prefix.trim_matches('/');
        Some(format!("{scheme}://{host}:{port}/{prefix}"))
    }
}

/// Something the user did, or that the background reports.
#[derive(Debug)]
pub enum Action {
    /// The app started, asked to open these files.
    Launch(Vec<PathBuf>),
    Open(Vec<PathBuf>),
    /// Reads a file again that could not be opened.
    Retry(EnvironmentId),
    Close(EnvironmentId),
    Select(EnvironmentId),
    Show(View),
    SelectRoute(String),
    SelectResponse(String),
    ToggleFolder(String),
    Start(EnvironmentId),
    Stop(EnvironmentId),
    Restart(EnvironmentId),
    DismissRepairs(EnvironmentId),
    DismissProblems(EnvironmentId),
    DismissMessages,
    /// The list of open Environments from the last run. Without `writable` it must not be saved
    /// over.
    ListRead {
        paths: Vec<PathBuf>,
        problem: Option<String>,
        writable: bool,
    },
    Loaded(EnvironmentId, Result<Box<Opened>, String>),
    /// The port the Mock Server listens on, or why it did not start.
    Started(EnvironmentId, Result<u16, String>),
    Stopped(EnvironmentId),
    ServerProblem(EnvironmentId, String),
    /// Something that concerns no Environment went wrong.
    Failed(String),
}

/// Work to do outside the state.
#[derive(Debug)]
pub enum Effect {
    ReadList,
    SaveList(Vec<PathBuf>),
    Load(EnvironmentId, PathBuf),
    /// Starts the Mock Server, stopping the one already running for this id.
    Start {
        id: EnvironmentId,
        environment: Box<Environment>,
        folder: PathBuf,
        disabled_routes: Vec<String>,
    },
    Stop(EnvironmentId),
    /// Tells screen readers.
    Announce(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum List {
    /// Not read yet, so saving now would lose it.
    #[default]
    Unread,
    Writable,
    ReadOnly,
}

#[derive(Debug, Default)]
pub struct Workspace {
    pub environments: Vec<OpenEnvironment>,
    pub selected: Option<EnvironmentId>,
    pub view: View,
    /// Problems that belong to no Environment.
    pub messages: Vec<String>,
    list: List,
    /// Files asked for at launch, opened after the ones in the list.
    requested: Vec<PathBuf>,
    next_id: u64,
}

impl Workspace {
    pub fn environment(&self, id: EnvironmentId) -> Option<&OpenEnvironment> {
        self.environments.iter().find(|e| e.id == id)
    }

    pub fn selected_environment(&self) -> Option<&OpenEnvironment> {
        self.environment(self.selected?)
    }

    fn environment_mut(&mut self, id: EnvironmentId) -> Option<&mut OpenEnvironment> {
        self.environments.iter_mut().find(|e| e.id == id)
    }

    fn document_mut(&mut self) -> Option<&mut Document> {
        let id = self.selected?;
        match &mut self.environment_mut(id)?.content {
            Content::Loaded(document) => Some(document),
            Content::Loading | Content::Failed(_) => None,
        }
    }

    pub fn apply(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Launch(paths) => {
                self.requested = paths;
                vec![Effect::ReadList]
            }
            Action::ListRead {
                paths,
                problem,
                writable,
            } => self.list_read(&paths, problem, writable),
            Action::Open(paths) => self.open(paths),
            Action::Retry(id) => self.retry(id),
            Action::Close(id) => self.close(id),
            Action::Start(id) => self.start(id, false),
            Action::Restart(id) => self.start(id, true),
            Action::Stop(id) => self.stop(id),
            Action::Loaded(id, result) => {
                self.loaded(id, result);
                Vec::new()
            }
            Action::Started(id, result) => self.started(id, result),
            Action::Stopped(id) => self.stopped(id),
            Action::Select(_)
            | Action::Show(_)
            | Action::SelectRoute(_)
            | Action::SelectResponse(_)
            | Action::ToggleFolder(_) => {
                self.navigate(action);
                Vec::new()
            }
            Action::DismissRepairs(_)
            | Action::DismissProblems(_)
            | Action::DismissMessages
            | Action::ServerProblem(..)
            | Action::Failed(_) => {
                self.report(action);
                Vec::new()
            }
        }
    }

    fn navigate(&mut self, action: Action) {
        match action {
            Action::Select(id) if self.environment(id).is_some() => self.selected = Some(id),
            Action::Show(view) => self.view = view,
            Action::SelectRoute(uuid) => {
                if let Some(document) = self.document_mut() {
                    document.select_route(&uuid);
                }
            }
            Action::SelectResponse(uuid) => {
                if let Some(document) = self.document_mut() {
                    document.response = Some(uuid);
                }
            }
            Action::ToggleFolder(uuid) => {
                if let Some(document) = self.document_mut()
                    && !document.collapsed.remove(&uuid)
                {
                    document.collapsed.insert(uuid);
                }
            }
            _ => {}
        }
    }

    fn report(&mut self, action: Action) {
        match action {
            Action::DismissRepairs(id) => {
                if let Some(entry) = self.environment_mut(id) {
                    entry.repairs.clear();
                }
            }
            Action::DismissProblems(id) => {
                if let Some(entry) = self.environment_mut(id) {
                    entry.problems.clear();
                }
            }
            Action::DismissMessages => self.messages.clear(),
            Action::ServerProblem(id, problem) => {
                if let Some(entry) = self.environment_mut(id)
                    && entry.problems.len() < MAX_PROBLEMS
                {
                    entry.problems.push(problem);
                }
            }
            Action::Failed(message) => self.messages.push(message),
            _ => {}
        }
    }

    /// Adds `path` at `position` unless it is open already. Returns its id and the load to do.
    fn add(&mut self, position: usize, path: PathBuf) -> (EnvironmentId, Option<Effect>) {
        if let Some(open) = self.environments.iter().find(|e| e.path == path) {
            return (open.id, None);
        }
        self.next_id += 1;
        let id = EnvironmentId(self.next_id);
        let load = Effect::Load(id, path.clone());
        self.environments.insert(
            position,
            OpenEnvironment {
                id,
                path,
                content: Content::Loading,
                server: Server::Stopped,
                repairs: Vec::new(),
                problems: Vec::new(),
            },
        );
        (id, Some(load))
    }

    fn save_list(&self) -> Option<Effect> {
        let paths = self.environments.iter().map(|e| e.path.clone()).collect();
        (self.list == List::Writable).then(|| Effect::SaveList(paths))
    }

    fn open(&mut self, paths: Vec<PathBuf>) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut first = None;
        let before = self.environments.len();
        for path in paths {
            let (id, load) = self.add(self.environments.len(), path);
            first.get_or_insert(id);
            // Asking for a file that could not be opened reads it again.
            effects.extend(load.map_or_else(|| self.retry(id), |load| vec![load]));
        }
        self.selected = first.or(self.selected);
        if self.environments.len() > before {
            effects.extend(self.save_list());
        }
        effects
    }

    fn list_read(
        &mut self,
        paths: &[PathBuf],
        problem: Option<String>,
        writable: bool,
    ) -> Vec<Effect> {
        self.messages.extend(problem);
        let mut effects = Vec::new();
        // In front of anything opened while the list was still being read.
        let mut position = 0;
        for path in paths {
            let (_, load) = self.add(position, path.clone());
            position += usize::from(load.is_some());
            effects.extend(load);
        }
        self.list = if writable {
            List::Writable
        } else {
            List::ReadOnly
        };
        let requested = mem::take(&mut self.requested);
        effects.extend(self.open(requested));
        self.selected = self.selected.or(self.environments.first().map(|e| e.id));
        // `open` saves if it added a file; this covers files opened before the list arrived.
        let saved = effects.iter().any(|e| matches!(e, Effect::SaveList(_)));
        if !saved && self.environments.iter().map(|e| &e.path).ne(paths) {
            effects.extend(self.save_list());
        }
        effects
    }

    fn retry(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if !matches!(entry.content, Content::Failed(_)) {
            return Vec::new();
        }
        entry.content = Content::Loading;
        vec![Effect::Load(id, entry.path.clone())]
    }

    fn close(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(position) = self.environments.iter().position(|e| e.id == id) else {
            return Vec::new();
        };
        let closed = self.environments.remove(position);
        let mut effects = Vec::new();
        if !matches!(closed.server, Server::Stopped | Server::Failed(_)) {
            effects.push(Effect::Stop(id));
        }
        if self.selected == Some(id) {
            let neighbour = self.environments.get(position);
            self.selected = neighbour.or(self.environments.last()).map(|e| e.id);
        }
        effects.extend(self.save_list());
        effects
    }

    fn loaded(&mut self, id: EnvironmentId, result: Result<Box<Opened>, String>) {
        let Some(entry) = self.environment_mut(id) else {
            return;
        };
        match result {
            Ok(mut opened) => {
                entry.repairs = mem::take(&mut opened.repairs);
                entry.content = Content::Loaded(Box::new(Document::new(*opened)));
            }
            Err(reason) => entry.content = Content::Failed(reason),
        }
    }

    fn start(&mut self, id: EnvironmentId, restart: bool) -> Vec<Effect> {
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
        let folder = entry
            .path
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf);
        let start = Effect::Start {
            id,
            environment: Box::new(document.environment.clone()),
            folder,
            disabled_routes: document.disabled_routes.clone(),
        };
        entry.server = Server::Starting;
        entry.problems.clear();
        vec![start]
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
                (Server::Failed(reason), said)
            }
        };
        entry.server = server;
        vec![Effect::Announce(said)]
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
}
