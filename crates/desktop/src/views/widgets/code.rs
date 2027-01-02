//! The code editor for bodies. Tab moves focus, so that the keyboard is never trapped in it.

use std::cell::RefCell;

use rune::{Color, El, Span, TextEdit, Tx, col, el};
use rune_kit::code_editor::CodeEditor;
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{Lens, at, explain, pretty};
use crate::Window;
use crate::state::Action;
use crate::theme::{code, space, syntax};
use crate::views::scroll_bar;

/// The key of the box an editor fills.
const BOX: &str = "editor-box";
/// An editor is not made lower than this; the view scrolls instead.
const LEAST: f32 = 140.0;

pub(crate) struct Code<'a> {
    pub(crate) key: &'a str,
    pub(crate) label: &'a str,
    pub(crate) edit: &'a TextEdit,
    pub(crate) language: &'a str,
    pub(crate) change: fn(String) -> Action,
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

/// The bar that shows that an editor has the focus, as it has no edge.
const FOCUS: f32 = 2.0;

/// How wide the column of the numbers is while they have up to two digits: these then begin where
/// the title over the editor does. Longer ones widen it.
const GUTTER: f32 = 42.0;
/// From the numbers' column to the text, and from the text to the end, where it has to leave the
/// scroll bar free.
const APART: f32 = 6.0;

/// The `editor` of the kit, which takes its height in points, as high as its column instead. To ask
/// for that height would build and lay out the window twice when a list above it gets longer.
fn filling(editor: El) -> El {
    let fills = |el: El| el.grow(1.0).min_h(0.0);
    let editor = at(fills(editor), "scroll-scroll-area", fills);
    at(editor, "scroll", |scroll| {
        // So that a click under the last line is in the text. Looked for in here, as an editor may
        // have the same key.
        let scroll = at(fills(scroll), "body", |body| body.grow(1.0).items_stretch());
        at(scroll, "code-pane", |mut pane| {
            if let Some(text) = pane.children.pop() {
                pane.children.push(text.h_full());
            }
            pane
        })
    })
}

/// An editor that fills the height that is left in its column, from edge to edge.
pub(crate) fn editor(shown: &Code<'_>, lens: impl Lens, k: &Kit) -> El {
    let &Code {
        key,
        label,
        edit,
        language,
        change,
    } = shown;
    let read = lens.clone();
    let (syntax, template) = syntax(k);
    // The numbers are on the same ground as the text, without a line between them.
    let mut bare = k.clone();
    bare.c.border_muted = Color::TRANSPARENT;
    bare.c.layer_01 = Color::TRANSPARENT;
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
        .gutter_width(if edit.text.lines().nth(99).is_none() {
            GUTTER
        } else {
            // As wide as the editor makes it.
            0.0
        })
        .padding(APART, space::NEAR)
        .height(LEAST)
        .plain()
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
        .build(&bare)
        .key(key);
    // Only text that wraps is aligned line by line, and the numbers are to end in one line.
    let editor = at(editor, "gutter-numbers", El::wrap);
    let editor = filling(editor);
    col()
        .key(BOX)
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(LEAST)
        .child(editor)
        .children(edit.focused.then(|| {
            el().key("focus-bar")
                .pin(Some(0.0), Some(0.0), None, Some(0.0))
                .w(FOCUS)
                .fill(k.c.border_focus)
                .a11y_hidden()
        }))
}

/// A longer text is not checked before the press, which would hold up typing: 64 KiB take a few
/// milliseconds to lay out, 5 MB take half a second.
const CHECKED: usize = 64 * 1024;

/// What laying out a text would do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Layout {
    Changes,
    Same,
    Fails(String),
}

/// What laying out `text` would do. One that is too long to ask ahead of the press counts as
/// changed. It is asked at every frame, so the last answer is kept.
fn layout(text: &str) -> Layout {
    thread_local! {
        static LAST: RefCell<Option<(String, Layout)>> = const { RefCell::new(None) };
    }
    if text.len() > CHECKED {
        return Layout::Changes;
    }
    LAST.with_borrow_mut(|last| match last {
        // Strings of different lengths are told apart without reading them.
        Some((asked, answer)) if asked == text => answer.clone(),
        _ => {
            let answer = match pretty(text) {
                Ok(formatted) if formatted == text => Layout::Same,
                Ok(_) => Layout::Changes,
                Err(why) => Layout::Fails(why),
            };
            *last = Some((text.to_owned(), answer.clone()));
            answer
        }
    })
}

/// A button that lays out the JSON in the text `lens` gets, which `text` is now and the editor
/// keyed `editor` shows. It is there when that would change something. Where it is known to be
/// impossible it is off, and its tooltip says why.
pub(crate) fn format_json(
    (key, editor): (&str, &'static str),
    text: &str,
    lens: impl Lens,
    change: fn(String) -> Action,
    k: &Kit,
) -> Option<El> {
    let layout = layout(text);
    if layout == Layout::Same {
        return None;
    }
    let button = Button::new("Format JSON")
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            let Some(edit) = lens(window) else {
                return;
            };
            let action = match pretty(&edit.text) {
                Ok(formatted) => {
                    // The editor's own history takes it, so that undo brings the text back.
                    edit.replace_text_recorded(formatted);
                    // The button goes, and the focus must not go with it.
                    tx.focus(editor, false);
                    change(edit.text.clone())
                }
                Err(why) => Action::Failed(format!("Cannot format this: {why}")),
            };
            window.dispatch(action, tx);
        });
    Some(match layout {
        Layout::Fails(why) => explain(button.aria_disabled(true).build(k).key(key), key, &why),
        _ => button.build(k).key(key),
    })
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

    #[test]
    fn what_laying_out_would_do_is_known_ahead() {
        assert_eq!(layout("{\"a\":1}"), Layout::Changes);
        assert_eq!(layout("{\n  \"a\": 1\n}"), Layout::Same);
        assert!(matches!(layout("{\"a\": oops}"), Layout::Fails(_)));
        assert_eq!(layout(&"x".repeat(CHECKED + 1)), Layout::Changes);
    }
}
