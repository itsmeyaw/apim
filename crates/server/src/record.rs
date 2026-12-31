//! Keeping a Transaction once both its bodies are known, without holding up a streamed one.

use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Instant, SystemTime};

use http_body_util::BodyExt as _;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header;

use crate::events::Event;
use crate::handler::Shared;
use crate::response::{Response, Streamed};
use crate::server::Live;
use crate::transaction::{self, MAX_STORED_BODY, Transaction};

/// The start of a body, as much as a Transaction keeps and one byte more.
#[derive(Default)]
pub(crate) struct Copied {
    bytes: Vec<u8>,
    /// How much passed, kept or not.
    length: usize,
    /// The body was read to its end.
    complete: bool,
}

pub(crate) type Copy = Arc<Mutex<Copied>>;

impl Copied {
    fn add(&mut self, data: &[u8]) {
        self.length += data.len();
        let room = (MAX_STORED_BODY + 1).saturating_sub(self.bytes.len());
        self.bytes.extend_from_slice(&data[..data.len().min(room)]);
    }

    /// The copy of a body that was read at once. It is a copy, so that the connection's read
    /// buffer is not kept with the Transaction.
    pub(crate) fn whole(body: &[u8]) -> Copy {
        let mut copied = Self {
            complete: true,
            ..Self::default()
        };
        copied.add(body);
        Arc::new(Mutex::new(copied))
    }

    fn body(copy: &Copy, encoding: Option<header::HeaderValue>) -> transaction::Body {
        let mut copied = lock(copy);
        let bytes = Bytes::from(std::mem::take(&mut copied.bytes));
        let length = copied.complete.then_some(copied.length);
        transaction::Body::new(bytes, length, encoding)
    }
}

fn lock(copy: &Copy) -> MutexGuard<'_, Copied> {
    // Appending bytes cannot leave the copy half changed.
    copy.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A body that copies what passes through it, and says when it is over: at its end, or when it is
/// dropped before that.
pub(crate) struct Tee<B> {
    body: B,
    copy: Copy,
    over: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl<B: Body> Tee<B> {
    pub(crate) fn new(body: B) -> (Self, Copy) {
        let copy = Copy::default();
        let tee = Self {
            body,
            copy: Arc::clone(&copy),
            over: None,
        };
        (tee, copy)
    }

    /// Notes an end that is already there, as nothing may ask for another frame.
    fn check_end(&mut self) {
        if self.body.is_end_stream() {
            lock(&self.copy).complete = true;
            self.finish();
        }
    }
}

impl<B> Tee<B> {
    fn finish(&mut self) {
        if let Some(over) = self.over.take() {
            over();
        }
    }
}

impl<B: Body<Data = Bytes> + Unpin> Body for Tee<B> {
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let polled = Pin::new(&mut self.body).poll_frame(context);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    lock(&self.copy).add(data);
                }
                self.check_end();
            }
            Poll::Ready(None) => {
                lock(&self.copy).complete = true;
                self.finish();
            }
            Poll::Ready(Some(Err(_))) | Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl<B> Drop for Tee<B> {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Keeps the Transaction and tells the owner: now, or for a streamed answer when it is over.
pub(crate) fn record(
    live: Arc<Live>,
    shared: Arc<Shared>,
    mut transaction: Transaction,
    sent: Option<Copy>,
    response: Response,
) -> Response {
    let made_while_sent = response.extensions().get::<Streamed>().is_some();
    let streamed = (transaction.proxied || made_while_sent) && transaction.response_body.is_none();
    let encoding = response.headers().get(header::CONTENT_ENCODING).cloned();
    let answered = Instant::now();
    let keep = move |received: Option<Copy>| {
        transaction.request_body = sent.map(|sent| Copied::body(&sent, None));
        if let Some(received) = received {
            transaction.response_body = Some(Copied::body(&received, encoding));
        }
        transaction.time = SystemTime::now();
        transaction.duration += answered.elapsed();
        let transaction = Arc::new(transaction);
        // A reset gives new global variables: what a request from before it did is not kept.
        live.transactions.push_if(Arc::clone(&transaction), || {
            Arc::ptr_eq(&shared.templates.globals, &live.current().templates.globals)
        });
        shared.report(Event::Transaction(transaction));
    };
    if !streamed {
        keep(None);
        return response;
    }
    let (parts, body) = response.into_parts();
    let (mut body, received) = Tee::new(body);
    body.over = Some(Box::new(move || keep(Some(received))));
    body.check_end();
    Response::from_parts(parts, body.boxed())
}
