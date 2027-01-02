//! How much one result of a tool may hold, as it goes into what an assistant has read.

use serde_json::Value;

/// About how many bytes of data one result holds. The data is counted once and sent twice, as text
/// and as `structuredContent`, so a result can be somewhat over twice this long.
pub(super) const RESULT: usize = 64 * 1024;

/// The description of a tool whose results can be long.
pub(super) fn description(text: &str) -> String {
    format!(
        "{text} A long result is cut to about {} KiB of data, sent both as text and as \
         structured data.",
        RESULT / 1024
    )
}

/// The bytes of a value as a result writes it.
pub(super) fn size(value: &Value) -> usize {
    serde_json::to_string_pretty(value).map_or(usize::MAX, |text| text.len())
}

/// The value with its long texts cut as far as it takes to fit in `room` bytes, and whether any
/// were. `None` if that is not enough.
pub(super) fn fit(mut value: Value, room: usize) -> Option<(Value, bool)> {
    let mut cut = false;
    for most in [4096, 256] {
        if size(&value) <= room {
            break;
        }
        cut |= cut_strings(&mut value, most);
    }
    (size(&value) <= room).then_some((value, cut))
}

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
