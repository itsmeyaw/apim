//! Menus, which open at the pointer or under the button that was pressed.

use rune::{El, Icon, PointerPress, Tx, el, memo};
use rune_kit::{Kit, Menu, MenuItem};

use crate::state::{Action, Edit};
use crate::views::close_menu;
use crate::{Window, motion};

/// The width of a menu with short words.
const LEAST: f32 = 176.0;

/// Where a menu opens.
#[derive(Clone, Debug)]
pub(crate) enum MenuAt {
    /// Where the pointer was at a secondary press.
    Pointer(PointerPress),
    /// Under the button with this key, by whatever means that was pressed.
    Button(String),
}

/// A menu that is open.
pub(crate) struct OpenMenu<'a> {
    pub(crate) key: &'a str,
    /// What a screen reader calls it.
    pub(crate) label: &'a str,
    pub(crate) at: &'a MenuAt,
}

/// Shows a menu with its items in `groups`.
pub(crate) fn menu(
    OpenMenu { key, label, at }: OpenMenu<'_>,
    groups: Vec<Vec<MenuItem>>,
    k: &Kit,
    layer: &mut Vec<El>,
) {
    let [x, y, width, height] = match at {
        MenuAt::Pointer(p) => [p.x, p.y, 0.0, 0.0],
        MenuAt::Button(button) => memo::window_layout(button).unwrap_or_default(),
    };
    // Rune puts a menu under the element with this key, or above it and to the other side where
    // there is no room.
    let place = el()
        .key(format!("{key}-trigger"))
        .absolute(x, y)
        .size(width, height)
        .a11y_hidden();
    layer.push(place);
    let menu = Menu::new(key)
        .min_width(LEAST)
        .open(true)
        .label(label)
        .on_close(close_menu);
    let mut menu = match at {
        MenuAt::Pointer(_) => menu.gutter(0.0),
        MenuAt::Button(button) => menu.focus_return(button.clone()),
    };
    for (number, group) in groups.into_iter().enumerate() {
        if number > 0 {
            menu = menu.separator();
        }
        menu = group.into_iter().fold(menu, Menu::item);
    }
    let below = layer.len();
    menu.build_overlay(k, layer);
    motion::menus(layer, below);
}

/// An item that closes the menu and does what `run` says.
pub(crate) fn menu_item(
    label: &str,
    icon: &'static Icon,
    run: impl Fn(&mut Window, &mut Tx) + 'static,
) -> MenuItem {
    MenuItem::new(label)
        .icon(icon)
        .on_select_tx(move |window: &mut Window, tx: &mut Tx| {
            close_menu(window);
            run(window, tx);
        })
}

/// An item that closes the menu and carries out `edit`.
pub(crate) fn edit_item(label: &str, edit: Edit) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |window: &mut Window, tx: &mut Tx| {
        close_menu(window);
        window.dispatch(Action::Edit(edit.clone()), tx);
    })
}
