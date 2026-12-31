//! A list of named things with the selected one beside it, as the Data and Callbacks views are.

use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ListRow, glyphs};

use crate::Window;
use crate::state::{Action, Edit};
use crate::theme::Theme;
use crate::views::widgets::{Confirm, act, confirm};
use crate::views::{centered, muted, send};

pub(super) struct Item<'a> {
    pub(super) uuid: &'a str,
    pub(super) name: &'a str,
    pub(super) detail: String,
}

pub(super) struct Master<'a> {
    /// The key of the list, and the words for one of its things.
    pub(super) key: &'static str,
    pub(super) title: &'static str,
    pub(super) one: &'static str,
    pub(super) items: Vec<Item<'a>>,
    pub(super) selected: Option<&'a str>,
    pub(super) select: fn(String) -> Action,
    pub(super) add: fn() -> Action,
}

fn list(master: &Master<'_>, theme: &Theme) -> El {
    let k = &theme.kit;
    let add = master.add;
    let title = row()
        .w_full()
        .px(14.0)
        .py(8.0)
        .items_center()
        .justify_between()
        .child(
            text(master.title)
                .font(k.ty.small_medium)
                .color(k.c.text_muted),
        )
        .child(
            Button::new("Add")
                .variant(ButtonVariant::Neutral)
                .on_press(send(add))
                .build(k)
                .label(format!("Add a {}", master.one))
                .key(format!("add-{}", master.key)),
        );
    let select = master.select;
    let rows = master.items.iter().map(|item| {
        let uuid = item.uuid.to_owned();
        ListRow::new(item.name.to_owned())
            .description(item.detail.clone())
            .selected(master.selected == Some(item.uuid))
            .on_press(send(move || select(uuid.clone())))
            .build(k)
            .key(format!("{}-{}", master.key, item.uuid))
    });
    col()
        .key(master.key)
        .w(240.0)
        .h_full()
        .gap(4.0)
        .child(title)
        .child(
            col()
                .key("items")
                .role("list")
                .label(master.title)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(6.0)
                .gap(2.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows),
        )
}

/// The list, then `detail` of the selected one, or what to do when there is none.
pub(super) fn view(master: &Master<'_>, detail: Option<El>, empty: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let detail = detail.unwrap_or_else(|| centered().child(muted(empty, theme)));
    row()
        .w_full()
        .h_full()
        .child(list(master, theme))
        .child(el().w(1.0).h_full().fill(k.c.border_muted))
        .child(col().grow(1.0).min_w(0.0).h_full().child(detail))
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
    let up = act(&glyphs::CHEVRON_UP, &up, index > 0, move_to(false), k);
    let down = format!("Move {one} down");
    let can_down = index + 1 < count;
    let down = act(&glyphs::CHEVRON_DOWN, &down, can_down, move_to(true), k);
    let copy = format!("Duplicate {one}");
    let copy = act(
        &glyphs::COPY,
        &copy,
        true,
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
