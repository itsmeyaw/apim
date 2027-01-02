//! Adding to an Environment what a newer specification has, as the Mockoon app's reimport does.

use crate::model::{
    ChildType, Environment, FolderChild, Method, ResponseMode, Route, RouteResponse, RouteType,
};

/// What [`Environment::apply_reimport`] would add. Remove what the user does not want.
#[derive(Debug, Default)]
pub struct Reimport {
    pub routes: Vec<Route>,
    /// Responses for a Route the Environment already has, by its UUID.
    pub responses: Vec<(String, RouteResponse)>,
}

impl Reimport {
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty() && self.responses.is_empty()
    }
}

impl Route {
    /// Whether requests meant for `later`, listed after this Route, go to this one.
    pub fn covers(&self, later: &Route) -> bool {
        self.kind == later.kind
            && self.endpoint == later.endpoint
            && (self.kind != RouteType::Http
                || self.method == later.method
                || self.method == Method::All)
            && self.response_mode != Some(ResponseMode::Fallback)
    }
}

impl Environment {
    /// Routes of `imported` this Environment does not have, and Responses with status codes its
    /// matching Routes do not have.
    pub fn plan_reimport(&self, imported: Environment) -> Reimport {
        let mut plan = Reimport::default();
        for new in imported.routes {
            match self.routes.iter().find(|route| route.covers(&new)) {
                None => plan.routes.push(new),
                Some(route) => {
                    let known = |status| route.responses.iter().any(|r| r.status_code == status);
                    let responses = new.responses.into_iter();
                    let responses = responses.filter(|r| !known(r.status_code));
                    plan.responses
                        .extend(responses.map(|r| (route.uuid.clone(), r)));
                }
            }
        }
        plan
    }

    pub fn apply_reimport(&mut self, plan: Reimport) {
        for (uuid, response) in plan.responses {
            if let Some(route) = self.routes.iter_mut().find(|r| r.uuid == uuid) {
                // The Route keeps its own Default Response.
                route.responses.push(RouteResponse {
                    is_default: false,
                    ..response
                });
            }
        }
        for route in plan.routes {
            self.root_children
                .push(FolderChild::new(ChildType::Route, route.uuid.as_str()));
            self.routes.push(route);
        }
    }
}
