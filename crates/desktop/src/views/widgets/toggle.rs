//! A setting that is on or off.

use rune::{El, col, row, text};
use rune_kit::{Kit, Switch};

use crate::motion::sliding;
use crate::state::Action;
use crate::theme::{Theme, space};
use crate::views::{hint, send};

/// A switch beside the lines that say what it does. It is centred on the first of them.
fn beside(
    label: &str,
    key: &str,
    on: bool,
    change: impl Fn(bool) -> Action + 'static,
    k: &Kit,
) -> (El, El) {
    // The switch's own label is muted, which reads as disabled between the other labels.
    let switch = Switch::new(on)
        .label(label)
        .hide_label()
        .on_toggle_tx(send(move || change(!on)))
        .build(&sliding(k))
        .key(key);
    let words = text(label.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap()
        .a11y_hidden();
    let switch = row().h(k.ty.ui.line_height).items_center().child(switch);
    (row().gap(space::NEAR).items_start().child(switch), words)
}

pub(crate) fn toggle(
    label: &str,
    key: &str,
    on: bool,
    change: impl Fn(bool) -> Action + 'static,
    k: &Kit,
) -> El {
    let (line, words) = beside(label, key, on, change, k);
    line.child(words)
}

/// A [`toggle`] with `mark` beside its name.
pub(crate) fn marked_toggle(
    (label, mark): (&str, Option<El>),
    key: &str,
    on: bool,
    change: impl Fn(bool) -> Action + 'static,
    k: &Kit,
) -> El {
    let (line, words) = beside(label, key, on, change, k);
    let words = row()
        .gap(space::TIGHT)
        .items_center()
        .children(mark)
        .child(words);
    line.child(words)
}

/// A [`toggle`] with `about` under its name.
pub(crate) fn explained(
    (label, about): (&str, &str),
    key: &str,
    on: bool,
    change: impl Fn(bool) -> Action + 'static,
    theme: &Theme,
) -> El {
    let (line, words) = beside(label, key, on, change, &theme.kit);
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::TIGHT)
        .child(words)
        .child(hint(about, theme));
    line.w_full().child(words)
}
