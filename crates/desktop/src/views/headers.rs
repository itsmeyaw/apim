//! The headers every Response of the Environment gets.

use rune::{El, ScrollSpec, col};

use crate::Window;
use crate::state::HeaderList;
use crate::theme::Theme;
use crate::views::preferences::titled;
use crate::views::widgets::headers;

/// A titled list of headers, with what it is for.
pub(super) fn section(
    window: &Window,
    list: HeaderList,
    (title, about): (&str, &str),
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    col()
        .key(format!("section-{list:?}"))
        .w_full()
        .max_w(720.0)
        .gap(14.0)
        .child(titled(title, about, theme))
        .child(headers(window, list, k))
}

pub(super) fn view(window: &Window, theme: &Theme) -> El {
    let words = (
        "Environment headers",
        "Added to every response. A Response's own header of the same name wins.",
    );
    col()
        .key("environment-headers")
        .w_full()
        .h_full()
        .padding(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(section(window, HeaderList::Environment, words, theme))
}
