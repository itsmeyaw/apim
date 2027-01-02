//! Buttons that show a glyph, named for screen readers and by a tooltip.

use std::f32::consts::FRAC_PI_2;

use rune::{Color, El, Icon, Tx, el, icon, row};
use rune_kit::{Button, ControlSize, IconButton, IconButtonVariant, Kit, Spinner};

use super::{at, lucide};
use crate::Window;
use crate::motion;
use crate::state::Action;
use crate::theme::size;
use crate::views::send;

/// An icon beside words that say the same.
pub(crate) fn beside(glyph: &'static Icon, color: Color) -> El {
    icon(glyph, size::ICON).color(color).a11y_hidden()
}

/// The icon of a button, which gives way to a spinner when what the button does takes long.
pub(crate) fn working(glyph: &'static Icon, size: f32, busy: bool, color: Color, k: &Kit) -> El {
    let shown = if busy {
        Spinner::new()
            .size(size)
            .color(color)
            .essential(true)
            .build(k)
            .key("working")
            .enter_delay(motion::BUSY_AFTER)
    } else {
        icon(glyph, size)
            .color(color)
            .key("at-rest")
            .exit_delay(motion::BUSY_AFTER)
    };
    el().size(size, size)
        .child(shown.transition(motion::fades()))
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
        &lucide::CHEVRON_DOWN
    } else {
        &lucide::CHEVRON_RIGHT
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

/// The same in a row of a list: smaller, and lit while its menu is `open`.
pub(crate) fn more_in_row(
    name: String,
    open: bool,
    press: impl Fn(&mut Window, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    IconButton::new(&lucide::ELLIPSIS)
        .control_size(ControlSize::Small)
        .variant(IconButtonVariant::GhostMuted)
        .help(name)
        .expanded(open)
        .on_press(press)
        .build(k)
}

/// Gives a quiet icon button in a row its `key`, and has its icon stand out while it has the
/// keyboard, as it does under the pointer.
pub(crate) fn in_row(button: El, key: &str) -> El {
    at(button, "icon", |icon| {
        motion::hover_at_once(icon.group_focus_within(key))
    })
    .key(key)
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

/// The room around a small button in a row of one line, which centres it there.
pub(crate) const INSET: f32 = (size::CONTROL - size::SMALL) / 2.0;
/// Over which the words of a row fade before the buttons that lie on them.
const FADE: f32 = 16.0;
/// How round their ground is, to leave the inner edge of the row's focus ring whole.
const ROUND: f32 = 4.0;

/// The small `buttons` at the end of a row, shown as [`on_hover`] says. They lie over what the row
/// ends with, on its own colour `under` them. `fades` if words can reach that far, which then end
/// softly. Their place is that in a row of one line; `pin` them again for another.
pub(crate) fn late(buttons: Vec<El>, under: Color, fades: bool, selected: bool) -> El {
    let fade = fades.then(|| {
        el().pin(Some(-FADE), Some(0.0), None, Some(0.0))
            .w(FADE)
            .linear_gradient(FRAC_PI_2, [(0.0, under.alpha(0.0)), (1.0, under)])
            .a11y_hidden()
    });
    let buttons = row()
        .pin(None, Some(INSET), Some(INSET), None)
        .fill(under)
        .corners([0.0, ROUND, ROUND, 0.0])
        .children(fade)
        .children(buttons);
    on_hover(buttons, selected)
}

/// A button that is `name`d by its tooltip and does `press`. With a reason why it is `off` it stays
/// in place and in reach of the keyboard, does nothing and gives the reason in its tooltip.
pub(crate) fn icon_button(
    glyph: &'static Icon,
    name: &str,
    off: Option<&str>,
    press: impl Fn(&mut Window, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    let button = IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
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
