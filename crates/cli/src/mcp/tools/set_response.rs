//! `set_response`, the one tool that writes: it changes one Response of a Route, or adds a Route if
//! asked to, and leaves the rest of the file as it was.

use std::fs;
use std::path::Path;

use mockaw_core::{BodyType, Environment, Header, Method, Problem, RouteResponse, RouteType};
use mockaw_server::{route_path, sendable_header, sendable_status};
use serde::{Deserialize, de::IntoDeserializer as _};
use serde_json::{Value, json};

use super::schema::{changes, integer, kind, method, object, only, path, route, told};
use super::{Done, Mocks, Tool, arguments, read, routes};
use crate::strict;

/// The Routes named when the one asked for is not there.
const CLOSEST: usize = 5;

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
struct Set {
    data: String,
    method: String,
    path: String,
    add: Option<bool>,
    route: Option<String>,
    response: Option<Choice>,
    status: Option<u16>,
    headers: Option<Vec<NewHeader>>,
    body: Option<String>,
    latency: Option<u64>,
}

/// What the tool gives.
fn done() -> Value {
    object(
        json!({
            "action": told("string", "added or changed"),
            "route": object(
                json!({
                    "uuid": kind("string"),
                    "method": kind("string"),
                    "path": kind("string"),
                }),
                &["uuid", "method", "path"],
            ),
            "response": object(
                json!({
                    "number": kind("integer"),
                    "uuid": kind("string"),
                    "status": kind("integer"),
                }),
                &["number", "uuid", "status"],
            ),
            "running": told("boolean", "Whether a running mock answers this way now"),
            "note": told("string", "What may not be as expected"),
        }),
        &["action", "route", "response", "running"],
    )
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "set_response",
        description: "Changes the status, headers, body or latency of one Response of a \
             Route of a local Environment File, named by method and path. With \
             `add: true` it adds that Route instead; without it, a method and path \
             that no Route has is refused. Writes the file, keeping the rest of it, \
             and a mock running from it answers the new way at once. Refused if the \
             file is found changed on disk since it was read. It is looked at last \
             just before it is replaced: a change by another program at that very \
             moment is lost."
            .to_owned(),
        input: only(
            json!({
                "data": told(
                    "string",
                    "Absolute path of the Environment File, as list_mocks gives it",
                ),
                "method": method(),
                "path": path(),
                "add": told(
                    "boolean",
                    "Add a new Route with this method and path. Without it none is added. \
                     With it, a Route that is there already is left as it is",
                ),
                "route": route(),
                "response": {
                    "type": ["string", "integer"],
                    "minimum": 1,
                    "description": "Which Response, if the Route has several: its number from 1, \
                                    label or UUID",
                },
                // What `sendable_status` lets through.
                "status": integer(200, Some(999), "HTTP status code"),
                "headers": {
                    "type": "array",
                    "items": only(
                        json!({ "key": kind("string"), "value": kind("string") }),
                        &["key", "value"],
                    ),
                    "description": "All headers of the Response; those not named are removed",
                },
                "body": told(
                    "string",
                    "The body, as text, in the place of a file or Data Bucket if the \
                     Response had one. It may use Handlebars Templates such as \
                     {{urlParam 'id'}}",
                ),
                "latency": integer(0, None, "Milliseconds to wait before answering"),
            }),
            &["data", "method", "path"],
        ),
        output: done(),
        annotations: changes(true, false),
        action: |mocks, given| Box::pin(async move { mocks.set(&arguments::<Set>(given)?) }),
    }
}

/// What [`Set::apply`] did.
struct Applied {
    added: bool,
    route: String,
    response: String,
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
            let mut items = old.iter().zip(new).enumerate();
            items.find_map(|(index, (old, new))| lost(old, new, &format!("{at}[{index}]")))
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
    let at = |number: usize| {
        number
            .checked_sub(1)
            .filter(|&index| index < responses.len())
    };
    let those = |wanted: &dyn Fn(&RouteResponse) -> bool| -> Vec<usize> {
        let all = responses.iter().enumerate();
        let those = all.filter(|(_, response)| wanted(response));
        those.map(|(index, _)| index).collect()
    };
    let found = match choice {
        None => those(&|_| true),
        Some(Choice::Number(number)) => at(*number).into_iter().collect(),
        Some(Choice::Name(name)) => {
            let mut found = those(&|response| response.uuid == *name);
            if found.is_empty() {
                found = those(&|response| response.label == *name);
            }
            // A number written as a string.
            if found.is_empty() {
                found.extend(name.parse().ok().and_then(at));
            }
            found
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
    fn new_route(&self, environment: &mut Environment) -> Result<String, String> {
        let absent = || routes::absent(environment, &self.method, &self.path, CLOSEST);
        if !self.add.unwrap_or_default() {
            return Err(format!(
                "{} Nothing was changed. To add it, call set_response again with `add: true`.",
                absent()
            ));
        }
        if self.route.is_some() || self.response.is_some() {
            return Err(absent());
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
        let uuid = environment.add_route(RouteType::Http, None);
        if let Some(route) = environment.route_mut(&uuid) {
            route.method = method;
            endpoint.clone_into(&mut route.endpoint);
        }
        Ok(uuid)
    }

    /// What is given must be what a Mock Server can send, by its own rules.
    fn check_sendable(&self, response: &RouteResponse) -> Result<(), String> {
        if let Some(status) = self.status
            && !sendable_status(status)
        {
            return Err(format!("A Mock Server cannot send status {status}."));
        }
        for NewHeader { key, value } in self.headers.iter().flatten() {
            if !sendable_header(response, &Header::new(key.as_str(), value.as_str())) {
                return Err(format!(
                    "A Mock Server cannot send the header `{}` with that value: HTTP does not \
                     allow the name or the value, or one of them is empty.",
                    key.escape_debug()
                ));
            }
        }
        Ok(())
    }

    /// Makes the change in `environment`.
    fn apply(&self, environment: &mut Environment) -> Result<Applied, String> {
        if self.add.unwrap_or_default()
            && !routes::named(environment, &self.method, &self.path).is_empty()
        {
            return Err(format!(
                "{} {} is a Route already, so nothing was changed. Leave out `add` to change it.",
                self.method.to_ascii_uppercase(),
                self.path
            ));
        }
        let route = routes::one(environment, &self.method, &self.path, self.route.as_deref())?;
        let found = route.map(|route| route.uuid.clone());
        let added = found.is_none();
        let route = match found {
            Some(uuid) => uuid,
            None => self.new_route(environment)?,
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
        self.check_sendable(response)?;
        Ok(Applied {
            added,
            response: response.uuid.clone(),
            route,
        })
    }
}

/// What tells one problem of a file from another: its kind, place, message and, for a Template
/// that cannot be read, the text. A header may move in its list, so its number does not count.
type Key = (&'static str, String, String, Option<Value>);

/// A path without the numbers of headers.
fn any_header(path: &str) -> String {
    let mut parts = path.split("headers[");
    let mut any = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        any.push_str("headers[");
        any.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
    }
    any
}

/// What `validate --strict` reports of a file.
fn problems(json: &str) -> Result<Vec<(Key, Problem)>, String> {
    let file: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let found = strict::report(json, true).map_err(|error| error.to_string())?;
    let found = found.into_iter().map(|(kind, problem)| {
        let pointer = problem.path.replace(['.', '['], "/").replace(']', "");
        // The message of a Template that cannot be read only gives its line; others name what is
        // wrong.
        let text = problem
            .message
            .starts_with("is not a Template")
            .then(|| file.pointer(&format!("/{pointer}")).cloned())
            .flatten();
        let place = any_header(&problem.path);
        ((kind, place, problem.message.clone(), text), problem)
    });
    Ok(found.collect())
}

/// The content to save, unless it has a problem that the content `before` did not have.
fn checked(before: &str, environment: &Environment) -> Result<String, String> {
    let json = environment.to_json().map_err(|error| error.to_string())?;
    let mut had: Vec<Key> = problems(before)?.into_iter().map(|(key, _)| key).collect();
    let added: Vec<_> = problems(&json)?
        .into_iter()
        .filter(|(key, _)| {
            let known = had.iter().position(|one| one == key);
            known.map(|at| had.swap_remove(at)).is_none()
        })
        .map(|(_, problem)| problem.to_string())
        .collect();
    if added.is_empty() {
        Ok(json)
    } else {
        Err(format!(
            "The change would add what `validate --strict` reports: {}",
            added.join("; ")
        ))
    }
}

impl Mocks {
    fn set(&mut self, asked: &Set) -> Result<Done, String> {
        let data = &asked.data;
        let file = self.allowed(data)?;
        let failed = |error: String| format!("cannot change {data}: {error}");
        let old = read(&file).map_err(failed)?;
        let changed = || {
            failed(
                "it changed on disk since it was read, so nothing was written. Look at it again \
                 with get_mock, then make the change."
                    .to_owned(),
            )
        };
        if self.changed(data, &file, &old) {
            return Err(changed());
        }
        let mut environment = editable(&old).map_err(failed)?;
        let before = environment
            .to_json()
            .map_err(|error| failed(error.to_string()))?;
        let applied = asked.apply(&mut environment)?;
        let new = checked(&before, &environment)?;
        // What was changed is what may be written over, also if the client never looked at it.
        self.saw(data, &file, &old);
        // Nor if a link has taken its place, which could lead out of the allowed folders.
        let in_place = || Ok(fs::canonicalize(&file)? == file);
        let saved = self.known.save(&file, new.as_bytes(), in_place);
        let saved = saved.map_err(|error| failed(error.to_string()))?;
        if !saved {
            return Err(changed());
        }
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
        let (number, response) = (1_usize..)
            .zip(&route.responses)
            .find(|(_, response)| response.uuid == applied.response)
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
