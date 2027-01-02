//! The top of the overview: the selected Environment's name, its address and its Mock Server.

use rune::{El, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::Window;
use crate::state::{Action, OpenEnvironment, Press};
use crate::theme::{Theme, size, space};
use crate::views::commands::Command;
use crate::views::widgets::{beside, explain, lucide, with_keys, working};
use crate::views::{pane_header, send};

/// The size of the icons of the Kit's buttons.
const BUTTON_ICON: f32 = 16.0;

/// The key of the button that starts and stops. It is one button all the time, so that it keeps the
/// focus.
const START_STOP: &str = "start-stop";

fn server_buttons(environment: &OpenEnvironment, theme: &Theme) -> Vec<El> {
    let k = &theme.kit;
    let id = environment.id;
    let Some(control) = environment.control() else {
        return Vec::new();
    };
    let off = control.why_off();
    let button = |press: Press, variant| {
        Button::new(press.words())
            .variant(variant)
            .aria_disabled(off.is_some())
            .on_press(send(move || Action::Server(press.action(id))))
    };
    let explained = |button: El, key: &'static str, press: Press| {
        let button = button.key(key);
        match &off {
            Some(why) => explain(button, key, why),
            None if press == control.press => {
                with_keys(button.help(press.help()), Command::StartStop)
            }
            None => button,
        }
    };
    if !environment.server.is_up() {
        let variant = if control.press == Press::Start {
            ButtonVariant::Submit
        } else {
            ButtonVariant::Neutral
        };
        let mut only = button(control.press, variant).build(k);
        // It stays as wide while it is busy, so that a quick start does not flicker.
        if let Some(doing) = control.doing {
            let doing = format!("{} the Mock Server", doing.words());
            only = only.label(doing).busy(true);
        }
        return vec![explained(only, START_STOP, control.press)];
    }
    // A restart only switches both off, so that nothing moves and the focus stays.
    let restarting = off.is_some();
    let variant = if control.press == Press::Restart {
        ButtonVariant::Submit
    } else {
        ButtonVariant::Ghost
    };
    let kit = k.clone();
    let restart = button(Press::Restart, variant)
        .leading_with(move |color| {
            working(&lucide::ROTATE_CW, BUTTON_ICON, restarting, color, &kit)
        })
        .build(k);
    let stop = button(Press::Stop, ButtonVariant::Neutral).build(k);
    vec![
        explained(restart, "restart", Press::Restart),
        explained(stop, START_STOP, Press::Stop),
    ]
}

/// The address of the Mock Server, which copies itself.
fn address_button(window: &Window, address: &str, k: &Kit) -> El {
    let address = address.trim_end_matches('/').to_owned();
    let glyph = if window.workspace.copied(&address) {
        &lucide::CHECK
    } else {
        &lucide::COPY
    };
    let ink = k.c.text_muted;
    let words = text(address.clone())
        .key("address")
        .font(k.ty.mono)
        .color(ink)
        .group_color(k.c.text_base)
        .truncate()
        .shrink();
    row()
        .key("copy-address")
        .role("button")
        .label(format!("Copy the URL {address}"))
        .help("Copy the URL")
        .focusable(true)
        .hover_group()
        .h(size::CONTROL)
        .min_w(0.0)
        .px(space::NEAR)
        .gap(space::TIGHT)
        .items_center()
        .radius(k.radius.md)
        .hover(k.c.hover)
        .on_press(send(move || Action::Copy {
            from: address.clone(),
            text: address.clone(),
        }))
        .child(words)
        .child(beside(glyph, ink).group_color(k.c.text_base))
}

pub(super) fn view(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> El {
    let k = &theme.kit;
    let name = text(environment.name())
        .key("environment-name")
        .font(k.ty.ui_medium)
        .color(k.c.text_strong)
        .truncate()
        .help_when_truncated(environment.name());
    let address = environment
        .address()
        .map(|address| address_button(window, &address, k));
    let title = row()
        .gap(space::NEAR)
        .items_center()
        .child(name)
        .children(address);
    pane_header(title, server_buttons(environment, theme)).key("header")
}
