//! The latency and the switches of a Response, and the streaming of an HTTP Route.

use mockaw_core::{Route, RouteResponse, RouteType};
use rune::{El, col, row};

use super::response::response_edit;
use super::{interval, streaming_mode};
use crate::Window;
use crate::state::{Edit, ResponseField};
use crate::theme::{Theme, space};
use crate::views::hint;
use crate::views::widgets::{
    Number, explain, explained, labelled, number, number_lens, select, toggle,
};

fn latency(window: &Window, route: &Route, theme: &Theme) -> El {
    let k = &theme.kit;
    let latency = Number {
        label: "Latency",
        state: &window.form.response.latency,
        limits: (0, u32::MAX),
        unit: "ms",
    };
    let lens = number_lens(|window: &mut Window| Some(&mut window.form.response.latency));
    let edit = |value| Edit::Response(ResponseField::Latency(value));
    let field = number(&latency, lens, edit, k).key("latency").w(160.0);
    // server/src/websocket/session.rs delays replies only, and a streaming Route sends none.
    let wait = match (route.kind, route.streaming_mode) {
        (RouteType::Ws, None) => "Delays the reply that this Response gives to a message.",
        (RouteType::Ws, Some(_)) => "Not used while this Route streams.",
        _ => "Delays this Response. The Environment's latency comes on top.",
    };
    labelled("Latency", explain(field, "input", wait), k)
}

/// The streaming of an HTTP Route, which seldom streams.
fn streaming(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let mode = streaming_mode(window, route, |window, choice, change| {
        select(window, choice, change, k, layer)
    });
    let controls = row()
        .key("streaming")
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(col().w(192.0).child(mode))
        .children(interval(window, route, theme).into_iter().flatten());
    let about = "For all its Responses. Mockoon ignores this on HTTP Routes.";
    col()
        .key("route-streaming")
        .w_full()
        .gap(space::TIGHT)
        .child(labelled("Streaming of this Route", controls, k))
        .child(hint(about, theme))
}

pub(super) fn view(
    window: &Window,
    route: &Route,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let templating = explained(
        (
            "Disable templating",
            "Templates in the body and file are sent as written.",
        ),
        "disable-templating",
        response.disable_templating,
        |on| response_edit(ResponseField::DisableTemplating(on)),
        theme,
    );
    let fallback = (route.kind != RouteType::Ws).then(|| {
        toggle(
            "Send the inline body with status 404 when the file is missing",
            "fallback-404",
            response.fallback_to_404,
            |on| response_edit(ResponseField::FallbackTo404(on)),
            k,
        )
    });
    let streaming = (route.kind == RouteType::Http).then(|| streaming(window, route, theme, layer));
    col()
        .key("response-settings")
        .w_full()
        .gap(space::FIELD)
        .items_start()
        .child(latency(window, route, theme))
        .child(templating)
        .children(fallback)
        .children(streaming)
}
