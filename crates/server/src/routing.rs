//! Which Route answers a request.
//!
//! Order and disabling follow Mockoon, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mockaw_core::{
    ChildType, Environment, Folder, FolderChild, Method, Route, RouteResponse, RouteType,
};

use crate::crud::{self, Operation};
use crate::events::{Event, RouteRef};
use crate::pattern::{Pattern, PatternError};
use crate::request::dedup_slashes;
use crate::rules::{Counters, Looked, Selector};
use crate::template::value::{Object, Value};

/// The enabled Routes, in the order they are tried.
pub(crate) struct Routes {
    http: Vec<Compiled>,
    web_sockets: Vec<Compiled>,
}

/// The requests a Route is for.
pub(crate) struct Matcher {
    method: Method,
    /// Of an HTTP Route, or of the list of a CRUD Route.
    pattern: Pattern,
    /// Of an item of a CRUD Route.
    item: Option<Pattern>,
}

impl Matcher {
    pub(crate) fn new(route: &Route, path: &str) -> Result<Self, PatternError> {
        let crud = route.kind == RouteType::Crud;
        let item = crud.then(|| Pattern::new(&item_path(path)));
        Ok(Self {
            method: route.method,
            pattern: Pattern::new(path)?,
            item: item.transpose()?,
        })
    }

    /// Whether the path is its, whatever the method.
    pub(crate) fn matches_path(&self, path: &str) -> bool {
        self.pattern.matches(path)
    }

    /// The ways this request matches: a CRUD Route has one for its list and one for an item.
    pub(crate) fn matches(
        &self,
        method: &str,
        path: &str,
    ) -> [Option<(&Pattern, Option<Operation>)>; 2] {
        let Some(item) = &self.item else {
            let hit = answers(self.method, method) && self.pattern.matches(path);
            return [hit.then_some((&self.pattern, None)), None];
        };
        let of = |pattern, one| {
            let operation = Operation::of(method, one)?;
            Pattern::matches(pattern, path).then_some((pattern, Some(operation)))
        };
        [of(&self.pattern, false), of(item, true)]
    }
}

/// Whether an HTTP Route for `wanted` is for a request with this method.
pub(crate) fn answers(wanted: Method, method: &str) -> bool {
    wanted == Method::All || wanted.as_str().eq_ignore_ascii_case(method)
}

/// Where a CRUD Route with this path serves an item.
pub(crate) fn item_path(path: &str) -> String {
    dedup_slashes(&format!("{path}/:id")).into_owned()
}

pub(crate) struct Compiled {
    matcher: Matcher,
    /// For each Response of a CRUD Route, how its Data Bucket makes ids.
    id_templates: Vec<Option<String>>,
    route: Arc<Route>,
    path: String,
    selector: Selector,
}

impl Compiled {
    pub(crate) fn route(&self) -> &Arc<Route> {
        &self.route
    }

    pub(crate) fn uuid(&self) -> &str {
        &self.route.uuid
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// The property that identifies an item of a CRUD Route.
    pub(crate) fn crud_key(&self) -> &str {
        let first = self.route.responses.first();
        first.map_or("id", |response| &response.crud_key)
    }

    /// The Response for this request and its number in the list, counted from 1. `None` when
    /// the request goes on to the next Route.
    pub(crate) fn choose(
        &self,
        looked: &Looked<'_>,
    ) -> Result<Option<(usize, &RouteResponse)>, String> {
        let chosen = self.selector.choose(&self.route, looked)?;
        let found = chosen.and_then(|index| Some((index + 1, self.route.responses.get(index)?)));
        Ok(found)
    }

    /// The match of a path, for a Route that does not look at the method.
    fn hit(&self) -> Hit<'_> {
        Hit {
            route: self,
            pattern: &self.matcher.pattern,
            operation: None,
        }
    }

    /// The parameters of a path this Route matches, as Templates and Rules read them.
    pub(crate) fn template_params(&self, path: &str) -> Object {
        self.hit().template_params(path)
    }

    /// The Response of a WebSocket Route for this request, which is its `number`th, and the
    /// Response's place in the list.
    pub(crate) fn pick(&self, looked: &Looked<'_>, number: u64) -> Result<Option<usize>, String> {
        self.selector.select(&self.route, looked, number)
    }

    pub(crate) fn response(&self, index: usize) -> Option<&RouteResponse> {
        self.route.responses.get(index)
    }

    fn new(
        route: &Route,
        environment: &Environment,
        counters: &Counters,
        path: &str,
    ) -> Result<Self, PatternError> {
        let mut compiled = Self {
            matcher: Matcher::new(route, path)?,
            id_templates: Vec::new(),
            selector: Selector::new(route, counters.of(&route.uuid)),
            route: Arc::new(route.clone()),
            path: path.to_owned(),
        };
        if route.kind == RouteType::Crud {
            let key = compiled.crud_key();
            let id_template = |response: &RouteResponse| {
                let mut buckets = environment.data.iter();
                let bucket = buckets.find(|bucket| bucket.id == response.data_bucket_id)?;
                crud::id_template(&bucket.value, key)
            };
            compiled.id_templates = route.responses.iter().map(id_template).collect();
        }
        Ok(compiled)
    }

    /// The ways this request matches, as [`Matcher::matches`] has them.
    fn hits(&self, method: &str, path: &str) -> [Option<Hit<'_>>; 2] {
        self.matcher.matches(method, path).map(|found| {
            found.map(|(pattern, operation)| Hit {
                route: self,
                pattern,
                operation,
            })
        })
    }
}

/// A Route whose path and method a request matches.
#[derive(Clone, Copy)]
pub(crate) struct Hit<'a> {
    pub(crate) route: &'a Compiled,
    pattern: &'a Pattern,
    /// What it asks of a CRUD Route.
    pub(crate) operation: Option<Operation>,
}

impl<'a> Hit<'a> {
    pub(crate) fn params(&self, path: &str) -> Vec<(String, String)> {
        self.pattern.params(path)
    }

    /// Express's `req.params`, as Templates and Rules read them.
    pub(crate) fn template_params(&self, path: &str) -> Object {
        let params = self.pattern.params(path).into_iter();
        params
            .map(|(name, value)| (name.into(), Value::string(value)))
            .collect()
    }

    /// How the Data Bucket of the Response at `number`, counted from 1, makes ids.
    pub(crate) fn id_template(&self, number: usize) -> Option<&'a str> {
        let found = self.route.id_templates.get(number.checked_sub(1)?)?;
        found.as_deref()
    }
}

impl Routes {
    /// Routes with a path that cannot be understood are reported and left out, as are HTTP
    /// Routes without Responses.
    pub(crate) fn new(
        environment: &Environment,
        disabled: &[String],
        counters: &Counters,
        report: impl Fn(Event),
    ) -> Self {
        let listed = Listing::new(environment, disabled).routes(&environment.root_children);
        let compiled = listed
            .into_iter()
            .filter(|route| route.kind == RouteType::Ws || !route.responses.is_empty())
            .filter_map(|route| {
                let path = route_path(&environment.endpoint_prefix, &route.endpoint);
                match Compiled::new(route, environment, counters, &path) {
                    Ok(compiled) => Some(compiled),
                    Err(error) => {
                        report(Event::Error {
                            message: format!("Invalid route path: {error}"),
                            route: Some(RouteRef {
                                uuid: route.uuid.clone(),
                                path,
                            }),
                        });
                        None
                    }
                }
            });
        let (web_sockets, http) =
            compiled.partition(|compiled| compiled.route.kind == RouteType::Ws);
        Self { http, web_sockets }
    }

    /// The Routes this request matches, in the order they are tried.
    pub(crate) fn matching<'a>(
        &'a self,
        method: &'a str,
        path: &'a str,
    ) -> impl Iterator<Item = Hit<'a>> {
        let hits = move |compiled: &'a Compiled| compiled.hits(method, path);
        self.http.iter().flat_map(hits).flatten()
    }

    pub(crate) fn has_web_sockets(&self) -> bool {
        !self.web_sockets.is_empty()
    }

    /// The first WebSocket Route whose path this is.
    pub(crate) fn web_socket_at(&self, path: &str) -> Option<&Compiled> {
        let mut routes = self.web_sockets.iter();
        routes.find(|compiled| compiled.matcher.matches_path(path))
    }

    pub(crate) fn find(&self, uuid: &str) -> Option<&Compiled> {
        let mut routes = self.web_sockets.iter().chain(&self.http);
        routes.find(|compiled| compiled.route.uuid == uuid)
    }

    /// The Route that `route` was, if it is still there as it was.
    pub(crate) fn unchanged(&self, route: &Arc<Route>) -> Option<&Compiled> {
        self.find(&route.uuid)
            .filter(|compiled| compiled.route == *route)
    }
}

/// The path that a Route with this endpoint is served at, under the Environment's prefix.
pub fn route_path(prefix: &str, endpoint: &str) -> String {
    let endpoint = endpoint.replace(' ', "%20");
    dedup_slashes(&format!("/{prefix}/{endpoint}")).into_owned()
}

/// Walks the Folders in the order they are listed.
pub(crate) struct Listing<'a> {
    routes: HashMap<&'a str, &'a Route>,
    folders: HashMap<&'a str, &'a Folder>,
    disabled: &'a [String],
    /// Folders already entered, so that a damaged file cannot make the walk endless.
    entered: HashSet<&'a str>,
}

impl<'a> Listing<'a> {
    pub(crate) fn new(environment: &'a Environment, disabled: &'a [String]) -> Self {
        Self {
            routes: environment
                .routes
                .iter()
                .map(|route| (route.uuid.as_str(), route))
                .collect(),
            folders: environment
                .folders
                .iter()
                .map(|folder| (folder.uuid.as_str(), folder))
                .collect(),
            disabled,
            entered: HashSet::new(),
        }
    }

    fn disables(&self, uuid: Option<&str>, name: &str) -> bool {
        self.disabled
            .iter()
            .any(|word| word == "*" || uuid == Some(word) || name.contains(word))
    }

    pub(crate) fn routes(&mut self, children: &'a [FolderChild]) -> Vec<&'a Route> {
        let mut listed = Vec::new();
        // An explicit stack: Folders nest as deep as the file says.
        let mut pending: Vec<&FolderChild> = children.iter().rev().collect();
        while let Some(child) = pending.pop() {
            let uuid = child.uuid.as_str();
            match child.kind {
                ChildType::Route => {
                    let route = self.routes.get(uuid).copied();
                    listed.extend(route.filter(|r| !self.disables(Some(&r.uuid), &r.endpoint)));
                }
                ChildType::Folder => {
                    let folder = self.folders.get(uuid).copied();
                    let entered = folder
                        .filter(|f| !self.disables(None, &f.name) && self.entered.insert(&f.uuid));
                    pending.extend(entered.iter().flat_map(|f| f.children.iter().rev()));
                }
            }
        }
        listed
    }
}
