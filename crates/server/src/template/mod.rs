//! The Template engine: Handlebars as Mockoon uses it, with Mockoon's Helpers.
//!
//! A Template cannot take the process down: nesting, work and memory are all limited, and every
//! fault is an [`Error`].

mod fake;
mod globals;
mod helpers;
mod lexer;
mod parser;
mod render;
pub(crate) mod value;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

use mockaw_core::{Environment, Header};

pub(crate) use self::fake::Seeds;
pub(crate) use self::globals::Globals;
pub(crate) use self::helpers::object_path;
use self::parser::Template;
use self::render::Render;
use self::value::Value;
use crate::request_data::RequestData;

/// Blocks and subexpressions inside each other.
const MAX_NESTING: usize = 100;
/// Arrays and objects inside each other.
const MAX_VALUE_DEPTH: usize = 200;
/// Nodes rendered, Helpers called and loop iterations, in one Template.
const MAX_STEPS: usize = 2_000_000;
/// Bytes of one rendered Template, or of one value made while rendering it.
const MAX_OUTPUT: usize = 32 * 1024 * 1024;
/// Bytes and array elements a Template may make or look through altogether.
const MAX_WORK: usize = 256 * 1024 * 1024;

/// Why a Template could not be rendered.
#[derive(Clone, Debug)]
pub(crate) struct Error {
    message: String,
    line: Option<usize>,
}

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            line: None,
        }
    }

    fn too_large() -> Self {
        Self::new(format!(
            "the Template makes more than {} MiB of text",
            MAX_OUTPUT / (1024 * 1024)
        ))
    }

    /// Says where it happened, unless a more exact place is already known.
    fn at(mut self, line: usize) -> Self {
        self.line.get_or_insert(line);
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "{} line {line}", self.message),
            None => formatter.write_str(&self.message),
        }
    }
}

/// Settings of the Mock Server that Helpers read.
pub(crate) struct Settings {
    pub(crate) env_vars_prefix: String,
    pub(crate) public_base_url: Option<String>,
    /// The port it listens on.
    pub(crate) port: u16,
    pub(crate) globals: Arc<Globals>,
    pub(crate) seeds: Arc<Seeds>,
}

struct Bucket {
    id: String,
    name: String,
    /// As written, for Rules.
    title: String,
    source: String,
    /// Read from the request, so parsed at the first request that asks for it.
    per_request: bool,
    value: OnceLock<Value>,
}

/// The Templates of one running Environment and the state they share.
pub(crate) struct Templates {
    parsed: HashMap<String, Result<Template, Error>>,
    buckets: Vec<Bucket>,
    pub(crate) globals: Arc<Globals>,
    pub(crate) seeds: Arc<Seeds>,
    env_vars_prefix: String,
    public_base_url: Option<String>,
    endpoint_prefix: String,
    https: bool,
    pub(crate) port: u16,
}

/// What a Template can read, besides the Environment.
#[derive(Clone, Copy, Default)]
pub(crate) struct Scope<'a> {
    pub(crate) request: Option<&'a RequestData>,
    /// Whether the `status` Helper exists, as it does for a body.
    pub(crate) response: bool,
}

pub(crate) struct Rendered<'a> {
    pub(crate) text: Result<Cow<'a, str>, Error>,
    /// Set by the `status` Helper, which counts even when what follows it fails.
    pub(crate) status: Option<u16>,
}

/// The sources that will be rendered, so that each is parsed once.
fn sources(environment: &Environment) -> impl Iterator<Item = &String> {
    fn values(headers: &[Header]) -> impl Iterator<Item = &String> {
        headers.iter().map(|header| &header.value)
    }
    let responses = environment.routes.iter().flat_map(|route| &route.responses);
    let responses = responses.flat_map(move |response| {
        let body = (!response.disable_templating).then_some(&response.body);
        body.into_iter()
            .chain([&response.file_path])
            .chain(values(&response.headers))
    });
    values(&environment.headers)
        .chain(values(&environment.proxy_req_headers))
        .chain(values(&environment.proxy_res_headers))
        .chain(responses)
        .chain(environment.data.iter().map(|bucket| &bucket.value))
}

impl Templates {
    pub(crate) fn new(environment: &Environment, settings: Settings) -> Self {
        let parsed: HashMap<_, _> = sources(environment)
            .filter(|source| source.contains("{{"))
            .map(|source| (source.clone(), Template::parse(source)))
            .collect();
        let buckets = environment.data.iter().map(|bucket| Bucket {
            id: bucket.id.clone(),
            name: bucket.name.to_lowercase(),
            title: bucket.name.clone(),
            source: bucket.value.clone(),
            per_request: matches!(
                parsed.get(&bucket.value),
                Some(Ok(template)) if template.calls(&helpers::REQUEST_NAMES)
            ),
            value: OnceLock::new(),
        });
        let templates = Self {
            buckets: buckets.collect(),
            parsed,
            globals: settings.globals,
            seeds: settings.seeds,
            env_vars_prefix: settings.env_vars_prefix,
            public_base_url: settings.public_base_url,
            endpoint_prefix: environment.endpoint_prefix.clone(),
            https: environment.tls_options.enabled,
            port: settings.port,
        };
        // In order, so that a Data Bucket can read the ones before it.
        for (index, bucket) in templates.buckets.iter().enumerate() {
            if !bucket.per_request {
                let mut render = Render::new(&templates, Scope::default());
                render.visible_buckets = index;
                let value = templates.parse_bucket(bucket, &mut render);
                // Each is set once, here.
                drop(bucket.value.set(value));
            }
        }
        templates
    }

    /// A Data Bucket's content: its Template rendered and read as JSON, or else as text. A
    /// Template that fails leaves the error message.
    fn parse_bucket(&self, bucket: &Bucket, render: &mut Render<'_>) -> Value {
        match self.run(&bucket.source, render) {
            Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(json) => Value::from(json),
                Err(_not_json) => Value::string(text),
            },
            Err(error) => Value::string(error.to_string()),
        }
    }

    pub(crate) fn render<'a>(&self, source: &'a str, scope: Scope<'_>) -> Rendered<'a> {
        if !source.contains("{{") {
            return Rendered {
                text: Ok(Cow::Borrowed(source)),
                status: None,
            };
        }
        let mut render = Render::new(self, scope);
        let text = self.run(source, &mut render).map(Cow::Owned);
        Rendered {
            text,
            status: render.status,
        }
    }

    fn run(&self, source: &str, render: &mut Render<'_>) -> Result<String, Error> {
        match self.parsed.get(source) {
            Some(Ok(template)) => render.program(&template.0),
            Some(Err(error)) => Err(error.clone()),
            // A file, or a setting that is not kept parsed.
            None => render.program(&Template::parse(source)?.0),
        }
    }
}
