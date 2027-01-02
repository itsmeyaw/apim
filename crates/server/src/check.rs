//! What is wrong with an Environment: what the format does not allow, and what it allows but a Mock
//! Server would stumble over. Whoever shows it only decides how.

mod taken;

use std::collections::{HashMap, HashSet};

use mockaw_core::{AS_WRITTEN, Problem, as_number, did_you_mean};
use serde_json::Value;

use crate::pattern::{Pattern, never_requested};
use crate::response::{header_name, header_value, status};
use crate::routing::route_path;
use crate::template::{HELPER_NAMES, unknown_in_template};

pub use taken::{Taken, taken_routes};

/// What kind of problem it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// The file is from a newer version, or is no Environment at all.
    Version,
    /// A property does not hold what the format asks for.
    Schema,
    UnknownProperty,
    /// The path of a Route cannot be served, or does not mean what it looks like.
    RoutePath,
    /// A text with `{{` that is not a Template.
    Template,
    /// A Template calls a Helper that does not exist.
    Helper,
    /// A Data Bucket that starts like JSON is not.
    Json,
    /// Something is named that is not in the Environment.
    Reference,
    DuplicateUuid,
    /// A status that cannot be sent.
    Status,
    /// A header that cannot be sent.
    Header,
}

impl ProblemKind {
    /// As `validate --json` names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::Schema => "schema",
            Self::UnknownProperty => "unknown-property",
            Self::RoutePath => "route-path",
            Self::Template | Self::Helper => "template",
            Self::Json => "json",
            Self::Reference => "reference",
            Self::DuplicateUuid => "duplicate-uuid",
            Self::Status => "status",
            Self::Header => "header",
        }
    }
}

/// Something wrong with an Environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: ProblemKind,
    /// What is wrong, such as the name that does not exist. With the kind and the place it tells
    /// one problem from another. Empty where those are enough.
    pub subject: String,
    /// The place, and words for people.
    pub problem: Problem,
}

/// Walks the file as it is, so that paths name what is written there.
struct Check<'a> {
    file: &'a Value,
    /// Id and name of each Data Bucket.
    buckets: Vec<(&'a str, &'a str)>,
    /// The UUIDs of each kind.
    callbacks: HashSet<&'a str>,
    routes: HashSet<&'a str>,
    folders: HashSet<&'a str>,
    found: Vec<Found>,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn items(value: &Value) -> impl Iterator<Item = (usize, &Value)> {
    value.as_array().into_iter().flatten().enumerate()
}

/// The character before a `?` that reads like the start of a query string. Mockoon makes that
/// character optional instead, so `search?q=1` answers `/searchq=1`.
fn query_mark(endpoint: &str) -> Option<char> {
    let chars: Vec<char> = endpoint.chars().collect();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    chars.windows(3).find_map(|three| match *three {
        [before, '?', after] if word(before) && (word(after) || "=&$".contains(after)) => {
            Some(before)
        }
        _ => None,
    })
}

/// The name in a segment such as `{id}`, how `OpenAPI` writes a parameter. Here it is an optional
/// part that holds a text.
fn braced(endpoint: &str) -> Option<&str> {
    endpoint.split('/').find_map(|segment| {
        let name = segment.strip_prefix('{')?.strip_suffix('}')?;
        let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        (starts && name.chars().all(word)).then_some(name)
    })
}

impl Check<'_> {
    fn report(&mut self, kind: ProblemKind, subject: &str, path: String, message: String) {
        self.found.push(Found {
            kind,
            subject: subject.to_owned(),
            problem: Problem { path, message },
        });
    }

    fn template(&mut self, path: String, source: &Value) {
        match unknown_in_template(text(source), &self.buckets) {
            Ok(unknown) => {
                for name in unknown.data_buckets {
                    self.no_data_bucket(path.clone(), &name);
                }
                for name in unknown.helpers {
                    let meant = did_you_mean(&name, HELPER_NAMES);
                    let message = format!("calls \"{name}\", which is not a helper{meant}");
                    self.report(ProblemKind::Helper, &name, path.clone(), message);
                }
            }
            Err(error) => {
                let message = format!("is not a Template: {error}");
                self.report(ProblemKind::Template, text(source), path, message);
            }
        }
    }

    /// The text of a Data Bucket that is no Template and starts like JSON must be that, as the
    /// server otherwise serves it as text.
    fn json(&mut self, path: &str, value: &str) {
        if value.contains("{{") || !starts_like_json(value) {
            return;
        }
        if let Err(error) = serde_json::from_str::<Value>(value) {
            let message =
                format!("starts like JSON but does not parse, so it is served as text: {error}");
            self.report(ProblemKind::Json, value, path.to_owned(), message);
        }
    }

    fn no_data_bucket(&mut self, path: String, name: &str) {
        let known = self.buckets.iter().flat_map(|&(id, name)| [id, name]);
        let meant = did_you_mean(name, known);
        let message = format!("reads the Data Bucket \"{name}\", which does not exist{meant}");
        self.report(ProblemKind::Reference, name, path, message);
    }

    fn header_values(&mut self, path: &str, headers: &Value) {
        for (index, header) in items(headers) {
            self.template(format!("{path}[{index}].value"), &header["value"]);
        }
    }

    /// Headers that a Mock Server leaves out although they say something: an empty one is normal
    /// in a file. Of a Template only the name is checked, as its text is not what is sent.
    fn headers_sent(&mut self, path: &str, headers: &Value, as_written: bool) {
        for (index, header) in items(headers) {
            let (key, value) = (text(&header["key"]), text(&header["value"]));
            if key.is_empty() || value.is_empty() {
                continue;
            }
            if header_name(key).is_none() {
                let message = format!(
                    "is \"{}\", which HTTP does not allow as a header name, so the header is not \
                     sent",
                    key.escape_debug()
                );
                let path = format!("{path}[{index}].key");
                self.report(ProblemKind::Header, key, path, message);
            }
            if value.contains("{{") && !as_written {
                continue;
            }
            let fits = |c: &char| header_value(c.encode_utf8(&mut [0; 4])).is_some();
            if let Some(wrong) = value.chars().find(|c| !fits(c)) {
                let message = format!(
                    "holds \"{}\", which a header cannot carry, so the header is not sent",
                    wrong.escape_debug()
                );
                let path = format!("{path}[{index}].value");
                self.report(ProblemKind::Header, value, path, message);
            }
        }
    }

    fn status(&mut self, path: &str, value: &Value) {
        // The format has no others, which the schema tells.
        let code = as_number(value).filter(|code| (100.0..1000.0).contains(code));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is in range, and opening the file cuts off a fraction too"
        )]
        let code = code.map(|code| code as u16);
        if let Some(code) = code.filter(|&code| status(code).is_none()) {
            let message =
                format!("asks for status {code}, which cannot be sent, so the request gets a 500");
            let path = format!("{path}.statusCode");
            self.report(ProblemKind::Status, &code.to_string(), path, message);
        }
    }

    /// The body, file path and Data Bucket of a Response or Callback: only what its `bodyType`
    /// uses.
    fn body(&mut self, path: &str, of: &Value, templated: bool) {
        let bucket = text(&of["databucketID"]);
        let file = &of["filePath"];
        match text(&of["bodyType"]) {
            "DATABUCKET" if self.buckets.iter().any(|&(id, _)| id == bucket) => return,
            "DATABUCKET" => {
                let meant = did_you_mean(bucket, self.buckets.iter().map(|&(id, _)| id));
                let message =
                    format!("names no Data Bucket \"{bucket}\" of this Environment{meant}");
                let path = format!("{path}.databucketID");
                self.report(ProblemKind::Reference, bucket, path, message);
                return;
            }
            "FILE" if !text(file).is_empty() => {
                self.template(format!("{path}.filePath"), file);
                return;
            }
            _ => {}
        }
        if templated {
            self.template(format!("{path}.body"), &of["body"]);
        }
    }

    /// A Rule that names a Data Bucket: its id or name starts the path.
    fn rule(&mut self, path: &str, rule: &Value) {
        let (property, named) = match (text(&rule["target"]), text(&rule["operator"])) {
            (_, "valid_json_schema") => ("value", text(&rule["value"])),
            ("data_bucket", _) => ("modifier", text(&rule["modifier"])),
            _ => return,
        };
        // A Template or JSONPath is only known at a request.
        if named.is_empty() || named.starts_with('$') || named.contains("{{") {
            return;
        }
        let found = self.buckets.iter().any(|&(id, name)| {
            [id, name].iter().any(|key| {
                let rest = named.strip_prefix(key);
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
        });
        if !found {
            let first = named.split('.').next().unwrap_or(named);
            self.no_data_bucket(format!("{path}.{property}"), first);
        }
    }

    /// A WebSocket Route sends neither the status nor the headers.
    fn response(&mut self, path: &str, response: &Value, web_socket: bool) {
        let templated = response["disableTemplating"] != true;
        let headers = format!("{path}.headers");
        self.header_values(&headers, &response["headers"]);
        if !web_socket {
            let as_written = !templated && response[AS_WRITTEN] == true;
            self.headers_sent(&headers, &response["headers"], as_written);
            self.status(path, &response["statusCode"]);
        }
        self.body(path, response, templated);
        for (index, sent) in items(&response["callbacks"]) {
            let uuid = text(&sent["uuid"]);
            if !self.callbacks.contains(uuid) {
                let path = format!("{path}.callbacks[{index}].uuid");
                let meant = did_you_mean(uuid, self.callbacks.iter().copied());
                let message = format!("names no Callback \"{uuid}\" of this Environment{meant}");
                self.report(ProblemKind::Reference, uuid, path, message);
            }
        }
        for (index, rule) in items(&response["rules"]) {
            self.rule(&format!("{path}.rules[{index}]"), rule);
        }
    }

    fn route_path(&mut self, path: String, endpoint: &str) {
        let prefix = text(&self.file["endpointPrefix"]);
        let whole = format!("{prefix}/{endpoint}");
        let message = if let Some(reason) = path_problem(prefix, endpoint) {
            format!("cannot be served: {reason}")
        } else if let Some(name) = braced(&whole) {
            // A parameter name cannot hold `-`.
            let meant = name.replace('-', "_");
            format!(
                "holds \"{{{name}}}\", an optional part that matches the text \"{name}\"; \
                 did you mean \":{meant}\"?"
            )
        } else if let Some(c) = query_mark(&whole) {
            format!(
                "holds \"?\", which starts no query string: \"{c}?\" makes \"{c}\" optional. \
                 Match a query with a Rule, or write the optional part as \"{{{c}}}\""
            )
        } else {
            return;
        };
        self.report(ProblemKind::RoutePath, endpoint, path, message);
    }

    fn routes(&mut self) {
        let file = self.file;
        for (index, route) in items(&file["routes"]) {
            let path = format!("routes[{index}]");
            self.route_path(format!("{path}.endpoint"), text(&route["endpoint"]));
            for (index, response) in items(&route["responses"]) {
                let path = format!("{path}.responses[{index}]");
                self.response(&path, response, text(&route["type"]) == "ws");
            }
        }
    }

    fn callbacks(&mut self) {
        let file = self.file;
        for (index, callback) in items(&file["callbacks"]) {
            let path = format!("callbacks[{index}]");
            self.template(format!("{path}.uri"), &callback["uri"]);
            let headers = format!("{path}.headers");
            self.header_values(&headers, &callback["headers"]);
            self.headers_sent(&headers, &callback["headers"], false);
            self.body(&path, callback, true);
        }
    }

    /// The UUIDs that list Routes and Folders must be of one.
    fn listed(&mut self, path: &str, children: &Value) {
        for (index, child) in items(children) {
            let (kind, known) = match text(&child["type"]) {
                "folder" => ("Folder", &self.folders),
                _ => ("Route", &self.routes),
            };
            let uuid = text(&child["uuid"]);
            if !known.contains(uuid) {
                let path = format!("{path}[{index}].uuid");
                let meant = did_you_mean(uuid, known.iter().copied());
                let message = format!("names no {kind} \"{uuid}\" of this Environment{meant}");
                self.report(ProblemKind::Reference, uuid, path, message);
            }
        }
    }

    /// Routes, Folders and Callbacks are referred to by UUID, so two of a kind may not share one.
    /// Any other UUID that is used twice is replaced when the file is opened, and nothing notices.
    fn used_twice(&mut self) {
        let file = self.file;
        for list in ["routes", "folders", "callbacks"] {
            let mut holders = HashMap::new();
            for (index, item) in items(&file[list]) {
                // One that is missing is told by the schema.
                let uuid = text(&item["uuid"]);
                if uuid.is_empty() {
                    continue;
                }
                if let Some(first) = holders.get(uuid) {
                    let message = format!(
                        "is \"{uuid}\", which is used already, by \"{list}[{first}].uuid\""
                    );
                    let path = format!("{list}[{index}].uuid");
                    self.report(ProblemKind::DuplicateUuid, uuid, path, message);
                } else {
                    holders.insert(uuid, index);
                }
            }
        }
    }
}

fn uuids(list: &Value) -> HashSet<&str> {
    items(list).map(|(_, item)| text(&item["uuid"])).collect()
}

/// The first bracket alone does not tell: `[a](b)` and `{note}` are text.
fn starts_like_json(value: &str) -> bool {
    let value = value.trim_start();
    if let Some(rest) = value.strip_prefix('{') {
        rest.trim_start().starts_with(['"', '}'])
    } else if let Some(rest) = value.strip_prefix('[') {
        let rest = rest.trim_start();
        rest.starts_with(['{', '[', '"', ']', '-'])
            || rest.starts_with(|c: char| c.is_ascii_digit())
            || ["true", "false", "null"]
                .iter()
                .any(|word| rest.starts_with(word))
    } else {
        false
    }
}

/// Why a Route with this endpoint is never served under the Environment's prefix, if so.
pub fn path_problem(prefix: &str, endpoint: &str) -> Option<String> {
    let path = route_path(prefix, endpoint);
    match Pattern::new(&path).and_then(|_| never_requested(&path)) {
        Ok(never) => Some(format!(
            "a request path never holds \"{}\"",
            never?.escape_debug()
        )),
        Err(error) => Some(error.to_string()),
    }
}

/// What is wrong with the text of an Environment File: what the format does not allow and, if
/// `strict`, what a Mock Server would stumble over.
pub fn problems(json: &str, strict: bool) -> Result<Vec<Found>, serde_json::Error> {
    let problems = mockaw_core::check(json)?;
    let version = problems.iter().any(|problem| problem.path.is_empty());
    let kind = if version {
        ProblemKind::Version
    } else {
        ProblemKind::Schema
    };
    let mut found = placed(kind, problems);
    // What a newer version means, or what is not an object, cannot be told.
    if strict && !version {
        found.extend(check(&serde_json::from_str(json)?));
    }
    Ok(found)
}

/// Problems that their kind and place tell apart.
fn placed(kind: ProblemKind, problems: Vec<Problem>) -> Vec<Found> {
    let problems = problems.into_iter();
    let found = problems.map(|problem| Found {
        kind,
        subject: String::new(),
        problem,
    });
    found.collect()
}

fn check(file: &Value) -> Vec<Found> {
    let unknown = mockaw_core::unknown_properties(file);
    let buckets = items(&file["data"]);
    let mut check = Check {
        file,
        buckets: buckets
            .map(|(_, bucket)| (text(&bucket["id"]), text(&bucket["name"])))
            .collect(),
        callbacks: uuids(&file["callbacks"]),
        routes: uuids(&file["routes"]),
        folders: uuids(&file["folders"]),
        found: placed(ProblemKind::UnknownProperty, unknown),
    };
    check.used_twice();
    check.listed("rootChildren", &file["rootChildren"]);
    for (index, folder) in items(&file["folders"]) {
        check.listed(&format!("folders[{index}].children"), &folder["children"]);
    }
    for list in ["headers", "proxyReqHeaders", "proxyResHeaders"] {
        check.header_values(list, &file[list]);
        if list == "headers" || file["proxyMode"] == true {
            check.headers_sent(list, &file[list], false);
        }
    }
    for (index, bucket) in items(&file["data"]) {
        let path = format!("data[{index}].value");
        check.json(&path, text(&bucket["value"]));
        check.template(path, &bucket["value"]);
    }
    check.callbacks();
    check.routes();
    check.found
}
