//! What the pages of a Data Bucket and a Callback share.

use rune::El;
use rune_kit::glyphs;

use crate::Window;
use crate::state::{Action, Edit};
use crate::theme::Theme;
use crate::views::widgets::{Confirm, act, at_end, confirm, lucide};
use crate::views::{centered, muted};

/// What is `shown` of the selected one, or what to do when there is none.
pub(super) fn view(shown: Option<El>, empty: &str, theme: &Theme) -> El {
    shown.unwrap_or_else(|| centered().child(muted(empty, theme)))
}

/// Move, copy and delete the selected thing.
pub(super) fn actions(
    window: &Window,
    one: &str,
    (uuid, index, count): (&str, usize, usize),
    (step, duplicate, delete): (fn(bool) -> Edit, Edit, Edit),
    theme: &Theme,
) -> [El; 4] {
    let k = &theme.kit;
    let move_to = |down| move || Action::Edit(step(down));
    let up = format!("Move {one} up");
    let off = at_end(false, index, count);
    let up = act(&glyphs::CHEVRON_UP, &up, off, move_to(false), k);
    let down = format!("Move {one} down");
    let off = at_end(true, index, count);
    let down = act(&glyphs::CHEVRON_DOWN, &down, off, move_to(true), k);
    let copy = format!("Duplicate {one}");
    let copy = act(
        &lucide::COPY_PLUS,
        &copy,
        None,
        move || Action::Edit(duplicate.clone()),
        k,
    );
    let question = Confirm {
        key: format!("delete-{uuid}"),
        label: None,
        name: &format!("Delete {one}"),
    };
    let remove = move || Action::Edit(delete.clone());
    [
        up.key("up"),
        down.key("down"),
        copy.key("duplicate"),
        confirm(window, question, remove, k),
    ]
}
