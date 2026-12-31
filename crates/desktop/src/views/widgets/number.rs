//! A field for a whole number within limits. What is out of range stays in the field while it is
//! typed, and is clamped when the field is left.

use rune::Tx;
use rune_kit::{Kit, NumberField, NumberFieldState};

use super::labelled;
use crate::Window;
use crate::state::{Action, Edit};

pub(crate) struct Number<'a> {
    pub(crate) label: &'a str,
    pub(crate) key: &'a str,
    pub(crate) state: &'a NumberFieldState,
    /// The least and the most.
    pub(crate) limits: (u32, u32),
    pub(crate) lens: fn(&mut Window) -> &mut NumberFieldState,
    pub(crate) edit: fn(u64) -> Edit,
}

pub(crate) fn number(number: &Number<'_>, k: &Kit) -> rune::El {
    let &Number {
        label,
        key,
        state,
        limits: (min, max),
        lens,
        edit,
    } = number;
    let field = NumberField::new(state)
        .label(label)
        .min(f64::from(min))
        .max(f64::from(max))
        .decimals(0)
        .allow_empty(false)
        .width(Some(120.0))
        .on_edit(lens)
        .on_change_text_tx(move |window: &mut Window, text, tx: &mut Tx| {
            if let Some(number) = text.and_then(|text| text.parse().ok()) {
                window.dispatch(Action::Edit(edit(number)), tx);
            }
        })
        .build(k)
        .key(key);
    labelled(label, field, k).w(160.0)
}
