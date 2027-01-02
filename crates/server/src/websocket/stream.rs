//! HTTP streaming Routes: an HTTP Route with a `streamingMode`. Its Response gives the status and
//! headers, and then chunks of the body follow as messages of a WebSocket Route would. Mockoon has
//! no such Route.

use std::sync::Arc;

use futures_util::{StreamExt as _, stream};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Bytes, Frame};
use mockaw_core::Route;
use tokio::sync::{mpsc, watch};

use super::push::{self, Push};
use super::session::{Source, Unasked, stopped};
use crate::handler::Shared;
use crate::request_data::RequestData;
use crate::response::BoxError;
use crate::routing::Compiled;
use crate::server::Live;

/// The body of the answer to `request`. One task makes it, until the client is gone.
pub(crate) fn body(
    live: &Arc<Live>,
    route: &Compiled,
    request: &RequestData,
) -> BoxBody<Bytes, BoxError> {
    // One chunk: a client that does not read stops more from being made.
    let (sender, mut receiver) = mpsc::channel(1);
    let streaming = Streaming {
        changed: live.follow(),
        source: Source::new(live, route.route(), || request.again()),
        live: Arc::clone(live),
        route: Arc::clone(route.route()),
        request: request.again(),
        number: 1,
    };
    tokio::spawn(streaming.run(sender));
    let chunks = stream::poll_fn(move |context| receiver.poll_recv(context));
    BodyExt::boxed(StreamBody::new(
        chunks.map(|chunk| Ok::<_, BoxError>(Frame::data(chunk))),
    ))
}

struct Streaming {
    live: Arc<Live>,
    route: Arc<Route>,
    /// Kept for the Templates and Rules of each chunk.
    request: RequestData,
    source: Source,
    changed: watch::Receiver<Arc<Shared>>,
    /// The number of the next chunk of a `UNICAST` Route, as Rules count them.
    number: u64,
}

impl Streaming {
    /// Ends the body when the Mock Server stops or the Route changes, and ends with it.
    async fn run(mut self, sender: mpsc::Sender<Bytes>) {
        let mut stopping = self.live.stopping.clone();
        loop {
            // Checked each time, so that no change is missed.
            let shared = self.live.current();
            let Some(route) = shared.routes.unchanged(&self.route) else {
                return;
            };
            let unasked = tokio::select! {
                () = sender.closed() => return,
                () = stopped(&mut stopping) => return,
                Ok(()) = self.changed.changed() => continue,
                unasked = self.source.next() => unasked,
            };
            let push = match unasked {
                Unasked::Tick => push::next(&shared, route, &self.request, &mut self.number).await,
                Unasked::Broadcast(push) => Some(push),
            };
            let (text, last) = match push {
                Some(Push::Message(text)) => (text, false),
                Some(Push::Last(text)) => (text, true),
                None => continue,
            };
            // An empty chunk would end the body.
            if !text.is_empty() {
                tokio::select! {
                    sent = sender.send(text.into()) => if sent.is_err() { return },
                    () = stopped(&mut stopping) => return,
                }
            }
            if last {
                return;
            }
        }
    }
}
