//! Swagger 2 and `OpenAPI` 3 to an Environment.

use std::{io, thread};

use regress::Regex;
use serde_json::Value;

use super::deref::{self, LoadReference, Node, Tree};
use super::document;
use super::template::{Generator, text_of};
use crate::model::{ChildType, Environment, FolderChild, Header, Method, Route, RouteResponse};

/// Why a specification cannot be imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{0}")]
    Syntax(String),
    #[error("Not a valid Swagger/OpenAPI specification")]
    NotASpecification,
    #[error("the specification has no paths")]
    NoPaths,
    #[error("cannot load $ref {reference}: {reason}")]
    Reference { reference: String, reason: String },
    #[error("the specification is too large or nested too deeply to import")]
    TooLarge,
    #[error("cannot start the import: {0}")]
    Thread(#[from] io::Error),
}

/// Enough for [`deref::MAX_DEPTH`] levels, which a caller's thread may not be.
const STACK: usize = 64 * 1024 * 1024;

/// Makes an Environment from a Swagger 2 or `OpenAPI` 3 specification in JSON or YAML.
///
/// `load` reads the documents an external `$ref` names, see [`super::file_loader`]; without it,
/// those references are not followed.
pub fn import(
    specification: &str,
    load: Option<&mut LoadReference<'_>>,
) -> Result<Environment, ImportError> {
    thread::scope(|scope| {
        let convert = move || convert(specification, load);
        let thread = thread::Builder::new().stack_size(STACK);
        let running = thread.spawn_scoped(scope, convert)?;
        let result = running.join();
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Version {
    Swagger,
    OpenApi,
}

fn version_of(specification: &Value) -> Option<Version> {
    if specification.get("swagger").is_some() {
        return Some(Version::Swagger);
    }
    let openapi = specification.get("openapi").and_then(Value::as_str);
    openapi
        .filter(|version| version.starts_with("3."))
        .map(|_| Version::OpenApi)
}

fn convert(
    specification: &str,
    load: Option<&mut LoadReference<'_>>,
) -> Result<Environment, ImportError> {
    let specification = document::parse(specification).map_err(ImportError::Syntax)?;
    let version = version_of(&specification).ok_or(ImportError::NotASpecification)?;
    let api = deref::dereference(specification, load)?;

    let title = api.get("info").and_then(|info| info.truthy("title"));
    let fallback = match version {
        Version::Swagger => "Swagger import",
        Version::OpenApi => "OpenAPI import",
    };
    let name = title.map_or_else(|| fallback.to_owned(), |title| text_of(title));
    let mut environment = Environment::new(name);
    match version {
        Version::Swagger => {
            if let Some(port) = port_of(&api) {
                environment.port = port;
            }
            let base = api.truthy("basePath").and_then(|base| base.as_str());
            if let Some(base) = base {
                base.strip_prefix('/')
                    .unwrap_or(base)
                    .clone_into(&mut environment.endpoint_prefix);
            }
        }
        Version::OpenApi => environment.endpoint_prefix = server_prefix(&api),
    }

    let mut importer = Importer::new(version, &api)?;
    environment.routes = importer.routes()?;
    environment.root_children = environment
        .routes
        .iter()
        .map(|route| FolderChild::new(ChildType::Route, route.uuid.as_str()))
        .collect();
    Ok(environment)
}

/// JavaScript's `parseInt(text, 10)`.
fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let number: i64 = digits.get(..end.unwrap_or(digits.len()))?.parse().ok()?;
    Some(sign * number)
}

/// The port in Swagger's `host`.
fn port_of(api: &Tree) -> Option<u16> {
    let host = api.get("host")?.as_str()?;
    let port = parse_int(host.split(':').nth(1)?)?;
    u16::try_from(port).ok().filter(|&port| port != 0)
}

/// Replaces each `{name}` whose name has only letters, digits, `_` and the `extra` characters.
fn replace_braces(text: &str, extra: char, replace: impl Fn(&str) -> String) -> String {
    let mut parts = text.split('{');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let named = part.split_once('}').filter(|(name, _)| {
            let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == extra;
            !name.is_empty() && name.chars().all(allowed)
        });
        if let Some((name, rest)) = named {
            out.push_str(&replace(name));
            out.push_str(rest);
        } else {
            out.push('{');
            out.push_str(part);
        }
    }
    out
}

/// The path of the first server's URL, without the leading slash.
fn server_prefix(api: &Tree) -> String {
    let servers = api.get("servers").and_then(|servers| servers.items());
    let Some(server) = servers.and_then(<[Node]>::first) else {
        return String::new();
    };
    let Some(url) = server.truthy("url").and_then(|url| url.as_str()) else {
        return String::new();
    };
    let variables = server.get("variables");
    let url = replace_braces(url, '_', |name| {
        let variable = variables.and_then(|variables| variables.get(name));
        let default = variable.and_then(|variable| variable.get("default"));
        default.map_or_else(String::new, |value| text_of(value))
    });
    let path = if url.starts_with('/') {
        url
    } else {
        url_path(&url).unwrap_or_default()
    };
    path.strip_prefix('/').unwrap_or(&path).to_owned()
}

/// What JavaScript's `new URL(url).pathname` gives, or `None` when that would throw.
fn url_path(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once(':')?;
    let valid = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) || !scheme.chars().all(valid) {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let web = ["http", "https", "ws", "wss", "ftp"].contains(&scheme.as_str());
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let path = if web || rest.starts_with("//") {
        let rest = rest.trim_start_matches('/');
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if web && host.is_empty() {
            return None;
        }
        if web && path.is_empty() { "/" } else { path }
    } else {
        rest
    };
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte <= b' ' || byte >= 0x7f || b"\"<>`{}".contains(&byte) {
            encoded.extend(format!("%{byte:02X}").chars());
        } else {
            encoded.push(char::from(byte));
        }
    }
    Some(encoded)
}

fn is_json(content_type: &str) -> bool {
    let lower = content_type.to_ascii_lowercase();
    let suffixed = lower.split_once("application/");
    lower.contains("application/json") || suffixed.is_some_and(|(_, rest)| rest.contains("+json"))
}

struct Importer<'a> {
    version: Version,
    api: &'a Tree,
    generator: Generator,
    /// Matches a quoted Helper that gives a number or boolean, to remove the quotes.
    primitives: Regex,
}

/// What the Responses for one status code of an operation share.
struct Status {
    code: u16,
    headers: Vec<Header>,
}

impl Status {
    fn response(&self, label: String, body: String) -> RouteResponse {
        RouteResponse {
            body,
            label,
            status_code: self.code,
            headers: self.headers.clone(),
            ..RouteResponse::new()
        }
    }
}

impl<'a> Importer<'a> {
    fn new(version: Version, api: &'a Tree) -> Result<Self, ImportError> {
        let number = r"-?\d+(?:\.\d+)?|true|false|null";
        let faker = r"faker '(?:number\.int|number\.float|datatype\.boolean)'(?: max=99999)?";
        let pattern =
            format!(r#""(\{{\{{(?:{faker}|oneOf (?:{number})(?: (?:{number}))*?)\}}\}})""#);
        let primitives =
            Regex::new(&pattern).map_err(|error| ImportError::Syntax(error.to_string()))?;
        Ok(Self {
            version,
            api,
            generator: Generator::default(),
            primitives,
        })
    }

    fn routes(&mut self) -> Result<Vec<Route>, ImportError> {
        let paths = self.api.truthy("paths").ok_or(ImportError::NoPaths)?;
        let mut routes = Vec::new();
        for (path, item) in paths.entries() {
            let endpoint = replace_braces(&path, '-', |name| format!(":{}", name.replace('-', "")));
            let endpoint = endpoint.strip_prefix('/').unwrap_or(&endpoint);
            for (method, operation) in item.entries() {
                let method = serde_json::from_value::<Method>(Value::String(method));
                if let Ok(method) = method
                    && method != Method::Unset
                {
                    routes.push(self.route(method, endpoint.to_owned(), operation)?);
                }
            }
        }
        Ok(routes)
    }

    fn route(
        &mut self,
        method: Method,
        endpoint: String,
        operation: &Tree,
    ) -> Result<Route, ImportError> {
        let mut responses = Vec::new();
        let listed = operation.get("responses");
        for (status, response) in listed.into_iter().flat_map(|r| r.entries()) {
            let code = if status == "default" {
                Some(200)
            } else {
                let code = parse_int(&status).and_then(|code| u16::try_from(code).ok());
                code.filter(|code| (100..=999).contains(code))
            };
            if let Some(code) = code {
                self.responses(code, operation, response, &mut responses)?;
            }
        }
        if responses.is_empty() {
            responses.push(RouteResponse {
                headers: vec![Header::new("Content-Type", "application/json")],
                body: String::new(),
                ..RouteResponse::new()
            });
        }
        if let Some(first) = responses.first_mut() {
            first.is_default = true;
        }
        let documentation = operation
            .truthy("summary")
            .or_else(|| operation.truthy("description"));
        Ok(Route {
            documentation: documentation.map_or_else(String::new, |d| text_of(d)),
            ..Route::http(method, endpoint, responses)
        })
    }

    fn content_types(&self, operation: &Tree, response: &Tree) -> Vec<String> {
        match self.version {
            Version::Swagger => {
                let listed = operation
                    .present("produces")
                    .or_else(|| operation.present("consumes"))
                    .or_else(|| self.api.present("produces"))
                    .or_else(|| self.api.present("consumes"));
                let listed = listed.and_then(|types| types.items()).unwrap_or_default();
                let types = listed.iter().filter_map(|t| t.as_str());
                types.map(str::to_owned).collect()
            }
            Version::OpenApi => {
                let content = response.truthy("content");
                let types = content.into_iter().flat_map(|c| c.entries());
                types.map(|(name, _)| name).collect()
            }
        }
    }

    /// Adds the Response generated from the schema of one status code, then one for each example.
    fn responses(
        &mut self,
        code: u16,
        operation: &Tree,
        response: &Tree,
        into: &mut Vec<RouteResponse>,
    ) -> Result<(), ImportError> {
        let content_types = self.content_types(operation, response);
        // Where the schema and examples of the JSON body are.
        let json = content_types.iter().find(|t| is_json(t));
        let media = json.and_then(|json| match self.version {
            Version::Swagger => Some(response),
            Version::OpenApi => response.get("content")?.get(json).map(|media| &**media),
        });
        let status = Status {
            code,
            headers: self.headers(&content_types, response.present("headers").map(|h| &**h))?,
        };

        let schema = media.and_then(|media| media.truthy("schema"));
        let generated = match schema {
            Some(schema) => self.generator.generate(schema, 0)?,
            None => None,
        };
        let label = response.truthy("description").map(|d| text_of(d));
        let body = self.body(generated.as_ref())?;
        into.push(status.response(label.unwrap_or_default(), body));

        let examples = media.and_then(|media| media.truthy("examples"));
        for (name, example) in examples.into_iter().flat_map(|e| e.entries()) {
            let value = match self.version {
                Version::Swagger => Some(example),
                Version::OpenApi => example.get("value"),
            };
            let value = match value {
                Some(value) => Some(self.generator.copy(value, 0)?),
                None => None,
            };
            let body = self.body(value.as_ref())?;
            into.push(status.response(name, body));
        }
        Ok(())
    }

    fn body(&self, value: Option<&Value>) -> Result<String, ImportError> {
        let Some(value) = value else {
            return Ok(String::new());
        };
        let text = serde_json::to_string_pretty(value)
            .map_err(|error| ImportError::Syntax(error.to_string()))?;
        Ok(self.primitives.replace_all(&text, "$1"))
    }

    fn headers(
        &mut self,
        content_types: &[String],
        headers: Option<&Tree>,
    ) -> Result<Vec<Header>, ImportError> {
        let json = "application/json";
        let content_type = content_types.first();
        let content_type = content_type.filter(|_| !content_types.iter().any(|t| t == json));
        let content_type = content_type.map_or(json, String::as_str);
        let mut list = vec![Header::new("Content-Type", content_type)];
        for (name, header) in headers.into_iter().flat_map(Tree::entries) {
            list.push(Header::new(name, self.header_value(header)?));
        }
        Ok(list)
    }

    fn header_value(&mut self, header: &Tree) -> Result<String, ImportError> {
        let value = if let Some(example) = header.present("example") {
            Some(self.generator.copy(example, 0)?)
        } else if let Some(examples) = header.present("examples") {
            let first = examples.entries().into_iter().next();
            match first.and_then(|(_, example)| example.get("value")) {
                Some(value) => Some(self.generator.copy(value, 0)?),
                None => None,
            }
        } else if let Some(schema) = header.present("schema") {
            self.generator.generate(schema, 0)?
        } else {
            None
        };
        // A header is text; anything else is written as JSON.
        Ok(match value {
            Some(Value::String(text)) => text,
            Some(value) => value.to_string(),
            None => String::new(),
        })
    }
}
