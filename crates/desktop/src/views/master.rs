//! A list of named things with the selected one beside it, as the Data and Callbacks views are.

use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, glyphs};

use crate::Window;
use crate::state::{Action, Edit};
use crate::theme::{Theme, space};
use crate::views::widgets::{Confirm, act, at_end, confirm, lucide};
use crate::views::{ROW_PADDING, centered, column_title, detail, entry, marked, muted, send};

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
        .px(space::EDGE)
        .items_center()
        .justify_between()
        .child(column_title(master.title, theme))
        .child(
            Button::new("Add")
                .icon(&glyphs::PLUS)
                .variant(ButtonVariant::Neutral)
                .on_press(send(add))
                .build(k)
                .label(format!("Add a {}", master.one))
                .key(format!("add-{}", master.key)),
        );
    let select = master.select;
    let rows = master.items.iter().map(|item| {
        let uuid = item.uuid.to_owned();
        let title = text(item.name.to_owned());
        let lines = vec![detail(item.detail.clone(), theme).w_full()];
        let select = move || select(uuid.clone());
        let row = entry(
            item.name,
            title,
            (lines, item.detail.clone()),
            select,
            theme,
        )
        .role("listitem")
        .key(format!("{}-{}", master.key, item.uuid));
        marked(row, master.selected == Some(item.uuid), theme)
    });
    col()
        .key(master.key)
        .w(240.0)
        .h_full()
        .pt(space::FIELD)
        .gap(space::NEAR)
        .child(title)
        .child(
            col()
                .key("items")
                .role("list")
                .label(master.title)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(space::EDGE - ROW_PADDING)
                .gap(2.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows),
        )
}

/// The list, then what is `shown` of the selected one, or what to do when there is none.
pub(super) fn view(master: &Master<'_>, shown: Option<El>, empty: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let shown = shown.unwrap_or_else(|| centered().child(muted(empty, theme)));
    row()
        .w_full()
        .h_full()
        .child(list(master, theme))
        .child(el().w(1.0).h_full().fill(k.c.border_muted))
        .child(col().grow(1.0).min_w(0.0).h_full().child(shown))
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
