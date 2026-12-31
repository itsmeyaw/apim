//! Buttons that show a glyph, named for screen readers and by a tooltip.

use rune::{El, Icon, Tx};
use rune_kit::{IconButton, IconButtonVariant, Kit};

use crate::Window;
use crate::state::Action;
use crate::views::send;

pub(crate) static TRASH: Icon = Icon {
    name: "mockaw-trash",
    view: 16.0,
    body: r#"<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 8.5h6l.5-8.5M6.8 7v3.5M9.2 7v3.5" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Dots that are centred on the line they stand in, which those of a font are not.
static MORE: Icon = Icon {
    name: "mockaw-more",
    view: 16.0,
    body: r#"<path d="M3.5 8h.01M8 8h.01M12.5 8h.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
};

/// The button that opens a menu, which `name` says.
pub(crate) fn more(name: String, open: impl Fn(&mut Window, &mut Tx) + 'static, k: &Kit) -> El {
    IconButton::new(&MORE)
        .variant(IconButtonVariant::GhostMuted)
        .label(name)
        .on_press(open)
        .build(k)
}

/// A button that is `name`d by its tooltip and does `press`. Without `enabled` it stays in place
/// and in reach of the keyboard, and does nothing.
fn icon_button(
    glyph: &'static Icon,
    name: &str,
    enabled: bool,
    press: impl Fn(&mut Window, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    let button = IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .help(name)
        .aria_disabled(!enabled);
    let button = if enabled {
        button.on_press(press)
    } else {
        button
    };
    button.build(k)
}

/// An [`icon_button`] that sends an [`Action`].
pub(crate) fn act(
    glyph: &'static Icon,
    name: &str,
    enabled: bool,
    action: impl Fn() -> Action + 'static,
    k: &Kit,
) -> El {
    icon_button(glyph, name, enabled, send(action), k)
}
