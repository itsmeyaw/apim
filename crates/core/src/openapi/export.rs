//! Environment to `OpenAPI` 3.0.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value, json};

use super::document::key_order;
use super::import::is_json;
use super::yaml;
use crate::model::{
    BodyType, ChildType, Environment, FolderChild, Header, Method, Route, RouteResponse, RouteType,
};

/// How [`export`] writes the specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    PrettyJson,
    Yaml,
}

/// Describes an Environment as an `OpenAPI` 3.0 specification. WebSocket Routes are left out.
pub fn export(environment: &Environment, format: Format) -> serde_json::Result<String> {
    let specification = describe(environment);
    match format {
        Format::Json => serde_json::to_string(&specification),
        Format::PrettyJson => serde_json::to_string_pretty(&specification),
        Format::Yaml => Ok(yaml::write(&specification)),
    }
}

/// Routes in the order the list shows them.
fn listed(environment: &Environment) -> Vec<&Route> {
    let routes = environment.routes.iter().map(|r| (r.uuid.as_str(), r));
    let routes: HashMap<&str, &Route> = routes.collect();
    let folders = environment.folders.iter();
    // Folders are taken as they are visited, so that one inside itself ends.
    let mut folders: HashMap<&str, &[FolderChild]> = folders
        .map(|f| (f.uuid.as_str(), f.children.as_slice()))
        .collect();
    let mut listed = Vec::new();
    let mut left: Vec<&FolderChild> = environment.root_children.iter().rev().collect();
    while let Some(child) = left.pop() {
        match child.kind {
            ChildType::Route => listed.extend(routes.get(child.uuid.as_str())),
            ChildType::Folder => {
                let inside = folders.remove(child.uuid.as_str()).unwrap_or_default();
                left.extend(inside.iter().rev());
            }
        }
    }
    listed
}

/// One operation: a method and path, and the Responses it can give.
struct Operation<'a> {
    method: &'a str,
    endpoint: String,
    documentation: &'a str,
    responses: Vec<(u16, &'a RouteResponse)>,
}

/// The operations of a CRUD Route: method, whether it has an `:id`, status and description.
const CRUD: [(&str, bool, u16, &str); 9] = [
    ("get", false, 200, "Get all items"),
    ("get", true, 200, "Get item by ID"),
    ("post", false, 201, "Create a new item"),
    ("put", false, 200, "Update all items"),
    ("put", true, 200, "Update item by ID"),
    ("patch", false, 200, "Partially update all items"),
    ("patch", true, 200, "Partially update item by ID"),
    ("delete", false, 200, "Delete all items"),
    ("delete", true, 200, "Delete item by ID"),
];

fn deduplicate_slashes(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if c != '/' || !out.ends_with('/') {
            out.push(c);
        }
    }
    out
}

fn operations(route: &Route) -> Vec<Operation<'_>> {
    match route.kind {
        RouteType::Http => vec![Operation {
            method: match route.method {
                Method::Unset => return Vec::new(),
                method => method.as_str(),
            },
            endpoint: route.endpoint.clone(),
            documentation: &route.documentation,
            responses: route.responses.iter().map(|r| (r.status_code, r)).collect(),
        }],
        RouteType::Crud => {
            let operation = |&(method, by_id, status, documentation)| {
                let id = if by_id { "/:id" } else { "" };
                Operation {
                    method,
                    endpoint: deduplicate_slashes(&format!("{}{id}", route.endpoint)),
                    documentation,
                    responses: route
                        .responses
                        .iter()
                        .take(1)
                        .map(|r| (status, r))
                        .collect(),
                }
            };
            CRUD.iter().map(operation).collect()
        }
        RouteType::Ws => Vec::new(),
    }
}

/// Turns each `:name` into `{name}` and lists the names.
fn path_of(endpoint: &str) -> (String, Vec<&str>) {
    let mut parts = endpoint.split(':');
    let mut path = format!("/{}", parts.next().unwrap_or_default());
    let mut names = Vec::new();
    for part in parts {
        let end = part.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let (name, rest) = part.split_at(end.unwrap_or(part.len()));
        if name.is_empty() {
            path.push(':');
        } else {
            path.push('{');
            path.push_str(name);
            path.push('}');
            names.push(name);
        }
        path.push_str(rest);
    }
    (path, names)
}

fn content_type(headers: &[Header]) -> Option<&str> {
    let header = headers
        .iter()
        .find(|h| h.key.eq_ignore_ascii_case("content-type"));
    header
        .map(|h| h.value.as_str())
        .filter(|value| !value.is_empty())
}

/// The `example` of a Response: the body itself where that is what is sent, else what Mockoon
/// writes, which is the text of a JSON body or `{}`.
fn example_of(response: &RouteResponse, media_type: &str) -> Value {
    if response.body_type != BodyType::Inline {
        return json!({});
    }
    let body = &response.body;
    if !is_json(media_type) {
        return json!(body);
    }
    match serde_json::from_str::<Value>(body) {
        Ok(value) if response.disable_templating => value,
        // Read back, the text of an object or array is that JSON again, but that of anything else
        // would become a quoted string.
        Ok(value) if !value.is_object() && !value.is_array() && !body.contains("{{") => value,
        Ok(_) => json!(body),
        Err(_) if response.disable_templating => json!(body),
        Err(_) => json!({}),
    }
}

fn response(environment: &Environment, response: &RouteResponse) -> Value {
    let kind = content_type(&response.headers)
        .or_else(|| content_type(&environment.headers))
        .unwrap_or("*/*");
    let example = example_of(response, kind);
    let headers = environment.headers.iter().chain(&response.headers);
    let headers = headers.filter(|h| !h.key.eq_ignore_ascii_case("content-type"));
    let mut described = Map::new();
    for header in headers {
        let schema = json!({ "schema": { "type": "string" }, "example": header.value });
        described.insert(header.key.clone(), schema);
    }
    let headers: Map<String, Value> = key_order(described.into_iter().collect())
        .into_iter()
        .collect();
    json!({
        "description": response.label,
        "content": { kind: { "example": example } },
        "headers": headers,
    })
}

fn describe(environment: &Environment) -> Value {
    let mut paths: Map<String, Value> = Map::new();
    for operation in listed(environment).into_iter().flat_map(operations) {
        let (path, parameters) = path_of(&operation.endpoint);
        // By status code, the last Response of each.
        let responses: BTreeMap<u16, &RouteResponse> = operation.responses.into_iter().collect();
        let responses: Map<String, Value> = responses
            .into_iter()
            .map(|(status, r)| (status.to_string(), response(environment, r)))
            .collect();
        let mut described = json!({
            "description": operation.documentation,
            "responses": responses,
        });
        if !parameters.is_empty() {
            let parameter = |name| {
                json!({ "name": name, "in": "path", "schema": { "type": "string" },
                    "required": true })
            };
            described["parameters"] = parameters.into_iter().map(parameter).collect();
        }
        let item = paths.entry(path).or_insert_with(|| json!({}));
        item[operation.method] = described;
    }

    let scheme = if environment.tls_options.enabled {
        "https"
    } else {
        "http"
    };
    let url = format!(
        "{scheme}://localhost:{}/{}",
        environment.port, environment.endpoint_prefix
    );
    json!({
        "openapi": "3.0.0",
        "info": { "title": environment.name, "version": "1.0.0" },
        "servers": [{ "url": url }],
        "paths": paths,
    })
}
