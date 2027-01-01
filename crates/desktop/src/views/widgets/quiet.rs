//! Controls that look like text until they are used, for what is read far more often than changed.

use rune::{Color, El, TextEdit, Tx};
use rune_kit::{Kit, Select, SelectAppearance, TextInput};

use super::select::{OpensIn, built};
use super::{Choice, Lens, at, input};
use crate::Window;
use crate::state::Action;
use crate::theme::size;

/// A field without an edge until the pointer or the keyboard is on it. An `empty` one keeps its
/// edge, as nothing else says that something can be typed there.
pub(crate) fn quiet(field: TextInput, empty: bool, k: &Kit) -> El {
    if empty {
        return field.build(k);
    }
    let mut bare = k.clone();
    bare.elevation = bare.elevation.clone().with_input([]);
    bare.c.bg_base = Color::TRANSPARENT;
    field.build(&bare).radius(k.radius.md).hover(k.c.hover)
}

/// What something is for, in the user's own words, under its name. It needs no edge while it is empty:
/// what stands in it asks to be typed over.
pub(crate) fn documentation(
    key: &str,
    edit: &TextEdit,
    lens: impl Lens,
    change: fn(String) -> Action,
    k: &Kit,
) -> El {
    let field = input(edit, lens, move |window: &mut Window, text, tx: &mut Tx| {
        window.dispatch(change(text), tx);
    })
    .label("Documentation")
    .placeholder("Add documentation")
    .height(size::SMALL)
    .width(None);
    let mut second = k.clone();
    second.c.text_base = k.c.text_muted;
    quiet(field, false, &second).key(key.to_owned())
}

/// A [`super::select()`] without an edge, as high as a small control and as wide as its words.
pub(crate) fn quiet_select(
    window: &Window,
    choice: &Choice<'_>,
    change: impl Fn(&str) -> Action + Clone + 'static,
    (k, layer): OpensIn<'_>,
) -> El {
    let select = Select::options(choice.key, choice.options).appearance(SelectAppearance::Inline);
    let mut quiet = k.clone();
    quiet.ty.ui_medium = k.ty.ui;
    let built = built(window, select, choice, change, (&quiet, layer));
    at(built, "value", |value| value.color(k.c.text_muted))
}
