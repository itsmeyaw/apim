//! What a pane shows that has nothing else to show: what is missing, and what can be done about it.

use rune::{El, Icon, Tx, col, icon, row, text};

use crate::Window;
use crate::theme::{self, Theme, space};
use crate::views::centered;
use crate::views::commands::{self, Command};

/// The width of the choices, and the most that a line of the words takes.
const WIDTH: f32 = 440.0;
const ICON: f32 = 16.0;

/// The `parts` of an empty pane below each other, in its middle. They share one left edge.
pub(crate) fn blank(parts: impl IntoIterator<Item = El>) -> El {
    centered().child(col().max_w(WIDTH).gap(space::FIELD).children(parts))
}

/// What is missing, with lines `about` it.
pub(crate) fn says(title: &str, about: impl IntoIterator<Item = El>, theme: &Theme) -> El {
    let title = text(title.to_owned())
        .font(theme::heading())
        .color(theme.kit.c.text_strong)
        .wrap();
    col().gap(space::TIGHT).child(title).children(about)
}

/// One thing that can be done.
pub(crate) struct Way {
    pub(crate) key: &'static str,
    pub(crate) icon: &'static Icon,
    pub(crate) name: &'static str,
    /// What comes of it, in a few words.
    pub(crate) about: &'static str,
    pub(crate) command: Command,
}

/// What can be done, each in a row of its own. The words start where those above them do.
pub(crate) fn ways(ways: &[Way], theme: &Theme) -> El {
    let out = -space::NEAR;
    col()
        .w(WIDTH - 2.0 * out)
        .mx(out)
        .children(ways.iter().map(|each| way(each, theme)))
}

fn way(way: &Way, theme: &Theme) -> El {
    let k = &theme.kit;
    let command = way.command;
    let name = text(way.name).font(k.ty.ui_medium).color(k.c.text_base);
    let about = text(way.about).font(k.ty.caption()).color(k.c.text_muted);
    let words = col().grow(1.0).min_w(0.0).child(name).child(about);
    let keys = commands::menu_keys(command)
        .map(|keys| text(keys).font(theme::keys()).color(k.c.text_faint));
    let row = row()
        .key(way.key)
        .role("button")
        .label(way.name)
        .description(way.about)
        .w_full()
        .padding(space::NEAR)
        .gap(space::APART)
        .items_center()
        .radius(k.radius.md)
        .focusable(true)
        .press_on_return()
        .on_press(move |window: &mut Window, tx: &mut Tx| commands::run(window, command, tx))
        .child(icon(way.icon, ICON).color(k.c.text_accent).a11y_hidden())
        .child(words.a11y_hidden())
        .children(keys.map(El::a11y_hidden));
    k.interactive(k.focus_ring(row, 2.0, -2.0))
}
