//! Buttons that show a glyph, named for screen readers and by a tooltip.

use rune::{Color, El, Icon, Tx, icon};
use rune_kit::{Button, IconButton, IconButtonVariant, Kit, glyphs};

use super::lucide;
use crate::Window;
use crate::motion;
use crate::state::Action;
use crate::views::send;

/// The size of an icon beside words. A button that is only an icon has a larger one.
const BESIDE: f32 = 14.0;

/// An icon beside words that say the same.
pub(crate) fn beside(glyph: &'static Icon, color: Color) -> El {
    icon(glyph, BESIDE).color(color).a11y_hidden()
}

/// A button with an icon beside its words, where there is room for one.
pub(crate) fn with_icon(button: Button, icon: Option<&'static Icon>) -> Button {
    match icon {
        Some(icon) => button.icon(icon),
        None => button,
    }
}

/// An icon in a row that says what is so, which its tooltip `name`s. The row itself says it to
/// screen readers.
pub(crate) fn mark(glyph: &'static Icon, name: &str, color: Color) -> El {
    beside(glyph, color).help(name).key(name)
}

/// The size of a [`caret`].
pub(crate) const CARET: f32 = 12.0;

/// The mark before a title that folds what is under it.
pub(crate) fn caret(open: bool, k: &Kit) -> El {
    let glyph = if open {
        &glyphs::CHEVRON_DOWN
    } else {
        &glyphs::CHEVRON_RIGHT
    };
    icon(glyph, CARET).color(k.c.icon_muted).a11y_hidden()
}

/// The button that opens a menu, which `name` says.
pub(crate) fn more(name: String, open: impl Fn(&mut Window, &mut Tx) + 'static, k: &Kit) -> El {
    IconButton::new(&lucide::ELLIPSIS)
        .variant(IconButtonVariant::GhostMuted)
        .help(name)
        .on_press(open)
        .build(k)
}

/// What of a row, or of a tab, is there when that is hovered or has the focus, or always if it is
/// `selected`. The row is a `hover_group` and keeps its room. The keyboard and assistive technology
/// find it at any time.
pub(crate) fn on_hover(button: El, selected: bool) -> El {
    if selected {
        button
    } else {
        motion::on_hover(button.group_opacity(0.0, 1.0))
    }
}

/// A button that is `name`d by its tooltip and does `press`. With a reason why it is `off` it stays
/// in place and in reach of the keyboard, does nothing and gives the reason in its tooltip.
fn icon_button(
    glyph: &'static Icon,
    name: &str,
    off: Option<&str>,
    press: impl Fn(&mut Window, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    let button = IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .help(name)
        .aria_disabled(off.is_some());
    let Some(why) = off else {
        return button.on_press(press).build(k);
    };
    // The name is heard as the label already.
    let words = format!("{name}. {why}");
    button.build(k).help(words).description(why.to_owned())
}

/// Why the thing at `index` of `count` cannot move `down`, or up.
pub(crate) fn at_end(down: bool, index: usize, count: usize) -> Option<&'static str> {
    if down {
        (index + 1 >= count).then_some("It is already last.")
    } else {
        (index == 0).then_some("It is already first.")
    }
}

/// An [`icon_button`] that sends an [`Action`].
pub(crate) fn act(
    glyph: &'static Icon,
    name: &str,
    off: Option<&str>,
    action: impl Fn() -> Action + 'static,
    k: &Kit,
) -> El {
    icon_button(glyph, name, off, send(action), k)
}
