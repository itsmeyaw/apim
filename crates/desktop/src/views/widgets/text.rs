//! A single-line text field.

use rune::{El, TextEdit, Tx, col, row};
use rune_kit::{Field, Kit, TextInput};

use super::Lens;
use crate::Window;
use crate::theme::space;

/// A field whose every change calls `changed` with the whole text.
pub(crate) fn input(
    edit: &TextEdit,
    lens: impl Lens,
    changed: impl Fn(&mut Window, String, &mut Tx) + 'static,
) -> TextInput {
    let read = lens.clone();
    TextInput::new(edit)
        .on_edit_opt(lens)
        .on_change(move |window: &mut Window, tx: &mut Tx| {
            if let Some(text) = read(window).map(|edit| edit.text.clone()) {
                changed(window, text, tx);
            }
        })
}

/// A control with its name above it.
pub(crate) fn labelled(label: &str, control: El, k: &Kit) -> El {
    let field = Field::new().label(label).control(control).build(k);
    field.gap(space::TIGHT)
}

/// Two fields side by side, each as wide as the other.
pub(crate) fn halves(left: El, right: El) -> El {
    let half = |field| col().w(0.0).grow(1.0).child(field);
    row()
        .w_full()
        .gap(space::FIELD)
        .items_start()
        .child(half(left))
        .child(half(right))
}
