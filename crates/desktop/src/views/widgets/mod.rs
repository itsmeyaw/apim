//! The fields that the editing views are made of. Each takes what it shows and the [`Action`] that a
//! change sends.

mod blank;
mod code;
mod combo;
mod confirm;
mod copy;
mod dialog;
mod file;
mod headers;
mod help;
mod icon;
mod json;
mod logo;
pub(crate) mod lucide;
mod menu;
mod number;
mod parts;
mod quiet;
mod select;
mod text;
mod toggle;

pub(super) use blank::{Way, blank, says, ways};
pub(super) use code::{Code, editor, format_json};
pub(super) use combo::{Combo, combo, query};
pub(super) use confirm::{Confirm, confirm, delete_choice};
pub(super) use copy::{Copy, copy, copy_icon, copy_icon_of, copy_line};
pub(super) use dialog::{NARROW, WIDE, WIDER, pressable, question, route_words};
pub(super) use file::{PathField, path_field};
pub(super) use headers::headers;
pub(super) use help::{at, explain, with_keys};
pub(super) use icon::{
    CARET, INSET, act, at_end, beside, caret, icon_button, in_row, late, mark, more, more_in_row,
    on_hover, with_icon, working,
};
pub(crate) use json::pretty;
pub(super) use logo::logo;
pub(crate) use menu::MenuAt;
pub(super) use menu::{OpenMenu, edit_item, menu, menu_item};
pub(super) use number::{Number, number, number_lens};
pub(super) use parts::{Part, parts};
pub(super) use quiet::{documentation, quiet, quiet_select};
pub(super) use select::{Choice, options, select};
pub(super) use text::{halves, input, labelled, named};
pub(super) use toggle::{explained, toggle};

use rune::TextEdit;

use crate::Window;

/// Gets the text a field edits, or `None` if its row is gone.
pub(super) trait Lens:
    for<'a> Fn(&'a mut Window) -> Option<&'a mut TextEdit> + Clone + 'static
{
}

impl<F> Lens for F where F: for<'a> Fn(&'a mut Window) -> Option<&'a mut TextEdit> + Clone + 'static {}

/// Lets a closure that is kept in a variable borrow for as long as its caller does.
pub(super) fn lens<F: Lens>(lens: F) -> F {
    lens
}
