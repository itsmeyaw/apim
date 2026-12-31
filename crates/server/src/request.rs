//! Reading what a client sent.

use std::borrow::Cow;
use std::time::Duration;

use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use hyper::body::{Body, Bytes};
use tokio::time::timeout;

use crate::response::BoxError;

/// Node's limit on the time to receive a request.
const BODY_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, thiserror::Error)]
pub(crate) enum BodyError {
    #[error("Payload too large")]
    TooLarge,
    #[error("Request timeout")]
    TooSlow,
    #[error("Cannot read the request body: {0}")]
    Broken(BoxError),
}

/// The whole body, of at most `limit` bytes (0: any size).
pub(crate) async fn read_body<B>(body: B, limit: u64) -> Result<Bytes, BodyError>
where
    B: Body,
    B::Error: Into<BoxError>,
{
    let limit = if limit == 0 { u64::MAX } else { limit };
    // A declared length that is too large is refused before anything is read.
    if body.size_hint().lower() > limit {
        return Err(BodyError::TooLarge);
    }
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    match timeout(BODY_TIMEOUT, Limited::new(body, limit).collect()).await {
        Ok(Ok(collected)) => Ok(collected.to_bytes()),
        Ok(Err(error)) if error.is::<LengthLimitError>() => Err(BodyError::TooLarge),
        Ok(Err(error)) => Err(BodyError::Broken(error)),
        Err(_elapsed) => Err(BodyError::TooSlow),
    }
}

pub(crate) fn dedup_slashes(path: &str) -> Cow<'_, str> {
    if !path.contains("//") {
        return Cow::Borrowed(path);
    }
    let mut previous = None;
    let deduped = path
        .chars()
        .filter(|&c| previous.replace(c) != Some('/') || c != '/');
    Cow::Owned(deduped.collect())
}

/// The first segment that JavaScript's `decodeURIComponent` refuses: a `%` without two hex digits,
/// or bytes that are not UTF-8. Express answers such a request with an error.
pub(crate) fn undecodable_segment(path: &str) -> Option<&str> {
    path.split('/')
        .find(|segment| segment.contains('%') && percent_decode(segment).is_none())
}

/// JavaScript's `decodeURIComponent`, `None` where it throws.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let hex = |byte: Option<u8>| char::from(byte?).to_digit(16);
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let high = hex(bytes.next())?;
        decoded.extend(u8::try_from(high * 16 + hex(bytes.next())?));
    }
    String::from_utf8(decoded).ok()
}
