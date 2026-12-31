//! What `validate --strict` adds: what the format allows but a Mock Server would stumble over.

use std::collections::{HashMap, HashSet};

use mockaw_core::{Problem, did_you_mean};
use serde_json::Value;

/// A problem and its kind, as `--json` names it.
pub(crate) type Found = (&'static str, Problem);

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
    fn report(&mut self, kind: &'static str, path: String, message: String) {
        self.found.push((kind, Problem { path, message }));
    }

    fn template(&mut self, path: String, source: &Value) {
        match mockaw_server::unknown_in_template(text(source), &self.buckets) {
            Ok(unknown) => {
                for name in unknown.data_buckets {
                    self.no_data_bucket(path.clone(), &name);
                }
                for name in unknown.helpers {
                    let meant = did_you_mean(&name, mockaw_server::HELPER_NAMES);
                    let message = format!("calls \"{name}\", which is not a helper{meant}");
                    self.report("template", path.clone(), message);
                }
            }
            Err(error) => self.report("template", path, format!("is not a Template: {error}")),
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
            self.report("json", path.to_owned(), message);
        }
    }

    fn no_data_bucket(&mut self, path: String, name: &str) {
        let known = self.buckets.iter().flat_map(|&(id, name)| [id, name]);
        let meant = did_you_mean(name, known);
        let message = format!("reads the Data Bucket \"{name}\", which does not exist{meant}");
        self.report("reference", path, message);
    }

    fn header_values(&mut self, path: &str, headers: &Value) {
        for (index, header) in items(headers) {
            self.template(format!("{path}[{index}].value"), &header["value"]);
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
                self.report("reference", format!("{path}.databucketID"), message);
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

    fn response(&mut self, path: &str, response: &Value) {
        self.header_values(&format!("{path}.headers"), &response["headers"]);
        let templated = response["disableTemplating"] != true;
        self.body(path, response, templated);
        for (index, sent) in items(&response["callbacks"]) {
            let uuid = text(&sent["uuid"]);
            if !self.callbacks.contains(uuid) {
                let path = format!("{path}.callbacks[{index}].uuid");
                let meant = did_you_mean(uuid, self.callbacks.iter().copied());
                let message = format!("names no Callback \"{uuid}\" of this Environment{meant}");
                self.report("reference", path, message);
            }
        }
        for (index, rule) in items(&response["rules"]) {
            self.rule(&format!("{path}.rules[{index}]"), rule);
        }
    }

    fn routes(&mut self) {
        let file = self.file;
        let prefix = match text(&file["endpointPrefix"]) {
            "" => String::new(),
            prefix => format!("{prefix}/"),
        };
        for (index, route) in items(&file["routes"]) {
            let path = format!("routes[{index}]");
            let endpoint = format!("{prefix}{}", text(&route["endpoint"]));
            if let Some(problem) = mockaw_server::path_problem(&endpoint) {
                let problem = problem.replacen("Invalid route path", "cannot be served", 1);
                self.report("route-path", format!("{path}.endpoint"), problem);
            } else if let Some(name) = braced(&endpoint) {
                // A parameter name cannot hold `-`.
                let meant = name.replace('-', "_");
                let message = format!(
                    "holds \"{{{name}}}\", an optional part that matches the text \"{name}\"; \
                     did you mean \":{meant}\"?"
                );
                self.report("route-path", format!("{path}.endpoint"), message);
            } else if let Some(c) = query_mark(&endpoint) {
                let message = format!(
                    "holds \"?\", which starts no query string: \"{c}?\" makes \"{c}\" optional. \
                     Match a query with a Rule, or write the optional part as \"{{{c}}}\""
                );
                self.report("route-path", format!("{path}.endpoint"), message);
            }
            for (index, response) in items(&route["responses"]) {
                self.response(&format!("{path}.responses[{index}]"), response);
            }
        }
    }

    fn callbacks(&mut self) {
        let file = self.file;
        for (index, callback) in items(&file["callbacks"]) {
            let path = format!("callbacks[{index}]");
            self.template(format!("{path}.uri"), &callback["uri"]);
            self.header_values(&format!("{path}.headers"), &callback["headers"]);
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
                self.report("reference", path, message);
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
                    self.report("duplicate-uuid", format!("{list}[{index}].uuid"), message);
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

/// What `validate` reports of the text of a file and, if `strict`, what that adds.
pub(crate) fn report(json: &str, strict: bool) -> Result<Vec<Found>, serde_json::Error> {
    let problems = mockaw_core::check(json)?;
    let version = problems.iter().any(|problem| problem.path.is_empty());
    let kind = if version { "version" } else { "schema" };
    let problems = problems.into_iter();
    let mut found: Vec<Found> = problems.map(|problem| (kind, problem)).collect();
    // What a newer version means, or what is not an object, cannot be told.
    if strict && !version {
        found.extend(check(&serde_json::from_str(json)?));
    }
    Ok(found)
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
        found: unknown
            .into_iter()
            .map(|problem| ("unknown-property", problem))
            .collect(),
    };
    check.used_twice();
    check.listed("rootChildren", &file["rootChildren"]);
    for (index, folder) in items(&file["folders"]) {
        check.listed(&format!("folders[{index}].children"), &folder["children"]);
    }
    for list in ["headers", "proxyReqHeaders", "proxyResHeaders"] {
        check.header_values(list, &file[list]);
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
