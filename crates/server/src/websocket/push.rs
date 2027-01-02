//! Which Response of a WebSocket or streaming Route is next, and what it sends: one text.

use mockaw_core::{BodyType, RouteResponse, RouteType};
use tokio_tungstenite::tungstenite::Utf8Bytes;

use crate::data_bucket::body_text;
use crate::file;
use crate::handler::Shared;
use crate::request_data::RequestData;
use crate::routing::Compiled;
use crate::rules::Looked;
use crate::template::Scope;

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
    let file = chosen.body_type == BodyType::File && !chosen.file_path.is_empty();
    let content = if file {
        match file::read(shared, &chosen.file_path, request).await {
            Ok((content, _)) => String::from_utf8_lossy(&content).into_owned(),
            Err(problem) => {
                let message = format!("Error while serving the file content: {problem}");
                shared.report_route(route, message);
                let told = format!("Status: 500, File reading error! ({problem})");
                return Some(Push::Last(told.into()));
            }
        }
    } else {
        content(shared, route, chosen, request)?
    };
    // An HTTP Route does not template a Data Bucket a second time.
    let bucket = chosen.body_type == BodyType::DataBucket && !chosen.data_bucket_id.is_empty();
    let as_is = bucket && route.route().kind == RouteType::Http;
    let content = if chosen.disable_templating || as_is {
        content
    } else {
        let scope = Scope {
            request: Some(request),
            // Mockoon ignores what `status` asks for here.
            response: true,
        };
        match shared.templates.render(&content, scope).text {
            Ok(rendered) => rendered.into_owned(),
            Err(error) => {
                let message = format!("Error while serving the content: {error}");
                shared.report_route(route, message);
                return None;
            }
        }
    };
    // An empty file is sent; an empty body is not.
    (file || !content.is_empty()).then(|| Push::Message(content.into()))
}

/// The body before its Template. Mockoon renders that of a Data Bucket once more on a WebSocket
/// Route.
fn content(
    shared: &Shared,
    route: &Compiled,
    chosen: &RouteResponse,
    request: &RequestData,
) -> Option<String> {
    if chosen.body_type == BodyType::DataBucket && !chosen.data_bucket_id.is_empty() {
        let bucket = shared
            .templates
            .data_bucket(&chosen.data_bucket_id, request);
        if let Some(content) = bucket.and_then(|bucket| bucket.content()) {
            return match body_text(&content.value) {
                Ok(text) => Some(text.into_owned()),
                Err(error) => {
                    let message = format!("Error while serving the content: {error}");
                    shared.report_route(route, message);
                    None
                }
            };
        }
    }
    Some(chosen.body.clone())
}
