//! The selected Environment's name, address and server controls, and the view tabs.

use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, SegmentedControl};

use crate::Window;
use crate::state::{Action, OpenEnvironment, Server, View};
use crate::theme::Theme;
use crate::views::{environments, send};

fn server_buttons(environment: &OpenEnvironment, theme: &Theme) -> Vec<El> {
    let k = &theme.kit;
    let id = environment.id;
    let button = |label: &str, key: &str, variant, action: fn(_) -> Action| {
        Button::new(label)
            .variant(variant)
            .on_press(send(move || action(id)))
            .build(k)
            .key(key)
    };
    let busy = |label: &str| {
        Button::new(label)
            .variant(ButtonVariant::Neutral)
            .disabled(true)
            .build(k)
            .key("busy")
    };
    if environment.document().is_none() {
        return Vec::new();
    }
    match environment.server {
        Server::Stopped | Server::Failed(_) => {
            vec![button(
                "Start",
                "start",
                ButtonVariant::Contrast,
                Action::Start,
            )]
        }
        Server::Running { .. } => vec![
            button("Restart", "restart", ButtonVariant::Ghost, Action::Restart),
            button("Stop", "stop", ButtonVariant::Neutral, Action::Stop),
        ],
        Server::Starting => vec![busy("Starting…")],
        Server::Stopping => vec![busy("Stopping…")],
    }
}

fn tabs(shown: View, theme: &Theme) -> El {
    let titles = View::ALL.map(View::title);
    let selected = View::ALL.iter().position(|&view| view == shown);
    SegmentedControl::new(&titles, selected)
        .as_tabs()
        .fit()
        .label("Views of the Environment")
        .on_pick(|window: &mut Window, index, tx| {
            if let Some(&view) = View::ALL.get(index) {
                window.dispatch(Action::Show(view), tx);
            }
        })
        .build(&theme.kit)
        .key("views")
}

pub(super) fn view(environment: &OpenEnvironment, shown: View, theme: &Theme) -> El {
    let k = &theme.kit;
    let (state, color) = environments::status(environment, theme);
    let mut server = row()
        .gap(6.0)
        .items_center()
        .child(environments::dot(color));
    server = server.child(
        text(state)
            .key("server-state")
            .font(k.ty.small_medium)
            .color(k.c.text_muted),
    );
    if let Some(address) = environment.address() {
        server = server.child(
            text(address)
                .key("address")
                .font(k.ty.mono)
                .color(k.c.text_muted)
                .truncate()
                .selectable(true),
        );
    }
    let title = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(environment.name())
                .key("environment-name")
                .font(k.ty.body_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .child(server);
    let tabs = environment
        .document()
        .map(|_| row().w_full().px(12.0).pb(8.0).child(tabs(shown, theme)));
    col()
        .key("header")
        .w_full()
        .child(
            row()
                .w_full()
                .px(16.0)
                .py(10.0)
                .gap(8.0)
                .items_center()
                .child(title)
                .children(server_buttons(environment, theme)),
        )
        .children(tabs)
        .child(el().w_full().h(1.0).fill(k.c.border_base))
}
