//! An Environment read from its file: what is selected in it and the Route list as it is shown.

use std::collections::{BTreeSet, HashMap};

use mockaw_core::{ChildType, Environment, FolderChild, Opened, Route, RouteResponse, RouteType};
use mockaw_server::taken_routes;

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
    /// UUIDs of the Routes that have a tab, in the order of the tabs.
    pub open: Vec<String>,
    /// UUID of the Route that is shown, which is one of `open`. Without one it is the overview.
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
    /// UUIDs of Routes whose requests earlier Routes of the list take, each with that of the
    /// earlier one if it takes them alone.
    pub duplicates: HashMap<String, Option<String>>,
    /// Whether `duplicates` is of before the last edits.
    unsettled: bool,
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
/// Routes and the Folders around them, all of them open. It does not recurse, so that deep nesting cannot overflow. Opening and editing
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
                    depth,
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
                let item = RowItem::Folder { index, open };
                list.push(Row { uuid, depth, item });
            }
        }
    }
    if filtered {
        drop_empty_folders(&mut list);
    }
    list
}

/// Leaves out the Folders in which no Route is listed.
fn drop_empty_folders(list: &mut Vec<Row>) {
    // From the end, what follows a Folder is known to stay: it is in the Folder if it is deeper.
    let mut after = 0;
    let mut kept = Vec::with_capacity(list.len());
    for row in list.drain(..).rev() {
        if matches!(row.item, RowItem::Route { .. }) || after > row.depth {
            after = row.depth;
            kept.push(row);
        }
    }
    kept.reverse();
    *list = kept;
}

/// The Routes that never answer, as earlier ones take all their requests.
fn duplicates(environment: &Environment) -> HashMap<String, Option<String>> {
    let taken = taken_routes(environment).into_iter();
    taken
        .filter(|(_, taken)| taken.all)
        .map(|(uuid, taken)| {
            let by = taken.alone.then(|| taken.by.uuid.clone());
            (uuid.to_owned(), by)
        })
        .collect()
}

impl Document {
    pub(super) fn new(opened: Opened) -> Self {
        let bucket = opened.environment.data.first().map(|b| b.uuid.clone());
        let callback = opened.environment.callbacks.first().map(|c| c.uuid.clone());
        let mut document = Self {
            environment: opened.environment,
            open: Vec::new(),
            route: None,
            response: None,
            bucket,
            callback,
            collapsed: opened.collapsed_folders.into_iter().collect(),
            disabled: opened.disabled_routes.into_iter().collect(),
            filter: String::new(),
            duplicates: HashMap::new(),
            unsettled: false,
            rows: Vec::new(),
            version: 0,
        };
        document.refresh();
        document
    }

    /// Keeps from `old`, the same Environment before its file was read again, what the file does
    /// not hold.
    pub(super) fn carry_over(&mut self, old: &Self) {
        self.collapsed.clone_from(&old.collapsed);
        self.disabled.clone_from(&old.disabled);
        self.filter.clone_from(&old.filter);
        self.version = old.version;
        self.list();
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
        self.restore_tabs(&old.open, old.route.as_ref());
        let responses = self.selected_route().map(|r| &r.responses);
        let held =
            responses.is_some_and(|all| all.iter().any(|r| Some(&r.uuid) == old.response.as_ref()));
        if held {
            self.response.clone_from(&old.response);
        }
    }

    /// Opens the tabs that were `open` and shows `route`. Those whose Routes are gone are closed.
    pub(super) fn restore_tabs(&mut self, open: &[String], route: Option<&String>) {
        self.open = open.to_vec();
        self.route = route.cloned();
        for uuid in open {
            if !self.knows(uuid) {
                self.close_route(uuid);
            }
        }
        if let Some(route) = self.route.take() {
            self.select_route(&route);
        }
    }

    /// Works out again what is listed and which Routes are duplicates, after `environment` changed.
    pub(super) fn refresh(&mut self) {
        self.duplicates = duplicates(&self.environment);
        self.unsettled = false;
        self.list();
    }

    /// Like [`Self::refresh`], but leaves the duplicates as they were until [`Self::settle`].
    pub(super) fn refresh_later(&mut self) {
        self.unsettled = true;
        self.list();
    }

    /// Finds the duplicates if [`Self::refresh_later`] left that to do.
    pub(super) fn settle(&mut self) {
        if self.unsettled {
            self.refresh();
        }
    }

    /// Builds the rows again after a change of what is listed of the same `environment`.
    pub(super) fn list(&mut self) {
        self.rows = rows(&self.environment, &self.collapsed, &self.filter);
        self.version += 1;
    }

    pub(super) fn set_filter(&mut self, filter: String) {
        if self.filter != filter {
            self.filter = filter;
            self.list();
        }
    }

    /// Opens or closes a Folder. With a filter they are all open.
    pub(super) fn toggle_folder(&mut self, uuid: &str) {
        if !self.filter.trim().is_empty() {
            return;
        }
        if !self.collapsed.remove(uuid) {
            self.collapsed.insert(uuid.to_owned());
        }
        self.list();
    }

    /// How many Routes are listed.
    pub fn listed(&self) -> usize {
        let routes = self.rows.iter();
        routes
            .filter(|row| matches!(row.item, RowItem::Route { .. }))
            .count()
    }

    /// Whether there is a Route with this UUID.
    pub(super) fn knows(&self, uuid: &str) -> bool {
        self.environment.routes.iter().any(|r| r.uuid == uuid)
    }

    /// Shows a Route and its first Response in the tab it has or a new one, and opens the Folders
    /// around it.
    pub(super) fn select_route(&mut self, uuid: &str) {
        if !self.knows(uuid) {
            return;
        }
        if !self.open.iter().any(|open| open == uuid) {
            self.open.push(uuid.to_owned());
        }
        self.show(Some(uuid.to_owned()));
        self.reveal(uuid);
    }

    /// Shows an open Route, or the overview.
    pub(super) fn show(&mut self, route: Option<String>) {
        self.route = route;
        let first = self.selected_route().and_then(|r| r.responses.first());
        self.response = first.map(|r| r.uuid.clone());
    }

    /// Closes the tab of a Route. If it was shown, the one right of it is next, else the one left
    /// of it, else the overview.
    pub(super) fn close_route(&mut self, uuid: &str) {
        let Some(at) = self.open.iter().position(|open| open == uuid) else {
            return;
        };
        self.open.remove(at);
        if self.route.as_deref() == Some(uuid) {
            self.show(self.open.get(at).or(self.open.last()).cloned());
        }
    }

    /// Closes all tabs, which leaves the overview.
    pub(super) fn close_routes(&mut self) {
        self.open.clear();
        self.show(None);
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
            self.list();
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

    /// The earlier Route of the list that takes all requests of this one alone.
    pub fn taker(&self, route: &Route) -> Option<&Route> {
        let taker = self.duplicates.get(&route.uuid)?.as_ref()?;
        self.environment.routes.iter().find(|r| r.uuid == *taker)
    }

    /// Whether this is the Response a CRUD Route serves its Data Bucket with.
    pub fn is_crud_default(&self, response: &RouteResponse) -> bool {
        let crud = self
            .selected_route()
            .is_some_and(|r| r.kind == RouteType::Crud);
        crud && response.is_default
    }
}
