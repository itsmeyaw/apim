//! How much one result of a tool may hold, as it goes into what an assistant has read.

use serde_json::Value;

/// Bytes of JSON in one result.
pub(super) const RESULT: usize = 64 * 1024;

/// Cuts every string longer than `most` bytes, and says whether there was one.
pub(super) fn cut_strings(value: &mut Value, most: usize) -> bool {
    match value {
        Value::String(text) if text.len() > most => {
            text.truncate(text.floor_char_boundary(most));
            text.push_str(" [cut]");
            true
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |cut, item| cut_strings(item, most) | cut),
        Value::Object(object) => object
            .values_mut()
            .fold(false, |cut, item| cut_strings(item, most) | cut),
        _ => false,
    }
}
