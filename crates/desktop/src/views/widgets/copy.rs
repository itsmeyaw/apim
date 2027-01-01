//! A button that copies and says so itself for a moment.

use rune::{El, Tx, el, icon, row, text};
use rune_kit::{
    Button, ButtonSkin, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit,
};

use super::lucide;
use crate::Window;
use crate::state::Action;
use crate::theme::{size, space};
use crate::views::send;

pub(crate) struct Copy<'a> {
    pub(crate) label: &'a str,
    pub(crate) variant: ButtonVariant,
    /// What the button copies, as in [`Action::Copy`].
    pub(crate) from: &'a str,
}

/// It keeps its width and its name while it says "Copied", so nothing moves and it keeps the focus.
pub(crate) fn copy(
    window: &Window,
    Copy {
        label,
        variant,
        from,
    }: Copy<'_>,
    press: impl Fn(&mut Window, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    let mut button = Button::new(label)
        .icon(&lucide::COPY)
        .variant(variant)
        .on_press(press)
        .build(k);
    if !window.workspace.copied(from) {
        return button;
    }
    for child in &mut button.children {
        *child = std::mem::replace(child, el()).opacity(0.0);
    }
    let skin = ButtonSkin::for_variant(k, variant);
    let words = text("Copied").font(k.ty.ui_medium).color(skin.ink);
    button.child(
        row()
            .key("copied")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .gap(space::TIGHT)
            .a11y_hidden()
            .child(icon(&lucide::CHECK, size::ICON).color(skin.icon))
            .child(words),
    )
}

/// A small button that is only an icon and copies `text`, which is in sight beside it. Its tick
/// takes the place of the icon for a moment.
pub(crate) fn copy_icon(window: &Window, name: &str, text: String, k: &Kit) -> El {
    let from = text.clone();
    let press = send(move || Action::Copy {
        from: text.clone(),
        text: text.clone(),
    });
    copy_icon_of(window, name, &from, press, k)
}

/// A [`copy_icon`] that does `press` to copy what is `from` there, as in [`Action::Copy`].
pub(crate) fn copy_icon_of(
    window: &Window,
    name: &str,
    from: &str,
    press: impl Fn(&mut Window, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    let glyph = if window.workspace.copied(from) {
        &lucide::CHECK
    } else {
        &lucide::COPY
    };
    IconButton::new(glyph)
        .control_size(ControlSize::Small)
        .variant(IconButtonVariant::GhostMuted)
        .help(name)
        .on_press(press)
        .build(k)
}

/// A [`copy`] button for `line`, which is in sight beside it.
pub(crate) fn copy_line(window: &Window, label: &str, line: String, k: &Kit) -> El {
    let look = Copy {
        label,
        variant: ButtonVariant::Neutral,
        from: &line.clone(),
    };
    let press = send(move || Action::Copy {
        from: line.clone(),
        text: line.clone(),
    });
    copy(window, look, press, k)
}
