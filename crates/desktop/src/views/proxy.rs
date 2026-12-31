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

fn unchecked_certificate(window: &Window, document: &Document, theme: &Theme) -> Option<El> {
    let environment = &document.environment;
    let settings = &window.workspace.settings;
    let verified = window
        .workspace
        .selected_environment()
        .is_some_and(|selected| selected.verifies_proxy_tls(settings));
    if verified || !may_be_https(environment.proxy_mode, &environment.proxy_host) {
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

/// Whether Proxy Mode sends to a target that may be HTTPS. A Template can give any address.
fn may_be_https(proxy_mode: bool, target: &str) -> bool {
    let target = target.trim();
    let http = target
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"));
    proxy_mode && !target.is_empty() && (!http || target.contains("{{"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_matters_only_for_a_target_that_may_be_https() {
        for target in [
            "https://a.test",
            "HTTPS://a.test",
            "a.test",
            "{{getEnvVar 'TARGET'}}",
            "http://{{getEnvVar 'TARGET'}}",
        ] {
            assert!(may_be_https(true, target), "{target}");
            assert!(!may_be_https(false, target), "Proxy Mode off: {target}");
        }
        for target in ["", "  ", "http://a.test", "HTTP://a.test", " Http://a.test"] {
            assert!(!may_be_https(true, target), "{target}");
        }
    }
}
