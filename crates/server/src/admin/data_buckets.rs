//! The Admin API's Data Buckets.
//!
//! Ported from Mockoon's `admin-api.ts`, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use hyper::StatusCode;
use hyper::body::Bytes;
use serde_json::{Map, Value as Json, json};

use crate::data_bucket::{Bucket, MAX_BODY};
use crate::request::percent_decode;
use crate::server::Live;
use crate::template::value::Value;

/// The properties of a Data Bucket besides its value, in Mockoon's order.
fn state(bucket: &Bucket, uuid: bool) -> (Map<String, Json>, Option<Value>) {
    let content = bucket.content();
    let mut state = Map::new();
    if uuid {
        state.insert("uuid".to_owned(), bucket.uuid.as_str().into());
    }
    state.insert("id".to_owned(), bucket.id.as_str().into());
    state.insert("name".to_owned(), bucket.name.as_str().into());
    state.insert("parsed".to_owned(), content.is_some().into());
    let valid = content.as_ref().is_some_and(|content| content.valid_json);
    state.insert("validJson".to_owned(), valid.into());
    (state, content.map(|content| content.value))
}

fn all(live: &Live, uuid: bool) -> Vec<Json> {
    let shared = live.current();
    let buckets = shared.templates.buckets.iter();
    buckets
        .map(|bucket| Json::from(state(bucket, uuid).0))
        .collect()
}

/// The `data-bucket-processed` message of the event stream, if there are Data Buckets.
pub(super) fn message(live: &Live) -> Option<Bytes> {
    let buckets = all(live, true);
    (!buckets.is_empty()).then(|| {
        let event = json!({ "event": "data-bucket-processed", "dataBuckets": buckets });
        format!("data: {event}\n\n").into()
    })
}

/// One Data Bucket with its value: found by its whole name in any case, its id or its UUID.
fn one(live: &Live, wanted: &str) -> (StatusCode, String) {
    let shared = live.current();
    let lower = wanted.to_lowercase();
    let found =
        shared.templates.buckets.iter().find(|bucket| {
            bucket.lower_name == lower || bucket.id == lower || bucket.uuid == lower
        });
    let Some(bucket) = found else {
        let message = json!({ "message": "Data bucket not found" });
        return (StatusCode::NOT_FOUND, message.to_string());
    };
    let (state, value) = state(bucket, true);
    // Before it is rendered, it holds its Template.
    let value = value.unwrap_or_else(|| Value::string(bucket.source.as_str()));
    let value = match value.to_json(0, MAX_BODY) {
        Ok(value) => value,
        Err(error) => {
            let message = json!({ "message": error.to_string() });
            return (StatusCode::INTERNAL_SERVER_ERROR, message.to_string());
        }
    };
    let mut fields: Vec<String> = state
        .iter()
        .map(|(key, value)| format!("\"{key}\":{value}"))
        .collect();
    // Between `name` and `parsed`; what was deleted has none.
    if let Some(value) = value {
        fields.insert(3, format!("\"value\":{value}"));
    }
    (StatusCode::OK, format!("{{{}}}", fields.join(",")))
}

fn purge(live: &Live) -> (StatusCode, String) {
    let (status, message) = if live.reset_data_buckets().is_ok() {
        let message = "Data buckets have been reset to their initial state";
        (StatusCode::OK, message)
    } else {
        let message = "Failed to reset the data buckets";
        (StatusCode::INTERNAL_SERVER_ERROR, message)
    };
    (status, json!({ "message": message }).to_string())
}

/// The answer for `path`, what follows the Admin API's prefix, or `None` if it is not one of these.
pub(super) fn answer(live: &Live, method: &str, path: &str) -> Option<(StatusCode, String)> {
    let lower = path.to_ascii_lowercase();
    let rest = lower.strip_prefix("/data-buckets")?;
    Some(match (method, rest) {
        ("GET", "") => (StatusCode::OK, Json::from(all(live, false)).to_string()),
        ("PURGE", "") | ("POST", "/purge") => purge(live),
        ("GET", rest) if rest.starts_with('/') => {
            // As sent: it is compared without regard to case anyway.
            let name = path.get("/data-buckets/".len()..)?;
            if name.is_empty() || name.contains('/') {
                return None;
            }
            match percent_decode(name) {
                Some(name) => one(live, &name),
                None => (
                    StatusCode::BAD_REQUEST,
                    r#"{"message":"Invalid request"}"#.to_owned(),
                ),
            }
        }
        _ => return None,
    })
}
