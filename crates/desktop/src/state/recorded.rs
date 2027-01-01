//! A Route that gives the answer of a Transaction again: the same status, headers and body.
//!
//! The body and headers are sent as written ([`AS_WRITTEN`]). A compressed body is kept
//! decompressed, so that it can be edited, and a binary one goes into a file next to the
//! Environment File.

use mockaw_core::{BodyType, Environment, Header, Method, Place, Route, RouteType};
use mockaw_server::{AS_WRITTEN, Transaction, not_found_page, readable};

/// The most a compressed body may hold once decompressed.
const MAX_BODY: usize = 16 << 20;

/// Headers that belong to one connection (RFC 9110, section 7.6.1).
const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// A file the Route answers with: its name in the Environment's folder and its content.
pub(super) type File = (String, Vec<u8>);

pub(super) struct Recorded {
    route: Route,
    file: Option<File>,
}

/// What comes after the `prefix` of an Environment in `path`, without a slash in front, if it is
/// in there.
pub fn after_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let path = path.trim_start_matches('/');
    let prefix = prefix.trim_matches('/');
    if prefix.is_empty() {
        return Some(path);
    }
    let (start, rest) = path.split_at_checked(prefix.len())?;
    if !start.eq_ignore_ascii_case(prefix) {
        return None;
    }
    rest.strip_prefix('/')
        .or_else(|| rest.is_empty().then_some(rest))
}

/// The method and path of the Route that takes the request again.
pub(super) fn target(
    transaction: &Transaction,
    environment: &Environment,
) -> Result<(Method, String), String> {
    let name = transaction.method.to_ascii_lowercase();
    let method = serde_json::from_value::<Method>(name.into())
        .ok()
        .filter(|method| !matches!(method, Method::Unset | Method::All))
        .ok_or_else(|| format!("A Route cannot answer the {} method.", transaction.method))?;
    // As the Mock Server reads a path: without doubled slashes.
    let mut path = transaction.path.clone();
    while path.contains("//") {
        path = path.replace("//", "/");
    }
    let prefix = environment.endpoint_prefix.trim_matches('/');
    let rest = after_prefix(&path, prefix).ok_or_else(|| {
        format!("The path is outside the prefix /{prefix}, so no Route can take it.")
    })?;
    // Characters that a Route path gives a meaning.
    let mut endpoint = String::with_capacity(rest.len());
    for c in rest.chars() {
        if "\\:*{}()[]+?!".contains(c) {
            endpoint.push('\\');
        }
        endpoint.push(c);
    }
    Ok((method, endpoint))
}

/// Whether an HTTP Route with this method and path is there already.
pub(super) fn known(environment: &Environment, method: Method, endpoint: &str) -> bool {
    environment.routes.iter().any(|route| {
        route.kind == RouteType::Http
            && route.endpoint == endpoint
            && (route.method == method || route.method == Method::All)
    })
}

/// The body as the Route holds it, and whether it was decompressed to get it.
fn body(transaction: &Transaction) -> Result<(Vec<u8>, bool), String> {
    let Some(body) = &transaction.response_body else {
        // Mockoon records none for its 404 page and for CORS preflights.
        let unmatched = transaction.route.is_none() && !transaction.proxied;
        if unmatched && transaction.status == 404 {
            let page = not_found_page(&transaction.method, &transaction.path);
            return Ok((page.into_bytes(), false));
        }
        let headers = transaction.response_headers.list();
        let length = headers.iter().find(|(name, _)| name == "content-length");
        return match length {
            Some((_, length)) if length != "0" => {
                Err("The answer's body was not recorded.".to_owned())
            }
            _ => Ok((Vec::new(), false)),
        };
    };
    let decoded = body.decode(MAX_BODY);
    if decoded.cut {
        return Err(
            "Only the start of the answer's body was kept (64 KiB), so a Route would not give the \
             same answer."
                .to_owned(),
        );
    }
    if decoded.bytes.as_ref() == mockaw_server::BINARY_BODY.as_bytes() {
        return Err("The answer was sent from a file, whose content is not recorded.".to_owned());
    }
    Ok((decoded.bytes.into_owned(), decoded.decompressed))
}

/// The answer's headers without those of the connection, the length and, if the body was
/// `decompressed`, the encoding. Those the Environment adds by itself are not repeated.
fn headers(
    transaction: &Transaction,
    environment: &Environment,
    decompressed: bool,
) -> Vec<Header> {
    let listed = transaction.response_headers.list();
    let named: Vec<String> = listed
        .iter()
        .filter(|(name, _)| name == "connection")
        .flat_map(|(_, value)| value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();
    let head = transaction.method == "HEAD";
    let kept = |name: &str| {
        !(HOP_BY_HOP.contains(&name)
            || named.iter().any(|named| named == name)
            // The length of a body that a `HEAD` answer does not send cannot be worked out.
            || (name == "content-length" && !head)
            || (name == "content-encoding" && decompressed))
    };
    let added = |value: &str| {
        environment
            .headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("set-cookie") && h.value == value)
    };
    // Each cookie apart: joined they would be one.
    let cookies = transaction
        .response_headers
        .pairs()
        .filter(|(name, value)| name == "set-cookie" && !added(value));
    listed
        .into_iter()
        .filter(|(name, _)| name != "set-cookie" && kept(name))
        .chain(cookies)
        .map(|(name, value)| Header::new(name, value))
        .collect()
}

/// The Route that answers as `transaction` was answered, or why there cannot be one.
pub(super) fn recorded(
    transaction: &Transaction,
    environment: &Environment,
) -> Result<Recorded, String> {
    if transaction.callback.is_some() {
        return Err("A Callback was sent by the Mock Server, so no Route takes it.".to_owned());
    }
    let (method, endpoint) = target(transaction, environment)?;
    if transaction.status < 200 {
        let status = transaction.status;
        return Err(format!("A Route cannot answer with status {status}."));
    }
    let (bytes, decompressed) = body(transaction)?;
    let mut route = Route::new(RouteType::Http);
    route.method = method;
    route.endpoint = endpoint;
    let mut file = None;
    if let Some(response) = route.responses.first_mut() {
        response.status_code = transaction.status;
        response.headers = headers(transaction, environment, decompressed);
        response.disable_templating = true;
        response.extra.insert(AS_WRITTEN.to_owned(), true.into());
        response.body = String::new();
        if let Some(text) = readable(&bytes, false) {
            text.clone_into(&mut response.body);
        } else {
            // Without an extension, so that no `Content-Type` comes from the name.
            let name = format!("recorded-{}", response.uuid);
            response.body_type = BodyType::File;
            response.file_path.clone_from(&name);
            response.send_file_as_body = true;
            file = Some((name, bytes));
        }
    }
    Ok(Recorded { route, file })
}

impl Recorded {
    /// The Route's method and path, for the user.
    pub(super) fn title(&self) -> String {
        format!(
            "{} /{}",
            self.route.method.as_str().to_uppercase(),
            self.route.endpoint
        )
    }

    /// Adds the Route at the end of the list, or with `first` in front of everything. Returns the
    /// UUIDs of the Route and its Response, and the file to write.
    pub(super) fn add_to(
        self,
        environment: &mut Environment,
        first: bool,
    ) -> ((String, String), Option<File>) {
        let front = environment.root_children.first().map(|c| c.uuid.clone());
        let uuid = environment.add_route(RouteType::Http, None);
        let response = self.route.responses.first().map(|r| r.uuid.clone());
        if let Some(added) = environment.route_mut(&uuid) {
            *added = Route {
                uuid: uuid.clone(),
                ..self.route
            };
        }
        if let Some(front) = front.filter(|_| first) {
            environment.move_child(&uuid, &Place::Before(front));
        }
        ((uuid, response.unwrap_or_default()), self.file)
    }
}
