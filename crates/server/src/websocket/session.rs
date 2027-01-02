//! The life of one connection. It keeps no queue of messages to send: a client that does not
//! take them stops the task from making more.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::FuturesUnordered;
use futures_util::{SinkExt as _, StreamExt as _};
use hyper::body::Bytes;
use hyper::http::request::Parts;
use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use mockaw_core::{Route, StreamingMode};
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::{Error, ProtocolError};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

use super::WebSocketConnection;
use super::push::{self, Push};
use crate::events::Event;
use crate::handler::Shared;
use crate::request_data::RequestData;
use crate::routing::Compiled;
use crate::server::Live;
use crate::transaction::MAX_STORED_BODY;

/// Replies waiting for their latency, at most. Nothing more is read until one is sent.
const MAX_PENDING: usize = 64;
/// Bytes of the messages that those replies answer. Past it, too, nothing more is read, so a
/// connection holds at most this and one message.
const MAX_PENDING_BYTES: usize = 16 << 20;
/// How much is read at a time. It is kept for every connection.
const READ_BUFFER: usize = 4 * 1024;
/// How long a client has to answer a close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

type Socket = WebSocketStream<TokioIo<Upgraded>>;

/// An accepted connection, before the upgrade is done.
pub(crate) struct Session {
    upgrade: OnUpgrade,
    connected: Connected,
}

/// What a connection is made of, besides its socket.
struct Connected {
    live: Arc<Live>,
    head: Parts,
    peer: IpAddr,
    /// As it was when the client connected. A change closes the connection.
    route: Arc<Route>,
    connection: Arc<WebSocketConnection>,
}

/// How a connection ends.
struct End {
    code: u16,
    reason: String,
    then: Then,
}

enum Then {
    /// We close it.
    Close(Option<CloseFrame>),
    /// The client closed it, and is owed an answer.
    Answer,
    /// It is gone.
    Drop,
}

impl End {
    fn close(code: CloseCode) -> Self {
        let frame = CloseFrame {
            code,
            reason: Utf8Bytes::default(),
        };
        Self {
            code: code.into(),
            reason: String::new(),
            then: Then::Close(Some(frame)),
        }
    }

    fn lost() -> Self {
        Self {
            code: CloseCode::Abnormal.into(),
            reason: String::new(),
            then: Then::Drop,
        }
    }

    fn closed_by_client(frame: Option<CloseFrame>) -> Self {
        let (code, reason) = frame.map_or_else(
            || (CloseCode::Status.into(), String::new()),
            |frame| (frame.code.into(), frame.reason.as_str().to_owned()),
        );
        Self {
            code,
            reason,
            then: Then::Answer,
        }
    }
}

/// A reply that waits for the latency of its Response.
struct Reply {
    /// The Environment as it was when the message came.
    shared: Arc<Shared>,
    /// The place of the Response in the Route.
    chosen: usize,
    message: Utf8Bytes,
}

async fn later(wait: Duration, reply: Reply) -> Reply {
    sleep(wait).await;
    reply
}

/// What a connection sends without being asked.
pub(super) enum Source {
    /// Nothing: it replies to messages.
    Replies,
    Own(Interval),
    Shared(broadcast::Receiver<Push>),
}

pub(super) enum Unasked {
    Tick,
    Broadcast(Push),
}

impl Source {
    /// `request` is what a new `BROADCAST` ticker makes its messages for.
    pub(super) fn new(
        live: &Arc<Live>,
        route: &Arc<Route>,
        request: impl FnOnce() -> RequestData,
    ) -> Self {
        match route.streaming_mode {
            None => Source::Replies,
            Some(StreamingMode::Unicast) => Source::Own(ticks(route)),
            Some(StreamingMode::Broadcast) => {
                let joined = live.sockets.broadcasts.join(live, route, request);
                // A Route that has changed sends nothing more.
                joined.map_or(Source::Replies, Source::Shared)
            }
        }
    }

    /// Waits for ever when there is nothing.
    pub(super) async fn next(&mut self) -> Unasked {
        match self {
            Source::Own(ticks) => {
                ticks.tick().await;
                return Unasked::Tick;
            }
            Source::Shared(broadcast) => loop {
                match broadcast.recv().await {
                    Ok(push) => return Unasked::Broadcast(push),
                    // A client this slow misses some.
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            },
            Source::Replies => {}
        }
        std::future::pending().await
    }
}

/// Ticks of a streaming Route: Mockoon allows no interval under 10 ms. Ticks that pass while a
/// client is slow are not made up for.
pub(super) fn ticks(route: &Route) -> Interval {
    let period = Duration::from_millis(route.streaming_interval.max(10));
    let mut ticks = interval_at(Instant::now() + period, period);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticks
}

/// Over when the Mock Server stops, or is dropped.
pub(super) async fn stopped(stopping: &mut watch::Receiver<bool>) {
    // An error means that it is gone, which is stopped too.
    drop(stopping.wait_for(|&stop| stop).await);
}

/// Says why it failed, if the client broke the protocol.
fn failed(error: &Error) -> (End, Option<String>) {
    let code = match error {
        Error::Capacity(_) => CloseCode::Size,
        Error::Utf8(_) => CloseCode::Invalid,
        Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) => return (End::lost(), None),
        Error::Protocol(_) => CloseCode::Protocol,
        _ => return (End::lost(), None),
    };
    (
        End::close(code),
        Some(format!("Web socket serving error: {error}")),
    )
}

impl Session {
    pub(super) fn new(
        live: Arc<Live>,
        upgrade: OnUpgrade,
        head: Parts,
        peer: IpAddr,
        route: &Compiled,
    ) -> Self {
        let connection = Arc::new(WebSocketConnection::new(&head, route.route()));
        let route = Arc::clone(route.route());
        Self {
            upgrade,
            connected: Connected {
                live,
                head,
                peer,
                route,
                connection,
            },
        }
    }

    /// Serves the connection until it ends.
    pub(crate) async fn run(self) {
        // The client may have left before it got the answer.
        let Ok(upgraded) = self.upgrade.await else {
            return;
        };
        let connected = self.connected;
        let limit = connected.live.options.max_request_body_size;
        let limit = (limit > 0).then(|| usize::try_from(limit).unwrap_or(usize::MAX));
        let config = WebSocketConfig::default()
            .read_buffer_size(READ_BUFFER)
            .write_buffer_size(0)
            .max_message_size(limit)
            .max_frame_size(limit);
        let io = TokioIo::new(upgraded);
        let socket = WebSocketStream::from_raw_socket(io, Role::Server, Some(config)).await;
        let connection = Arc::clone(&connected.connection);
        connected.report(Event::WebSocketOpened(Arc::clone(&connection)));
        let mut client = Client {
            stopping: connected.live.stopping.clone(),
            number: 1,
            socket,
            connected,
        };
        let Err(end) = client.serve().await;
        client.finish(end).await;
    }
}

impl Connected {
    fn report(&self, event: Event) {
        self.live.current().report(event);
    }

    /// Whether the Route is still there, as it was.
    fn unchanged(&self) -> bool {
        let shared = self.live.current();
        shared.routes.unchanged(&self.route).is_some()
    }

    /// The upgrade request with `message` as its body, as Rules and Templates see it.
    fn request(&self, route: &Compiled, message: Bytes) -> RequestData {
        let head = self.head.clone();
        let mut request = RequestData::socket(head, message, self.peer, &self.route.endpoint);
        request.set_params(route.template_params(self.head.uri.path()));
        request
    }

    /// The Response for a message.
    fn choose(&self, shared: &Shared, message: Bytes, number: u64) -> Option<usize> {
        let route = shared.routes.find(&self.route.uuid)?;
        let request = self.request(route, message);
        push::choose(shared, route, &request, number)
    }

    async fn render(&self, shared: &Shared, chosen: usize, request: &RequestData) -> Option<Push> {
        let route = shared.routes.find(&self.route.uuid)?;
        push::render(shared, route, route.response(chosen)?, request).await
    }
}

struct Client {
    socket: Socket,
    connected: Connected,
    stopping: watch::Receiver<bool>,
    /// The number of the next request, as Rules count them.
    number: u64,
}

impl Client {
    /// A connection does not outlive its Route, or a change of it.
    fn check_route(&self) -> Result<(), End> {
        if self.connected.unchanged() {
            Ok(())
        } else {
            Err(End::close(CloseCode::Restart))
        }
    }

    /// Takes what the client sent. The reply to it is sent now, or returned to be sent later.
    async fn message(
        &mut self,
        message: Option<Result<Message, Error>>,
    ) -> Result<Option<(Duration, Reply)>, End> {
        let message = self.received(message)?;
        // A streaming Route reads nothing.
        let message = message.filter(|_| self.connected.route.streaming_mode.is_none());
        let Some((wait, reply)) = message.and_then(|message| self.reply_to(message)) else {
            return Ok(None);
        };
        if wait.is_zero() {
            self.reply(reply).await?;
            return Ok(None);
        }
        Ok(Some((wait, reply)))
    }

    async fn serve(&mut self) -> Result<std::convert::Infallible, End> {
        // Before the check, so that no change is missed.
        let mut changed = self.connected.live.sockets.changed.subscribe();
        self.check_route()?;
        let mut source = self.source();
        let mut pending = FuturesUnordered::new();
        let mut held = 0;
        // A zero interval would panic.
        let period = self.connected.live.options.web_socket_ping;
        let period = period.max(Duration::from_millis(1));
        let mut ping = interval_at(Instant::now() + period, period);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = true;
        let mut stopping = self.stopping.clone();
        loop {
            let reading = pending.len() < MAX_PENDING && held < MAX_PENDING_BYTES;
            tokio::select! {
                () = stopped(&mut stopping) => return Err(End::close(CloseCode::Away)),
                Ok(()) = changed.changed() => self.check_route()?,
                message = self.socket.next(), if reading => {
                    heard = true;
                    if let Some((wait, reply)) = self.message(message).await? {
                        held += reply.message.len();
                        pending.push(later(wait, reply));
                    }
                }
                Some(reply) = pending.next() => {
                    held -= reply.message.len();
                    self.reply(reply).await?;
                }
                unasked = source.next() => match unasked {
                    Unasked::Tick => self.tick().await?,
                    Unasked::Broadcast(push) => self.push(push).await?,
                },
                _ = ping.tick() => {
                    // While nothing is read, nothing can be heard.
                    if !heard && reading {
                        return Err(End::lost());
                    }
                    heard = false;
                    self.send(Message::Ping(Bytes::new())).await?;
                }
            }
        }
    }

    fn source(&self) -> Source {
        let connected = &self.connected;
        let shared = connected.live.current();
        // A Route that is gone by now closes the connection next.
        let route = shared.routes.unchanged(&connected.route);
        route.map_or(Source::Replies, |route| {
            let request = || connected.request(route, Bytes::new());
            Source::new(&connected.live, &connected.route, request)
        })
    }

    /// The text of a message, if that is what came.
    fn received(&self, message: Option<Result<Message, Error>>) -> Result<Option<Utf8Bytes>, End> {
        match message {
            Some(Ok(Message::Text(text))) => Ok(Some(text)),
            Some(Ok(Message::Binary(_))) => {
                // A streaming Route reads nothing, so it does not mind.
                if self.connected.route.streaming_mode.is_none() {
                    self.error("Unsupported content received from websocket".to_owned());
                }
                Ok(None)
            }
            // Pings are answered by the next read or write.
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => Ok(None),
            Some(Ok(Message::Close(frame))) => Err(End::closed_by_client(frame)),
            Some(Err(error)) => Err(self.broken(&error)),
            None => Err(End::lost()),
        }
    }

    fn broken(&self, error: &Error) -> End {
        let (end, problem) = failed(error);
        if let Some(problem) = problem {
            self.error(problem);
        }
        end
    }

    fn error(&self, message: String) {
        let shared = self.connected.live.current();
        match shared.routes.find(&self.connected.route.uuid) {
            Some(route) => shared.report_route(route, message),
            None => shared.report(Event::Error {
                message,
                route: None,
            }),
        }
    }

    /// Chooses the reply to a message, and says how long to wait before sending it.
    fn reply_to(&mut self, message: Utf8Bytes) -> Option<(Duration, Reply)> {
        let shown = message.as_str();
        let cut = shown.floor_char_boundary(MAX_STORED_BODY);
        self.connected.report(Event::WebSocketMessage {
            connection: Arc::clone(&self.connected.connection),
            message: shown[..cut].to_owned(),
            truncated: cut < shown.len(),
        });
        let shared = self.connected.live.current();
        let bytes = Bytes::from(message.clone());
        let chosen = self.connected.choose(&shared, bytes, self.number)?;
        self.number += 1;
        let route = shared.routes.find(&self.connected.route.uuid)?;
        let wait = Duration::from_millis(route.response(chosen)?.latency);
        let reply = Reply {
            shared,
            chosen,
            message,
        };
        Some((wait, reply))
    }

    async fn reply(&mut self, reply: Reply) -> Result<(), End> {
        let Some(route) = reply.shared.routes.find(&self.connected.route.uuid) else {
            return Ok(());
        };
        let request = self.connected.request(route, reply.message.into());
        let push = self
            .connected
            .render(&reply.shared, reply.chosen, &request)
            .await;
        match push {
            Some(push) => self.push(push).await,
            None => Ok(()),
        }
    }

    /// One message of a `UNICAST` Route.
    async fn tick(&mut self) -> Result<(), End> {
        let shared = self.connected.live.current();
        let Some(route) = shared.routes.unchanged(&self.connected.route) else {
            return Ok(());
        };
        let request = self.connected.request(route, Bytes::new());
        match push::next(&shared, route, &request, &mut self.number).await {
            Some(push) => self.push(push).await,
            None => Ok(()),
        }
    }

    async fn push(&mut self, push: Push) -> Result<(), End> {
        match push {
            Push::Message(text) => self.send(Message::Text(text)).await,
            Push::Last(text) => {
                self.send(Message::Text(text)).await?;
                Err(End {
                    code: CloseCode::Status.into(),
                    reason: String::new(),
                    then: Then::Close(None),
                })
            }
        }
    }

    async fn send(&mut self, message: Message) -> Result<(), End> {
        let patience = self.connected.live.options.web_socket_ping * 2;
        let sent = tokio::select! {
            sent = timeout(patience, self.socket.send(message)) => sent,
            () = stopped(&mut self.stopping) => return Err(End::close(CloseCode::Away)),
        };
        match sent {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(self.broken(&error)),
            Err(_too_slow) => Err(End::lost()),
        }
    }

    /// Does the closing handshake and says that the connection is over.
    async fn finish(mut self, end: End) {
        let socket = &mut self.socket;
        let closing = async {
            match end.then {
                Then::Close(frame) => drop(socket.close(frame).await),
                Then::Answer => {}
                Then::Drop => return,
            }
            // Until the other side has closed too.
            while let Some(Ok(_)) = socket.next().await {}
        };
        // A client that does not answer is dropped.
        drop(timeout(CLOSE_TIMEOUT, closing).await);
        self.connected.report(Event::WebSocketClosed {
            connection: Arc::clone(&self.connected.connection),
            code: end.code,
            reason: end.reason,
        });
    }
}
