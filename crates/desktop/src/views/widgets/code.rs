//! The code editor for bodies. Tab moves focus, so that the keyboard is never trapped in it.

use std::cell::RefCell;

use rune::{Color, El, Span, TextEdit, Tx, col};
use rune_kit::code_editor::CodeEditor;
use rune_kit::{Button, ButtonVariant, Kit};

use super::{Lens, explain, pretty};
use crate::Window;
use crate::state::Action;
use crate::theme::{code, syntax};
use crate::views::scroll_bar;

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

/// The templates in `text`, which the languages know nothing of, in `color`.
pub(crate) fn templates(text: &str, color: Color) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("{{").map(|at| from + at) {
        let Some(end) = text[start..].find("}}").map(|at| start + at + 2) else {
            break;
        };
        // Three braces leave the value as it is.
        let end =
            end + usize::from(text[end..].starts_with('}') && text[start..].starts_with("{{{"));
        spans.push(Span::new(start, end).color(color));
        from = end;
    }
    spans
}

/// An editor that fills the height that is left in its column.
pub(crate) fn editor(shown: &Code<'_>, lens: impl Lens, k: &Kit) -> El {
    let &Code {
        key,
        label,
        edit,
        language,
        change,
        room,
    } = shown;
    let height = room.map_or(LEAST, |[_, height]| height.max(LEAST));
    let read = lens.clone();
    let (syntax, template) = syntax(k);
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
        .style(code())
        .syntax_theme(syntax)
        .spans(templates(&edit.text, template))
        .scroll_bar_styled(scroll_bar(k))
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
    /// The width of the edge, which is drawn inside the frame.
    const EDGE: f32 = 1.0;
    let radius = k.radius.md;
    let inside = col().w_full().clip_rounded(radius - EDGE).child(editor);
    let frame = col().w_full().padding(EDGE).radius(radius);
    k.elevate(frame, k.elevation.input()).child(inside)
}

/// A longer text is not checked before the press, which would hold up typing: 64 KiB take a few
/// milliseconds to lay out, 5 MB take half a second.
const CHECKED: usize = 64 * 1024;

/// Why `text` cannot be laid out, if it is short enough to say ahead of the press. It is asked at
/// every frame, so the last answer is kept.
fn why_not(text: &str) -> Option<String> {
    thread_local! {
        static LAST: RefCell<Option<(String, Option<String>)>> = const { RefCell::new(None) };
    }
    if text.len() > CHECKED {
        return None;
    }
    LAST.with_borrow_mut(|last| match last {
        // Strings of different lengths are told apart without reading them.
        Some((asked, answer)) if asked == text => answer.clone(),
        _ => {
            let answer = pretty(text).err();
            *last = Some((text.to_owned(), answer.clone()));
            answer
        }
    })
}

/// A button that lays out the JSON in the text `lens` gets, which `text` is now. Where that is
/// known to be impossible it is off, and its tooltip says why.
pub(crate) fn format_json(
    key: &str,
    text: &str,
    lens: impl Lens,
    change: fn(String) -> Action,
    k: &Kit,
) -> El {
    let button = Button::new("Format JSON")
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            let Some(edit) = lens(window) else {
                return;
            };
            let action = match pretty(&edit.text) {
                Ok(formatted) => {
                    // The editor's own history takes it, so that undo brings the text back.
                    edit.replace_text_recorded(formatted);
                    change(edit.text.clone())
                }
                Err(why) => Action::Failed(format!("Cannot format this: {why}")),
            };
            window.dispatch(action, tx);
        });
    match why_not(text) {
        Some(why) => explain(button.aria_disabled(true).build(k).key(key), key, &why),
        None => button.build(k).key(key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_found_with_their_braces() {
        let found = |text: &str| -> Vec<String> {
            let spans = templates(text, Color::WHITE);
            let of = |s: &Span| text[s.start as usize..s.end as usize].to_owned();
            spans.iter().map(of).collect()
        };
        assert_eq!(
            found(r#"{"é": "{{uuid}}", "n": {{{int 1 2}}}}"#),
            ["{{uuid}}", "{{{int 1 2}}}"]
        );
        assert_eq!(found(r#"{"a": {"b": {{now}}}}"#), ["{{now}}"]);
        assert_eq!(found("{{ not closed"), [""; 0]);
    }
}
