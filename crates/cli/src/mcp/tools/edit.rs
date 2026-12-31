//! `set_response`, the one tool that writes: it adds a Route, or changes one Response of a Route,
//! and leaves the rest of the file as it was.

use std::fs;
use std::hash::{DefaultHasher, Hasher as _};
use std::path::Path;

use mockaw_core::{
    BodyType, Environment, Header, Method, RouteResponse, RouteType, replace_file_if,
};
use mockaw_server::{path_problem, route_path, template_problem};
use serde::{Deserialize, de::IntoDeserializer as _};
use serde_json::{Value, json};

use super::{Done, Mocks, routes};

/// A Response by its number from 1, or by its label or UUID.
#[derive(Deserialize)]
#[serde(untagged)]
enum Choice {
    Number(usize),
    Name(String),
}

#[derive(Deserialize)]
struct NewHeader {
    key: String,
    value: String,
}

#[derive(Deserialize)]
pub(super) struct Set {
    pub(super) data: String,
    method: String,
    path: String,
    route: Option<String>,
    response: Option<Choice>,
    status: Option<u16>,
    headers: Option<Vec<NewHeader>>,
    body: Option<String>,
    latency: Option<u64>,
}

/// What [`Set::apply`] did.
struct Applied {
    added: bool,
    route: String,
    response: String,
}

/// Content that a file had, to tell whether it has changed since.
pub(super) fn fingerprint(content: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(content);
    hasher.finish()
}

/// The first property of `old` that `new` does not hold as it was. `new` may hold more.
fn lost(old: &Value, new: &Value, at: &str) -> Option<String> {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => old.iter().find_map(|(key, old)| {
            let at = if at.is_empty() {
                key.clone()
            } else {
                format!("{at}.{key}")
            };
            match new.get(key) {
                Some(new) => lost(old, new, &at),
                None => Some(at),
            }
        }),
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            let items = (0..).zip(old.iter().zip(new));
            let mut items = items.map(|(index, (old, new)): (usize, _)| (index, old, new));
            items.find_map(|(index, old, new)| lost(old, new, &format!("{at}[{index}]")))
        }
        _ => (old != new).then(|| at.to_owned()),
    }
}

/// The Environment of a file that can be written back with nothing changed but what is asked for.
fn editable(content: &[u8]) -> Result<Environment, String> {
    let text = std::str::from_utf8(content).map_err(|error| format!("it is not UTF-8: {error}"))?;
    let opened = Environment::parse(text)
        .map_err(|error| format!("it is not an Environment File that can be opened: {error}"))?;
    let environment = opened.environment;
    let old: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let new = serde_json::to_value(&environment).map_err(|error| error.to_string())?;
    if old["lastMigration"] != new["lastMigration"] {
        return Err(
            "it is from an older version, and saving it would upgrade it. Open and save it in \
             Mockaw first."
                .to_owned(),
        );
    }
    match lost(&old, &new, "") {
        Some(property) => Err(format!(
            "saving it would also change `{property}`, which holds something the format does not \
             allow. Correct it first; `mockaw validate` says what is wrong."
        )),
        None => Ok(environment),
    }
}

/// Such as `2 Responses`.
fn count(responses: usize) -> String {
    let plural = if responses == 1 { "" } else { "s" };
    format!("{responses} Response{plural}")
}

fn choices(responses: &[RouteResponse]) -> String {
    let lines: Vec<_> = (1..)
        .zip(responses)
        .take(50)
        .map(|(number, response): (usize, _)| {
            let default = if response.is_default { ", default" } else { "" };
            format!(
                "- {number}: status {}, label \"{}\"{default}",
                response.status_code, response.label
            )
        })
        .collect();
    lines.join("\n")
}

/// The place of the chosen Response, or of the only one.
fn choose(responses: &[RouteResponse], choice: Option<&Choice>) -> Result<usize, String> {
    let found: Vec<usize> = match choice {
        None => (0..responses.len()).collect(),
        Some(Choice::Number(number)) => number
            .checked_sub(1)
            .filter(|&index| index < responses.len())
            .into_iter()
            .collect(),
        Some(Choice::Name(name)) => {
            let named = |of: fn(&RouteResponse) -> &str| -> Vec<usize> {
                let all = (0..).zip(responses);
                all.filter(|&(_, response)| of(response) == name)
                    .map(|(index, _)| index)
                    .collect()
            };
            let by_uuid = named(|response| &response.uuid);
            let by_label = || named(|response| &response.label);
            let by_number = || {
                let number: Option<usize> = name.parse().ok();
                let index = number.and_then(|number| number.checked_sub(1));
                index.filter(|&index| index < responses.len())
            };
            match by_uuid {
                found if !found.is_empty() => found,
                _ => Some(by_label())
                    .filter(|found| !found.is_empty())
                    .unwrap_or_else(|| by_number().into_iter().collect()),
            }
        }
    };
    match found.as_slice() {
        [one] => Ok(*one),
        _ => Err(format!(
            "The Route has {}. Name one with `response`, by its number, label or UUID:\n{}",
            count(responses.len()),
            choices(responses)
        )),
    }
}

/// Whether HTTP can carry it: no name with a space or `:`, and no line break anywhere.
fn check_header(header: &NewHeader) -> Result<(), String> {
    let control = |c: char| c.is_control() && c != '\t';
    let name = &header.key;
    let bad_name = name.is_empty()
        || name
            .chars()
            .any(|c| c == ':' || c.is_whitespace() || c.is_control());
    if bad_name || header.value.chars().any(control) {
        return Err(format!(
            "`{}` is not a header that HTTP can carry.",
            name.escape_debug()
        ));
    }
    Ok(())
}

/// The new headers, keeping what else the file said of one with the same name.
fn replaced(old: &[Header], new: &[NewHeader]) -> Vec<Header> {
    let mut old = old.to_vec();
    new.iter()
        .map(|NewHeader { key, value }| {
            let same = old.iter().position(|h| h.key.eq_ignore_ascii_case(key));
            let mut header = same.map_or_else(|| Header::new("", ""), |at| old.remove(at));
            header.key.clone_from(key);
            header.value.clone_from(value);
            header
        })
        .collect()
}

impl Set {
    fn changes_nothing(&self) -> bool {
        self.status.is_none()
            && self.headers.is_none()
            && self.body.is_none()
            && self.latency.is_none()
    }

    /// Appends the Route that `method` and `path` name, and gives its UUID.
    fn add(&self, environment: &mut Environment) -> Result<String, String> {
        if self.route.is_some() || self.response.is_some() {
            return Err(routes::absent(environment, &self.method, &self.path));
        }
        let name = self.method.to_ascii_lowercase();
        let method: Result<Method, serde::de::value::Error> =
            Method::deserialize(name.as_str().into_deserializer());
        let method = method
            .ok()
            .filter(|&method| method != Method::Unset)
            .ok_or_else(|| {
                format!(
                    "`{}` is not a method that a Route can be added with. Use one of {}.",
                    self.method,
                    Method::NAMES[1..].join(", ")
                )
            })?;
        let path = route_path("", &self.path);
        let prefix = route_path(&environment.endpoint_prefix, "");
        // The path may be given with the prefix or without; the file has it without.
        let under = path.strip_prefix(&prefix).filter(|_| prefix != "/");
        let endpoint = under.unwrap_or_else(|| path.trim_start_matches('/'));
        if let Some(problem) = path_problem(endpoint) {
            return Err(problem);
        }
        let uuid = environment.add_route(RouteType::Http, None);
        if let Some(route) = environment.route_mut(&uuid) {
            route.method = method;
            endpoint.clone_into(&mut route.endpoint);
        }
        Ok(uuid)
    }

    /// The texts given must be Templates that parse, where they are read as Templates.
    fn check_templates(&self, response: &RouteResponse) -> Result<(), String> {
        let body = self.body.as_ref().filter(|_| !response.disable_templating);
        let body = body.map(|body| ("body", body));
        let headers = self.headers.iter().flatten();
        let headers = headers.map(|header| (header.key.as_str(), &header.value));
        for (name, text) in body.into_iter().chain(headers) {
            if let Some(problem) = template_problem(text) {
                return Err(format!(
                    "`{name}` is not a Template that can be read: {problem}"
                ));
            }
        }
        Ok(())
    }

    /// Makes the change in `environment`.
    fn apply(&self, environment: &mut Environment) -> Result<Applied, String> {
        for header in self.headers.iter().flatten() {
            check_header(header)?;
        }
        let route = routes::one(environment, &self.method, &self.path, self.route.as_deref())?;
        let found = route.map(|route| route.uuid.clone());
        let added = found.is_none();
        let route = match found {
            Some(uuid) => uuid,
            None => self.add(environment)?,
        };
        if !added && self.changes_nothing() {
            return Err("Give at least one of status, headers, body or latency.".to_owned());
        }
        let gone = || "The Route is gone.".to_owned();
        let found = environment.route_mut(&route).ok_or_else(gone)?;
        let index = choose(&found.responses, self.response.as_ref())?;
        let crud = found.kind == RouteType::Crud;
        let response = &mut found.responses[index];
        if let Some(body) = &self.body {
            if crud && response.is_default {
                return Err(
                    "This Response of a CRUD Route serves its Data Bucket, so it has no body of \
                     its own."
                        .to_owned(),
                );
            }
            body.clone_into(&mut response.body);
            response.body_type = BodyType::Inline;
        }
        if let Some(status) = self.status {
            response.status_code = status;
        }
        if let Some(latency) = self.latency {
            response.latency = latency;
        }
        if let Some(headers) = &self.headers {
            response.headers = replaced(&response.headers, headers);
        }
        self.check_templates(response)?;
        Ok(Applied {
            added,
            response: response.uuid.clone(),
            route,
        })
    }
}

/// The content to save, once it has passed the check that `validate` makes.
fn checked(environment: &Environment) -> Result<String, String> {
    let json = environment.to_json().map_err(|error| error.to_string())?;
    let problems = mockaw_core::check(&json).map_err(|error| error.to_string())?;
    if problems.is_empty() {
        Ok(json)
    } else {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        Err(format!(
            "The result would not be a valid Environment File: {}",
            problems.join("; ")
        ))
    }
}

impl Mocks {
    pub(super) fn set(&mut self, asked: &Set) -> Result<Done, String> {
        let data = &asked.data;
        let file = self.allowed(data)?;
        let failed = |error: String| format!("cannot change {data}: {error}");
        let old = fs::read(&file).map_err(|error| failed(error.to_string()))?;
        let changed = || {
            failed(
                "it changed on disk since it was read, so nothing was written. Look at it again \
                 with get_mock, then make the change."
                    .to_owned(),
            )
        };
        let seen = self.seen.get(&file);
        if seen.is_some_and(|&seen| seen != fingerprint(&old)) {
            return Err(changed());
        }
        let mut environment = editable(&old).map_err(failed)?;
        let applied = asked.apply(&mut environment)?;
        let new = checked(&environment)?;
        let unchanged = || Ok(fs::read(&file)? == old);
        let saved = replace_file_if(&file, new.as_bytes(), unchanged)
            .map_err(|error| failed(error.to_string()))?;
        if !saved {
            return Err(changed());
        }
        self.seen.insert(file.clone(), fingerprint(new.as_bytes()));
        self.say(&file, &environment, &applied)
    }

    /// Gives the running mocks of `file` its new content, and says what was done.
    fn say(
        &self,
        file: &Path,
        environment: &Environment,
        applied: &Applied,
    ) -> Result<Done, String> {
        let mut served = false;
        let mut notes = Vec::new();
        for running in self.running.iter().filter(|one| one.file == file) {
            served = true;
            if let Err(error) = running.server.update(environment.clone(), Vec::new()) {
                notes.push(format!(
                    "The running mock could not take the change: {error}. Stop it and start it \
                     again."
                ));
            }
        }
        let answering = served && notes.is_empty();
        let gone = || "The Route is gone.".to_owned();
        let route = environment
            .routes
            .iter()
            .find(|route| route.uuid == applied.route)
            .ok_or_else(gone)?;
        let (number, response) = (1..)
            .zip(&route.responses)
            .find(|(_, response)| response.uuid == applied.response)
            .map(|(number, response): (usize, _)| (number, response))
            .ok_or_else(gone)?;
        let title = routes::title(environment, route);
        let mut text = if applied.added {
            format!("Added the Route {title} and saved the file.")
        } else {
            format!("Changed Response {number} of {title} and saved the file.")
        };
        if answering {
            text.push_str(" The running mock answers this way now.");
        } else if !served {
            text.push_str(" No mock of this file is running.");
        }
        if let Some(first) = routes::answering_first(environment, route) {
            notes.push(format!(
                "An earlier Route, {first}, answers requests to this path first."
            ));
        }
        let mut data = json!({
            "action": if applied.added { "added" } else { "changed" },
            "route": {
                "uuid": route.uuid,
                "method": routes::method(route),
                "path": routes::path(environment, route),
            },
            "response": {
                "number": number,
                "uuid": response.uuid,
                "status": response.status_code,
            },
            "running": answering,
        });
        if !notes.is_empty() {
            let notes = notes.join(" ");
            text = format!("{text} {notes}");
            data["note"] = notes.into();
        }
        Ok(Done::new(text, data))
    }
}
