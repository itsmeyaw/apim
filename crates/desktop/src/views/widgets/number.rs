//! A field for a whole number within limits. What is out of range stays in the field while it is
//! typed, and is clamped when the field is left.

use rune::{El, Tx};
use rune_kit::{Kit, NumberField, NumberFieldState};

use crate::Window;
use crate::state::{Action, Edit};

/// Gets the number a field edits, or `None` if its row is gone.
pub(crate) trait NumberLens:
    for<'a> Fn(&'a mut Window) -> Option<&'a mut NumberFieldState> + Clone + 'static
{
}

impl<F> NumberLens for F where
    F: for<'a> Fn(&'a mut Window) -> Option<&'a mut NumberFieldState> + Clone + 'static
{
}

/// Lets a closure that is kept in a variable borrow for as long as its caller does.
pub(crate) fn number_lens<F: NumberLens>(lens: F) -> F {
    lens
}

pub(crate) struct Number<'a> {
    pub(crate) label: &'a str,
    pub(crate) state: &'a NumberFieldState,
    /// The least and the most.
    pub(crate) limits: (u32, u32),
    /// The unit, written in the field.
    pub(crate) unit: &'a str,
}

pub(crate) fn number(
    number: &Number<'_>,
    lens: impl NumberLens,
    edit: impl Fn(u64) -> Edit + 'static,
    k: &Kit,
) -> El {
    let &Number {
        label,
        state,
        limits: (min, max),
        unit,
    } = number;
    NumberField::new(state)
        .label(label)
        .min(f64::from(min))
        .max(f64::from(max))
        .decimals(0)
        .allow_empty(false)
        .suffix(unit)
        .width(Some(110.0))
        .on_edit_opt(lens)
        .on_change_text_tx(move |window: &mut Window, text, tx: &mut Tx| {
            if let Some(number) = text.and_then(|text| text.parse().ok()) {
                window.dispatch(Action::Edit(edit(number)), tx);
            }
        })
        .build(k)
}
