//! How a Route is named to a tool: by its method and path.

use std::cmp::Reverse;

use mockaw_core::{Environment, Route, RouteType};
use mockaw_server::{first_route, route_path};

/// The method of a Route, or its type if it has none.
pub(super) fn method(route: &Route) -> &'static str {
    match route.kind {
        RouteType::Http => route.method.as_str(),
        RouteType::Crud => "crud",
        RouteType::Ws => "ws",
    }
}

/// The path a Route is served at.
pub(super) fn path(environment: &Environment, route: &Route) -> String {
    route_path(&environment.endpoint_prefix, &route.endpoint)
}

/// Such as `GET /users/:id`.
pub(super) fn title(environment: &Environment, route: &Route) -> String {
    let method = method(route).to_ascii_uppercase();
    format!("{method} {}", path(environment, route))
}

/// What a CRUD Route serves: a method, and whether it is on an item under the path.
const CRUD: [(&str, bool); 9] = [
    ("get", false),
    ("post", false),
    ("put", false),
    ("patch", false),
    ("delete", false),
    ("get", true),
    ("put", true),
    ("patch", true),
    ("delete", true),
];

/// A Route that is tried before this one for some request that this one is for, if there is one.
pub(super) fn answering_first(environment: &Environment, route: &Route) -> Option<String> {
    let path = path(environment, route);
    let served = if route.kind == RouteType::Crud {
        let item = route_path(&path, ":id");
        let on = |one: bool| if one { item.clone() } else { path.clone() };
        CRUD.map(|(method, one)| (method, on(one))).to_vec()
    } else {
        vec![(route.method.as_str(), path)]
    };
    served.iter().find_map(|(method, path)| {
        let first = first_route(environment, method, path)?;
        let first = environment.routes.iter().find(|one| one.uuid == first)?;
        (first.uuid != route.uuid).then(|| title(environment, first))
    })
}

/// The Routes with this method and path, with or without the Environment's prefix.
pub(super) fn named<'a>(environment: &'a Environment, method: &str, path: &str) -> Vec<&'a Route> {
    let wanted = route_path("", path);
    let under = |prefix: &str| -> Vec<&Route> {
        let routes = environment.routes.iter().filter(|route| {
            self::method(route).eq_ignore_ascii_case(method)
                && route_path(prefix, &route.endpoint) == wanted
        });
        routes.collect()
    };
    let found = under(&environment.endpoint_prefix);
    if found.is_empty() { under("") } else { found }
}

/// The one Route named, with `uuid` to choose among several. `None` if none is.
pub(super) fn one<'a>(
    environment: &'a Environment,
    method: &str,
    path: &str,
    uuid: Option<&str>,
) -> Result<Option<&'a Route>, String> {
    let found = named(environment, method, path);
    let asked = format!("{} {path}", method.to_ascii_uppercase());
    if let Some(uuid) = uuid {
        let chosen = found.iter().find(|route| route.uuid == uuid);
        let chosen = chosen.ok_or_else(|| format!("No Route {asked} has the UUID {uuid}."))?;
        return Ok(Some(chosen));
    }
    match found.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        several => {
            let choices: Vec<_> = several
                .iter()
                .take(50)
                .map(|route| {
                    let responses = route.responses.len();
                    format!(
                        "- {}: {}, {responses} Responses",
                        route.uuid,
                        title(environment, route)
                    )
                })
                .collect();
            Err(format!(
                "{} Routes are {asked}. Name one with `route`:\n{}",
                several.len(),
                choices.join("\n")
            ))
        }
    }
}

/// How alike two paths are: the parts that match, then the characters they start with alike.
fn alike(wanted: &str, path: &str) -> (usize, usize, bool) {
    let parts = |path| str::split(path, '/').filter(|part| !part.is_empty());
    let (mut matched, mut start) = (0, 0);
    for (wanted, part) in parts(wanted).zip(parts(path)) {
        matched += usize::from(wanted == part || part.starts_with(':'));
        start += wanted
            .chars()
            .zip(part.chars())
            .take_while(|(a, b)| a == b)
            .count();
    }
    (matched, start, parts(wanted).count() == parts(path).count())
}

/// What to say when no Route has this method and path, with the closest `most` Routes.
pub(super) fn absent(environment: &Environment, method: &str, path: &str, most: usize) -> String {
    let wanted = route_path("", path);
    let mut routes: Vec<_> = environment.routes.iter().collect();
    routes.sort_by_cached_key(|route| {
        // The path may be given with the prefix or without.
        let with = alike(&wanted, &self::path(environment, route));
        let without = alike(&wanted, &route_path("", &route.endpoint));
        let same = self::method(route).eq_ignore_ascii_case(method);
        Reverse((with.max(without), same))
    });
    let listed: Vec<_> = routes
        .into_iter()
        .take(most)
        .map(|route| title(environment, route))
        .collect();
    let method = method.to_ascii_uppercase();
    let more = if environment.routes.len() > listed.len() {
        ", and more"
    } else {
        ""
    };
    format!(
        "No Route is {method} {path}. The closest Routes are: {}{more}.",
        listed.join(", ")
    )
}
