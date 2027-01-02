//! Which Routes take the requests that later ones are for, as a Mock Server matches them.

use std::cell::OnceCell;
use std::collections::HashMap;

use mockaw_core::{Environment, ResponseMode, Route, RouteType};

use crate::crud::REQUESTS;
use crate::pattern::{ANY, Outline, Start};
use crate::routing::{Listing, Matcher, answers, item_path, route_path};

/// What earlier Routes take of the requests that a Route is for.
#[derive(Clone, Copy, Debug)]
pub struct Taken<'a> {
    /// The first Route of the list that may answer one of them.
    pub by: &'a Route,
    /// Whether an earlier Route, not always the same, is sure to answer each of them, so that this
    /// one never does.
    pub all: bool,
    /// Whether `by` is that Route for all of them.
    pub alone: bool,
}

/// The Routes some of whose requests an earlier one takes, by UUID. Switched off Routes count as the
/// others do. A `FALLBACK` Route passes on what fulfils no Rule, so it never takes all, and nothing
/// without Rules. What its Rules ask for is not looked at, so one that nothing fulfils counts too.
pub fn taken_routes(environment: &Environment) -> HashMap<&str, Taken<'_>> {
    let mut found = HashMap::new();
    // WebSocket Routes are asked for apart from the others.
    let (mut http, mut web_sockets) = (Earlier::default(), Earlier::default());
    for route in Listing::new(environment, &[]).routes(&environment.root_children) {
        let path = route_path(&environment.endpoint_prefix, &route.endpoint);
        // The server leaves out a path that it cannot read.
        let Ok(outline) = Outline::new(&path) else {
            continue;
        };
        let web_socket = route.kind == RouteType::Ws;
        let earlier = if web_socket {
            &mut web_sockets
        } else {
            &mut http
        };
        let requests = requests(route, &path, &outline);
        let takers = requests.iter();
        let takers: Vec<_> = takers
            .map(|(method, path)| earlier.first(method, path))
            .collect();
        if let Some(place) = takers.iter().filter_map(|&(first, _)| first).min() {
            let Tried {
                route: by,
                passes_on,
                ..
            } = earlier.routes[place];
            let all = takers.iter().all(|&(_, sure)| sure);
            let alone = all && !passes_on && takers.iter().all(|&(first, _)| first == Some(place));
            found.insert(route.uuid.as_str(), Taken { by, all, alone });
            // What it could take of later ones is taken already.
            if all {
                continue;
            }
        }
        // A WebSocket stays with the first Route of its path.
        let passes_on = !web_socket && route.response_mode == Some(ResponseMode::Fallback);
        let answers = if passes_on {
            route.responses.iter().any(|one| !one.rules.is_empty())
        } else {
            web_socket || !route.responses.is_empty()
        };
        if answers {
            let tried = Tried {
                route,
                path,
                passes_on,
                matcher: OnceCell::new(),
            };
            earlier.add(tried, outline.starts);
        }
    }
    found
}

/// Requests that stand for all that a Route is for: a method and a path.
fn requests(route: &Route, path: &str, outline: &Outline) -> Vec<(&'static str, String)> {
    let with = |method, outline: &Outline| -> Vec<_> {
        let samples = outline.samples.iter();
        samples.map(|sample| (method, sample.clone())).collect()
    };
    if route.kind != RouteType::Crud {
        return with(route.method.as_str(), outline);
    }
    let Ok(item) = Outline::new(&item_path(path)) else {
        return Vec::new();
    };
    let operations = REQUESTS.iter();
    operations
        .flat_map(|&(method, one)| with(method, if one { &item } else { outline }))
        .collect()
}

/// A Route, and what it matches once that is asked for.
struct Tried<'a> {
    route: &'a Route,
    path: String,
    /// Whether it may leave a request to later ones.
    passes_on: bool,
    matcher: OnceCell<Option<Matcher>>,
}

impl Tried<'_> {
    fn takes(&self, method: &str, path: &str) -> bool {
        // Before its path is compiled, which takes the longest by far.
        if self.route.kind == RouteType::Http && !answers(self.route.method, method) {
            return false;
        }
        let matcher = self
            .matcher
            .get_or_init(|| Matcher::new(self.route, &self.path).ok());
        matcher.as_ref().is_some_and(|matcher| {
            if self.route.kind == RouteType::Ws {
                matcher.matches_path(path)
            } else {
                matcher.matches(method, path).iter().any(Option::is_some)
            }
        })
    }
}

/// The Routes that are tried before another, in order.
#[derive(Default)]
struct Earlier<'a> {
    routes: Vec<Tried<'a>>,
    places: Places,
}

/// Places in [`Earlier::routes`] by what the paths start with, so that a path is only compared with
/// those it can match: there may be thousands.
#[derive(Default)]
struct Places {
    /// Those that end here.
    ended: Vec<usize>,
    /// Those that may go on.
    open: Vec<usize>,
    longer: HashMap<String, Places>,
}

impl<'a> Earlier<'a> {
    fn add(&mut self, tried: Tried<'a>, starts: Vec<Start>) {
        // Its items are under its path.
        let crud = tried.route.kind == RouteType::Crud;
        for start in starts {
            let mut place = &mut self.places;
            for segment in start.segments {
                place = place.longer.entry(segment).or_default();
            }
            let here = if start.open || crud {
                &mut place.open
            } else {
                &mut place.ended
            };
            here.push(self.routes.len());
        }
        self.routes.push(tried);
    }

    /// The place of the first Route that may answer this request, and whether that one or a later
    /// one is sure to.
    fn first(&self, method: &str, path: &str) -> (Option<usize>, bool) {
        let lower = path.to_ascii_lowercase();
        let mut found = self.places.open.clone();
        let mut places = vec![&self.places];
        for segment in lower.trim_end_matches('/').split('/').skip(1) {
            let either = [segment, ANY];
            let either = if segment == ANY {
                &either[1..]
            } else {
                &either
            };
            let longer = places.iter().flat_map(|place| {
                let either = either.iter();
                either.filter_map(|&segment| place.longer.get(segment))
            });
            places = longer.collect();
            found.extend(places.iter().flat_map(|place| &place.open));
        }
        found.extend(places.iter().flat_map(|place| &place.ended));
        found.sort_unstable();
        found.dedup();
        let mut first = None;
        for place in found {
            let tried = &self.routes[place];
            if tried.takes(method, path) {
                first = first.or(Some(place));
                if !tried.passes_on {
                    return (first, true);
                }
            }
        }
        (first, false)
    }
}
