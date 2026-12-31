//! The code editor for bodies. Tab moves focus, so that the keyboard is never trapped in it.

use rune::{El, TextEdit, Tx, col};
use rune_kit::Kit;
use rune_kit::code_editor::CodeEditor;

use super::Lens;
use crate::Window;
use crate::state::Action;

/// Points of height; longer texts scroll inside.
const HEIGHT: f32 = 320.0;

pub(crate) struct Code<'a> {
    pub(crate) key: &'a str,
    pub(crate) label: &'a str,
    pub(crate) edit: &'a TextEdit,
    pub(crate) language: &'a str,
    pub(crate) change: fn(String) -> Action,
}

pub(crate) fn editor(code: &Code<'_>, lens: impl Lens, k: &Kit) -> El {
    let &Code {
        key,
        label,
        edit,
        language,
        change,
    } = code;
    let read = lens.clone();
    let editor = CodeEditor::new(edit)
        .language(language)
        .label(label)
        .line_numbers(true)
        .wrap(true)
        .tab_width(2)
        .indent_with_tab(false)
        .height(HEIGHT)
        .on_edit_opt(lens)
        .on_change(move |window: &mut Window, tx: &mut Tx| {
            if let Some(text) = read(window).map(|edit| edit.text.clone()) {
                window.dispatch(change(text), tx);
            }
        })
        .build(k)
        .key(key);
    col()
        .w_full()
        .padding(4.0)
        .radius(k.radius.md)
        .border(1.0, k.c.border_base)
        .fill(k.c.layer_01)
        .child(editor)
}
