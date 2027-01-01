//! The rows of a header list: name and value, both free text.

use rune::{El, TextEdit, Tx, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{Confirm, Lens, confirm, input, lens, lucide};
use crate::Window;
use crate::state::{Action, Edit, HeaderChange, HeaderList};
use crate::theme::{size, space};
use crate::views::send;

/// One of the two fields of a row.
struct Cell {
    list: HeaderList,
    index: usize,
    name: &'static str,
    change: fn(usize, String) -> HeaderChange,
}

fn cell(cell: &Cell, edit: &TextEdit, lens: impl Lens, k: &Kit) -> El {
    let &Cell {
        list,
        index,
        name,
        change,
    } = cell;
    input(edit, lens, move |window: &mut Window, text, tx: &mut Tx| {
        let edit = Edit::Headers(list, change(index, text));
        window.dispatch(Action::Edit(edit), tx);
    })
    .label(format!("Header {} {}", index + 1, name.to_lowercase()))
    .placeholder(name)
    .text_style(k.ty.mono)
    .height(size::CONTROL)
    .width(None)
    .build(k)
    .key(format!("header-{list:?}-{index}-{name}"))
}

fn line(
    window: &Window,
    list: HeaderList,
    index: usize,
    (key, value): &(TextEdit, TextEdit),
    k: &Kit,
) -> El {
    let number = index + 1;
    let key_lens = lens(move |window: &mut Window| {
        let row = window.form.headers_mut(list).get_mut(index);
        row.map(|row| &mut row.0)
    });
    let value_lens = lens(move |window: &mut Window| {
        let row = window.form.headers_mut(list).get_mut(index);
        row.map(|row| &mut row.1)
    });
    let name = Cell {
        list,
        index,
        name: "Name",
        change: HeaderChange::Key,
    };
    let content = Cell {
        name: "Value",
        change: HeaderChange::Value,
        ..name
    };
    let remove = move || Action::Edit(Edit::Headers(list, HeaderChange::Remove(index)));
    let delete = Confirm {
        key: format!("delete-header-{list:?}-{index}"),
        label: None,
        name: &format!("Delete header {number}"),
    };
    let name = cell(&name, key, key_lens, k);
    let content = cell(&content, value, value_lens, k);
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        // Shares of the width, whatever is in them, so that the values start in one line.
        .child(col().w(0.0).grow(5.0).child(name))
        .child(col().w(0.0).grow(6.0).child(content))
        .child(confirm(window, delete, remove, k))
}

pub(crate) fn headers(window: &Window, list: HeaderList, k: &Kit) -> El {
    let fields = window.form.headers(list).iter().enumerate();
    let lines = fields.map(|(index, fields)| line(window, list, index, fields, k));
    let add = move || Action::Edit(Edit::Headers(list, HeaderChange::Add));
    col()
        .key(format!("headers-{list:?}"))
        .w_full()
        .gap(space::NEAR)
        .items_start()
        .children(lines)
        .child(
            Button::new("Add header")
                .icon(&lucide::PLUS)
                .control_size(ControlSize::Small)
                .variant(ButtonVariant::Neutral)
                .on_press(send(add))
                .build(k)
                .key(format!("add-header-{list:?}"))
                .mt(space::TIGHT),
        )
}
