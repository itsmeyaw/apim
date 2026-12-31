//! Passing requests that no Route answers on to another server.

use rune::{El, ScrollSpec, col};

use super::headers::listed;
use crate::Window;
use crate::state::{Action, Document, Edit, HeaderList, Setting};
use crate::theme::{Theme, space};
use crate::views::muted;
use crate::views::widgets::{input, labelled, toggle};

fn setting(setting: Setting) -> Action {
    Action::Edit(Edit::Setting(setting))
}

/// Whether to proxy, where to and with which path.
fn target(window: &Window, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let environment = &document.environment;
    let mode = toggle(
        "Proxy the requests that no Route matches",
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
        muted("Nothing is proxied without a target URL.", theme)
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
    col()
        .w_full()
        .max_w(560.0)
        .gap(space::FIELD)
        .child(mode)
        .child(
            col()
                .w_full()
                .gap(space::TIGHT)
                .child(labelled("Target URL", host, k))
                .children(missing),
        )
        .child(prefix)
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme) -> El {
    let request = ("Request headers", "Set on requests to the target.");
    let response = ("Response headers", "Set on responses from the target.");
    col()
        .key("proxy")
        .w_full()
        .h_full()
        .padding(space::EDGE)
        .gap(space::GROUP)
        .items_start()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(target(window, document, theme))
        .child(listed(window, HeaderList::ProxyRequest, request, theme))
        .child(listed(window, HeaderList::ProxyResponse, response, theme))
}
