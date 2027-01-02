//! Who answers a request, in the order of Mockoon's middleware. It is decided once, before the
//! body is read: a forwarded body is streamed. The handler carries it out.

use std::iter::Peekable;

use hyper::{Method, Uri};

use crate::admin::{self, AdminApi};
use crate::handler::Shared;
use crate::proxy::Proxy;
use crate::request::undecodable_segment;
use crate::routing::Hit;
use crate::server::Live;

/// `H` gives the Routes that match. Each is looked for when it is asked for, so those after the
/// first only if a `FALLBACK` Route passes the request on.
pub(crate) enum Answerer<'a, H: Iterator> {
    /// The Admin API. What it does not know is left to the others, but never forwarded.
    AdminApi(&'a AdminApi, Peekable<H>, Otherwise<'a>),
    /// The first Route that takes it. There is at least one to ask.
    Routes(Peekable<H>, Otherwise<'a>),
    Otherwise(Otherwise<'a>),
}

/// Who answers what no Route takes.
pub(crate) enum Otherwise<'a> {
    /// This segment of the path cannot be decoded, so no Route is asked.
    Undecodable(&'a str),
    Preflight,
    Proxy(&'a Proxy),
    Nobody,
}

/// `path` is that of `uri` without doubled slashes.
pub(crate) fn decide<'a>(
    live: &'a Live,
    shared: &'a Shared,
    method: &'a Method,
    uri: &Uri,
    path: &'a str,
) -> Answerer<'a, impl Iterator<Item = Hit<'a>>> {
    let enabled = live.options.admin_api.as_ref();
    let admin_api = enabled.filter(|_| admin::under(uri.path()));
    let undecodable = undecodable_segment(path);
    let otherwise = if let Some(segment) = undecodable {
        Otherwise::Undecodable(segment)
    } else if shared.environment.cors && method == Method::OPTIONS {
        Otherwise::Preflight
    } else {
        // A path of the Admin API comes with its token, so it never leaves this server, however it
        // is spelled. And Node does not forward `CONNECT`.
        let stays = || enabled.is_some() && admin::may_be_read_as_under(path);
        let proxy = shared.proxy.as_ref();
        let proxy = proxy.filter(|_| method != Method::CONNECT && !stays());
        proxy.map_or(Otherwise::Nobody, Otherwise::Proxy)
    };
    let routes = undecodable
        .is_none()
        .then(|| shared.routes.matching(method.as_str(), path));
    let mut routes = routes.into_iter().flatten().peekable();
    if let Some(admin_api) = admin_api {
        Answerer::AdminApi(admin_api, routes, otherwise)
    } else if routes.peek().is_some() {
        Answerer::Routes(routes, otherwise)
    } else {
        Answerer::Otherwise(otherwise)
    }
}
