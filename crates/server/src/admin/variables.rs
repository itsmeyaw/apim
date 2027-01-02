//! The Admin API's environment and global variables.

use hyper::StatusCode;
use serde_json::{Value as Json, json};

use crate::env_vars;
use crate::request::percent_decode;
use crate::request_data::RequestData;
use crate::server::Live;
use crate::template::value::Value;

/// The longest text a variable is shown with.
const MAX_TEXT: usize = 32 * 1024 * 1024;

/// A status and a JSON body.
type Answer = (StatusCode, String);

/// The answer for `path`, what follows the Admin API's prefix, or `None` if it is not one of these.
pub(super) fn answer(
    live: &Live,
    request: &RequestData,
    method: &str,
    path: &str,
) -> Option<Answer> {
    // The path is matched without regard to case, but a variable's name keeps its own.
    let lower = path.to_ascii_lowercase();
    let name = |start: &str| {
        let name = path.get(lower.strip_prefix(start).map(|_| start.len())?..)?;
        (!name.is_empty() && !name.contains('/')).then_some(name)
    };
    Some(match (method, lower.as_str()) {
        ("POST" | "PUT" | "PATCH", "/env-vars") => set_env(live, request).unwrap_or_else(invalid),
        ("POST" | "PUT" | "PATCH", "/global-vars") => {
            set_global(live, request).unwrap_or_else(invalid)
        }
        ("PURGE", "/global-vars") | ("POST", "/global-vars/purge") => {
            live.current().templates.globals.clear();
            said(StatusCode::OK, "Global variables have been purged")
        }
        ("GET", _) => match (name("/env-vars/"), name("/global-vars/")) {
            (Some(name), _) => {
                percent_decode(name).map_or_else(|| invalid(()), |name| get_env(live, &name))
            }
            (_, Some(name)) => {
                percent_decode(name).map_or_else(|| invalid(()), |name| get_global(live, &name))
            }
            _ => return None,
        },
        _ => return None,
    })
}

fn said(status: StatusCode, message: &str) -> Answer {
    (status, json!({ "message": message }).to_string())
}

fn invalid((): ()) -> Answer {
    said(StatusCode::BAD_REQUEST, "Invalid request")
}

fn found(name: &str, value: &str) -> Answer {
    let name = Json::from(name);
    (
        StatusCode::OK,
        format!("{{\"key\":{name},\"value\":{value}}}"),
    )
}

fn get_env(live: &Live, name: &str) -> Answer {
    let name = env_vars::prefixed(&live.options.env_vars_prefix, name);
    match env_vars::get(&name) {
        Some(value) => found(&name, &Json::from(value).to_string()),
        None => said(StatusCode::NOT_FOUND, "Environment variable not found"),
    }
}

fn get_global(live: &Live, name: &str) -> Answer {
    let value = live.current().templates.globals.get(name);
    let json = value.and_then(|value| value.to_json(0, MAX_TEXT).ok().flatten());
    match json {
        Some(json) => found(name, &json),
        None => said(StatusCode::NOT_FOUND, "Global variable not found"),
    }
}

/// The `key` and `value` of the body, which may be JSON, a form or XML.
fn key_and_value(request: &RequestData) -> Result<(Value, Value), ()> {
    let body = request.body();
    let (key, value) = (body.get("key"), body.get("value"));
    let missing = |part: &Value| matches!(part, Value::Undefined);
    if missing(&key) || missing(&value) {
        return Err(());
    }
    Ok((key, value))
}

/// As JavaScript writes it into a string.
fn text(value: &Value) -> Result<String, ()> {
    value.to_text(MAX_TEXT).map_err(drop)
}

fn set_env(live: &Live, request: &RequestData) -> Result<Answer, ()> {
    let (key, value) = key_and_value(request)?;
    let prefix = &live.options.env_vars_prefix;
    if prefix.is_empty() {
        let message = "Environment variable writes are disabled when the prefix is empty";
        return Ok(said(StatusCode::FORBIDDEN, message));
    }
    let name = env_vars::prefixed(prefix, key.as_str().ok_or(())?);
    let value = text(&value)?;
    let message = format!("Environment variable '{name}' has been set to '{value}'");
    env_vars::set(&name, value);
    Ok(said(StatusCode::OK, &message))
}

fn set_global(live: &Live, request: &RequestData) -> Result<Answer, ()> {
    let (key, value) = key_and_value(request)?;
    let name = text(&key)?;
    let message = format!(
        "Global variable '{name}' has been set to '{}'",
        text(&value)?
    );
    let globals = &live.current().templates.globals;
    globals.set(name.into(), value).map_err(drop)?;
    Ok(said(StatusCode::OK, &message))
}
