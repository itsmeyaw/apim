//! An Environment read from its file: what is selected in it and the Route list as it is shown.

use std::collections::{BTreeSet, HashMap, HashSet};

use mockaw_core::{ChildType, Environment, FolderChild, Opened, Route, RouteResponse, RouteType};

/// A line of the Route list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// UUID of the Route or Folder.
    pub uuid: String,
    pub depth: u16,
    pub item: RowItem,
}

/// What a [`Row`] shows: a position in `environment.folders` or `environment.routes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowItem {
    Folder { index: usize, open: bool },
    Route { index: usize },
}

/// An Environment and what is selected in it.
#[derive(Debug)]
pub struct Document {
    pub environment: Environment,
    /// UUID of the selected Route.
    pub route: Option<String>,
    /// UUID of the selected Response.
    pub response: Option<String>,
    /// UUID of the Data Bucket shown in the Data view.
    pub bucket: Option<String>,
    /// UUID of the Callback shown in the Callbacks view.
    pub callback: Option<String>,
    /// UUIDs of closed Folders.
    pub collapsed: BTreeSet<String>,
    /// UUIDs of switched off Routes.
    pub disabled: BTreeSet<String>,
    /// Only Routes that match it are listed.
    pub filter: String,
    /// UUIDs of Routes whose requests an earlier Route of the list takes.
    pub duplicates: HashSet<String>,
    /// The Route list in the order it is shown.
    pub rows: Vec<Row>,
    /// Counts the changes to `rows`.
    pub version: u64,
}

/// Whether every word of `filter` is in the Route's type, method, path or documentation.
fn matches(route: &Route, filter: &str) -> bool {
    let text = format!(
        "{} {} /{} {}",
        route.kind.as_str(),
        route.method.as_str(),
        route.endpoint,
        route.documentation
    )
    .to_lowercase();
    filter
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// The Route list: the tree of `root_children` and the Folders, or with a filter the matching
/// Routes alone. It does not recurse, so that deep nesting cannot overflow. Opening and editing
/// leave every Route and Folder with one reference at most, so this ends.
fn rows(environment: &Environment, collapsed: &BTreeSet<String>, filter: &str) -> Vec<Row> {
    let routes: HashMap<&str, usize> = environment
        .routes
        .iter()
        .enumerate()
        .map(|(index, r)| (r.uuid.as_str(), index))
        .collect();
    let folders: HashMap<&str, usize> = environment
        .folders
        .iter()
        .enumerate()
        .map(|(index, f)| (f.uuid.as_str(), index))
        .collect();
    let filtered = !filter.trim().is_empty();
    let level = |children: &'_ [FolderChild], depth: u16| -> Vec<(ChildType, String, u16)> {
        let item = |c: &FolderChild| (c.kind, c.uuid.clone(), depth);
        children.iter().rev().map(item).collect()
    };
    let mut list = Vec::new();
    let mut next = level(&environment.root_children, 0);
    while let Some((kind, uuid, depth)) = next.pop() {
        match kind {
            ChildType::Route => {
                let found = routes.get(uuid.as_str()).copied();
                let shown =
                    found.filter(|&index| !filtered || matches(&environment.routes[index], filter));
                list.extend(shown.map(|index| Row {
                    uuid,
                    depth: if filtered { 0 } else { depth },
                    item: RowItem::Route { index },
                }));
            }
            ChildType::Folder => {
                let Some(&index) = folders.get(uuid.as_str()) else {
                    continue;
                };
                let open = filtered || !collapsed.contains(&uuid);
                if open {
                    let children = &environment.folders[index].children;
                    next.extend(level(children, depth.saturating_add(1)));
                }
                if !filtered {
                    let item = RowItem::Folder { index, open };
                    list.push(Row { uuid, depth, item });
                }
            }
        }
    }
    list
}

/// The Routes whose requests an earlier Route of the list takes. Only Routes of the same path can.
fn duplicates(environment: &Environment) -> HashSet<String> {
    let mut earlier: HashMap<&str, Vec<&Route>> = HashMap::new();
    let mut found = HashSet::new();
    for row in rows(environment, &BTreeSet::new(), "") {
        let RowItem::Route { index } = row.item else {
            continue;
        };
        let route = &environment.routes[index];
        let same = earlier.entry(&route.endpoint).or_default();
        if same.iter().any(|other| other.covers(route)) {
            found.insert(row.uuid);
        }
        same.push(route);
    }
    found
}

impl Document {
    pub(super) fn new(opened: Opened) -> Self {
        let bucket = opened.environment.data.first().map(|b| b.uuid.clone());
        let callback = opened.environment.callbacks.first().map(|c| c.uuid.clone());
        let mut document = Self {
            environment: opened.environment,
            route: None,
            response: None,
            bucket,
            callback,
            collapsed: opened.collapsed_folders.into_iter().collect(),
            disabled: opened.disabled_routes.into_iter().collect(),
            filter: String::new(),
            duplicates: HashSet::new(),
            rows: Vec::new(),
            version: 0,
        };
        document.refresh();
        document.select_first_route();
        document
    }

    /// Keeps from `old`, the same Environment before its file was read again, what the file does
    /// not hold.
    pub(super) fn carry_over(&mut self, old: &Self) {
        self.collapsed.clone_from(&old.collapsed);
        self.disabled.clone_from(&old.disabled);
        self.filter.clone_from(&old.filter);
        self.version = old.version;
        self.refresh();
        let buckets = &self.environment.data;
        if buckets.iter().any(|b| Some(&b.uuid) == old.bucket.as_ref()) {
            self.bucket.clone_from(&old.bucket);
        }
        let callbacks = &self.environment.callbacks;
        if callbacks
            .iter()
            .any(|c| Some(&c.uuid) == old.callback.as_ref())
        {
            self.callback.clone_from(&old.callback);
        }
        let known = |uuid: &&str| self.environment.routes.iter().any(|r| r.uuid == *uuid);
        let Some(route) = old.route.as_deref().filter(known) else {
            return;
        };
        self.select_route(route);
        let responses = self.selected_route().map(|r| &r.responses);
        let held =
            responses.is_some_and(|all| all.iter().any(|r| Some(&r.uuid) == old.response.as_ref()));
        if held {
            self.response.clone_from(&old.response);
        }
    }

    /// Builds the rows again after a change.
    pub(super) fn refresh(&mut self) {
        self.rows = rows(&self.environment, &self.collapsed, &self.filter);
        self.duplicates = duplicates(&self.environment);
        self.version += 1;
    }

    pub(super) fn set_filter(&mut self, filter: String) {
        if self.filter != filter {
            self.filter = filter;
            self.refresh();
        }
    }

    pub(super) fn toggle_folder(&mut self, uuid: &str) {
        if !self.collapsed.remove(uuid) {
            self.collapsed.insert(uuid.to_owned());
        }
        self.refresh();
    }

    /// Selects the first Route of the whole tree, closed Folders included.
    pub(super) fn select_first_route(&mut self) {
        let all = rows(&self.environment, &BTreeSet::new(), "");
        let first = all
            .into_iter()
            .find(|row| matches!(row.item, RowItem::Route { .. }));
        if let Some(row) = first {
            self.select_route(&row.uuid);
        } else {
            (self.route, self.response) = (None, None);
        }
    }

    /// Selects a Route and its first Response, and opens the Folders around it.
    pub(super) fn select_route(&mut self, uuid: &str) {
        let route = self.environment.routes.iter().find(|r| r.uuid == uuid);
        self.response = route
            .and_then(|r| r.responses.first())
            .map(|r| r.uuid.clone());
        self.route = route.map(|r| r.uuid.clone());
        self.reveal(uuid);
    }

    /// Opens the Folders around a Route or Folder.
    pub(super) fn reveal(&mut self, uuid: &str) {
        let mut changed = false;
        let mut inner = uuid.to_owned();
        while let Some(folder) = self.environment.folder_of(&inner) {
            changed |= self.collapsed.remove(folder);
            inner = folder.to_owned();
        }
        if changed {
            self.refresh();
        }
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

    /// Whether an earlier Route of the list takes the requests of the selected one.
    pub fn is_duplicate_route(&self) -> bool {
        let route = self.route.as_ref();
        route.is_some_and(|uuid| self.duplicates.contains(uuid))
    }

    /// Whether this is the Response a CRUD Route serves its Data Bucket with.
    pub fn is_crud_default(&self, response: &RouteResponse) -> bool {
        let crud = self
            .selected_route()
            .is_some_and(|r| r.kind == RouteType::Crud);
        crud && response.is_default
    }
}
