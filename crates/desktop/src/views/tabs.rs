//! The views of an Environment other than its Routes.

use rune::El;

use crate::state::View;
use crate::theme::Theme;
use crate::views::{centered, muted};

pub(super) fn view(shown: View, theme: &Theme) -> El {
    let words = format!("The {} view is not available yet.", shown.title());
    centered().key("view").child(muted(words, theme))
}
