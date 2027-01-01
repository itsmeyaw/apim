//! Passing requests that no Route answers on to another server.

use rune::{El, Side, col};

use super::headers::{WIDTH, page};
use crate::Window;
use crate::state::{Action, Document, Edit, HeaderList, Setting, View};
use crate::theme::{self, Theme, space};
use crate::views::widgets::{at, explain, explained, headers, input, labelled, toggle};
use crate::views::{muted, section};

fn setting(setting: Setting) -> Action {
    Action::Edit(Edit::Setting(setting))
}

fn unchecked_certificate(window: &Window, document: &Document, theme: &Theme) -> Option<El> {
    let environment = &document.environment;
    let settings = &window.workspace.settings;
    let verified = window
        .workspace
        .selected_environment()
        .is_some_and(|selected| selected.verifies_proxy_tls(settings));
    if verified || !is_https(environment.proxy_mode, &environment.proxy_host) {
        return None;
    }
    let turn_on = if settings.proxy_verify_tls {
        "Restart the Mock Server to turn the check on."
    } else {
        "Settings can turn the check on."
    };
    let words = format!(
        "The TLS certificate of the target is not checked, so do not send secrets over a network \
         you do not trust. {turn_on}"
    );
    let warning = muted(words, theme).key("unchecked-certificate");
    Some(warning.color(theme.kit.c.warning.fg))
}

/// Whether to proxy, where to and with which path.
fn target(window: &Window, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let environment = &document.environment;
    let about = "Requests that no Route matches go on to another server.";
    let mode = explained(
        ("Proxy Mode", about),
        "proxy-mode",
        environment.proxy_mode,
        |on| setting(Setting::ProxyMode(on)),
        theme,
    );
    let host = input(
        &window.form.environment.proxy_host,
        |window: &mut Window| Some(&mut window.form.environment.proxy_host),
        |window: &mut Window, host, tx| window.dispatch(setting(Setting::ProxyHost(host)), tx),
    )
    .label("Target URL")
    .placeholder("https://api.example.com")
    .text_style(theme::in_field(k))
    .width(None)
    .build(k)
    .key("proxy-host");
    let words = "An http or https address. Each request's path and query are added to it, less a \
                 removed path prefix.";
    // Above the field, so that it does not cover the warning under it.
    let host = at(explain(host, "input", words), "input", |input| {
        input.help_side(Side::Top)
    });
    let unchecked = unchecked_certificate(window, document, theme);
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

/// A titled list of headers, with what it is for.
fn listed(window: &Window, list: HeaderList, [title, about]: [&str; 2], theme: &Theme) -> El {
    let rows = vec![headers(window, list, &theme.kit)];
    section(title, Some(about), rows, theme).max_w(WIDTH)
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme) -> El {
    let request = ["Request headers", "Set on requests to the target."];
    let response = ["Response headers", "Set on responses from the target."];
    let parts = vec![
        target(window, document, theme),
        listed(window, HeaderList::ProxyRequest, request, theme),
        listed(window, HeaderList::ProxyResponse, response, theme),
    ];
    page(View::Proxy, "proxy", parts, theme)
}

/// Whether Proxy Mode sends to an HTTPS target. Templates are not filled in there.
fn is_https(proxy_mode: bool, target: &str) -> bool {
    let scheme = target.trim().get(..8);
    proxy_mode && scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_matters_only_for_an_https_target() {
        for target in ["https://a.test", " HTTPS://a.test"] {
            assert!(is_https(true, target), "{target}");
            assert!(!is_https(false, target), "Proxy Mode off: {target}");
        }
        for target in ["", "a.test", "HTTP://a.test", "{{getEnvVar 'TARGET'}}"] {
            assert!(!is_https(true, target), "{target}");
        }
    }
}
