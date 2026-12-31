//! Editing an Environment: adding, copying, moving and removing its Routes, Folders, Responses,
//! Data Buckets and Callbacks, as the Mockoon app does (`reducer.ts`, `reducer-utils.ts`). Every
//! edit leaves the references right.
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use crate::model::{
    Callback, CallbackInvocation, ChildType, DataBucket, Environment, Folder, FolderChild, Route,
    RouteResponse, RouteType,
};
use crate::schema::{new_short_id, new_uuid};

/// Where a Route or Folder is moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// In front of the item with this UUID, in the Folder that one is in.
    Before(String),
    /// Behind the item with this UUID, in the Folder that one is in.
    After(String),
    /// At the end of this Folder, or of the root with `None`.
    End(Option<String>),
}

/// Something that was deleted and can be put back.
#[derive(Debug)]
pub struct Removed {
    item: Item,
    /// UUID of what was in front of it.
    after: Option<String>,
}

#[derive(Debug)]
enum Item {
    Route(Box<Route>, Option<String>),
    Folder(Folder, Option<String>),
    Response(String, Box<RouteResponse>),
    /// With the Route and Response UUIDs that named it.
    DataBucket(Box<DataBucket>, Vec<(String, String)>),
    /// With where it was sent from.
    Callback(Box<Callback>, Vec<Sent>),
}

/// One place in a Response's list of Callbacks.
#[derive(Debug)]
struct Sent {
    route: String,
    response: String,
    at: usize,
    invocation: CallbackInvocation,
}

impl Removed {
    /// How many Responses used the Data Bucket or Callback that was deleted.
    pub fn references(&self) -> usize {
        match &self.item {
            Item::DataBucket(_, named) => named.len(),
            Item::Callback(_, sent) => {
                let mut responses: Vec<&str> = sent.iter().map(|s| s.response.as_str()).collect();
                responses.dedup();
                responses.len()
            }
            _ => 0,
        }
    }
}

/// Swaps the item with `uuid` with its neighbour below or above.
fn step<T>(list: &mut [T], uuid: &str, down: bool, id: impl Fn(&T) -> &str) -> bool {
    let Some(from) = list.iter().position(|item| id(item) == uuid) else {
        return false;
    };
    let to = if down {
        Some(from + 1).filter(|&to| to < list.len())
    } else {
        from.checked_sub(1)
    };
    to.is_some_and(|to| {
        list.swap(from, to);
        true
    })
}

/// A short id that none of `used` has.
fn unused_id(used: &[&str]) -> String {
    loop {
        let id = new_short_id();
        if !used.contains(&id.as_str()) {
            return id;
        }
    }
}

/// Whether a Response is the one a CRUD Route serves its Data Bucket with, which stays first and
/// default.
fn is_crud_default(route: &Route, index: usize) -> bool {
    route.kind == RouteType::Crud && route.responses.get(index).is_some_and(|r| r.is_default)
}

/// Inserts after the item `after` picks, or in front of everything without one. What is no longer
/// there puts it at the end.
fn insert_after<T>(list: &mut Vec<T>, item: T, after: Option<&str>, uuid: impl Fn(&T) -> &str) {
    let position = match after {
        Some(after) => {
            let found = list.iter().position(|i| uuid(i) == after);
            found.map_or(list.len(), |found| found + 1)
        }
        None => 0,
    };
    list.insert(position, item);
}

impl Environment {
    pub fn route_mut(&mut self, uuid: &str) -> Option<&mut Route> {
        self.routes.iter_mut().find(|r| r.uuid == uuid)
    }

    pub fn response_mut(&mut self, route: &str, response: &str) -> Option<&mut RouteResponse> {
        let responses = &mut self.route_mut(route)?.responses;
        responses.iter_mut().find(|r| r.uuid == response)
    }

    fn folder(&self, uuid: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.uuid == uuid)
    }

    /// The children of a Folder, or of the root for `None` or a Folder that is not there.
    fn children_mut(&mut self, folder: Option<&str>) -> &mut Vec<FolderChild> {
        let found = folder.and_then(|uuid| self.folders.iter().position(|f| f.uuid == uuid));
        match found {
            Some(index) => &mut self.folders[index].children,
            None => &mut self.root_children,
        }
    }

    /// UUID of the Folder a Route or Folder is in. `None` at the root.
    pub fn folder_of(&self, uuid: &str) -> Option<&str> {
        let holds = |f: &&Folder| f.children.iter().any(|c| c.uuid == uuid);
        self.folders.iter().find(holds).map(|f| f.uuid.as_str())
    }

    /// Takes the reference to `uuid` out of its list and returns it, with what was in front of it.
    fn unlink(&mut self, uuid: &str) -> Option<(FolderChild, Option<String>, Option<String>)> {
        let folder = self.folder_of(uuid).map(str::to_owned);
        let children = self.children_mut(folder.as_deref());
        let index = children.iter().position(|c| c.uuid == uuid)?;
        let child = children.remove(index);
        let after = index.checked_sub(1).map(|i| children[i].uuid.clone());
        Some((child, folder, after))
    }

    fn link(&mut self, kind: ChildType, uuid: &str, folder: Option<&str>) {
        let child = FolderChild::new(kind, uuid);
        self.children_mut(folder).push(child);
    }

    /// Appends a new Route of this kind to a Folder or the root, and returns its UUID.
    pub fn add_route(&mut self, kind: RouteType, folder: Option<&str>) -> String {
        let route = Route::new(kind);
        let uuid = route.uuid.clone();
        self.link(ChildType::Route, &uuid, folder);
        self.routes.push(route);
        uuid
    }

    /// Appends a new Folder to a Folder or the root, and returns its UUID.
    pub fn add_folder(&mut self, parent: Option<&str>) -> String {
        let folder = Folder::new();
        let uuid = folder.uuid.clone();
        self.link(ChildType::Folder, &uuid, parent);
        self.folders.push(folder);
        uuid
    }

    /// Appends a copy of a Route to the Folder the original is in.
    pub fn duplicate_route(&mut self, uuid: &str) -> Option<String> {
        let original = self.routes.iter().find(|r| r.uuid == uuid)?.clone();
        let folder = self.folder_of(uuid).map(str::to_owned);
        Some(self.add_copy(original, folder.as_deref()))
    }

    /// Appends a copy of a Route, which may be of another Environment, to the root and returns its
    /// UUID. What the Route names, such as a Data Bucket, is not copied, as in Mockoon.
    pub fn add_route_copy(&mut self, route: &Route) -> String {
        self.add_copy(route.clone(), None)
    }

    fn add_copy(&mut self, mut copy: Route, folder: Option<&str>) -> String {
        copy.uuid = new_uuid();
        for response in &mut copy.responses {
            response.uuid = new_uuid();
        }
        let new = copy.uuid.clone();
        self.link(ChildType::Route, &new, folder);
        self.routes.push(copy);
        new
    }

    /// Whether `uuid` is the Folder `root` or anywhere inside it.
    pub fn is_within(&self, uuid: &str, root: &str) -> bool {
        let mut next = vec![root];
        while let Some(current) = next.pop() {
            if current == uuid {
                return true;
            }
            let children = self.folder(current).map(|f| &f.children);
            next.extend(children.into_iter().flatten().map(|c| c.uuid.as_str()));
        }
        false
    }

    /// The children of a Folder, or of the root.
    fn children(&self, folder: Option<&str>) -> &[FolderChild] {
        let found = folder.and_then(|uuid| self.folder(uuid));
        found.map_or(&self.root_children, |f| &f.children)
    }

    /// UUID of what is right before a Route or Folder among its siblings.
    pub fn sibling_before(&self, uuid: &str) -> Option<&str> {
        let children = self.children(self.folder_of(uuid));
        let index = children.iter().position(|c| c.uuid == uuid)?;
        let before = children.get(index.checked_sub(1)?)?;
        Some(&before.uuid)
    }

    /// Moves a Route or Folder. A Folder cannot go into itself. Says whether the order changed.
    pub fn move_child(&mut self, uuid: &str, place: &Place) -> bool {
        let (target, next_to) = match place {
            Place::Before(other) | Place::After(other) => {
                (self.folder_of(other).map(str::to_owned), Some(other))
            }
            Place::End(folder) => (folder.clone(), None),
        };
        let into_itself = target.as_deref().is_some_and(|t| self.is_within(t, uuid));
        let onto_itself = next_to.is_some_and(|other| other == uuid);
        if into_itself || onto_itself {
            return false;
        }
        let old = (
            self.folder_of(uuid).map(str::to_owned),
            self.sibling_before(uuid).map(str::to_owned),
        );
        let Some((child, ..)) = self.unlink(uuid) else {
            return false;
        };
        let after = usize::from(matches!(place, Place::After(_)));
        let children = self.children_mut(target.as_deref());
        let other = next_to.and_then(|other| children.iter().position(|c| &c.uuid == other));
        children.insert(other.map_or(children.len(), |i| i + after), child);
        let new = (target, self.sibling_before(uuid).map(str::to_owned));
        old != new
    }

    /// Moves a Route or Folder one place up or down among its siblings.
    pub fn step_child(&mut self, uuid: &str, down: bool) -> bool {
        let folder = self.folder_of(uuid).map(str::to_owned);
        let children = self.children_mut(folder.as_deref());
        let Some(from) = children.iter().position(|c| c.uuid == uuid) else {
            return false;
        };
        let to = if down {
            Some(from + 1).filter(|&to| to < children.len())
        } else {
            from.checked_sub(1)
        };
        to.is_some_and(|to| {
            children.swap(from, to);
            true
        })
    }

    /// Deletes a Route, or a Folder that is empty.
    pub fn remove(&mut self, uuid: &str) -> Option<Removed> {
        if self.folder(uuid).is_some_and(|f| !f.children.is_empty()) {
            return None;
        }
        let (child, folder, after) = self.unlink(uuid)?;
        let item = match child.kind {
            ChildType::Route => {
                let index = self.routes.iter().position(|r| r.uuid == uuid)?;
                Item::Route(Box::new(self.routes.remove(index)), folder)
            }
            ChildType::Folder => {
                let index = self.folders.iter().position(|f| f.uuid == uuid)?;
                Item::Folder(self.folders.remove(index), folder)
            }
        };
        Some(Removed { item, after })
    }

    /// Appends a new Response, which is not the default, and returns its UUID.
    pub fn add_response(&mut self, route: &str) -> Option<String> {
        let route = self.route_mut(route)?;
        let response = RouteResponse::new();
        let uuid = response.uuid.clone();
        route.responses.push(response);
        Some(uuid)
    }

    /// Puts a copy of a Response after the original. The copy is not the default.
    pub fn duplicate_response(&mut self, route: &str, response: &str) -> Option<String> {
        let responses = &mut self.route_mut(route)?.responses;
        let index = responses.iter().position(|r| r.uuid == response)?;
        let mut copy = responses[index].clone();
        copy.uuid = new_uuid();
        copy.label = format!("{} (copy)", copy.label);
        copy.is_default = false;
        let uuid = copy.uuid.clone();
        responses.insert(index + 1, copy);
        Some(uuid)
    }

    /// Deletes a Response, but not the last one, nor the one a CRUD Route serves its data with. If
    /// it was the default, the first of the others becomes the default.
    pub fn remove_response(&mut self, route: &str, response: &str) -> Option<Removed> {
        let found = self.route_mut(route)?;
        let index = found.responses.iter().position(|r| r.uuid == response)?;
        if found.responses.len() < 2 || is_crud_default(found, index) {
            return None;
        }
        let removed = found.responses.remove(index);
        if removed.is_default
            && let Some(first) = found.responses.first_mut()
        {
            first.is_default = true;
        }
        let after = index
            .checked_sub(1)
            .map(|i| found.responses[i].uuid.clone());
        Some(Removed {
            item: Item::Response(route.to_owned(), Box::new(removed)),
            after,
        })
    }

    /// Puts back what was deleted, in its old place, or at the root if its Folder is gone. A
    /// Response does not come back as the default.
    pub fn restore(&mut self, removed: Removed) -> bool {
        let after = removed.after.as_deref();
        let (child, folder) = match removed.item {
            Item::DataBucket(bucket, named) => {
                self.name_again(&bucket.id, &named);
                insert_after(&mut self.data, *bucket, after, |b| &b.uuid);
                return true;
            }
            Item::Callback(callback, sent) => {
                self.send_again(sent);
                insert_after(&mut self.callbacks, *callback, after, |c| &c.uuid);
                return true;
            }
            Item::Route(route, folder) => {
                let child = FolderChild::new(ChildType::Route, route.uuid.as_str());
                self.routes.push(*route);
                (child, folder)
            }
            Item::Folder(restored, folder) => {
                let child = FolderChild::new(ChildType::Folder, restored.uuid.as_str());
                self.folders.push(restored);
                (child, folder)
            }
            Item::Response(route, mut response) => {
                let Some(route) = self.route_mut(&route) else {
                    return false;
                };
                response.is_default = false;
                insert_after(&mut route.responses, *response, after, |r| &r.uuid);
                return true;
            }
        };
        let gone = folder.as_deref().is_some_and(|f| self.folder(f).is_none());
        let folder = folder.filter(|_| !gone);
        let children = self.children_mut(folder.as_deref());
        if gone {
            children.push(child);
        } else {
            insert_after(children, child, after, |c| &c.uuid);
        }
        true
    }

    /// Gives the Data Bucket back to the Responses that have not chosen another since.
    fn name_again(&mut self, id: &str, named: &[(String, String)]) {
        for (route, response) in named {
            if let Some(response) = self.response_mut(route, response)
                && response.data_bucket_id.is_empty()
            {
                id.clone_into(&mut response.data_bucket_id);
            }
        }
    }

    fn send_again(&mut self, sent: Vec<Sent>) {
        for each in sent {
            if let Some(response) = self.response_mut(&each.route, &each.response) {
                let at = each.at.min(response.callbacks.len());
                response.callbacks.insert(at, each.invocation);
            }
        }
    }

    fn bucket_ids(&self) -> Vec<&str> {
        self.data.iter().map(|b| b.id.as_str()).collect()
    }

    fn callback_ids(&self) -> Vec<&str> {
        self.callbacks.iter().map(|c| c.id.as_str()).collect()
    }

    /// Appends a new Data Bucket and returns its UUID.
    pub fn add_data_bucket(&mut self) -> String {
        let id = unused_id(&self.bucket_ids());
        let bucket = DataBucket {
            id,
            ..DataBucket::new()
        };
        let uuid = bucket.uuid.clone();
        self.data.push(bucket);
        uuid
    }

    /// Puts a copy of a Data Bucket, with its own id, after the original.
    pub fn duplicate_data_bucket(&mut self, uuid: &str) -> Option<String> {
        let index = self.data.iter().position(|b| b.uuid == uuid)?;
        let mut copy = self.data[index].clone();
        copy.uuid = new_uuid();
        copy.id = unused_id(&self.bucket_ids());
        copy.name = format!("{} (copy)", copy.name);
        let new = copy.uuid.clone();
        self.data.insert(index + 1, copy);
        Some(new)
    }

    /// Deletes a Data Bucket. The Responses that used it then use none.
    pub fn remove_data_bucket(&mut self, uuid: &str) -> Option<Removed> {
        let index = self.data.iter().position(|b| b.uuid == uuid)?;
        let bucket = self.data.remove(index);
        let mut named = Vec::new();
        for route in &mut self.routes {
            for response in &mut route.responses {
                if !bucket.id.is_empty() && response.data_bucket_id == bucket.id {
                    response.data_bucket_id.clear();
                    named.push((route.uuid.clone(), response.uuid.clone()));
                }
            }
        }
        let after = index.checked_sub(1).map(|i| self.data[i].uuid.clone());
        let item = Item::DataBucket(Box::new(bucket), named);
        Some(Removed { item, after })
    }

    /// Moves a Data Bucket one place down or up.
    pub fn step_data_bucket(&mut self, uuid: &str, down: bool) -> bool {
        step(&mut self.data, uuid, down, |b| &b.uuid)
    }

    /// Appends a new Callback and returns its UUID.
    pub fn add_callback(&mut self) -> String {
        let id = unused_id(&self.callback_ids());
        let callback = Callback {
            id,
            ..Callback::new()
        };
        let uuid = callback.uuid.clone();
        self.callbacks.push(callback);
        uuid
    }

    /// Puts a copy of a Callback, with its own id, after the original.
    pub fn duplicate_callback(&mut self, uuid: &str) -> Option<String> {
        let index = self.callbacks.iter().position(|c| c.uuid == uuid)?;
        let mut copy = self.callbacks[index].clone();
        copy.uuid = new_uuid();
        copy.id = unused_id(&self.callback_ids());
        copy.name = format!("{} (copy)", copy.name);
        let new = copy.uuid.clone();
        self.callbacks.insert(index + 1, copy);
        Some(new)
    }

    /// Deletes a Callback. No Response sends it then.
    pub fn remove_callback(&mut self, uuid: &str) -> Option<Removed> {
        let index = self.callbacks.iter().position(|c| c.uuid == uuid)?;
        let callback = self.callbacks.remove(index);
        let mut sent = Vec::new();
        for route in &mut self.routes {
            for response in &mut route.responses {
                let taken = response.callbacks.iter().enumerate();
                let taken = taken.filter(|(_, c)| c.uuid == uuid);
                sent.extend(taken.map(|(at, invocation)| Sent {
                    route: route.uuid.clone(),
                    response: response.uuid.clone(),
                    at,
                    invocation: invocation.clone(),
                }));
                response.callbacks.retain(|c| c.uuid != uuid);
            }
        }
        let after = index.checked_sub(1).map(|i| self.callbacks[i].uuid.clone());
        let item = Item::Callback(Box::new(callback), sent);
        Some(Removed { item, after })
    }

    /// Moves a Callback one place down or up.
    pub fn step_callback(&mut self, uuid: &str, down: bool) -> bool {
        step(&mut self.callbacks, uuid, down, |c| &c.uuid)
    }

    /// Makes a Response the default of its Route. A CRUD Route's cannot change.
    pub fn set_default_response(&mut self, route: &str, response: &str) -> bool {
        let Some(route) = self.route_mut(route) else {
            return false;
        };
        let known = route.responses.iter().any(|r| r.uuid == response);
        if route.kind == RouteType::Crud || !known {
            return false;
        }
        for each in &mut route.responses {
            each.is_default = each.uuid == response;
        }
        true
    }

    /// Moves a Response to a position in its Route's list.
    pub fn move_response(&mut self, route: &str, response: &str, to: usize) -> bool {
        let Some(route) = self.route_mut(route) else {
            return false;
        };
        let Some(from) = route.responses.iter().position(|r| r.uuid == response) else {
            return false;
        };
        let fixed = is_crud_default(route, from) || is_crud_default(route, to);
        if fixed || from == to || to >= route.responses.len() {
            return false;
        }
        let moved = route.responses.remove(from);
        route.responses.insert(to, moved);
        true
    }
}
