//! Swagger 2 and `OpenAPI` 3 to an Environment.

use std::rc::Rc;
use std::{io, thread};

use regress::Regex;
use serde_json::Value;

use super::deref::{self, LoadReference, Node, Tree};
use super::document;
use super::left_out::{LeftOut, MAX_EXAMPLES};
use super::template::{Generator, escape_literals, mark_literals, text_of};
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

/// What an import gives.
#[derive(Debug)]
pub struct Imported {
    pub environment: Environment,
    /// What the Environment lacks of what the specification says, one line for each kind.
    pub warnings: Vec<String>,
}

/// Makes an Environment from a Swagger 2 or `OpenAPI` 3 specification in JSON or YAML.
///
/// `load` reads the documents an external `$ref` names, see [`super::referenced_file`]; without it,
/// those references are not followed.
pub fn import(
    specification: &str,
    load: Option<&mut LoadReference<'_>>,
) -> Result<Imported, ImportError> {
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

/// Whether `text` is a Swagger 2 or `OpenAPI` 3 specification, as [`import`] tells.
pub fn is_specification(text: &str) -> bool {
    document::parse(text).is_ok_and(|parsed| version_of(&parsed).is_some())
}

fn convert(
    specification: &str,
    load: Option<&mut LoadReference<'_>>,
) -> Result<Imported, ImportError> {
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
    Ok(Imported {
        environment,
        warnings: importer.left_out.warnings(),
    })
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

fn pretty(value: &Value) -> Result<String, ImportError> {
    serde_json::to_string_pretty(value).map_err(|error| ImportError::Syntax(error.to_string()))
}

pub(super) fn is_json(content_type: &str) -> bool {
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
    left_out: LeftOut,
}

/// What the Responses for one status code of an operation share.
#[derive(Clone)]
struct Status {
    code: u16,
    headers: Vec<Header>,
}

impl Status {
    fn content_type(&self) -> &str {
        let header = self.headers.first();
        header.map_or("application/json", |header| header.value.as_str())
    }

    /// Makes the `Content-Type` that of the media type a body is taken from, if it names one.
    fn send_as(&mut self, media_type: &str) {
        let concrete = media_type.contains('/') && !media_type.contains('*');
        if let Some(header) = self.headers.first_mut().filter(|_| concrete) {
            media_type.clone_into(&mut header.value);
        }
    }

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

/// Where one Response of the specification says what its body is.
#[derive(Clone, Copy, Default)]
struct Described<'r> {
    /// The `OpenAPI` media type the body is taken from.
    media_type: Option<&'r str>,
    example: Option<&'r Node>,
    /// By name in `OpenAPI`, by media type in Swagger.
    examples: Option<&'r Node>,
    schema: Option<&'r Node>,
    /// Whether a body may be generated from the schema.
    generates: bool,
}

/// Whether a media type, or a Swagger response, says anything about a body.
fn describes_body(media: &Tree) -> bool {
    has_examples(media) || media.truthy("schema").is_some()
}

fn has_examples(media: &Tree) -> bool {
    media.get("example").is_some() || media.truthy("examples").is_some()
}

/// How good the best source of a body in a media type is, the lowest first; `None` if it has none.
fn source_rank(media: &Tree, name: &str) -> Option<u8> {
    let examples = media.truthy("examples").map(|examples| examples.entries());
    let mut examples = examples.into_iter().flatten();
    let schema = media.truthy("schema");
    if media.get("example").is_some() {
        Some(0)
    } else if examples.any(|(_, example)| example.get("value").is_some()) {
        Some(1)
    } else if schema.is_some_and(|schema| schema.get("example").is_some()) {
        Some(2)
    } else {
        // A body is only generated as JSON.
        (schema.is_some() && is_json(name)).then_some(3)
    }
}

/// The media type of an `OpenAPI` response to take the body from: the one with the best source of
/// a body, a JSON one among equals.
fn chosen_media_type<'t>(content: &Tree, content_types: &'t [String]) -> Option<&'t str> {
    let ranked = content_types.iter().filter_map(|name| {
        let rank = source_rank(content.get(name)?, name)?;
        Some(((rank, !is_json(name)), name))
    });
    let best = ranked.min_by_key(|(key, _)| *key).map(|(_, name)| name);
    // With no body to take, one that may still have examples to warn about.
    best.or_else(|| content_types.iter().find(|t| is_json(t)))
        .or_else(|| {
            content_types
                .iter()
                .find(|name| content.get(name).is_some_and(|m| has_examples(m)))
        })
        .map(String::as_str)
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
            left_out: LeftOut::default(),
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
        let place = format!("{} /{endpoint}", method.as_str().to_uppercase());
        for (status, response) in listed.into_iter().flat_map(|r| r.entries()) {
            let code = if status == "default" {
                Some(200)
            } else {
                let code = parse_int(&status).and_then(|code| u16::try_from(code).ok());
                code.filter(|code| (100..=999).contains(code))
            };
            if let Some(code) = code {
                responses.extend(self.responses(&place, code, operation, response)?);
            } else if !status.starts_with("x-") {
                self.left_out.statuses.push(format!("{place} {status}"));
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

    fn described<'r>(&self, content_types: &'r [String], response: &'r Tree) -> Described<'r> {
        match self.version {
            Version::Swagger => {
                let json = content_types.iter().any(|t| is_json(t));
                Described {
                    media_type: None,
                    example: None,
                    examples: response.truthy("examples"),
                    schema: response.truthy("schema"),
                    generates: json || content_types.is_empty(),
                }
            }
            Version::OpenApi => {
                let Some(content) = response.truthy("content") else {
                    return Described::default();
                };
                let chosen = chosen_media_type(content, content_types);
                let media = chosen.and_then(|name| content.get(name));
                Described {
                    media_type: chosen,
                    example: media.and_then(|m| m.get("example")),
                    examples: media.and_then(|m| m.truthy("examples")),
                    schema: media.and_then(|m| m.truthy("schema")),
                    generates: chosen.is_some_and(is_json),
                }
            }
        }
    }

    /// The Responses for one status code: one for each example, else one with the example of the
    /// schema or a body generated from it.
    fn responses(
        &mut self,
        place: &str,
        code: u16,
        operation: &Tree,
        response: &Tree,
    ) -> Result<Vec<RouteResponse>, ImportError> {
        let content_types = self.content_types(operation, response);
        let described = self.described(&content_types, response);
        let mut status = Status {
            code,
            headers: self.headers(&content_types, response.present("headers").map(|h| &**h))?,
        };
        if let Some(media_type) = described.media_type {
            status.send_as(media_type);
        }
        let place = format!("{place} {code}");
        self.note_other_media_types(&place, response, described.media_type);
        let label = response.truthy("description").map(|d| text_of(d));
        let label = label.unwrap_or_default();

        let mut responses = Vec::new();
        if let Some(example) = described.example {
            responses.push(self.example_response(&status, label.clone(), example, &described)?);
        }
        let examples = described.examples.map(|e| e.entries());
        let examples = examples.unwrap_or_default();
        if let Some(over @ 1..) = examples.len().checked_sub(MAX_EXAMPLES) {
            self.left_out.over_limit(&place, over);
        }
        for (name, entry) in examples.into_iter().take(MAX_EXAMPLES) {
            match self.version {
                Version::Swagger => {
                    let mut own = status.clone();
                    own.send_as(&name);
                    responses.push(self.example_response(&own, name, entry, &described)?);
                }
                Version::OpenApi => match entry.get("value") {
                    Some(value) => {
                        responses.push(self.example_response(&status, name, value, &described)?);
                    }
                    None => self.left_out.example(&place, &name, entry),
                },
            }
        }
        if responses.is_empty() {
            let fallback = self.schema_response(&status, label, &described)?;
            // An empty example is the body the specification asks for.
            let asked_for = described.schema.and_then(|s| s.get("example"));
            if fallback.body.is_empty() && asked_for.is_none() && self.describes(response) {
                self.left_out.empty.push(place);
            }
            responses.push(fallback);
        }
        Ok(responses)
    }

    /// Notes the media types with examples that are not the one the body is taken from.
    fn note_other_media_types(&mut self, place: &str, response: &Tree, chosen: Option<&str>) {
        if self.version == Version::Swagger {
            return;
        }
        let Some(content) = response.truthy("content") else {
            return;
        };
        let taken = chosen.and_then(|name| content.get(name)?.truthy("schema"));
        for (name, media) in content.entries() {
            // A schema that both media types refer to loses nothing.
            let own_schema = media
                .truthy("schema")
                .filter(|schema| !taken.is_some_and(|taken| Rc::ptr_eq(schema, taken)));
            let example = own_schema.and_then(|schema| schema.get("example"));
            if Some(name.as_str()) != chosen && (has_examples(media) || example.is_some()) {
                self.left_out.media_types.push(format!("{place} {name}"));
            }
        }
    }

    /// Whether the specification describes a body for this response.
    fn describes(&self, response: &Tree) -> bool {
        match self.version {
            Version::Swagger => describes_body(response),
            Version::OpenApi => {
                let content = response.truthy("content").into_iter();
                let mut media = content.flat_map(|content| content.entries());
                media.any(|(_, media)| describes_body(media))
            }
        }
    }

    /// The Response when there is no example of the media type.
    fn schema_response(
        &mut self,
        status: &Status,
        label: String,
        described: &Described<'_>,
    ) -> Result<RouteResponse, ImportError> {
        let schema = described.schema;
        if let Some(example) = schema.and_then(|schema| schema.get("example")) {
            return self.example_response(status, label, example, described);
        }
        let generated = match schema.filter(|_| described.generates) {
            Some(schema) => self.generator.generate(schema, 0)?,
            None => None,
        };
        let body = self.body(generated.as_ref())?;
        Ok(status.response(label, body))
    }

    /// A Response with an example as its body, which is never run as a Template.
    fn example_response(
        &mut self,
        status: &Status,
        label: String,
        example: &Tree,
        described: &Described<'_>,
    ) -> Result<RouteResponse, ImportError> {
        let media_type = described
            .media_type
            .unwrap_or_else(|| status.content_type());
        let body = self.written(example, media_type)?;
        Ok(RouteResponse {
            disable_templating: body.contains("{{"),
            ..status.response(label, body)
        })
    }

    /// An example as text: JSON readably, anything else as it is.
    fn written(&mut self, example: &Tree, media_type: &str) -> Result<String, ImportError> {
        let wildcard = media_type.contains('*');
        let value = match self.generator.copy(example, 0)? {
            Value::String(text) if !is_json(media_type) && !wildcard => return Ok(text),
            Value::String(text) => match serde_json::from_str::<Value>(&text) {
                // Copied again, so that its indentation counts against the budget.
                Ok(json @ (Value::Object(_) | Value::Array(_))) => {
                    self.generator.copy(Tree::from_value(&json)?.as_ref(), 0)?
                }
                _ if wildcard => return Ok(text),
                _ => Value::String(text),
            },
            value => value,
        };
        pretty(&value)
    }

    /// A generated body.
    fn body(&self, value: Option<&Value>) -> Result<String, ImportError> {
        let Some(value) = value else {
            return Ok(String::new());
        };
        let text = pretty(value)?;
        Ok(escape_literals(&self.primitives.replace_all(&text, "$1")))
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
            Some(mark_literals(self.generator.copy(example, 0)?))
        } else if let Some(examples) = header.present("examples") {
            let first = examples.entries().into_iter().next();
            match first.and_then(|(_, example)| example.get("value")) {
                Some(value) => Some(mark_literals(self.generator.copy(value, 0)?)),
                None => None,
            }
        } else if let Some(schema) = header.present("schema") {
            self.generator.generate(schema, 0)?
        } else {
            None
        };
        // A header is text; anything else is written as JSON.
        let text = match value {
            Some(Value::String(text)) => text,
            Some(value) => value.to_string(),
            None => String::new(),
        };
        Ok(escape_literals(&text))
    }
}
