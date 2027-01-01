//! The top of the overview: the selected Environment's name, its address and its Mock Server.

use rune::{Color, El, Icon, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Spinner};

use crate::Window;
use crate::motion;
use crate::state::{Action, OpenEnvironment, Server};
use crate::theme::{Theme, space};
use crate::views::commands::Command;
use crate::views::widgets::{copy_icon, explain, lucide, with_keys};
use crate::views::{pane_header, send};

/// The size of the icons of the Kit's buttons.
const BUTTON_ICON: f32 = 16.0;

/// The Restart button's icon, which gives way to a spinner when a restart takes long.
fn restart_icon(restarting: bool, color: Color, k: &Kit) -> El {
    let size = BUTTON_ICON;
    let shown = if restarting {
        Spinner::new()
            .size(size)
            .color(color)
            .essential(true)
            .build(k)
            .key("restarting")
            .enter_delay(motion::BUSY_AFTER)
    } else {
        rune::icon(&lucide::ROTATE_CW, size)
            .color(color)
            .key("restart-icon")
            .exit_delay(motion::BUSY_AFTER)
    };
    el().size(size, size)
        .child(shown.transition(motion::fades()))
}

/// The key of the button that starts and stops. It is one button all the time, so that it keeps the
/// focus.
const START_STOP: &str = "start-stop";

/// That button while the Mock Server is `doing` what it was pressed for. It stays as wide, so that
/// a quick start does not flicker.
fn busy(label: &str, icon: &'static Icon, variant: ButtonVariant, doing: &str, k: &Kit) -> El {
    let button = Button::new(label)
        .icon(icon)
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
            let start = button("Start", ButtonVariant::Contrast, Action::Start);
            let start = start.icon(&lucide::PLAY).build(k).key(START_STOP);
            vec![shortcut(start, "Start the Mock Server")]
        }
        // A restart only switches both off, so that nothing moves and the focus stays.
        Server::Running { .. } | Server::Restarting { .. } => {
            let restarting = matches!(environment.server, Server::Restarting { .. });
            let stale = environment.needs_restart;
            let variant = if stale {
                ButtonVariant::Warning
            } else {
                ButtonVariant::Ghost
            };
            let kit = k.clone();
            let restart = button("Restart", variant, Action::Restart)
                .leading_with(move |color| restart_icon(restarting, color, &kit))
                .aria_disabled(restarting)
                .build(k)
                .key("restart");
            let stop = button("Stop", ButtonVariant::Neutral, Action::Stop)
                .icon(&lucide::SQUARE)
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
            let variant = ButtonVariant::Contrast;
            vec![busy("Start", &lucide::PLAY, variant, "Starting", k)]
        }
        Server::Stopping => {
            let variant = ButtonVariant::Neutral;
            vec![busy("Stop", &lucide::SQUARE, variant, "Stopping", k)]
        }
    }
}

fn shortcut(button: El, words: &str) -> El {
    with_keys(button.help(words), Command::StartStop)
}

pub(super) fn view(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> El {
    let k = &theme.kit;
    let name = text(environment.name())
        .key("environment-name")
        .font(k.ty.ui_medium)
        .color(k.c.text_strong)
        .truncate()
        .help_when_truncated(environment.name());
    let address = environment.address().map(|address| {
        let words = text(address.clone())
            .key("address")
            .font(k.ty.mono)
            .color(k.c.text_muted)
            .truncate()
            .selectable(true);
        row()
            .min_w(0.0)
            .gap(space::TIGHT)
            .items_center()
            .child(words)
            .child(copy_icon(window, "Copy address", address, k).key("copy-address"))
    });
    let title = row()
        .gap(space::FIELD)
        .items_center()
        .child(name)
        .children(address);
    pane_header(title, server_buttons(environment, theme)).key("header")
}
