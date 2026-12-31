//! `get_mock`: a mock file, one Route of it or a summary, without its passwords and no larger
//! than one result may be.

use mockaw_core::{Environment, Route};
use serde::Deserialize;
use serde_json::{Value, json};

use super::limit::{self, fit};
use super::{Done, routes};

/// How many Data Buckets a summary names.
const BUCKETS: usize = 100;

/// In the place of a password.
const HIDDEN: &str = "[REDACTED]";

#[derive(Deserialize)]
pub(super) struct Get {
    pub(super) data: String,
    method: Option<String>,
    path: Option<String>,
    route: Option<String>,
    #[serde(default)]
    summary: bool,
}

/// A URL without the name and password in it, if it had them.
fn without_credentials(url: &str) -> Option<String> {
    let start = url.find("://").map_or(0, |at| at + 3);
    // To the last `@`: a password that is not escaped may hold `@`, `/`, `?` or `#`.
    let at = url.rfind('@').filter(|&at| at >= start)?;
    Some(format!("{}{HIDDEN}{}", &url[..start], &url[at..]))
}

fn hide_passwords(environment: &mut Environment) {
    if !environment.tls_options.passphrase.is_empty() {
        HIDDEN.clone_into(&mut environment.tls_options.passphrase);
    }
    if let Some(shown) = without_credentials(&environment.proxy_host) {
        environment.proxy_host = shown;
    }
}

fn route_summary(environment: &Environment, route: &Route, most: usize) -> Value {
    let responses: Vec<_> = (1..)
        .zip(&route.responses)
        .take(most)
        .map(|(number, response)| {
            json!({
                "number": number,
                "status": response.status_code,
                "label": response.label,
                "default": response.is_default,
            })
        })
        .collect();
    json!({
        "uuid": route.uuid,
        "method": routes::method(route),
        "path": routes::path(environment, route),
        "responses": responses,
    })
}

/// The Environment in short: as many of its Routes as fit, and what was left out.
fn summary(environment: &Environment) -> (Value, Option<String>) {
    let all = environment.routes.len();
    let mut listed: Vec<_> = environment
        .routes
        .iter()
        .map(|route| route_summary(environment, route, usize::MAX))
        .collect();
    let buckets: Vec<_> = environment
        .data
        .iter()
        .take(BUCKETS)
        .map(|bucket| json!({ "id": bucket.id, "name": bucket.name }))
        .collect();
    let mut summary = json!({
        "uuid": environment.uuid,
        "name": environment.name,
        "hostname": environment.hostname,
        "port": environment.port,
        "endpointPrefix": environment.endpoint_prefix,
        "routes": [],
        "dataBuckets": buckets,
    });
    limit::cut_strings(&mut summary, 256);
    let mut size = limit::size(&summary);
    let fitting = listed
        .iter_mut()
        .map_while(|route| {
            limit::cut_strings(route, 256);
            size += limit::size(route);
            (size <= limit::RESULT).then_some(())
        })
        .count();
    listed.truncate(fitting);
    summary["routes"] = listed.into();
    let mut notes = Vec::new();
    if fitting < all {
        notes.push(format!("Only {fitting} of the {all} Routes are listed."));
    }
    if environment.data.len() > BUCKETS {
        let all = environment.data.len();
        notes.push(format!(
            "Only {BUCKETS} of the {all} Data Buckets are listed."
        ));
    }
    let note = (!notes.is_empty()).then(|| notes.join(" "));
    (summary, note)
}

/// The result: the text is the thing itself, and a cut is said in a block of its own.
fn shown(kind: &str, value: &Value, cut: Option<String>) -> Result<Done, String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    let mut done = Done::new(text, json!({ kind: value }));
    if let Some(cut) = cut {
        done.data["cut"] = cut.as_str().into();
        done.text.push(cut);
    }
    Ok(done)
}

pub(super) fn get(mut environment: Environment, asked: &Get) -> Result<Done, String> {
    hide_passwords(&mut environment);
    let cut = "Long texts are cut to keep the result small.";
    let route = match (&asked.method, &asked.path) {
        (Some(method), Some(path)) => {
            let route = routes::one(&environment, method, path, asked.route.as_deref())?;
            Some(route.ok_or_else(|| routes::absent(&environment, method, path))?)
        }
        (None, None) if asked.route.is_none() => None,
        _ => return Err("Give both `method` and `path` to choose a Route.".to_owned()),
    };
    if let Some(route) = route {
        let value = serde_json::to_value(route).map_err(|error| error.to_string())?;
        return if let Some((value, was_cut)) = fit(value) {
            shown("route", &value, was_cut.then(|| cut.to_owned()))
        } else {
            let mut summary = route_summary(&environment, route, 100);
            limit::cut_strings(&mut summary, 256);
            let note = format!(
                "The Route is too large to give whole; this is its summary, with at most 100 of \
                 its {} Responses.",
                route.responses.len()
            );
            shown("summary", &summary, Some(note))
        };
    }
    if !asked.summary {
        let value = serde_json::to_value(&environment).map_err(|error| error.to_string())?;
        if let Some((value, was_cut)) = fit(value) {
            let note = format!("{cut} Ask for one Route with `method` and `path`.");
            return shown("environment", &value, was_cut.then_some(note));
        }
    }
    let (summary, left_out) = summary(&environment);
    let mut notes: Vec<_> = left_out.into_iter().collect();
    if !asked.summary {
        notes.insert(
            0,
            "The file is too large to give whole; this is its summary. Ask for one Route with \
             `method` and `path`."
                .to_owned(),
        );
    }
    let notes = (!notes.is_empty()).then(|| notes.join(" "));
    shown("summary", &summary, notes)
}
