//! A button that acts on its second press, as Mockoon asks before deleting.

use rune::{El, Icon, Tx};
use rune_kit::{Button, ButtonVariant, Kit, MenuItem};

use super::{act, in_row, lucide, with_icon};
use crate::Window;
use crate::state::Action;
use crate::views::send;

pub(crate) struct Confirm<'a> {
    /// Tells this button from the others.
    pub(crate) key: String,
    /// The words on the button and an icon beside them, or none for a bin.
    pub(crate) label: Option<(&'a str, Option<&'static Icon>)>,
    /// What a screen reader calls it.
    pub(crate) name: &'a str,
}

pub(crate) fn confirm(
    window: &Window,
    Confirm { key, label, name }: Confirm<'_>,
    action: impl Fn() -> Action + 'static,
    k: &Kit,
) -> El {
    let arm = key.clone();
    let arm = move || Action::Arm(arm.clone());
    let button = if window.workspace.armed(&key) {
        let (words, icon) = label.map_or_else(
            || ("Confirm".to_owned(), None),
            |(label, icon)| (format!("Confirm: {label}"), icon),
        );
        with_icon(Button::new(words), icon)
            .variant(ButtonVariant::Danger)
            .on_press(send(action))
            .build(k)
            .label(format!("Confirm: {name}"))
    } else if let Some((label, icon)) = label {
        with_icon(Button::new(label), icon)
            .variant(ButtonVariant::Neutral)
            .on_press(send(arm))
            .build(k)
            .label(name.to_owned())
    } else {
        return in_row(act(&lucide::TRASH_2, name, None, arm, k), &key);
    };
    button.key(key)
}

/// The deletion in a menu: the first choice arms it under `key`, and the second is `confirmed`.
pub(crate) fn delete_choice(
    window: &Window,
    key: String,
    confirmed: impl FnOnce(&str) -> MenuItem,
) -> MenuItem {
    let item = if window.workspace.armed(&key) {
        confirmed("Confirm delete")
    } else {
        MenuItem::new("Delete").close_on_select(false).on_select_tx(
            move |window: &mut Window, tx: &mut Tx| {
                window.dispatch(Action::Arm(key.clone()), tx);
            },
        )
    };
    item.icon(&lucide::TRASH_2).danger(true)
}
