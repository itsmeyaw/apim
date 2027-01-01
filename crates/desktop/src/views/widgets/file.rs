//! A path to a file: typed, or picked with the system's dialog.

use rune::{El, FileDialogOptions, TextEdit, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit};

use super::{Lens, input};
use crate::Window;
use crate::state::Action;
use crate::theme::{in_field, space};

pub(crate) struct PathField<'a> {
    /// The key of the field; the button's is `browse-{key}`.
    pub(crate) key: &'a str,
    /// The accessible name.
    pub(crate) label: &'a str,
    pub(crate) edit: &'a TextEdit,
    pub(crate) change: fn(String) -> Action,
}

fn choose(window: &Window, title: String, change: fn(String) -> Action, tx: &mut Tx) {
    // The dialog need not be modal, so something else may be selected by the time of the answer.
    let asked_for = window.workspace.selection();
    let options = FileDialogOptions {
        title,
        ..FileDialogOptions::default()
    };
    tx.open_file(options, move |window: &mut Window, answer, tx| {
        let action = match answer {
            Ok(Some(path)) => {
                let change = change(path.display().to_string());
                Action::Chosen(Box::new(asked_for), Box::new(change))
            }
            Ok(None) => return,
            Err(error) => Action::Failed(format!(
                "Cannot show the file dialog: {error}. You can type the path."
            )),
        };
        window.dispatch(action, tx);
    });
}

pub(crate) fn path_field(field: &PathField<'_>, lens: impl Lens, k: &Kit) -> El {
    let &PathField {
        key,
        label,
        edit,
        change,
    } = field;
    // The words that stand in for a path are not code.
    let style = if edit.text.is_empty() {
        k.ty.ui_compact
    } else {
        in_field(k)
    };
    let typed = input(edit, lens, move |window: &mut Window, text, tx| {
        window.dispatch(change(text), tx);
    })
    .label(label)
    .placeholder("Absolute, or from the Environment's folder")
    .text_style(style)
    .width(None)
    .build(k)
    .key(key);
    let title = format!("Choose the {}", label.to_lowercase());
    let browse = Button::new("Browse…")
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, tx: &mut Tx| choose(window, title.clone(), change, tx))
        .build(k)
        .label(format!("Browse for the {}", label.to_lowercase()))
        .key(format!("browse-{key}"));
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(typed))
        .child(browse)
}
