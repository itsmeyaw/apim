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
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::{Error, ProtocolError};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

use super::WebSocketConnection;
use super::follow::{Ended, Follow, Reply};
use super::push::Push;
use crate::events::Event;
use crate::request_data::RequestData;
use crate::routing::Compiled;
use crate::server::Live;
use crate::transaction::MAX_STORED_BODY;

/// Replies waiting for their latency, at most. Nothing more is read until one is sent.
const MAX_PENDING: usize = 64;
/// Bytes of the messages that those replies answer. Past it, too, nothing more is read, so a
/// connection holds at most this, one message, and the upgrade request once for each reply.
const MAX_PENDING_BYTES: usize = 16 << 20;
/// How much is read at a time. It is kept for every connection.
const READ_BUFFER: usize = 4 * 1024;
/// How long a client has to answer a close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

type Socket = WebSocketStream<TokioIo<Upgraded>>;

/// An accepted connection, before the upgrade is done.
pub(crate) struct Session {
    upgrade: OnUpgrade,
    follow: Follow,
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

async fn later(wait: Duration, reply: Reply) -> Reply {
    sleep(wait).await;
    reply
}

/// A connection does not outlive its Route, or a change of it.
impl From<Ended> for End {
    fn from(ended: Ended) -> Self {
        Self::close(match ended {
            Ended::Changed => CloseCode::Restart,
            Ended::Stopped => CloseCode::Away,
        })
    }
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
        live: &Arc<Live>,
        upgrade: OnUpgrade,
        head: Parts,
        peer: IpAddr,
        route: &Compiled,
    ) -> Self {
        let connection = Arc::new(WebSocketConnection::new(&head, route.route()));
        let params = route.template_params(head.uri.path());
        let mut request = RequestData::socket(head, peer, &route.route().endpoint);
        request.set_params(params);
        Self {
            upgrade,
            follow: Follow::new(live, route.route(), request),
            connection,
        }
    }

    /// Serves the connection until it ends.
    pub(crate) async fn run(self) {
        // The client may have left before it got the answer.
        let Ok(upgraded) = self.upgrade.await else {
            return;
        };
        let limit = self.follow.live.options.max_request_body_size;
        let limit = (limit > 0).then(|| usize::try_from(limit).unwrap_or(usize::MAX));
        let config = WebSocketConfig::default()
            .read_buffer_size(READ_BUFFER)
            .write_buffer_size(0)
            .max_message_size(limit)
            .max_frame_size(limit);
        let io = TokioIo::new(upgraded);
        let socket = WebSocketStream::from_raw_socket(io, Role::Server, Some(config)).await;
        let mut client = Client {
            socket,
            follow: self.follow,
            connection: self.connection,
        };
        let opened = Event::WebSocketOpened(Arc::clone(&client.connection));
        client.follow.report(opened);
        let Err(end) = client.serve().await;
        client.finish(end).await;
    }
}

struct Client {
    socket: Socket,
    follow: Follow,
    connection: Arc<WebSocketConnection>,
}

impl Client {
    /// Takes what the client sent. The reply to it is sent now, or returned to be sent later.
    async fn message(
        &mut self,
        message: Option<Result<Message, Error>>,
    ) -> Result<Option<(Duration, Reply)>, End> {
        let message = self.received(message)?;
        // A streaming Route reads nothing.
        let message = message.filter(|_| self.follow.route.streaming_mode.is_none());
        let Some(message) = message else {
            return Ok(None);
        };
        let Some((wait, mut reply)) = self.reply_to(message)? else {
            return Ok(None);
        };
        if wait.is_zero() {
            self.reply(reply).await?;
            return Ok(None);
        }
        reply.forget_parsed();
        Ok(Some((wait, reply)))
    }

    async fn serve(&mut self) -> Result<std::convert::Infallible, End> {
        let mut source = self.follow.listen()?;
        let mut pending = FuturesUnordered::new();
        let mut held = 0;
        // A zero interval would panic.
        let period = self.follow.live.options.web_socket_ping;
        let period = period.max(Duration::from_millis(1));
        let mut ping = interval_at(Instant::now() + period, period);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = true;
        loop {
            let reading = pending.len() < MAX_PENDING && held < MAX_PENDING_BYTES;
            tokio::select! {
                message = self.socket.next(), if reading => {
                    heard = true;
                    if let Some((wait, reply)) = self.message(message).await? {
                        held += reply.message_len();
                        pending.push(later(wait, reply));
                    }
                }
                Some(reply) = pending.next() => {
                    held -= reply.message_len();
                    self.reply(reply).await?;
                }
                unasked = self.follow.unasked(&mut source) => {
                    let push = self.follow.push(unasked?).await?;
                    self.push(push).await?;
                }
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

    /// The text of a message, if that is what came.
    fn received(&self, message: Option<Result<Message, Error>>) -> Result<Option<Utf8Bytes>, End> {
        match message {
            Some(Ok(Message::Text(text))) => Ok(Some(text)),
            Some(Ok(Message::Binary(_))) => {
                // A streaming Route reads nothing, so it does not mind.
                if self.follow.route.streaming_mode.is_none() {
                    self.follow
                        .report_error("Unsupported content received from websocket".to_owned());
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
            self.follow.report_error(problem);
        }
        end
    }

    /// Tells of a message, and chooses the reply to it.
    fn reply_to(&mut self, message: Utf8Bytes) -> Result<Option<(Duration, Reply)>, Ended> {
        let shown = message.as_str();
        let cut = shown.floor_char_boundary(MAX_STORED_BODY);
        self.follow.report(Event::WebSocketMessage {
            connection: Arc::clone(&self.connection),
            message: shown[..cut].to_owned(),
            truncated: cut < shown.len(),
        });
        self.follow.reply_to(message.into())
    }

    async fn reply(&mut self, reply: Reply) -> Result<(), End> {
        self.push(reply.push().await).await
    }

    async fn push(&mut self, push: Option<Push>) -> Result<(), End> {
        match push {
            None => Ok(()),
            Some(Push::Message(text)) => self.send(Message::Text(text)).await,
            Some(Push::Last(text)) => {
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
        let patience = self.follow.live.options.web_socket_ping * 2;
        let sent = tokio::select! {
            sent = timeout(patience, self.socket.send(message)) => sent,
            () = self.follow.stopped() => return Err(End::close(CloseCode::Away)),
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
        self.follow.report(Event::WebSocketClosed {
            connection: Arc::clone(&self.connection),
            code: end.code,
            reason: end.reason,
        });
    }
}
