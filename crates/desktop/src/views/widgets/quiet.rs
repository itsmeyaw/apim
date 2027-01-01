//! Controls that look like text until they are used, for what is read far more often than changed.

use rune::{Color, El};
use rune_kit::{Kit, Select, SelectAppearance, TextInput};

use super::Choice;
use super::select::{OpensIn, built};
use crate::Window;
use crate::state::Action;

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

/// A [`super::select()`] without an edge, as high as a line of text and as wide as its words.
pub(crate) fn quiet_select(
    window: &Window,
    choice: &Choice<'_>,
    change: impl Fn(&str) -> Action + Clone + 'static,
    (k, layer): OpensIn<'_>,
) -> El {
    let select = Select::options(choice.key, choice.options).appearance(SelectAppearance::Inline);
    let mut quiet = k.clone();
    quiet.ty.ui_medium = k.ty.ui;
    built(window, select, choice, change, (&quiet, layer))
}
