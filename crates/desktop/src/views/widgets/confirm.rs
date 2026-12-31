//! A button that acts on its second press, as Mockoon asks before deleting.

use rune::El;
use rune_kit::{Button, ButtonVariant, Kit};

use crate::Window;
use crate::state::Action;
use crate::views::send;

pub(crate) struct Confirm<'a> {
    /// Tells this button from the others.
    pub(crate) key: String,
    pub(crate) label: &'a str,
    /// What a screen reader calls it.
    pub(crate) name: &'a str,
}

pub(crate) fn confirm(
    window: &Window,
    Confirm { key, label, name }: Confirm<'_>,
    action: impl Fn() -> Action + 'static,
    k: &Kit,
) -> El {
    let button = if window.workspace.armed(&key) {
        Button::new(format!("Confirm: {label}"))
            .variant(ButtonVariant::Danger)
            .on_press(send(action))
            .build(k)
            .label(format!("Confirm: {name}"))
    } else {
        let arm = key.clone();
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .on_press(send(move || Action::Arm(arm.clone())))
            .build(k)
            .label(name.to_owned())
    };
    button.key(key)
}
