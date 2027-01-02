//! A request as Templates, and later Rules, read it: query, headers, cookies and the body parsed
//! by its Content-Type, each on first use.
//!
//! Parsing gives what Mockoon's does, which uses Express, `qs`, `append-field` and `xml-js`.

mod form;
mod xml;

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};

use hyper::body::Bytes;
use hyper::header::{self, HeaderMap};
use hyper::http::request::Parts;

use crate::request::percent_decode;
use crate::template::value::{Object, Value};

/// A clone shares the head, the body and what was already parsed.
#[derive(Clone)]
pub(crate) struct RequestData {
    pub(crate) head: Arc<Parts>,
    raw: Bytes,
    peer: IpAddr,
    /// Set once the Route that answers is known.
    params: Value,
    /// The path of the WebSocket Route, for its upgrade request or a message on it.
    socket: Option<Arc<str>>,
    text: OnceLock<Arc<str>>,
    body: OnceLock<(Value, Option<String>)>,
    query: OnceLock<Value>,
    headers: OnceLock<Value>,
    cookies: OnceLock<Value>,
}

/// A header value holds one byte for each character, as Node reads it.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

impl RequestData {
    pub(crate) fn new(head: Arc<Parts>, raw: Bytes, peer: IpAddr) -> Self {
        Self {
            head,
            raw,
            peer,
            params: Value::shallow_object(Object::new()),
            socket: None,
            text: OnceLock::new(),
            body: OnceLock::new(),
            query: OnceLock::new(),
            headers: OnceLock::new(),
            cookies: OnceLock::new(),
        }
    }

    /// The upgrade request of a WebSocket Route.
    pub(crate) fn socket(head: Arc<Parts>, peer: IpAddr, route_path: &str) -> Self {
        let slash = if route_path.starts_with('/') { "" } else { "/" };
        Self {
            socket: Some(format!("{slash}{route_path}").into()),
            ..Self::new(head, Bytes::new(), peer)
        }
    }

    /// This request once more, for what outlives its answer.
    pub(crate) fn again(&self) -> Self {
        self.with_message(self.raw.clone())
    }

    /// The upgrade request of a WebSocket with a message as its body.
    pub(crate) fn with_message(&self, message: Bytes) -> Self {
        Self {
            params: self.params.clone(),
            socket: self.socket.clone(),
            ..Self::new(Arc::clone(&self.head), message, self.peer)
        }
    }

    /// Frees what was parsed. It is parsed again when it is next read.
    pub(crate) fn forget_parsed(&mut self) {
        *self = self.again();
    }

    pub(crate) fn socket_path(&self) -> Option<&str> {
        self.socket.as_deref()
    }

    pub(crate) fn is_message(&self) -> bool {
        self.socket.is_some() && !self.raw.is_empty()
    }

    /// The parameters of the Route's path.
    pub(crate) fn set_params(&mut self, params: Object) {
        self.params = Value::shallow_object(params);
    }

    pub(crate) fn params(&self) -> &Value {
        &self.params
    }

    pub(crate) fn method(&self) -> &str {
        self.head.method.as_str()
    }

    /// Mockoon believes `X-Forwarded-For` on a WebSocket, but not on an HTTP request.
    pub(crate) fn ip(&self) -> String {
        let forwarded = self.socket.as_ref();
        let forwarded = forwarded.and_then(|_| self.header("x-forwarded-for"));
        forwarded.map_or_else(|| self.peer.to_string(), |ip| ip.to_string())
    }

    /// The `hostname` Helper: the `Host` header, without its port on an HTTP request.
    pub(crate) fn hostname(&self) -> String {
        if self.socket.is_some() {
            return self.host();
        }
        self.host_name()
    }

    fn host(&self) -> String {
        let host = self.head.headers.get(header::HOST);
        host.map_or_else(String::new, |host| latin1(host.as_bytes()))
    }

    /// The `Host` header without its port.
    pub(crate) fn host_name(&self) -> String {
        let host = self.host();
        let after_address = host.find(']').filter(|_| host.starts_with('['));
        let from = after_address.map_or(0, |end| end + 1);
        match host[from..].find(':') {
            Some(colon) => host[..from + colon].to_owned(),
            None => host,
        }
    }

    pub(crate) fn headers(&self) -> &Value {
        self.headers
            .get_or_init(|| node_headers(&self.head.headers))
    }

    /// Express's `req.get`: any case, and `Referrer` is `Referer`.
    pub(crate) fn header_value(&self, name: &str) -> Value {
        let mut name = name.to_ascii_lowercase();
        if name == "referrer" {
            "referer".clone_into(&mut name);
        }
        self.headers().get(&name)
    }

    /// The text of [`RequestData::header_value`], if there is any.
    pub(crate) fn header(&self, name: &str) -> Option<Arc<str>> {
        match self.header_value(name) {
            Value::String(value) if !value.is_empty() => Some(value),
            Value::Array(values) => {
                let values = Value::Array(values).to_text(1024 * 1024);
                values.ok().map(Into::into)
            }
            _ => None,
        }
    }

    pub(crate) fn cookies(&self) -> &Value {
        self.cookies.get_or_init(|| {
            let lines = self.head.headers.get_all(header::COOKIE).iter();
            let line: Vec<String> = lines.map(|line| latin1(line.as_bytes())).collect();
            cookies(&line.join("; "))
        })
    }

    pub(crate) fn query(&self) -> &Value {
        self.query
            .get_or_init(|| query_params(self.head.uri.query().unwrap_or("")).into())
    }

    /// The body as received, to send it on.
    pub(crate) fn bytes(&self) -> Bytes {
        self.raw.clone()
    }

    /// The body as received.
    pub(crate) fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// The body as text.
    pub(crate) fn text(&self) -> Arc<str> {
        let text = self
            .text
            .get_or_init(|| String::from_utf8_lossy(&self.raw).into());
        Arc::clone(text)
    }

    /// The parsed body; undefined when its Content-Type is not one that is parsed, or it cannot
    /// be read as that.
    pub(crate) fn body(&self) -> &Value {
        &self.parsed_body().0
    }

    /// Why the body could not be parsed, if something asked for it.
    pub(crate) fn body_error(&self) -> Option<&str> {
        self.body.get().and_then(|(_, error)| error.as_deref())
    }

    fn parsed_body(&self) -> &(Value, Option<String>) {
        self.body.get_or_init(|| {
            let content_type = self.head.headers.get(header::CONTENT_TYPE);
            let content_type = content_type.map_or_else(String::new, |v| latin1(v.as_bytes()));
            if self.socket.is_some() {
                return (self.parse_message(&content_type), None);
            }
            match self.parse_body(&content_type) {
                Ok(body) => (body, None),
                Err((partly, error)) => (partly, Some(error)),
            }
        })
    }

    /// A WebSocket message as Mockoon reads it: JSON or XML if the upgrade request says so and
    /// it is, else its text.
    fn parse_message(&self, content_type: &str) -> Value {
        if self.raw.is_empty() {
            return Value::Undefined;
        }
        let structured = is_json(content_type) || is_xml(content_type);
        let parsed = structured.then(|| self.parse_body(content_type).ok());
        parsed
            .flatten()
            .unwrap_or_else(|| Value::String(self.text()))
    }

    fn parse_body(&self, content_type: &str) -> Result<Value, (Value, String)> {
        let none = |error: String| (Value::Undefined, error);
        if is_json(content_type) {
            serde_json::from_str::<serde_json::Value>(&self.text())
                .map(Value::from)
                .map_err(|error| none(error.to_string()))
        } else if content_type.contains("application/x-www-form-urlencoded") {
            Ok(form::parse(&self.text(), 10).into())
        } else if content_type.contains("multipart/form-data") {
            form::multipart(content_type, &self.raw)
        } else if is_xml(content_type) {
            xml::parse(&self.text()).map_err(none)
        } else {
            Ok(Value::Undefined)
        }
    }
}

fn is_xml(content_type: &str) -> bool {
    ["application/xml", "application/soap+xml", "text/xml"]
        .iter()
        .any(|xml| content_type.contains(xml))
}

fn is_json(content_type: &str) -> bool {
    let lower = content_type.to_ascii_lowercase();
    let suffixed = || {
        let after = lower.split_once("application/").map(|(_, after)| after);
        after.is_some_and(|after| after.contains("+json"))
    };
    content_type.contains("application/json") || suffixed()
}

/// The parameters of a query string, as Express's `extended` query parser gives them: `qs` with its
/// defaults.
pub(crate) fn query_params(query: &str) -> serde_json::Value {
    form::parse(query, 5)
}

/// What Node puts between the values of a repeated header; `None` if it keeps only the first.
pub(crate) fn separator(name: &str) -> Option<&'static str> {
    match name {
        "cookie" => Some("; "),
        "set-cookie" => Some(","),
        "age"
        | "authorization"
        | "content-length"
        | "content-type"
        | "etag"
        | "expires"
        | "from"
        | "host"
        | "if-modified-since"
        | "if-unmodified-since"
        | "last-modified"
        | "location"
        | "max-forwards"
        | "proxy-authorization"
        | "referer"
        | "retry-after"
        | "server"
        | "user-agent" => None,
        _ => Some(", "),
    }
}

/// Node's `req.headers`: lower case names, and repeated ones joined or dropped by name.
fn node_headers(headers: &HeaderMap) -> Value {
    let entries = headers.keys().map(|name| {
        let mut values = headers
            .get_all(name)
            .iter()
            .map(|value| latin1(value.as_bytes()));
        let name = name.as_str();
        let value = if name == "set-cookie" {
            Value::shallow_array(values.map(Value::string).collect())
        } else if let Some(separator) = separator(name) {
            Value::string(values.collect::<Vec<_>>().join(separator))
        } else {
            Value::string(values.next().unwrap_or_default())
        };
        (name.into(), value)
    });
    Value::shallow_object(entries.collect())
}

/// `cookie-parser`: the first of each name, decoded; a `j:` value is JSON.
fn cookies(line: &str) -> Value {
    let mut found = Object::new();
    for cookie in line.split(';') {
        let Some((name, value)) = cookie.split_once('=') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(value);
        let value = percent_decode(value).unwrap_or_else(|| value.to_owned());
        let json = value.strip_prefix("j:").and_then(|json| {
            serde_json::from_str::<serde_json::Value>(json)
                .ok()
                .map(Value::from)
        });
        let value = json.unwrap_or_else(|| Value::string(value));
        found.entry(name.into()).or_insert(value);
    }
    Value::shallow_object(found)
}
