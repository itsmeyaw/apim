//! A setting that is on or off.

use rune::{El, row, text};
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
    // The switch's own label is muted, which reads as disabled between the other labels.
    let switch = Switch::new(on)
        .label(label)
        .hide_label()
        .on_toggle_tx(send(move || change(!on)))
        .build(k)
        .key(key);
    let words = text(label.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap()
        .a11y_hidden();
    row().gap(8.0).items_center().child(switch).child(words)
}
