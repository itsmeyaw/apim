//! The Environment's own settings: its name and where its Mock Server listens.

use rune::{El, ScrollSpec, Tx, col};

use crate::Window;
use crate::state::{Action, Edit, Setting};
use crate::theme::Theme;
use crate::views::widgets::{Number, input, labelled, number};

fn setting(window: &mut Window, setting: Setting, tx: &mut Tx) {
    window.dispatch(Action::Edit(Edit::Setting(setting)), tx);
}

pub(super) fn view(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let fields = &window.form.environment;
    let name = input(
        &fields.name,
        |window: &mut Window| Some(&mut window.form.environment.name),
        |window: &mut Window, name, tx| setting(window, Setting::Name(name), tx),
    )
    .label("Name")
    .width(None)
    .build(k)
    .key("name");
    let hostname = input(
        &fields.hostname,
        |window: &mut Window| Some(&mut window.form.environment.hostname),
        |window: &mut Window, host, tx| setting(window, Setting::Hostname(host), tx),
    )
    .label("Host")
    .placeholder("All interfaces")
    .width(None)
    .build(k)
    .key("hostname");
    let port = Number {
        label: "Port",
        key: "port",
        state: &fields.port,
        limits: (0, u16::MAX.into()),
        lens: |window| &mut window.form.environment.port,
        edit: |port| Edit::Setting(Setting::Port(u16::try_from(port).unwrap_or(u16::MAX))),
    };
    col()
        .key("settings")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().max_w(480.0).child(labelled("Name", name, k)))
        .child(
            col()
                .w_full()
                .max_w(480.0)
                .child(labelled("Host", hostname, k)),
        )
        .child(number(&port, k))
}
