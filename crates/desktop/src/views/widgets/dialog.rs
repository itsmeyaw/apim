//! What all dialogs have in common.

use rune::{Color, El, text};
use rune_kit::{Dialog, IconButtonVariant, Kit};

use super::at;
use crate::theme::{self, Theme, size, space};

/// The widths of a dialog: for a question, and for one with fields or a list of short lines.
pub(crate) const NARROW: f32 = 440.0;
pub(crate) const WIDE: f32 = 520.0;
/// For lists of longer lines, such as paths.
pub(crate) const WIDER: f32 = 560.0;

/// Puts `dialog` in `layer`, as high as what it holds.
pub(crate) fn dialog(dialog: Dialog, theme: &Theme, layer: &mut Vec<El>) {
    let below = layer.len();
    dialog
        .fit()
        // Clear of the window buttons of macOS, which are in the strip.
        .layer_margin(size::STRIP)
        .close_variant(IconButtonVariant::GhostMuted)
        .build(&theme.dialog(), layer);
    for over in layer.drain(below..).collect::<Vec<_>>() {
        // What is above the buttons has space under it already.
        layer.push(at(over, "footer", |footer| footer.pt(0.0)));
    }
}

/// A `dialog` that asks before something is lost. It has no button to close it, as its first
/// choice does that.
pub(crate) fn question(question: Dialog, theme: &Theme, layer: &mut Vec<El>) {
    let question = question
        .role("alertdialog")
        .close_button(false)
        .width(NARROW);
    dialog(question, theme, layer);
}

/// A row in a dialog that can be pressed as a whole. Its words start where those above it do, in a
/// list made by [`crate::views::scrolling_rows`].
pub(crate) fn pressable(row: El, k: &Kit) -> El {
    k.interactive(k.focus_ring(row.px(space::NEAR).radius(k.radius.md), 2.0, -2.0))
}

/// The method of a Route and its path, in columns.
pub(crate) fn route_words(method: &str, color: Color, path: El, k: &Kit) -> [El; 2] {
    /// As wide as the longest method.
    const METHOD: f32 = 64.0;
    let method = text(method.to_owned())
        .font(theme::naming(k))
        .color(color)
        .w(METHOD);
    let path = path.font(k.ty.mono).color(k.c.text_base).truncate();
    [method, path]
}
