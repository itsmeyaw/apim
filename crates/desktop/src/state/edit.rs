//! Edits of the selected Environment. The structural ones are in `mockaw_core`; here they keep the
//! selection right and set single properties.

use mockaw_core::{
    BodyType, Header, LogicalOperator, Method, Place, ResponseMode, RouteType, StreamingMode,
};
use mockaw_core::{Removed, RouteResponse};

use super::parts::{
    BucketChange, CallbackChange, RuleChange, SendChange, TlsChange, set_tls, used_note,
};
use super::{
    Action, BackgroundEffect, Dismiss, Document, Effect, EnvironmentId, Row, RowItem, UNDO_TIME,
    Undo, View, Workspace, tabs,
};

/// A change to the selected Environment, or to its selected Route and Response.
#[derive(Clone, Debug)]
pub enum Edit {
    /// A new Route at the end of a Folder, or of the root.
    AddRoute(RouteType, Option<String>),
    AddFolder(Option<String>),
    /// Copies a Route within its Folder.
    Duplicate(String),
    /// Deletes a Route, or an empty Folder.
    Delete(String),
    Move(String, Place),
    /// Moves a Route or Folder to the end of the Folder right above it.
    MoveIn(String),
    /// Moves a Route or Folder out of its Folder, to behind it.
    MoveOut(String),
    /// A row of the list was dragged from one position to another, both counted without it.
    Drop {
        uuid: String,
        from: usize,
        to: usize,
    },
    /// Moves a Route or Folder one place down or up among its siblings.
    Step {
        uuid: String,
        down: bool,
    },
    RenameFolder(String, String),
    /// Switches a Route on or off.
    ToggleRoute(String),
    /// Switches each Route directly in a Folder on or off.
    ToggleRoutesIn(String),
    AddResponse,
    DuplicateResponse,
    DeleteResponse,
    SetDefaultResponse,
    /// Moves the selected Response to this position.
    MoveResponse(usize),
    Route(RouteField),
    Response(ResponseField),
    Headers(HeaderList, HeaderChange),
    Setting(Setting),
    Rules(RuleChange),
    Sends(SendChange),
    Bucket(BucketChange),
    /// Deletes the selected Data Bucket.
    DeleteBucket,
    Callback(CallbackChange),
    DeleteCallback,
}

#[derive(Clone, Debug)]
pub enum RouteField {
    Method(Method),
    Path(String),
    Documentation(String),
    ResponseMode(Option<ResponseMode>),
    StreamingMode(Option<StreamingMode>),
    /// Milliseconds.
    StreamingInterval(u64),
}

#[derive(Clone, Debug)]
pub enum ResponseField {
    Status(u16),
    /// Milliseconds.
    Latency(u64),
    Label(String),
    Body(String),
    BodyType(BodyType),
    FilePath(String),
    SendFileAsBody(bool),
    /// The `id` of a Data Bucket.
    DataBucket(String),
    CrudKey(String),
    RulesOperator(LogicalOperator),
    DisableTemplating(bool),
    FallbackTo404(bool),
}

/// A property of the Environment itself.
#[derive(Clone, Debug)]
pub enum Setting {
    Name(String),
    Hostname(String),
    Port(u16),
    Prefix(String),
    /// Milliseconds.
    Latency(u64),
    Cors(bool),
    ProxyMode(bool),
    ProxyHost(String),
    ProxyRemovePrefix(bool),
    Tls(TlsChange),
}

/// The lists of headers an Environment has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderList {
    /// Of the selected Response.
    Response,
    Environment,
    ProxyRequest,
    ProxyResponse,
    /// Of the selected Callback.
    Callback,
}

#[derive(Clone, Debug)]
pub enum HeaderChange {
    Add,
    Remove(usize),
    Key(usize, String),
    Value(usize, String),
}

/// A path as it is stored: without the leading `/` and without doubled ones, as Mockoon keeps it.
pub fn clean_path(path: &str) -> String {
    let mut clean = String::with_capacity(path.len());
    for c in path.chars() {
        if c != '/' || !(clean.is_empty() || clean.ends_with('/')) {
            clean.push(c);
        }
    }
    clean
}

/// Stores `value` and says whether that changed anything.
pub(super) fn set<T: PartialEq>(field: &mut T, value: T) -> bool {
    let changed = *field != value;
    *field = value;
    changed
}

fn change_headers(headers: &mut Vec<Header>, change: HeaderChange) -> bool {
    match change {
        HeaderChange::Add => {
            headers.push(Header::new("", ""));
            true
        }
        HeaderChange::Remove(index) if index < headers.len() => {
            headers.remove(index);
            true
        }
        HeaderChange::Key(index, key) => {
            headers.get_mut(index).is_some_and(|h| set(&mut h.key, key))
        }
        HeaderChange::Value(index, value) => headers
            .get_mut(index)
            .is_some_and(|h| set(&mut h.value, value)),
        HeaderChange::Remove(_) => false,
    }
}

impl Document {
    pub(super) fn selected_response_mut(&mut self) -> Option<&mut RouteResponse> {
        let (route, response) = (self.route.as_deref()?, self.response.as_deref()?);
        self.environment.response_mut(route, response)
    }

    fn set_route(&mut self, field: RouteField) -> bool {
        let uuid = self.route.as_deref();
        let Some(route) = uuid.and_then(|uuid| self.environment.route_mut(uuid)) else {
            return false;
        };
        match field {
            RouteField::Method(method) => set(&mut route.method, method),
            RouteField::Path(path) => set(&mut route.endpoint, clean_path(&path)),
            RouteField::Documentation(text) => set(&mut route.documentation, text),
            RouteField::ResponseMode(mode) => set(&mut route.response_mode, mode),
            RouteField::StreamingMode(mode) => set(&mut route.streaming_mode, mode),
            RouteField::StreamingInterval(interval) => set(&mut route.streaming_interval, interval),
        }
    }

    fn set_response(&mut self, field: ResponseField) -> bool {
        let Some(response) = self.selected_response_mut() else {
            return false;
        };
        match field {
            ResponseField::Status(status) => set(&mut response.status_code, status),
            ResponseField::Latency(latency) => set(&mut response.latency, latency),
            ResponseField::Label(label) => set(&mut response.label, label),
            ResponseField::Body(body) => set(&mut response.body, body),
            ResponseField::BodyType(kind) => set(&mut response.body_type, kind),
            ResponseField::FilePath(path) => set(&mut response.file_path, path),
            ResponseField::SendFileAsBody(on) => set(&mut response.send_file_as_body, on),
            ResponseField::DataBucket(id) => set(&mut response.data_bucket_id, id),
            ResponseField::CrudKey(key) => set(&mut response.crud_key, key),
            ResponseField::RulesOperator(operator) => set(&mut response.rules_operator, operator),
            ResponseField::DisableTemplating(on) => set(&mut response.disable_templating, on),
            ResponseField::FallbackTo404(on) => set(&mut response.fallback_to_404, on),
        }
    }

    fn set_setting(&mut self, setting: Setting) -> bool {
        let environment = &mut self.environment;
        match setting {
            Setting::Name(name) => set(&mut environment.name, name),
            Setting::Hostname(hostname) => set(&mut environment.hostname, hostname),
            Setting::Port(port) => set(&mut environment.port, port),
            Setting::Prefix(prefix) => self.set_prefix(&prefix),
            Setting::Latency(latency) => set(&mut environment.latency, latency),
            Setting::Cors(on) => set(&mut environment.cors, on),
            Setting::ProxyMode(on) => set(&mut environment.proxy_mode, on),
            Setting::ProxyHost(host) => set(&mut environment.proxy_host, host),
            Setting::ProxyRemovePrefix(on) => set(&mut environment.proxy_remove_prefix, on),
            Setting::Tls(change) => set_tls(&mut environment.tls_options, change),
        }
    }

    fn set_headers(&mut self, list: HeaderList, change: HeaderChange) -> bool {
        let headers = match list {
            HeaderList::Response => match self.selected_response_mut() {
                Some(response) => &mut response.headers,
                None => return false,
            },
            HeaderList::Environment => &mut self.environment.headers,
            HeaderList::ProxyRequest => &mut self.environment.proxy_req_headers,
            HeaderList::ProxyResponse => &mut self.environment.proxy_res_headers,
            HeaderList::Callback => match self.callback_mut() {
                Some(callback) => &mut callback.headers,
                None => return false,
            },
        };
        change_headers(headers, change)
    }

    /// Selects a new Route and shows it, whatever the filter was.
    fn show_new_route(&mut self, uuid: &str) {
        self.filter.clear();
        self.refresh();
        self.select_route(uuid);
    }

    fn add_route(&mut self, kind: RouteType, folder: Option<&str>) -> bool {
        let uuid = self.environment.add_route(kind, folder);
        self.show_new_route(&uuid);
        true
    }

    fn add_folder(&mut self, parent: Option<&str>) -> bool {
        let uuid = self.environment.add_folder(parent);
        self.filter.clear();
        self.reveal(&uuid);
        true
    }

    fn duplicate(&mut self, uuid: &str) -> bool {
        let copy = self.environment.duplicate_route(uuid);
        copy.inspect(|copy| self.show_new_route(copy)).is_some()
    }

    /// Adds or copies a Response of the selected Route and selects it.
    fn new_response(&mut self, copy: bool) -> bool {
        let Some(route) = self.route.as_deref() else {
            return false;
        };
        let new = if copy {
            let original = self.response.as_deref();
            original.and_then(|r| self.environment.duplicate_response(route, r))
        } else {
            self.environment.add_response(route)
        };
        new.map(|new| self.response = Some(new)).is_some()
    }

    fn set_default(&mut self) -> bool {
        let (Some(route), Some(response)) = (self.route.as_deref(), self.response.as_deref())
        else {
            return false;
        };
        let already = self.environment.response_mut(route, response);
        let already = already.is_some_and(|r| r.is_default);
        !already && self.environment.set_default_response(route, response)
    }

    fn move_response(&mut self, to: usize) -> bool {
        match (self.route.as_deref(), self.response.as_deref()) {
            (Some(route), Some(response)) => self.environment.move_response(route, response, to),
            _ => false,
        }
    }

    fn move_to(&mut self, uuid: &str, place: &Place) -> bool {
        let moved = self.environment.move_child(uuid, place);
        if moved {
            self.reveal(uuid);
        }
        moved
    }

    fn move_in(&mut self, uuid: &str) -> bool {
        let above = self.environment.sibling_before(uuid);
        let folder = self
            .environment
            .folders
            .iter()
            .find(|f| Some(f.uuid.as_str()) == above);
        let place = folder.map(|f| Place::End(Some(f.uuid.clone())));
        place.is_some_and(|place| self.move_to(uuid, &place))
    }

    fn move_out(&mut self, uuid: &str) -> bool {
        let folder = self.environment.folder_of(uuid).map(str::to_owned);
        folder.is_some_and(|folder| self.move_to(uuid, &Place::After(folder)))
    }

    /// Where a dragged row lands. Dragged down, it goes behind the row above it; dragged up, in
    /// front of the row below it. That keeps it in a Folder at the Folder's end.
    fn drop_row(&mut self, uuid: &str, from: usize, to: usize) -> bool {
        // What a dragged Folder holds moves with it.
        let others: Vec<(usize, &Row)> = (self.rows.iter().filter(|row| row.uuid != uuid))
            .enumerate()
            .filter(|(_, row)| !self.environment.is_within(&row.uuid, uuid))
            .collect();
        let above = others.iter().rev().find(|(index, _)| *index < to);
        let below = others.iter().find(|(index, _)| *index >= to);
        let place = match (above, below) {
            (Some((_, above)), below) if to > from => match above.item {
                RowItem::Folder { open: true, .. } => match below {
                    Some((_, below)) if below.depth > above.depth => {
                        Place::Before(below.uuid.clone())
                    }
                    _ => Place::End(Some(above.uuid.clone())),
                },
                _ => Place::After(above.uuid.clone()),
            },
            (_, Some((_, below))) => Place::Before(below.uuid.clone()),
            _ => Place::End(None),
        };
        self.move_to(uuid, &place)
    }

    fn rename_folder(&mut self, uuid: &str, name: String) -> bool {
        let folder = self.environment.folders.iter_mut().find(|f| f.uuid == uuid);
        folder.is_some_and(|f| set(&mut f.name, name))
    }

    fn toggle_route(&mut self, uuid: &str) {
        if !self.disabled.remove(uuid) {
            self.disabled.insert(uuid.to_owned());
        }
    }

    fn toggle_routes_in(&mut self, folder: &str) {
        let folder = self.environment.folders.iter().find(|f| f.uuid == folder);
        let children = folder.into_iter().flat_map(|f| &f.children);
        let routes: Vec<String> = children
            .filter(|c| c.kind == mockaw_core::ChildType::Route)
            .map(|c| c.uuid.clone())
            .collect();
        for uuid in routes {
            self.toggle_route(&uuid);
        }
    }

    /// Deletes a Route or empty Folder, and says what for the undo notice.
    fn delete(&mut self, uuid: &str) -> Option<(Removed, String)> {
        let route = self.environment.routes.iter().find(|r| r.uuid == uuid);
        let folder = self.environment.folders.iter().find(|f| f.uuid == uuid);
        let words = match (route, folder) {
            (Some(route), _) => format!("Route /{} deleted", route.endpoint),
            (_, Some(folder)) => format!("Folder {} deleted", folder.name),
            _ => return None,
        };
        let removed = self.environment.remove(uuid)?;
        self.close_route(uuid);
        Some((removed, words))
    }

    fn delete_response(&mut self) -> Option<(Removed, String)> {
        let (route, response) = (self.route.as_deref()?, self.response.as_deref()?);
        let found = self.environment.response_mut(route, response)?;
        let words = format!("Response {} deleted", found.status_code);
        let removed = self.environment.remove_response(route, response)?;
        let first = self.selected_route().and_then(|r| r.responses.first());
        self.response = first.map(|r| r.uuid.clone());
        Some((removed, words))
    }

    /// Carries out an edit other than a deletion, and says whether the file's content changed.
    fn apply(&mut self, edit: Edit) -> bool {
        match edit {
            Edit::AddRoute(kind, folder) => self.add_route(kind, folder.as_deref()),
            Edit::AddFolder(parent) => self.add_folder(parent.as_deref()),
            Edit::Duplicate(uuid) => self.duplicate(&uuid),
            Edit::Move(uuid, place) => self.environment.move_child(&uuid, &place),
            Edit::Step { uuid, down } => self.environment.step_child(&uuid, down),
            Edit::MoveIn(uuid) => self.move_in(&uuid),
            Edit::MoveOut(uuid) => self.move_out(&uuid),
            Edit::Drop { uuid, from, to } => self.drop_row(&uuid, from, to),
            Edit::RenameFolder(uuid, name) => self.rename_folder(&uuid, name),
            // Not part of the file: the app remembers it.
            Edit::ToggleRoute(uuid) => {
                self.toggle_route(&uuid);
                false
            }
            Edit::ToggleRoutesIn(uuid) => {
                self.toggle_routes_in(&uuid);
                false
            }
            Edit::AddResponse => self.new_response(false),
            Edit::DuplicateResponse => self.new_response(true),
            Edit::SetDefaultResponse => self.set_default(),
            Edit::MoveResponse(to) => self.move_response(to),
            Edit::Route(field) => self.set_route(field),
            Edit::Response(field) => self.set_response(field),
            Edit::Headers(list, change) => self.set_headers(list, change),
            Edit::Setting(setting) => self.set_setting(setting),
            Edit::Rules(change) => self.set_rules(change),
            Edit::Sends(change) => self.set_sends(change),
            Edit::Bucket(change) => self.set_bucket(change),
            Edit::Callback(change) => self.set_callback(change),
            Edit::Delete(_) | Edit::DeleteResponse | Edit::DeleteBucket | Edit::DeleteCallback => {
                false
            }
        }
    }
}

impl Edit {
    /// Whether it says nothing of which requests a Route is for. These are typed into the most.
    fn keeps_requests(&self) -> bool {
        matches!(
            self,
            Self::Response(_)
                | Self::Headers(..)
                | Self::Rules(_)
                | Self::Sends(_)
                | Self::Bucket(_)
                | Self::Callback(_)
        )
    }
}

impl Workspace {
    pub(super) fn edit(&mut self, edit: Edit) -> Vec<Effect> {
        let Some(id) = self.selected else {
            return Vec::new();
        };
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let Some(document) = entry.document_mut() else {
            return Vec::new();
        };
        let toggles = matches!(edit, Edit::ToggleRoute(_) | Edit::ToggleRoutesIn(_));
        let keeps_requests = edit.keeps_requests();
        let before = tabs(document);
        let deletes = match &edit {
            Edit::Delete(uuid) if document.knows(uuid) => Some(uuid.clone()),
            _ => None,
        };
        let removed = match &edit {
            Edit::Delete(uuid) => document.delete(uuid),
            Edit::DeleteResponse => document.delete_response(),
            Edit::DeleteBucket => document.delete_bucket(),
            Edit::DeleteCallback => document.delete_callback(),
            _ => None,
        };
        // Nothing is left to apply of a deletion, whether or not there was something to delete.
        let changed = removed.is_some() || document.apply(edit);
        // Rows show much of a Route: its path, mode, Responses and whether it is ever reached.
        if changed && !keeps_requests {
            document.refresh();
        } else if changed || toggles {
            document.list();
        }
        let moved = tabs(document) != before;
        let mut effects = Vec::new();
        if let Some((removed, words)) = removed {
            self.deletions += 1;
            self.undo = Some(Undo {
                id,
                words,
                route: deletes,
                note: used_note(removed.references()),
                number: self.deletions,
                removed,
            });
            let hide = Box::new(Action::Dismiss(Dismiss::UndoOver(self.deletions)));
            effects.push(BackgroundEffect::Later(UNDO_TIME, hide).into());
        }
        if toggles || moved {
            effects.extend(self.remember());
        }
        if toggles {
            effects.extend(self.update_server(id));
        }
        if changed {
            effects.extend(self.edited(id));
        }
        effects
    }

    /// Copies the selected Route to the root of another Environment and shows it there.
    pub(super) fn copy_route(&mut self, to: EnvironmentId) -> Vec<Effect> {
        let route = self.document().and_then(Document::selected_route).cloned();
        let Some(route) = route.filter(|_| self.selected != Some(to)) else {
            return Vec::new();
        };
        let Some(entry) = self.environment_mut(to) else {
            return Vec::new();
        };
        let Some(document) = entry.document_mut() else {
            return Vec::new();
        };
        let new = document.environment.add_route_copy(&route);
        document.show_new_route(&new);
        self.select(Some(to));
        self.view = View::Routes;
        let mut effects = self.edited(to);
        effects.extend(self.remember());
        effects
    }

    pub(super) fn undo(&mut self) -> Vec<Effect> {
        let Some(undo) = self.undo.take() else {
            return Vec::new();
        };
        let Some(entry) = self.environment_mut(undo.id) else {
            return Vec::new();
        };
        let Some(document) = entry.document_mut() else {
            return Vec::new();
        };
        if !document.environment.restore(undo.removed) {
            return Vec::new();
        }
        document.refresh();
        let mut effects = Vec::new();
        if let Some(route) = undo.route {
            document.select_route(&route);
            if self.selected == Some(undo.id) {
                self.view = View::Routes;
            }
            effects = self.remember();
        }
        effects.extend(self.edited(undo.id));
        effects
    }
}
