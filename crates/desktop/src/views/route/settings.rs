//! The switches of a Response, and the streaming of an HTTP Route.

use mockaw_core::{Route, RouteResponse, RouteType};
use rune::{El, col};

use super::response::response_edit;
use super::streaming;
use crate::Window;
use crate::state::ResponseField;
use crate::theme::{Theme, space};
use crate::views::widgets::{explain, labelled, toggle};

pub(super) fn view(
    window: &Window,
    route: &Route,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let templating = toggle(
        "Disable templating in the body and file",
        "disable-templating",
        response.disable_templating,
        |on| response_edit(ResponseField::DisableTemplating(on)),
        k,
    );
    let words =
        "When on, Templates such as {{body}} in the inline body or the file are sent as written.";
    let templating = explain(templating, "disable-templating", words);
    let fallback = (route.kind != RouteType::Ws).then(|| {
        toggle(
            "Send the inline body with status 404 when the file is missing",
            "fallback-404",
            response.fallback_to_404,
            |on| response_edit(ResponseField::FallbackTo404(on)),
            k,
        )
    });
    let streaming = (route.kind == RouteType::Http).then(|| {
        let controls = streaming(window, route, theme, layer);
        labelled("Streaming of this Route", controls, k).key("route-streaming")
    });
    col()
        .key("response-settings")
        .w_full()
        .gap(space::FIELD)
        .items_start()
        .child(templating)
        .children(fallback)
        .children(streaming)
}
