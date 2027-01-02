//! The headers every Response of the Environment gets.

use rune::{El, col};

use super::setup::page_header;
use crate::Window;
use crate::state::{HeaderList, View};
use crate::theme::{Theme, space};
use crate::views::widgets::headers;
use crate::views::{muted, scrolling};

/// The most points of width for a list of headers.
pub(super) const WIDTH: f32 = 720.0;

/// A page of Setup: its header, and its `parts`, which scroll under it.
pub(super) fn page(page: View, key: &str, parts: Vec<El>, theme: &Theme) -> El {
    let content = col()
        .key(key.to_owned())
        .w_full()
        .h(0.0)
        .grow(1.0)
        .px(space::EDGE)
        // The edge of a first field is drawn just outside it.
        .pt(space::TIGHT)
        .pb(space::GROUP)
        .gap(space::PART)
        .children(parts);
    col()
        .w_full()
        .h_full()
        .child(page_header(page, theme))
        .child(scrolling(content, &theme.kit))
}

pub(super) fn view(window: &Window, theme: &Theme) -> El {
    let words = "Added to every Response that has no header of the same name.";
    let list = col()
        .w_full()
        .max_w(WIDTH)
        .gap(space::APART)
        .child(muted(words, theme))
        .child(headers(window, HeaderList::Environment, &theme.kit));
    page(View::Headers, "environment-headers", vec![list], theme)
}
