//! A setting that is on or off.

use rune::El;
use rune_kit::{Kit, Switch};

use crate::state::Action;
use crate::views::send;

pub(crate) fn toggle(
    label: &str,
    key: &str,
    on: bool,
    change: impl Fn(bool) -> Action + 'static,
    k: &Kit,
) -> El {
    Switch::new(on)
        .label(label)
        .on_toggle_tx(send(move || change(!on)))
        .build(k)
        .key(key)
}
