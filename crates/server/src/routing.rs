//! Which Route answers a request.
//!
//! Order and disabling follow Mockoon, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::collections::{HashMap, HashSet};

use mockaw_core::{
    ChildType, Environment, Folder, FolderChild, Method, Route, RouteResponse, RouteType,
};

use crate::events::{Event, RouteRef};
use crate::pattern::Pattern;
use crate::request::dedup_slashes;
use crate::template::value::Object;

/// The enabled Routes, in the order they are tried.
pub(crate) struct Routes(Vec<Compiled>);

pub(crate) struct Compiled {
    pattern: Pattern,
    route: Route,
    path: String,
}

impl Compiled {
    pub(crate) fn uuid(&self) -> &str {
        &self.route.uuid
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn params(&self, path: &str) -> Vec<(String, String)> {
        self.pattern.params(path)
    }

    pub(crate) fn template_params(&self, path: &str) -> Object {
        self.pattern.template_params(path)
    }

    /// The Default Response and its number in the list, counted from 1.
    pub(crate) fn default_response(&self) -> (usize, &RouteResponse) {
        let responses = &self.route.responses;
        let index = responses.iter().position(|r| r.is_default).unwrap_or(0);
        // `Routes::new` leaves out Routes without Responses.
        (index + 1, &responses[index])
    }
}

impl Routes {
    /// Routes with a path that cannot be understood are reported and left out.
    pub(crate) fn new(
        environment: &Environment,
        disabled: &[String],
        report: impl Fn(Event),
    ) -> Self {
        let compiled = Listing::new(environment, disabled)
            .routes(&environment.root_children)
            .into_iter()
            .filter(|route| route.kind == RouteType::Http && !route.responses.is_empty())
            .filter_map(|route| {
                let endpoint = route.endpoint.replace(' ', "%20");
                let path = dedup_slashes(&format!("/{}/{endpoint}", environment.endpoint_prefix))
                    .into_owned();
                match Pattern::new(&path) {
                    Ok(pattern) => Some(Compiled {
                        pattern,
                        route: route.clone(),
                        path,
                    }),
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
        Self(compiled.collect())
    }

    pub(crate) fn find(&self, method: &str, path: &str) -> Option<&Compiled> {
        let answers =
            |wanted: Method| wanted == Method::All || wanted.as_str().eq_ignore_ascii_case(method);
        self.0
            .iter()
            .find(|compiled| answers(compiled.route.method) && compiled.pattern.matches(path))
    }
}

/// Walks the Folders in the order they are listed.
struct Listing<'a> {
    routes: HashMap<&'a str, &'a Route>,
    folders: HashMap<&'a str, &'a Folder>,
    disabled: &'a [String],
    /// Folders already entered, so that a damaged file cannot make the walk endless.
    entered: HashSet<&'a str>,
}

impl<'a> Listing<'a> {
    fn new(environment: &'a Environment, disabled: &'a [String]) -> Self {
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

    fn routes(&mut self, children: &'a [FolderChild]) -> Vec<&'a Route> {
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
