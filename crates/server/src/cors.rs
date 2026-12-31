//! CORS preflight requests, answered when the Environment enables CORS and no Route takes them.
//!
//! The headers are Mockoon's, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;

use hyper::{HeaderMap, StatusCode};
use mockaw_core::Header;

use crate::response::{self, Response};

const HEADERS: [(&str, &str); 3] = [
    ("Access-Control-Allow-Origin", "*"),
    (
        "Access-Control-Allow-Methods",
        "GET,POST,PUT,PATCH,DELETE,HEAD,OPTIONS",
    ),
    (
        "Access-Control-Allow-Headers",
        "Content-Type, Origin, Accept, Authorization, Content-Length, X-Requested-With",
    ),
];

/// The Environment's own headers override the CORS ones.
pub(crate) fn preflight<'a>(
    mut headers: HeaderMap,
    environment: &'a [Header],
    parse: impl FnMut(&'a str) -> Cow<'a, str>,
) -> Response {
    let cors = HEADERS.map(|(key, value)| Header {
        key: key.to_owned(),
        value: value.to_owned(),
        extra: mockaw_core::Extra::new(),
        key_order: mockaw_core::KeyOrder::default(),
    });
    response::add_headers(&mut headers, &cors, Cow::Borrowed);
    response::add_headers(&mut headers, environment, parse);
    response::empty(StatusCode::OK, headers)
}
