//! Passing requests that no Route answers on to another server.

use rune::{El, ScrollSpec, Side, col};

use super::headers::listed;
use crate::Window;
use crate::state::{Action, Document, Edit, HeaderList, Setting};
use crate::theme::{Theme, space};
use crate::views::muted;
use crate::views::widgets::{at, explain, input, labelled, toggle};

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
    let words = "An http or https address. The request keeps its own path and query after it.";
    // Above the field, so that it does not cover the warning under it.
    let host = at(explain(host, "input", words), "input", |input| {
        input.help_side(Side::Top)
    });
    let checked = window.workspace.settings.proxy_verify_tls
        || environment.proxy_host.trim_start().starts_with("http://");
    let unchecked = (!checked).then(|| {
        let words = "The TLS certificate of the target is not checked, so do not send secrets over \
                     a network you do not trust. Settings can turn the check on.";
        muted(words, theme)
            .key("unchecked-certificate")
            .color(k.c.warning.fg)
    });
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
                .children(missing)
                .children(unchecked),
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
