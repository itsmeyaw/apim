//! What is in the editable fields. Each field follows the Environment, and is made anew when it comes
//! to show another item, so that the caret and the undo history stay with what is being edited.

use mockaw_core::Header;
use mockaw_server::{Body, Headers, MAX_STORED_BODY};
use rune::TextEdit;
use rune_kit::NumberFieldState;

use crate::state::{Document, EnvironmentId, HeaderList, Logs, Workspace, readable};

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

/// A body of the selected Transaction, as it is shown.
pub struct BodyField {
    /// `None` for a binary body.
    pub edit: Option<TextEdit>,
    /// Of the body once decompressed, as far as it was kept.
    pub bytes: usize,
    pub cut: bool,
    pub decompressed: bool,
    pub language: &'static str,
}

impl BodyField {
    /// `None` for no body. JSON is shown indented, as Mockoon shows it.
    fn new(body: Option<&Body>, headers: &Headers) -> Option<Self> {
        let decoded = body?.decode(MAX_STORED_BODY);
        if decoded.bytes.is_empty() {
            return None;
        }
        let content_type = headers
            .pairs()
            .find(|(name, _)| name == "content-type")
            .map_or_else(String::new, |(_, value)| value.to_ascii_lowercase());
        let language = ["json", "html", "xml", "css"]
            .into_iter()
            .find(|language| content_type.contains(language))
            .unwrap_or("text");
        let text = readable(&decoded.bytes, decoded.cut).map(|text| {
            let value = (language == "json" && !decoded.cut)
                .then(|| serde_json::from_str::<serde_json::Value>(text).ok())
                .flatten();
            let indented = value.and_then(|value| serde_json::to_string_pretty(&value).ok());
            TextEdit::new(indented.as_deref().unwrap_or(text))
        });
        Some(Self {
            edit: text,
            bytes: decoded.bytes.len(),
            cut: decoded.cut,
            decompressed: decoded.decompressed,
            language,
        })
    }
}

/// Fields of the Logs view.
#[derive(Default)]
pub struct LogFields {
    /// The id of the Transaction whose bodies these are.
    shows: Option<String>,
    pub filter: TextEdit,
    pub request_body: Option<BodyField>,
    pub response_body: Option<BodyField>,
}

#[derive(Default)]
pub struct Form {
    pub environment: EnvironmentFields,
    pub route: RouteFields,
    pub response: ResponseFields,
    pub logs: LogFields,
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
        if let Some(environment) = workspace.selected_environment() {
            self.sync_logs(&environment.logs);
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

    fn sync_logs(&mut self, logs: &Logs) {
        let fields = &mut self.logs;
        text(&mut fields.filter, &logs.filter);
        let selected = logs.selected();
        if fields.shows.as_ref() == selected.map(|row| &row.id) {
            return;
        }
        fields.shows = selected.map(|row| row.id.clone());
        let transaction = selected.map(|row| &row.transaction);
        fields.request_body =
            transaction.and_then(|t| BodyField::new(t.request_body.as_ref(), &t.request_headers));
        fields.response_body =
            transaction.and_then(|t| BodyField::new(t.response_body.as_ref(), &t.response_headers));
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
