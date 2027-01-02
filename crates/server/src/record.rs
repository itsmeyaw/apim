//! Recording a request and its answer, from the start to the end: those a Mock Server receives and
//! the Callbacks it sends. A streamed answer is not held up.

use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Instant, SystemTime};

use http_body_util::BodyExt as _;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header::{self, HeaderValue};
use hyper::http::request::Parts;

use crate::events::Event;
use crate::handler::Shared;
use crate::response::{Answer, BINARY_BODY, Outgoing, Response, Shown};
use crate::server::Live;
use crate::transaction::{self, Headers, MAX_STORED_BODY, Matched, Transaction, new_uuid};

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
    pub(crate) fn add(&mut self, data: &[u8]) {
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

    /// The body, after all of it was added.
    pub(crate) fn end(mut self, encoding: Option<HeaderValue>) -> transaction::Body {
        self.complete = true;
        self.body(encoding)
    }

    fn body(&mut self, encoding: Option<HeaderValue>) -> transaction::Body {
        let bytes = Bytes::from(std::mem::take(&mut self.bytes));
        let length = self.complete.then_some(self.length);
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

/// What is known of a request and its answer once the answer begins.
pub(crate) struct Heads {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) query: String,
    pub(crate) request_headers: Headers,
    pub(crate) status: u16,
    pub(crate) response_headers: Headers,
    pub(crate) route: Option<Matched>,
    pub(crate) proxied: bool,
    pub(crate) callback: Option<String>,
}

/// Records one request. It is made when the request begins.
pub(crate) struct Recorder {
    pub(crate) live: Arc<Live>,
    /// What the request is answered with. For a Callback, that of the request that led to it.
    pub(crate) shared: Arc<Shared>,
    started: Instant,
}

impl Recorder {
    pub(crate) fn start(live: Arc<Live>, shared: Arc<Shared>) -> Self {
        Self {
            live,
            shared,
            started: Instant::now(),
        }
    }

    /// Records a request that was received: now, or for a streamed answer when it is over. `sent`
    /// is the copy of its body, `None` if it was refused before it was read.
    pub(crate) fn received(
        self,
        head: &Parts,
        sent: Option<Copy>,
        response: Response,
        proxied: bool,
    ) -> Outgoing {
        let (parts, answer) = response.into_parts();
        let Answer { body, shown, route } = *answer;
        let encoding = parts.headers.get(header::CONTENT_ENCODING).cloned();
        let heads = Heads {
            method: head.method.as_str().to_owned(),
            path: head.uri.path().to_owned(),
            query: head.uri.query().unwrap_or("").to_owned(),
            request_headers: Headers::new(&head.headers),
            status: parts.status.as_u16(),
            response_headers: Headers::new(&parts.headers),
            route,
            proxied,
            callback: None,
        };
        let finish = move |response_body| {
            let request_body = sent.map(|sent| lock(&sent).body(None));
            self.finish(heads, request_body, response_body);
        };
        match shown {
            Shown::Nothing => finish(None),
            Shown::Whole(bytes) => finish(Some(transaction::Body::whole(bytes, encoding))),
            Shown::File => {
                let marker = Bytes::from_static(BINARY_BODY.as_bytes());
                finish(Some(transaction::Body::whole(marker, encoding)));
            }
            Shown::AsSent => {
                let (mut body, received) = Tee::new(body);
                body.over = Some(Box::new(move || {
                    let received = lock(&received).body(encoding);
                    finish(Some(received));
                }));
                body.check_end();
                return Outgoing::from_parts(parts, body.boxed());
            }
        }
        Outgoing::from_parts(parts, body)
    }

    /// Makes the Transaction, keeps it if it is to be kept, and tells the owner.
    pub(crate) fn finish(
        self,
        heads: Heads,
        request_body: Option<transaction::Body>,
        response_body: Option<transaction::Body>,
    ) {
        let Self {
            live,
            shared,
            started,
        } = self;
        let kept = heads.callback.is_none() || live.options.keep_callbacks;
        let transaction = Arc::new(Transaction {
            uuid: new_uuid(),
            time: SystemTime::now(),
            duration: started.elapsed(),
            method: heads.method,
            path: heads.path,
            query: heads.query,
            request_headers: heads.request_headers,
            request_body,
            status: heads.status,
            response_headers: heads.response_headers,
            response_body,
            route: heads.route,
            proxied: heads.proxied,
            callback: heads.callback,
        });
        if kept {
            // A reset gives new global variables: what began before it is not kept. A purge
            // through the Admin API leaves them, and so keeps what was in flight, as Mockoon does.
            live.transactions.push_if(Arc::clone(&transaction), || {
                Arc::ptr_eq(&shared.templates.globals, &live.current().templates.globals)
            });
        }
        shared.report(Event::Transaction(transaction));
    }
}

/// An answer that no Transaction is made of.
pub(crate) fn unrecorded(response: Response) -> Outgoing {
    response.map(|answer| answer.body)
}
