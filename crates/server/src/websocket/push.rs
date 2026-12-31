//! Which Response of a WebSocket Route is next, and what it sends: one text message.

use mockaw_core::{BodyType, RouteResponse};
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
        match file::read_text(shared, chosen, request).await {
            Ok(content) => content,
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
    let content = if chosen.disable_templating {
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

/// The body before its Template. Mockoon renders that of a Data Bucket once more here, unlike on
/// an HTTP Route.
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
