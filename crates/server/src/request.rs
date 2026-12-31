//! Reading what a client sent.

use std::borrow::Cow;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use hyper::body::{Body, Bytes, Frame, SizeHint};
use tokio::time::{Sleep, sleep, timeout};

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
    match timeout(BODY_TIMEOUT, limited(body, limit)?.collect()).await {
        Ok(Ok(collected)) => Ok(collected.to_bytes()),
        Ok(Err(error)) => Err(body_error(error)),
        Err(_elapsed) => Err(BodyError::TooSlow),
    }
}

fn limited<B: Body>(body: B, limit: u64) -> Result<Limited<B>, BodyError> {
    let limit = if limit == 0 { u64::MAX } else { limit };
    // A declared length that is too large is refused before anything is read.
    if body.size_hint().lower() > limit {
        return Err(BodyError::TooLarge);
    }
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    Ok(Limited::new(body, limit))
}

fn body_error(error: BoxError) -> BodyError {
    if error.is::<LengthLimitError>() {
        BodyError::TooLarge
    } else {
        BodyError::Broken(error)
    }
}

/// The body as it arrives, under the limits of [`read_body`]. It fails with a [`BodyError`].
pub(crate) fn streamed_body<B: Body>(body: B, limit: u64) -> Result<Streamed<B>, BodyError> {
    Ok(Streamed {
        body: limited(body, limit)?,
        late: Box::pin(sleep(BODY_TIMEOUT)),
    })
}

pub(crate) struct Streamed<B> {
    body: Limited<B>,
    late: Pin<Box<Sleep>>,
}

impl<B> Body for Streamed<B>
where
    B: Body + Unpin,
    B::Error: Into<BoxError>,
{
    type Data = B::Data;
    type Error = BodyError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<B::Data>, BodyError>>> {
        if let Poll::Ready(frame) = Pin::new(&mut self.body).poll_frame(context) {
            return Poll::Ready(frame.map(|frame| frame.map_err(body_error)));
        }
        let late = self.late.as_mut().poll(context);
        late.map(|()| Some(Err(BodyError::TooSlow)))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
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
    path.split('/').find(|segment| !decodes(segment))
}

fn decodes(segment: &str) -> bool {
    !segment.contains('%') || percent_decode(segment).is_some()
}

/// JavaScript's `decodeURIComponent`: `None` where it throws.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let hex = |byte: Option<u8>| char::from(byte?).to_digit(16);
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let (high, low) = (hex(bytes.next())?, hex(bytes.next())?);
        decoded.extend(u8::try_from(high * 16 + low));
    }
    String::from_utf8(decoded).ok()
}
