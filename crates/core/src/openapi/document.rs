//! Reading a specification as JavaScript sees it: JSON, or else YAML 1.2.

use serde_json::{Number, Value};
use serde_saphyr::MergeKeyPolicy;

/// YAML aliases are limited by the parser's budget, so that they cannot use all the memory.
pub(super) fn parse(text: &str) -> Result<Value, String> {
    let value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(json) => {
            let options = serde_saphyr::options! {
                budget: serde_saphyr::budget! { max_depth: 128 },
                strict_booleans: true,
                allow_numeric_underscores: false,
                lowercase_radix_prefixes_only: true,
                merge_keys: MergeKeyPolicy::AsOrdinary,
                with_snippet: false,
            };
            serde_saphyr::from_str_with_options(text, options)
                .map_err(|yaml| format!("Invalid JSON or YAML format: {json} {yaml}"))?
        }
    };
    Ok(as_javascript(value))
}

/// `1.0` is `1`, and keys that are numbers come first.
fn as_javascript(value: Value) -> Value {
    match value {
        Value::Number(number) => Value::Number(whole(number)),
        Value::Array(items) => items.into_iter().map(as_javascript).collect(),
        Value::Object(object) => {
            let entries = object.into_iter().map(|(k, v)| (k, as_javascript(v)));
            Value::Object(key_order(entries.collect()).into_iter().collect())
        }
        other => other,
    }
}

fn whole(number: Number) -> Number {
    /// Above this not every whole number has a float.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    match number.as_f64() {
        Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < EXACT => {
            #[expect(clippy::cast_possible_truncation, reason = "checked to be exact")]
            let integer = float as i64;
            integer.into()
        }
        _ => number,
    }
}

/// The order `Object.keys` gives: array indexes ascending, then the other keys as they were added.
pub(super) fn key_order<T>(mut entries: Vec<(String, T)>) -> Vec<(String, T)> {
    entries.sort_by_key(|(key, _)| array_index(key).map_or(u64::MAX, u64::from));
    entries
}

fn array_index(key: &str) -> Option<u32> {
    let canonical = key == "0" || key.starts_with(|c: char| ('1'..='9').contains(&c));
    let index = key.parse().ok().filter(|_| canonical);
    index.filter(|&index| index < u32::MAX)
}
