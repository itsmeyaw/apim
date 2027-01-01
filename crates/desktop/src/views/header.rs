//! The top of the overview: the selected Environment's name, its address and its Mock Server.

use rune::{Color, El, TextStyle, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Spinner};

use crate::Window;
use crate::motion;
use crate::state::{Action, OpenEnvironment, Server};
use crate::theme::{Theme, size, space};
use crate::views::commands::Command;
use crate::views::widgets::{beside, explain, lucide, with_keys};
use crate::views::{pane_header, send};

/// The word of the Restart button, which gives way to a spinner when a restart takes long.
fn restart_word(restarting: bool, (font, color): (TextStyle, Color), k: &Kit) -> El {
    let word = || text("Restart").font(font).color(color);
    let shown = if restarting {
        Spinner::new()
            .size(size::ICON)
            .color(color)
            .essential(true)
            .build(k)
            .key("restarting")
            .enter_delay(motion::BUSY_AFTER)
    } else {
        word().key("restart-word").exit_delay(motion::BUSY_AFTER)
    };
    let shown = row()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .child(shown.transition(motion::fades()));
    // The button stays as wide as its word.
    el().a11y_hidden().child(word().opacity(0.0)).child(shown)
}

/// The key of the button that starts and stops. It is one button all the time, so that it keeps the
/// focus.
const START_STOP: &str = "start-stop";

/// That button while the Mock Server is `doing` what it was pressed for. It stays as wide, so that
/// a quick start does not flicker.
fn busy(label: &str, variant: ButtonVariant, doing: &str, k: &Kit) -> El {
    let button = Button::new(label)
        .variant(variant)
        .aria_disabled(true)
        .build(k)
        .key(START_STOP)
        .label(format!("{doing} the Mock Server"))
        .busy(true);
    let why = format!("The Mock Server is {}.", doing.to_lowercase());
    explain(button, START_STOP, &why)
}

fn server_buttons(environment: &OpenEnvironment, theme: &Theme) -> Vec<El> {
    let k = &theme.kit;
    let id = environment.id;
    let button = |label: &str, variant, action: fn(_) -> Action| {
        Button::new(label)
            .variant(variant)
            .on_press(send(move || action(id)))
    };
    if environment.document().is_none() {
        return Vec::new();
    }
    match environment.server {
        Server::Stopped | Server::Failed(_) => {
            let start = button("Start", ButtonVariant::Submit, Action::Start);
            let start = start.build(k).key(START_STOP);
            vec![shortcut(start, "Start the Mock Server")]
        }
        // A restart only switches both off, so that nothing moves and the focus stays.
        Server::Running { .. } | Server::Restarting { .. } => {
            let restarting = matches!(environment.server, Server::Restarting { .. });
            let stale = environment.needs_restart;
            let variant = if stale {
                ButtonVariant::Submit
            } else {
                ButtonVariant::Ghost
            };
            let kit = k.clone();
            let restart = button("Restart", variant, Action::Restart)
                .label_with(move |font, color| restart_word(restarting, (font, color), &kit))
                .aria_disabled(restarting)
                .build(k)
                .key("restart");
            let stop = button("Stop", ButtonVariant::Neutral, Action::Stop)
                .aria_disabled(restarting)
                .build(k)
                .key(START_STOP);
            // The one shortcut restarts a Mock Server that needs it and stops any other.
            if restarting {
                let why = "The Mock Server is restarting.";
                vec![
                    explain(restart, "restart", why),
                    explain(stop, START_STOP, why),
                ]
            } else if stale {
                vec![shortcut(restart, "Restart to apply the changes"), stop]
            } else {
                vec![restart, shortcut(stop, "Stop the Mock Server")]
            }
        }
        Server::Starting => {
            let variant = ButtonVariant::Submit;
            vec![busy("Start", variant, "Starting", k)]
        }
        Server::Stopping => {
            let variant = ButtonVariant::Neutral;
            vec![busy("Stop", variant, "Stopping", k)]
        }
    }
}

fn shortcut(button: El, words: &str) -> El {
    with_keys(button.help(words), Command::StartStop)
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
        .label(format!("Copy address {address}"))
        .help("Copy address")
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
