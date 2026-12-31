//! The switches of a Response.

use mockaw_core::{Route, RouteResponse, RouteType};
use rune::{El, col};

use super::response::response_edit;
use crate::state::ResponseField;
use crate::theme::Theme;
use crate::views::widgets::toggle;

pub(super) fn view(route: &Route, response: &RouteResponse, theme: &Theme) -> El {
    let k = &theme.kit;
    let templating = toggle(
        "Disable templating in the body and file",
        "disable-templating",
        response.disable_templating,
        |on| response_edit(ResponseField::DisableTemplating(on)),
        k,
    );
    let fallback = (route.kind != RouteType::Ws).then(|| {
        toggle(
            "Use the typed body with status 404 when the file is missing",
            "fallback-404",
            response.fallback_to_404,
            |on| response_edit(ResponseField::FallbackTo404(on)),
            k,
        )
    });
    col()
        .key("response-settings")
        .w_full()
        .gap(12.0)
        .items_start()
        .child(templating)
        .children(fallback)
}
