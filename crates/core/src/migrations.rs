//! Mockoon's 33 migrations (`packages/commons/src/libs/migrations.ts`), applied to the raw JSON.
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use serde_json::{Map, Value, json};

use crate::faker_v8;
use crate::schema::new_uuid;

type Object = Map<String, Value>;

/// What migrations 31 and 32 take out of the file, to be kept in application settings.
#[derive(Debug, Default)]
pub(crate) struct Moved {
    pub(crate) disabled_routes: Vec<String>,
    pub(crate) collapsed_folders: Vec<String>,
}

type Migration = fn(&mut Object, &mut Moved);

/// In order: the first is migration 1.
const MIGRATIONS: [Migration; 33] = [
    proxy_settings,
    cors_and_content_type,
    route_uuids,
    headers_and_documentation,
    flat_file,
    route_responses,
    response_uuids,
    enabled_routes,
    response_labels,
    proxy_headers,
    numeric_status,
    rules_operator,
    random_response,
    sequential_response,
    proxy_remove_prefix,
    hostname,
    fallback_to_404,
    rule_operator,
    tls_options,
    default_response,
    response_mode,
    rule_invert,
    data_buckets,
    body_type,
    folders,
    route_type,
    empty_hostname,
    crud_key,
    faker_names,
    callbacks,
    route_toggling,
    folder_collapsing,
    websocket_settings,
];

/// The newest format: the number of the last migration.
pub(crate) const NEWEST: u32 = 33;

/// Upgrades an Environment last saved after migration `from`.
pub(crate) fn migrate(environment: &mut Object, from: f64) -> Moved {
    let mut moved = Moved::default();
    if from < f64::from(NEWEST) {
        for (id, migration) in (1..=NEWEST).zip(MIGRATIONS) {
            if f64::from(id) > from {
                migration(environment, &mut moved);
            }
        }
        environment.insert("lastMigration".to_owned(), NEWEST.into());
    }
    moved
}

/// The objects in an array property.
fn objects<'a>(object: &'a mut Object, key: &str) -> impl Iterator<Item = &'a mut Object> {
    object
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
}

fn each_route(environment: &mut Object, change: impl FnMut(&mut Object)) {
    objects(environment, "routes").for_each(change);
}

fn each_response(environment: &mut Object, mut change: impl FnMut(&mut Object)) {
    each_route(environment, |route| {
        objects(route, "responses").for_each(&mut change);
    });
}

fn each_rule(environment: &mut Object, mut change: impl FnMut(&mut Object)) {
    each_response(environment, |response| {
        objects(response, "rules").for_each(&mut change);
    });
}

/// JavaScript's idea of a true value, which Mockoon's `if (!x)` relies on.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

fn set(object: &mut Object, key: &str, value: impl Into<Value>) {
    object.insert(key.to_owned(), value.into());
}

/// `if (!object[key]) object[key] = value`
fn set_if_falsy(object: &mut Object, key: &str, value: impl Into<Value>) {
    if !truthy(object.get(key)) {
        set(object, key, value);
    }
}

/// `object[key] ??= value`
fn set_if_null(object: &mut Object, key: &str, value: impl Into<Value>) {
    if object.get(key).is_none_or(Value::is_null) {
        set(object, key, value);
    }
}

/// Removes a property without reordering the others.
fn take(object: &mut Object, key: &str) -> Value {
    object.shift_remove(key).unwrap_or(Value::Null)
}

fn uuid_of(object: &Object) -> String {
    let uuid = object.get("uuid").and_then(Value::as_str);
    uuid.unwrap_or_default().to_owned()
}

fn proxy_settings(environment: &mut Object, _: &mut Moved) {
    set_if_falsy(environment, "proxyMode", false);
    set_if_falsy(environment, "proxyHost", "");
    set_if_falsy(environment, "https", false);
}

fn cors_and_content_type(environment: &mut Object, _: &mut Moved) {
    set_if_falsy(environment, "cors", true);
    each_route(environment, |route| {
        set_if_falsy(route, "uuid", new_uuid());
        let content_type = take(route, "contentType");
        let Some(Value::Array(headers)) = route.get_mut("customHeaders") else {
            return;
        };
        if !headers.iter().any(|header| header["key"] == "Content-Type") {
            headers.insert(0, json!({"key": "Content-Type", "value": content_type}));
        }
    });
}

fn route_uuids(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| set_if_falsy(route, "uuid", new_uuid()));
}

fn headers_and_documentation(environment: &mut Object, _: &mut Moved) {
    set_if_falsy(environment, "headers", json!([{"key": "", "value": ""}]));
    each_route(environment, |route| {
        if let Some(Value::Object(file)) = route.get_mut("file") {
            if !file.contains_key("sendAsBody") {
                set(file, "sendAsBody", false);
            }
        }
        set_if_null(route, "documentation", "");
        if truthy(route.get("customHeaders")) {
            let headers = take(route, "customHeaders");
            set(route, "headers", headers);
        }
    });
}

fn flat_file(environment: &mut Object, _: &mut Moved) {
    take(environment, "duplicates");
    each_route(environment, |route| {
        let file = take(route, "file");
        if truthy(Some(&file)) {
            set(route, "filePath", file["path"].clone());
            set(route, "sendFileAsBody", file["sendAsBody"].clone());
        } else {
            set(route, "filePath", "");
            set(route, "sendFileAsBody", false);
        }
        take(route, "duplicates");
    });
}

fn route_responses(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| {
        let status = take(route, "statusCode");
        let status = if status.is_null() {
            "200".into()
        } else {
            status
        };
        let response = json!({
            "uuid": new_uuid(),
            "statusCode": status,
            "label": "",
            "latency": take(route, "latency"),
            "filePath": take(route, "filePath"),
            "sendFileAsBody": take(route, "sendFileAsBody"),
            "headers": take(route, "headers"),
            "body": take(route, "body"),
            "rules": [],
        });
        set(route, "responses", vec![response]);
    });
}

fn response_uuids(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| set(response, "uuid", new_uuid()));
}

fn enabled_routes(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| set(route, "enabled", true));
}

fn response_labels(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| set_if_falsy(response, "label", ""));
}

fn proxy_headers(environment: &mut Object, _: &mut Moved) {
    let empty = json!([{"key": "", "value": ""}]);
    set_if_falsy(environment, "proxyReqHeaders", empty.clone());
    set_if_falsy(environment, "proxyResHeaders", empty);
    // Headers of this age carry ids, which Mockoon drops.
    let drop_id = |header: &mut Object| {
        take(header, "uuid");
    };
    objects(environment, "headers").for_each(drop_id);
    each_response(environment, |response| {
        objects(response, "headers").for_each(drop_id);
    });
}

/// JavaScript's `parseInt(value, 10)`.
fn parse_int(value: Option<&Value>) -> Value {
    let text = match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    let text = text.trim_start();
    let sign = usize::from(text.starts_with(['+', '-']));
    let end = text
        .char_indices()
        .skip(sign)
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(text.len(), |(index, _)| index);
    text.get(..end)
        .and_then(|digits| digits.parse::<i64>().ok())
        .map_or(Value::Null, Value::from)
}

fn numeric_status(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| {
        set_if_null(response, "disableTemplating", false);
        let status = parse_int(response.get("statusCode"));
        set(response, "statusCode", status);
    });
}

fn rules_operator(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| {
        set_if_null(response, "rulesOperator", "OR");
    });
}

fn random_response(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| {
        set_if_null(route, "randomResponse", false)
    });
}

fn sequential_response(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| {
        set_if_null(route, "sequentialResponse", false);
    });
}

fn proxy_remove_prefix(environment: &mut Object, _: &mut Moved) {
    set_if_null(environment, "proxyRemovePrefix", false);
}

fn hostname(environment: &mut Object, _: &mut Moved) {
    set_if_falsy(environment, "hostname", "0.0.0.0");
}

fn fallback_to_404(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| {
        set_if_null(response, "fallbackTo404", false);
    });
}

fn rule_operator(environment: &mut Object, _: &mut Moved) {
    each_rule(environment, |rule| {
        if truthy(Some(&take(rule, "isRegex"))) {
            set(rule, "operator", "regex");
        }
        set_if_null(rule, "operator", "equals");
    });
}

fn tls_options(environment: &mut Object, _: &mut Moved) {
    let https = take(environment, "https");
    let options = json!({
        "enabled": https,
        "type": "CERT",
        "pfxPath": "",
        "certPath": "",
        "keyPath": "",
        "caPath": "",
        "passphrase": "",
    });
    set_if_falsy(environment, "tlsOptions", options);
}

fn default_response(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| {
        for (index, response) in objects(route, "responses").enumerate() {
            if !response.contains_key("default") {
                set(response, "default", index == 0);
            }
        }
    });
}

fn response_mode(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| {
        let sequential = truthy(Some(&take(route, "sequentialResponse")));
        let random = truthy(Some(&take(route, "randomResponse")));
        let mode = match (sequential, random) {
            (true, _) => "SEQUENTIAL".into(),
            (false, true) => "RANDOM".into(),
            (false, false) => Value::Null,
        };
        set_if_null(route, "responseMode", mode);
    });
}

fn rule_invert(environment: &mut Object, _: &mut Moved) {
    each_rule(environment, |rule| set_if_null(rule, "invert", false));
}

fn data_buckets(environment: &mut Object, _: &mut Moved) {
    set_if_null(environment, "data", json!([]));
}

fn body_type(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| {
        set_if_null(response, "databucketID", "");
        if !response.contains_key("bodyType") {
            let from_file = truthy(response.get("filePath"));
            set(
                response,
                "bodyType",
                if from_file { "FILE" } else { "INLINE" },
            );
        }
    });
}

fn folders(environment: &mut Object, _: &mut Moved) {
    set_if_null(environment, "folders", json!([]));
    let children: Vec<Value> = objects(environment, "routes")
        .map(|route| json!({"type": "route", "uuid": uuid_of(route)}))
        .collect();
    set_if_null(environment, "rootChildren", children);
}

fn route_type(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| set_if_null(route, "type", "http"));
}

fn empty_hostname(environment: &mut Object, _: &mut Moved) {
    if environment.get("hostname").is_some_and(|h| h == "0.0.0.0") {
        set(environment, "hostname", "");
    }
}

fn crud_key(environment: &mut Object, _: &mut Moved) {
    each_response(environment, |response| {
        set_if_null(response, "crudKey", "id");
    });
}

fn faker_names(environment: &mut Object, _: &mut Moved) {
    let renames = faker_v8::Renames::new();
    let rename = |object: &mut Object, key: &str| {
        if let Some(Value::String(text)) = object.get_mut(key) {
            renames.apply(text);
        }
    };
    objects(environment, "data").for_each(|data| rename(data, "value"));
    each_response(environment, |response| rename(response, "body"));
}

fn callbacks(environment: &mut Object, _: &mut Moved) {
    set_if_falsy(environment, "callbacks", json!([]));
    each_response(environment, |response| {
        set(response, "callbacks", json!([]))
    });
}

fn route_toggling(environment: &mut Object, moved: &mut Moved) {
    each_route(environment, |route| {
        if !truthy(Some(&take(route, "enabled"))) {
            moved.disabled_routes.push(uuid_of(route));
        }
    });
}

fn folder_collapsing(environment: &mut Object, moved: &mut Moved) {
    for folder in objects(environment, "folders") {
        if truthy(Some(&take(folder, "collapsed"))) {
            moved.collapsed_folders.push(uuid_of(folder));
        }
    }
}

fn websocket_settings(environment: &mut Object, _: &mut Moved) {
    each_route(environment, |route| {
        set(route, "streamingMode", Value::Null);
        set(route, "streamingInterval", 0);
    });
}
