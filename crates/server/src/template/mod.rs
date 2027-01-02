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
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mockaw_core::{Environment, Header};
use tokio::sync::watch;

pub(crate) use self::fake::Seeds;
pub(crate) use self::globals::Globals;
pub(crate) use self::helpers::object_path;
use self::parser::Template;
use self::render::Render;
use self::value::Value;
use crate::data_bucket::{Bucket, Content};
use crate::request_data::RequestData;

/// Blocks and subexpressions inside each other.
const MAX_NESTING: usize = 100;
/// Arrays and objects inside each other.
pub(crate) const MAX_VALUE_DEPTH: usize = 200;
/// Nodes rendered, Helpers called and loop iterations, in one Template.
const MAX_STEPS: usize = 2_000_000;
/// Bytes of one rendered Template, or of one value made while rendering it.
const MAX_OUTPUT: usize = 32 * 1024 * 1024;
/// Bytes and array elements a Template may make or look through altogether.
const MAX_WORK: usize = 256 * 1024 * 1024;
/// How long a Template with a loop may hold its worker and the connections that wait for it. Ten
/// orders with fake names take about 30 µs, so they stay: to move costs about as much again, and
/// on one core the threads that it wakes make some requests wait for tens of milliseconds.
const WORKER_TIME: Duration = Duration::from_micros(500);
/// Bytes and values one Helper may look through on the worker. Slow ones, such as `sort`, need
/// about 200 ns for each, so that this takes them a few times [`WORKER_TIME`].
const WORKER_SIZE: usize = 8 * 1024;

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
    /// Told when a Data Bucket is rendered, or all of them again.
    pub(crate) processed: Arc<watch::Sender<()>>,
}

/// The Templates of one running Environment and the state they share.
pub(crate) struct Templates {
    parsed: HashMap<String, Result<Template, Error>>,
    pub(crate) buckets: Vec<Arc<Bucket>>,
    /// Held by what changes Data Buckets, so that one change cannot undo another made between
    /// its read and its write.
    writers: Arc<Mutex<()>>,
    processed: Arc<watch::Sender<()>>,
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

pub(crate) use helpers::NAMES as HELPER_NAMES;

/// What a Template names that is not there.
#[derive(Debug, Default)]
pub(crate) struct Unknown {
    /// Data Buckets that are read or written but not in the Environment.
    pub(crate) data_buckets: Vec<String>,
    /// Helpers that are called but do not exist, so that the call gives nothing.
    pub(crate) helpers: Vec<String>,
}

/// Whether the Template calls a Helper that reads the request being answered.
pub fn reads_request(source: &str) -> bool {
    Template::parse(source).is_ok_and(|template| template.calls(&helpers::REQUEST_NAMES))
}

/// What `source` names that is not there, with each Data Bucket given by its id and name. An error
/// if it is not a Template.
pub(crate) fn unknown_in_template(
    source: &str,
    buckets: &[(&str, &str)],
) -> Result<Unknown, String> {
    if !source.contains("{{") {
        return Ok(Unknown::default());
    }
    let template = Template::parse(source).map_err(|error| error.to_string())?;
    let mut missing = template.data_buckets();
    if !missing.is_empty() {
        let buckets: Vec<(&str, String)> = buckets
            .iter()
            .map(|&(id, name)| (id, name.to_lowercase()))
            .collect();
        missing.retain(|wanted| {
            !buckets
                .iter()
                .any(|(id, name)| helpers::named(id, name, wanted))
        });
    }
    let mut unknown = template.called();
    unknown.retain(|name| !helpers::NAMES.contains(name));
    let mut told = HashSet::new();
    unknown.retain(|name| told.insert(*name));
    Ok(Unknown {
        data_buckets: missing.iter().map(ToString::to_string).collect(),
        helpers: unknown.into_iter().map(str::to_owned).collect(),
    })
}

/// What a tag of a Template does to what is around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagRole {
    /// Writes something where it stands, as `{{name}}` does.
    Value,
    /// Opens a block.
    Open,
    Else,
    /// Closes a block.
    Close,
    Comment,
}

/// Where each tag of `source` stands, in order. An error if it is not a Template.
pub fn template_tags(source: &str) -> Result<Vec<(Range<usize>, TagRole)>, String> {
    // Also says whether the blocks match, which the pieces do not.
    Template::parse(source).map_err(|error| error.to_string())?;
    let pieces = lexer::pieces(source).map_err(|error| error.to_string())?;
    let tags = pieces.into_iter().filter_map(|piece| match piece {
        lexer::Piece::Text(_) => None,
        lexer::Piece::Tag(tag) => {
            let role = match tag.kind {
                lexer::Kind::Mustache { .. } | lexer::Kind::Raw => TagRole::Value,
                lexer::Kind::Open | lexer::Kind::OpenInverse => TagRole::Open,
                lexer::Kind::Else => TagRole::Else,
                lexer::Kind::Close => TagRole::Close,
                lexer::Kind::Comment => TagRole::Comment,
            };
            Some((tag.span, role))
        }
    });
    Ok(tags.collect())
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
    let callbacks = environment.callbacks.iter().flat_map(|callback| {
        [&callback.uri, &callback.body, &callback.file_path]
            .into_iter()
            .chain(values(&callback.headers))
    });
    values(&environment.headers)
        .chain(callbacks)
        .chain(values(&environment.proxy_req_headers))
        .chain(values(&environment.proxy_res_headers))
        .chain(responses)
        .chain(environment.data.iter().map(|bucket| &bucket.value))
}

impl Templates {
    /// Renders the Data Buckets. Those of `previous` that the Environment still describes are
    /// kept with their changes.
    pub(crate) fn new(
        environment: &Environment,
        settings: Settings,
        previous: Option<&Templates>,
    ) -> Self {
        let parsed: HashMap<_, _> = sources(environment)
            .filter(|source| source.contains("{{"))
            .map(|source| (source.clone(), Template::parse(source)))
            .collect();
        let buckets = environment.data.iter().map(|bucket| {
            let kept = previous.and_then(|old| old.buckets.iter().find(|old| old.is(bucket)));
            kept.map_or_else(
                || {
                    let per_request = matches!(
                        parsed.get(&bucket.value),
                        Some(Ok(template)) if template.calls(&helpers::REQUEST_NAMES)
                    );
                    Arc::new(Bucket::new(bucket, per_request))
                },
                Arc::clone,
            )
        });
        let templates = Self {
            buckets: buckets.collect(),
            parsed,
            writers: previous.map_or_else(Arc::default, |old| Arc::clone(&old.writers)),
            processed: settings.processed,
            globals: settings.globals,
            seeds: settings.seeds,
            env_vars_prefix: settings.env_vars_prefix,
            public_base_url: settings.public_base_url,
            endpoint_prefix: environment.endpoint_prefix.clone(),
            https: environment.tls_options.enabled,
            port: settings.port,
        };
        templates.render_buckets();
        templates
    }

    /// An index into `length` items, from the seed of the random Helpers.
    pub(crate) fn random_below(&self, length: usize) -> usize {
        self.seeds.next_rng().below(length)
    }

    /// Renders those that do not read the request, in order, so that a Data Bucket can read the
    /// ones before it.
    fn render_buckets(&self) {
        for (index, bucket) in self.buckets.iter().enumerate() {
            if !bucket.per_request && bucket.content().is_none() {
                let mut render = Render::new(self, Scope::default());
                render.visible_buckets = index;
                bucket.fill(self.parse_bucket(bucket, &mut render));
            }
        }
    }

    /// A Data Bucket's content: its Template rendered and read as JSON, or else as text. A
    /// Template that fails leaves the error message.
    fn parse_bucket(&self, bucket: &Bucket, render: &mut Render<'_>) -> Content {
        let rendered = match self.parsed.get(&bucket.source) {
            Some(template) => run(template, render),
            // One without a tag is its own result.
            None => Ok(bucket.source.clone()),
        };
        let text = match rendered {
            Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(json) => {
                    return Content {
                        value: Value::from(json),
                        valid_json: true,
                        highest: None,
                    };
                }
                Err(_not_json) => text,
            },
            Err(error) => error.to_string(),
        };
        Content {
            value: Value::string(text),
            valid_json: false,
            highest: None,
        }
    }

    /// Keeps other changes of Data Buckets waiting. Never held over an `await`.
    pub(crate) fn writing(&self) -> MutexGuard<'_, ()> {
        crate::lock_off_worker(&self.writers)
    }

    pub(crate) fn render<'a>(&self, source: &'a str, scope: Scope<'_>) -> Rendered<'a> {
        if !source.contains("{{") {
            return Rendered {
                text: Ok(Cow::Borrowed(source)),
                status: None,
            };
        }
        let made;
        let template = if let Some(template) = self.parsed.get(source) {
            template
        } else {
            // A file, or a setting that is not kept parsed.
            made = Template::parse(source);
            &made
        };
        let mut render = Render::new(self, scope);
        // A whole Template at a time, as `{{setData 'set' 'n' '' (add (data 'n') 1)}}` needs.
        let writing = matches!(template, Ok(template) if template.writes).then(|| self.writing());
        let text = run(template, &mut render).map(Cow::Owned);
        drop(writing);
        Rendered {
            text,
            status: render.status,
        }
    }
}

fn run(template: &Result<Template, Error>, render: &mut Render<'_>) -> Result<String, Error> {
    match template {
        Ok(template) => render.template(template),
        Err(error) => Err(error.clone()),
    }
}
