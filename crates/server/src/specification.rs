//! Where `OpenAPI` specifications are read from: paths and URLs, and what their `$ref`s name.

use std::path::Path;

use mockaw_core::openapi::{self, Document};
use tokio::runtime::Handle;

use crate::client::{fetch_text, resolve_url};

/// Whether `name` is a URL to read over HTTP, not a path.
pub fn is_url(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Loads what the `$ref`s of `specification` name: over HTTP for URLs and for anything referred
/// to from a URL, otherwise from the specification's folder.
///
/// Call it on a tokio runtime, and use what it returns on a thread that may wait for that runtime.
pub fn reference_loader(
    specification: &str,
) -> impl FnMut(Option<&str>, &str) -> Result<Document, String> + Send + use<> {
    let mut files = openapi::file_loader(Path::new(specification));
    let url = is_url(specification).then(|| specification.to_owned());
    let runtime = Handle::current();
    move |from, reference| {
        let base = from.or(url.as_deref()).filter(|base| is_url(base));
        let target = match base {
            Some(base) => resolve_url(base, reference).ok_or_else(|| "not a URL".to_owned())?,
            None if is_url(reference) => reference.to_owned(),
            None => return files(from, reference),
        };
        let content = runtime.block_on(fetch_text(&target, None));
        Ok(Document {
            content: content.map_err(|error| error.to_string())?,
            location: target,
        })
    }
}
