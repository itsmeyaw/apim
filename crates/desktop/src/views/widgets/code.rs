//! The code editor for bodies. Tab moves focus, so that the keyboard is never trapped in it.

use rune::{El, TextEdit, Tx, col};
use rune_kit::code_editor::CodeEditor;
use rune_kit::{Button, ButtonVariant, Kit};

use super::Lens;
use crate::Window;
use crate::state::Action;

/// The key of the box an editor fills; its size last frame gives the editor's height.
pub(crate) const BOX: &str = "editor-box";
/// An editor is not made lower than this; the view scrolls instead.
const LEAST: f32 = 140.0;

pub(crate) struct Code<'a> {
    pub(crate) key: &'a str,
    pub(crate) label: &'a str,
    pub(crate) edit: &'a TextEdit,
    pub(crate) language: &'a str,
    pub(crate) change: fn(String) -> Action,
    /// The size of [`BOX`].
    pub(crate) room: Option<[f32; 2]>,
}

/// An editor that fills the height that is left in its column.
pub(crate) fn editor(code: &Code<'_>, lens: impl Lens, k: &Kit) -> El {
    let &Code {
        key,
        label,
        edit,
        language,
        change,
        room,
    } = code;
    let height = room.map_or(LEAST, |[_, height]| height.max(LEAST));
    let read = lens.clone();
    let editor = CodeEditor::new(edit)
        .language(language)
        .label(label)
        .line_numbers(true)
        .wrap(true)
        .tab_width(2)
        .indent_with_tab(false)
        // Where the cursor is matters only while it is typed at.
        .highlight_active_line(edit.focused)
        .highlight_matching_brackets(edit.focused)
        .height(height)
        .on_edit_opt(lens)
        .on_change(move |window: &mut Window, tx: &mut Tx| {
            if let Some(text) = read(window).map(|edit| edit.text.clone()) {
                window.dispatch(change(text), tx);
            }
        })
        .build(k)
        .key(key);
    col()
        .key(BOX)
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(LEAST)
        .child(framed(editor, k))
}

/// Gives an editor the edge that fields have; its own is under its gutter.
pub(crate) fn framed(editor: El, k: &Kit) -> El {
    let inside = col().w_full().clip_rounded(k.radius.md).child(editor);
    let frame = col().w_full().radius(k.radius.md);
    k.elevate(frame, k.elevation.input()).child(inside)
}

fn new_line(out: &mut String, depth: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n("  ", depth));
}

/// Lays out JSON with two spaces a level. Only whitespace changes: writing the parsed value again
/// would round large numbers.
pub(crate) fn pretty(text: &str) -> Result<String, serde_json::Error> {
    serde_json::from_str::<serde_json::Value>(text)?;
    let mut out = String::with_capacity(text.len());
    let (mut depth, mut quoted, mut escaped, mut opened) = (0_usize, false, false, false);
    for c in text.chars() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let closes = matches!(c, '}' | ']');
        if closes {
            depth = depth.saturating_sub(1);
        }
        // An empty object or array stays on one line.
        if opened != closes {
            new_line(&mut out, depth);
        }
        out.push(c);
        opened = matches!(c, '{' | '[');
        quoted = c == '"';
        match c {
            '{' | '[' => depth += 1,
            ',' => new_line(&mut out, depth),
            ':' => out.push(' '),
            _ => {}
        }
    }
    Ok(out)
}

/// A button that lays out the JSON in the text `lens` gets.
pub(crate) fn format_json(key: &str, lens: impl Lens, change: fn(String) -> Action, k: &Kit) -> El {
    Button::new("Format JSON")
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            let Some(formatted) = lens(window).map(|edit| pretty(&edit.text)) else {
                return;
            };
            let action = formatted.map_or_else(
                |error| {
                    Action::Failed(format!(
                        "Cannot format this, as it is not valid JSON: {error}"
                    ))
                },
                change,
            );
            window.dispatch(action, tx);
        })
        .build(k)
        .key(key)
}

#[cfg(test)]
mod tests {
    use super::pretty;

    #[test]
    fn formatting_changes_only_whitespace() {
        let text = r#" {"b":12345678901234567890123,"a":[],"c":{ },"d":["x, \"{ \\",1.50]} "#;
        let laid_out = r#"{
  "b": 12345678901234567890123,
  "a": [],
  "c": {},
  "d": [
    "x, \"{ \\",
    1.50
  ]
}"#;
        assert_eq!(pretty(text).ok().as_deref(), Some(laid_out));
        assert!(pretty("{{ now }}").is_err());
    }
}
