//! Where `OpenAPI` specifications are read from: paths and URLs, and what their `$ref`s name.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use http_body_util::LengthLimitError;
pub use mockaw_core::openapi::is_url;
use mockaw_core::openapi::{self, Document};
use tokio::runtime::Handle;

use crate::client::{FetchError, fetch_within, resolve_url};

/// What one import may load, the specification included. Large published specifications are some
/// tens of MiB, and split ones have some hundreds of files.
pub(crate) const MAX_BYTES: usize = 100 * 1024 * 1024;
const MAX_DOCUMENTS: usize = 1000;
const MAX_TIME: Duration = Duration::from_secs(120);

fn too_large() -> String {
    format!(
        "the import is over the limit of {} MiB",
        MAX_BYTES / 1024 / 1024
    )
}

fn too_late() -> String {
    format!(
        "the import took longer than {} s to load",
        MAX_TIME.as_secs()
    )
}

/// Loads what the `$ref`s of `specification` name: over HTTP for URLs and for anything referred
/// to from a URL, otherwise from the specification's folder.
///
/// `read` is the size of the specification and `started` when reading it began: both count against
/// the limits of the whole import. No file of more than `largest` bytes is read.
///
/// Call it on a tokio runtime, and use what it returns on a thread that may wait for that runtime.
pub fn reference_loader(
    specification: &str,
    read: usize,
    started: Instant,
    largest: usize,
) -> impl FnMut(Option<&str>, &str) -> Result<Document, String> + Send + use<> {
    let mut files = openapi::file_loader(Path::new(specification), largest);
    let url = is_url(specification).then(|| specification.to_owned());
    let runtime = Handle::current();
    let mut bytes_left = MAX_BYTES.saturating_sub(read);
    // By location, so that each counts once. Downloads are kept, so that none is made twice.
    let mut loaded: HashMap<String, Option<String>> = HashMap::new();
    move |from, reference| {
        let time_left = MAX_TIME.saturating_sub(started.elapsed());
        if time_left.is_zero() {
            return Err(too_late());
        }
        let base = from.or(url.as_deref()).filter(|base| is_url(base));
        let target = match base {
            Some(base) => Some(resolve_url(base, reference).ok_or_else(|| "not a URL".to_owned())?),
            None => is_url(reference).then(|| reference.to_owned()),
        };
        let document = match target {
            None => files(from, reference)?,
            Some(location) => {
                if let Some(Some(content)) = loaded.get(&location) {
                    let content = content.clone();
                    return Ok(Document { location, content });
                }
                let fetched = fetch_within(&location, None, bytes_left, time_left);
                let content = runtime.block_on(fetched).map_err(|error| match error {
                    FetchError::Failed(cause) if cause.is::<LengthLimitError>() => too_large(),
                    _ if started.elapsed() >= MAX_TIME => too_late(),
                    error => error.to_string(),
                })?;
                Document { location, content }
            }
        };
        if !loaded.contains_key(&document.location) {
            // The specification is one of them.
            if loaded.len() + 1 >= MAX_DOCUMENTS {
                return Err(format!(
                    "the import is over the limit of {MAX_DOCUMENTS} documents"
                ));
            }
            bytes_left = bytes_left
                .checked_sub(document.content.len())
                .ok_or_else(too_large)?;
            let kept = is_url(&document.location).then(|| document.content.clone());
            loaded.insert(document.location.clone(), kept);
        }
        Ok(document)
    }
}
