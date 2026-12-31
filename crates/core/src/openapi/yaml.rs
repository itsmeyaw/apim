//! A small YAML writer in the style of the `yaml` package Mockoon uses, for JSON values.

use serde_json::Value;

pub(super) fn write(value: &Value) -> String {
    let mut out = String::new();
    match value {
        Value::Object(object) if !object.is_empty() => mapping(&mut out, object, 0),
        Value::Array(items) if !items.is_empty() => sequence(&mut out, items, 0),
        value => scalar(&mut out, value, 0),
    }
    out
}

fn indent(out: &mut String, level: usize) {
    out.extend(std::iter::repeat_n("  ", level));
}

fn mapping(out: &mut String, object: &serde_json::Map<String, Value>, level: usize) {
    for (index, (key, value)) in object.iter().enumerate() {
        // The first key of a mapping in a sequence follows its `- `.
        if index > 0 || !out.ends_with("- ") {
            indent(out, level);
        }
        string(out, key, None);
        out.push(':');
        match value {
            Value::Object(object) if !object.is_empty() => {
                out.push('\n');
                mapping(out, object, level + 1);
            }
            Value::Array(items) if !items.is_empty() => {
                out.push('\n');
                sequence(out, items, level + 1);
            }
            value => {
                out.push(' ');
                scalar(out, value, level + 1);
            }
        }
    }
}

fn sequence(out: &mut String, items: &[Value], level: usize) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 || !out.ends_with("- ") {
            indent(out, level);
        }
        out.push_str("- ");
        match item {
            Value::Object(object) if !object.is_empty() => mapping(out, object, level + 1),
            Value::Array(items) if !items.is_empty() => sequence(out, items, level + 1),
            item => scalar(out, item, level + 1),
        }
    }
}

/// A value on the rest of the line; `level` indents the lines of a block string.
fn scalar(out: &mut String, value: &Value, level: usize) {
    match value {
        Value::String(text) => string(out, text, Some(level)),
        // Empty collections, numbers, booleans and null read the same as in JSON.
        value => out.push_str(&value.to_string()),
    }
    out.push('\n');
}

/// Whether a plain scalar would be read back as this text.
fn is_plain(text: &str) -> bool {
    let first = text.chars().next();
    let start = first.is_some_and(|c| !" -?:,[]{}#&*!|>'\"%@`~.+".contains(c));
    let radix = text.get(..2).is_some_and(|start| {
        let prefixes = ["0x", "0o", "0b"];
        prefixes
            .iter()
            .any(|prefix| start.eq_ignore_ascii_case(prefix))
    });
    let number =
        first.is_some_and(|c| c.is_ascii_digit()) && (radix || text.parse::<f64>().is_ok());
    let word = ["null", "true", "false"]
        .iter()
        .any(|word| text.eq_ignore_ascii_case(word));
    start
        && !number
        && !word
        && !text.ends_with([' ', ':'])
        && !text.contains(": ")
        && !text.contains(" #")
        && !text.chars().any(needs_escape)
}

/// Characters YAML does not allow as they are, or that would end a line.
fn needs_escape(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
        )
}

/// Whether the text can be written as a literal block.
fn is_block(text: &str) -> bool {
    let first = text.lines().find(|line| !line.is_empty());
    text.contains('\n')
        && !text.ends_with("\n\n")
        && first.is_some_and(|line| !line.starts_with([' ', '\t']))
        && !text
            .chars()
            .any(|c| c != '\n' && c != '\t' && needs_escape(c))
}

/// `block` is the indentation a block string would have, where one is allowed.
fn string(out: &mut String, text: &str, block: Option<usize>) {
    if is_plain(text) {
        out.push_str(text);
    } else if let Some(level) = block.filter(|_| is_block(text)) {
        let (header, lines) = match text.strip_suffix('\n') {
            Some(lines) => ("|", lines),
            None => ("|-", text),
        };
        out.push_str(header);
        for line in lines.split('\n') {
            out.push('\n');
            if !line.is_empty() {
                indent(out, level);
                out.push_str(line);
            }
        }
    } else if text.contains('"') && !text.contains('\'') && !text.chars().any(needs_escape) {
        out.push('\'');
        out.push_str(text);
        out.push('\'');
    } else {
        quoted(out, text);
    }
}

/// Double quoted, which takes JSON's escapes.
fn quoted(out: &mut String, text: &str) {
    for c in Value::from(text).to_string().chars() {
        // JSON leaves some characters as they are that YAML does not allow.
        if needs_escape(c) {
            out.extend(format!("\\u{:04x}", u32::from(c)).chars());
        } else {
            out.push(c);
        }
    }
}
