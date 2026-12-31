//! What is in the editable fields. Each field follows the Environment, and is made anew when it comes
//! to show another item, so that the caret and the undo history stay with what is being edited.

use mockaw_core::Header;
use rune::TextEdit;
use rune_kit::NumberFieldState;

use crate::state::{Document, EnvironmentId, HeaderList, Workspace};

/// The name and value fields of each row of a header list.
pub type HeaderFields = Vec<(TextEdit, TextEdit)>;

/// Fields of the Environment itself.
#[derive(Default)]
pub struct EnvironmentFields {
    shows: Option<EnvironmentId>,
    pub name: TextEdit,
    pub hostname: TextEdit,
    pub port: NumberFieldState,
    /// The filter of the Route list.
    pub filter: TextEdit,
    pub headers: HeaderFields,
    pub proxy_request: HeaderFields,
    pub proxy_response: HeaderFields,
}

#[derive(Default)]
pub struct RouteFields {
    shows: Option<String>,
    pub path: TextEdit,
    pub documentation: TextEdit,
    pub interval: NumberFieldState,
}

#[derive(Default)]
pub struct ResponseFields {
    shows: Option<String>,
    pub label: TextEdit,
    pub status: NumberFieldState,
    pub latency: NumberFieldState,
    pub body: TextEdit,
    pub file_path: TextEdit,
    pub crud_key: TextEdit,
    pub headers: HeaderFields,
}

#[derive(Default)]
pub struct Form {
    pub environment: EnvironmentFields,
    pub route: RouteFields,
    pub response: ResponseFields,
}

fn text(field: &mut TextEdit, value: &str) {
    if field.text != value {
        field.replace_text(value);
    }
}

fn number(field: &mut NumberFieldState, value: u64) {
    let value = f64::from(u32::try_from(value).unwrap_or(u32::MAX));
    if field.value() != Some(value) {
        field.set_value(Some(value));
    }
}

fn headers(fields: &mut HeaderFields, values: &[Header]) {
    fields.resize_with(values.len(), Default::default);
    for ((key, value), header) in fields.iter_mut().zip(values) {
        text(key, &header.key);
        text(value, &header.value);
    }
}

impl Form {
    pub(crate) fn headers_mut(&mut self, list: HeaderList) -> &mut HeaderFields {
        match list {
            HeaderList::Response => &mut self.response.headers,
            HeaderList::Environment => &mut self.environment.headers,
            HeaderList::ProxyRequest => &mut self.environment.proxy_request,
            HeaderList::ProxyResponse => &mut self.environment.proxy_response,
        }
    }

    pub(crate) fn headers(&self, list: HeaderList) -> &HeaderFields {
        match list {
            HeaderList::Response => &self.response.headers,
            HeaderList::Environment => &self.environment.headers,
            HeaderList::ProxyRequest => &self.environment.proxy_request,
            HeaderList::ProxyResponse => &self.environment.proxy_response,
        }
    }

    /// Makes the fields show the selection of `workspace`.
    pub(crate) fn sync(&mut self, workspace: &Workspace) {
        let shows = workspace.selected;
        if self.environment.shows != shows {
            *self = Self::default();
            self.environment.shows = shows;
        }
        let Some(document) = workspace.document() else {
            return;
        };
        let environment = &document.environment;
        let fields = &mut self.environment;
        text(&mut fields.name, &environment.name);
        text(&mut fields.hostname, &environment.hostname);
        number(&mut fields.port, environment.port.into());
        text(&mut fields.filter, &document.filter);
        headers(&mut fields.headers, &environment.headers);
        headers(&mut fields.proxy_request, &environment.proxy_req_headers);
        headers(&mut fields.proxy_response, &environment.proxy_res_headers);
        self.sync_route(document);
        self.sync_response(document);
    }

    fn sync_route(&mut self, document: &Document) {
        if self.route.shows != document.route {
            self.route = RouteFields {
                shows: document.route.clone(),
                ..RouteFields::default()
            };
        }
        let Some(route) = document.selected_route() else {
            return;
        };
        text(&mut self.route.path, &route.endpoint);
        text(&mut self.route.documentation, &route.documentation);
        number(&mut self.route.interval, route.streaming_interval);
    }

    fn sync_response(&mut self, document: &Document) {
        if self.response.shows != document.response {
            self.response = ResponseFields {
                shows: document.response.clone(),
                ..ResponseFields::default()
            };
        }
        let Some(response) = document.selected_response() else {
            return;
        };
        let fields = &mut self.response;
        text(&mut fields.label, &response.label);
        number(&mut fields.status, response.status_code.into());
        number(&mut fields.latency, response.latency);
        text(&mut fields.body, &response.body);
        text(&mut fields.file_path, &response.file_path);
        text(&mut fields.crud_key, &response.crud_key);
        headers(&mut fields.headers, &response.headers);
    }
}
