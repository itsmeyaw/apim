//! The tabs of a part of a pane, such as the body and the headers of a Response.

use rune::{El, Tx, row, text};
use rune_kit::Kit;

use crate::Window;
use crate::theme::{size, space};

/// A tab, and how many things it holds if it says so. None are not said.
pub(crate) type Part = (&'static str, Option<usize>);

/// The tabs `parts`, of which the one at `shown` is. `label` says what they are parts of. Their
/// words, not their fill, are in line with what is above and below them.
pub(crate) fn parts(
    (key, label): (&str, &str),
    parts: &[Part],
    shown: Option<usize>,
    pick: impl Fn(&mut Window, usize, &mut Tx) + Clone + 'static,
    k: &Kit,
) -> El {
    let c = &k.c;
    let tabs = parts.iter().enumerate().map(|(at, &(name, count))| {
        let selected = shown == Some(at);
        let pick = pick.clone();
        let count = count.filter(|&count| count > 0).map(|n| n.to_string());
        let tab = row()
            .key(name)
            .role("tab")
            .label(name)
            .focus_selected(selected)
            .focusable(true)
            .h(size::SMALL)
            .px(space::NEAR)
            .gap(space::TIGHT)
            .items_center()
            .radius(k.radius.sm)
            .on_press(move |window: &mut Window, tx: &mut Tx| pick(window, at, tx))
            .role("tab");
        let tab = match &count {
            Some(count) => tab.description(count.clone()),
            None => tab,
        };
        let (tab, font, ink) = if selected {
            (tab.fill(c.layer_02), k.ty.ui_medium, c.text_base)
        } else {
            (tab.hover(c.hover), k.ty.ui, c.text_muted)
        };
        let count = count.map(|count| {
            text(count)
                .font(k.ty.small)
                .color(c.text_muted)
                .a11y_hidden()
        });
        tab.child(text(name).font(font).color(ink)).children(count)
    });
    row()
        .key(key.to_owned())
        .role("tablist")
        .label(label.to_owned())
        .focus_group()
        .focus_follows()
        .mx(-space::NEAR)
        .gap(space::TIGHT)
        .children(tabs)
}
