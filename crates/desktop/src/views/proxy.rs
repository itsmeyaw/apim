//! Passing requests that no Route answers on to another server.

use rune::{El, ScrollSpec, col};

use super::headers::section;
use crate::Window;
use crate::state::{Action, Document, Edit, HeaderList, Setting};
use crate::theme::Theme;
use crate::views::muted;
use crate::views::widgets::{input, labelled, toggle};

fn setting(setting: Setting) -> Action {
    Action::Edit(Edit::Setting(setting))
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let environment = &document.environment;
    let mode = toggle(
        "Proxy the requests that no Route answers",
        "proxy-mode",
        environment.proxy_mode,
        |on| setting(Setting::ProxyMode(on)),
        k,
    );
    let host = input(
        &window.form.environment.proxy_host,
        |window: &mut Window| Some(&mut window.form.environment.proxy_host),
        |window: &mut Window, host, tx| window.dispatch(setting(Setting::ProxyHost(host)), tx),
    )
    .label("Target URL")
    .placeholder("https://api.example.com")
    .width(None)
    .build(k)
    .key("proxy-host");
    let missing = (environment.proxy_mode && environment.proxy_host.trim().is_empty()).then(|| {
        muted("Without a target URL nothing is proxied.", theme)
            .key("no-target")
            .color(k.c.warning.fg)
    });
    let prefix = toggle(
        "Remove the path prefix before proxying",
        "proxy-remove-prefix",
        environment.proxy_remove_prefix,
        |on| setting(Setting::ProxyRemovePrefix(on)),
        k,
    );
    let request = ("Request headers", "Set on the request that is passed on.");
    let response = ("Response headers", "Set on the answer that comes back.");
    col()
        .key("proxy")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(26.0)
        .items_start()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(mode)
        .child(
            col()
                .w_full()
                .max_w(560.0)
                .gap(6.0)
                .child(labelled("Target URL", host, k))
                .children(missing),
        )
        .child(prefix)
        .child(section(window, HeaderList::ProxyRequest, request, theme))
        .child(section(window, HeaderList::ProxyResponse, response, theme))
}
