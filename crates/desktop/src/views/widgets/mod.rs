//! The fields that the editing views are made of. Each takes what it shows and the [`Action`] that a
//! change sends.

mod code;
mod confirm;
mod headers;
mod number;
mod select;
mod text;
mod toggle;

pub(super) use code::{Code, editor};
pub(super) use confirm::{Confirm, confirm};
pub(super) use headers::headers;
pub(super) use number::{Number, number};
pub(super) use select::{Choice, select};
pub(super) use text::{input, labelled};
pub(super) use toggle::toggle;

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
