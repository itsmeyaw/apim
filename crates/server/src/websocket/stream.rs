//! HTTP streaming Routes: an HTTP Route with a `streamingMode`. Its Response gives the status and
//! headers, and then chunks of the body follow as messages of a WebSocket Route would. Mockoon has
//! no such Route.

use std::sync::Arc;

use futures_util::{StreamExt as _, stream};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Bytes, Frame};
use tokio::sync::mpsc;

use super::follow::{Ended, Follow, Source};
use super::push::Push;
use crate::request_data::RequestData;
use crate::response::BoxError;
use crate::routing::Compiled;
use crate::server::Live;

/// The body of the answer to `request`. One task makes it, until the client is gone. It is empty
/// if the Route has changed since the request came.
pub(crate) fn body(
    live: &Arc<Live>,
    route: &Compiled,
    request: &RequestData,
) -> BoxBody<Bytes, BoxError> {
    // One chunk: a client that does not read stops more from being made.
    let (sender, mut receiver) = mpsc::channel(1);
    let follow = Follow::new(live, route.route(), request.again());
    if let Ok(source) = follow.listen() {
        tokio::spawn(run(follow, source, sender));
    }
    let chunks = stream::poll_fn(move |context| receiver.poll_recv(context));
    BodyExt::boxed(StreamBody::new(
        chunks.map(|chunk| Ok::<_, BoxError>(Frame::data(chunk))),
    ))
}

/// Ends the body when the Mock Server stops or the Route changes, and ends with it.
async fn run(
    mut follow: Follow,
    mut source: Source,
    sender: mpsc::Sender<Bytes>,
) -> Result<(), Ended> {
    loop {
        let unasked = tokio::select! {
            () = sender.closed() => return Ok(()),
            unasked = follow.unasked(&mut source) => unasked?,
        };
        let (text, last) = match follow.push(unasked).await? {
            Some(Push::Message(text)) => (text, false),
            Some(Push::Last(text)) => (text, true),
            None => continue,
        };
        // An empty chunk would end the body.
        if !text.is_empty() {
            tokio::select! {
                sent = sender.send(text.into()) => if sent.is_err() { return Ok(()) },
                () = follow.stopped() => return Ok(()),
            }
        }
        if last {
            return Ok(());
        }
    }
}
