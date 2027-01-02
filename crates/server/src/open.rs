//! Opening an Environment File or an `OpenAPI` specification, from a path or a URL. Nothing is
//! printed here: who opens one decides what becomes of what was learned.

use std::fs;
use std::path::Path;
use std::time::Instant;

use mockaw_core::openapi::{self, ImportError, LoadReference, is_specification};
use mockaw_core::{
    Environment, Explained, OpenError, Opened, read_real_file, read_real_file_anyway,
};

use crate::client::fetch_text;
use crate::specification::{MAX_BYTES, is_url, reference_loader};

/// An Environment, and what was learned while it was opened.
#[derive(Debug)]
pub struct OpenedFile {
    pub environment: Environment,
    /// Whether it was imported from a specification, and is no Environment File.
    pub specification: bool,
    /// What was read, as it was.
    pub text: String,
    /// What the import left out of a specification, one line for each kind.
    pub left_out: Vec<String>,
    /// What was replaced in an Environment File.
    pub repairs: Vec<Explained>,
}

impl OpenedFile {
    /// Opens an Environment File that may lack a version, see [`Environment::parse_or_repair`].
    pub fn repair(text: String) -> Result<Self, OpenError> {
        let opened = Environment::parse_or_repair(&text)?;
        Ok(Self::environment_file(opened, text))
    }

    fn environment_file(opened: Opened, text: String) -> Self {
        Self {
            environment: opened.environment,
            specification: false,
            text,
            left_out: Vec::new(),
            repairs: opened.explained,
        }
    }
}

/// Why nothing was opened. What it says is meant for one who asked for a specification.
#[derive(Debug, thiserror::Error)]
pub enum OpenFailure {
    #[error("{0}")]
    Unreadable(String),
    /// It can be opened neither as a specification nor as an Environment File.
    #[error("{specification}")]
    Neither {
        text: String,
        specification: ImportError,
        environment: OpenError,
    },
}

/// What becomes of the `$ref`s of a specification that name other documents.
#[derive(Clone, Copy, Debug)]
pub enum References {
    Ignored,
    Followed,
    /// Followed for someone who set the folders that may be read: to nothing of more than so many
    /// bytes, and to no file that cannot be told to be in them.
    FollowedUpTo(usize),
}

/// The text at a path or a URL, to which `token` is sent as a bearer token.
pub async fn read_text(from: &str, token: Option<&str>) -> Result<String, String> {
    if is_url(from) {
        let fetched = fetch_text(from, token).await;
        fetched.map_err(|error| error.to_string())
    } else if from.to_ascii_lowercase().starts_with("cloud://") {
        Err("Cloud URLs are no longer supported. Use a local file or an HTTP(S) URL.".to_owned())
    } else {
        fs::read_to_string(from).map_err(|error| error.to_string())
    }
}

/// `path` with the links and `..` of its folder followed. If the file is a link itself, references
/// still start from where that is.
fn in_real_folder(path: &str) -> Option<String> {
    let path = Path::new(path);
    let folder = path.parent()?;
    let folder = Path::new(".").join(folder);
    let real = fs::canonicalize(folder).ok()?.join(path.file_name()?);
    real.to_str().map(str::to_owned)
}

/// Opens what is at a path or a URL, see [`read_text`] and [`open_text`].
pub async fn open(
    from: &str,
    token: Option<&str>,
    references: References,
) -> Result<OpenedFile, OpenFailure> {
    let started = Instant::now();
    let text = read_text(from, token).await;
    let real = (!is_url(from)).then(|| in_real_folder(from)).flatten();
    parse(
        real.as_deref().unwrap_or(from),
        text.map_err(OpenFailure::Unreadable)?,
        references,
        started,
    )
}

/// Opens `text`, which was read from `from`: a URL, or a path with links and `..` followed, which
/// is not done again, as the path may lead elsewhere since it was checked.
///
/// Call it on a tokio runtime, from a thread that may wait: the import reads what a specification
/// refers to.
pub fn open_text(
    from: &str,
    text: String,
    references: References,
) -> Result<OpenedFile, OpenFailure> {
    parse(from, text, references, Instant::now())
}

/// The Environment in `text`, or `None` for a specification, which is not imported. It is told
/// from its content, in the order that [`open`] keeps to.
pub fn recognize(text: &str) -> Result<Option<Opened>, OpenError> {
    match Environment::parse(text) {
        Ok(opened) => Ok(Some(opened)),
        Err(_) if is_specification(text) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `started` is when reading `text` began, which counts against the time of an import.
fn parse(
    from: &str,
    text: String,
    references: References,
    started: Instant,
) -> Result<OpenedFile, OpenFailure> {
    // First, as it is the cheaper of the two and a specification has no version of our format.
    let environment = match Environment::parse(&text) {
        Ok(opened) => return Ok(OpenedFile::environment_file(opened, text)),
        Err(error) => error,
    };
    let load = |largest, read_file| {
        let text = text.clone();
        Some(reference_loader(from, text, started, largest, read_file))
    };
    let mut load = match references {
        References::Ignored => None,
        References::Followed => load(MAX_BYTES, read_real_file_anyway),
        References::FollowedUpTo(largest) => load(largest, read_real_file),
    };
    let load = load.as_mut().map(|load| load as &mut LoadReference<'_>);
    match openapi::import(&text, load) {
        Ok(imported) => Ok(OpenedFile {
            environment: imported.environment,
            specification: true,
            text,
            left_out: imported.warnings,
            repairs: Vec::new(),
        }),
        Err(specification) => Err(OpenFailure::Neither {
            text,
            specification,
            environment,
        }),
    }
}
