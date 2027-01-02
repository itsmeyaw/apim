//! Which Response of a WebSocket or streaming Route is next, and what it sends: one text.

use mockaw_core::RouteResponse;
use tokio_tungstenite::tungstenite::Utf8Bytes;

use crate::content::{Problem, unservable};
use crate::file::FILE_ERROR;
use crate::handler::Shared;
use crate::request_data::RequestData;
use crate::routing::Compiled;
use crate::rules::Looked;

#[derive(Clone)]
pub(super) enum Push {
    Message(Utf8Bytes),
    /// The connection is closed after it.
    Last(Utf8Bytes),
}

/// What the `number`th request gets, counting it if the Route has a Response for it.
pub(super) async fn next(
    shared: &Shared,
    route: &Compiled,
    request: &RequestData,
    number: &mut u64,
) -> Option<Push> {
    let chosen = choose(shared, route, request, *number)?;
    *number += 1;
    render(shared, route, route.response(chosen)?, request).await
}

/// The place of the Response for the `number`th request, if the Route has one for it.
pub(super) fn choose(
    shared: &Shared,
    route: &Compiled,
    request: &RequestData,
    number: u64,
) -> Option<usize> {
    let report = |why: &str| {
        shared.report_route(route, format!("A Rule was not fulfilled: {why}"));
    };
    let looked = Looked {
        templates: &shared.templates,
        request,
        report: &report,
    };
    match route.pick(&looked, number) {
        Ok(chosen) => chosen.filter(|&index| route.response(index).is_some()),
        Err(error) => {
            shared.report_route(route, error);
            None
        }
    }
}

/// `None` if there is nothing to send. Problems are reported.
pub(super) async fn render(
    shared: &Shared,
    route: &Compiled,
    chosen: &RouteResponse,
    request: &RequestData,
) -> Option<Push> {
    let made = shared.contents(request);
    let (message, told) = match made.message(chosen, route.route().kind).await {
        Ok(text) => return text.map(|text| Push::Message(text.into_owned().into())),
        Err(Problem::File(problem)) => {
            let told = format!("Status: 500, File reading error! ({problem})");
            let message = format!("{FILE_ERROR}: {problem}");
            (message, Some(Push::Last(told.into())))
        }
        Err(Problem::Body(problem)) => (unservable(&problem), None),
    };
    shared.report_route(route, message);
    told
}
