//! The headers every Response of the Environment gets.

use rune::{El, ScrollSpec, col};

use crate::Window;
use crate::state::HeaderList;
use crate::theme::{Theme, space};
use crate::views::section;
use crate::views::widgets::headers;

/// A titled list of headers, with what it is for.
pub(super) fn listed(
    window: &Window,
    list: HeaderList,
    (title, about): (&str, &str),
    theme: &Theme,
) -> El {
    let rows = vec![headers(window, list, &theme.kit)];
    section(title, Some(about), rows, theme)
        .key(format!("section-{list:?}"))
        .max_w(720.0)
}

pub(super) fn view(window: &Window, theme: &Theme) -> El {
    let words = (
        "Environment headers",
        "Added to every response, unless the Response has a header of the same name.",
    );
    col()
        .key("environment-headers")
        .w_full()
        .h_full()
        .padding(space::EDGE)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(listed(window, HeaderList::Environment, words, theme))
}
