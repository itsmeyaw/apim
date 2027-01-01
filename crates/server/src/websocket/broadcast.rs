//! `BROADCAST` Routes, WebSocket or HTTP: one ticker for each Route, whose message every client
//! of it gets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use mockaw_core::Route;
use tokio::sync::broadcast::{Receiver, Sender};

use super::push::{self, Push};
use super::session::ticks;
use crate::request_data::RequestData;
use crate::server::Live;
use crate::template::Globals;

/// Messages a slow client may fall behind before it misses some.
const BACKLOG: usize = 16;

/// Where a Route is in its Responses.
#[derive(Clone)]
struct Position {
    /// The global variables it counts under. A reset, and only a reset, makes new ones. Weak, so
    /// that an idle channel does not keep the old ones.
    globals: Weak<Globals>,
    /// The number of the next message, as Rules count them.
    number: u64,
}

struct Channel {
    route: Arc<Route>,
    /// Where the last ticker left off. A running one has its own.
    position: Position,
    sender: Sender<Push>,
    /// Whether a ticker feeds `sender`.
    running: bool,
}

/// The channels of one Mock Server, by the UUID of their Route.
#[derive(Default)]
pub(crate) struct Broadcasts(Mutex<HashMap<String, Channel>>);

impl Broadcasts {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Channel>> {
        // Nothing here can leave the map half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Listens to a Route, starting its ticker if this is its only client. Mockoon makes every
    /// message for the request of the first client; so does the ticker, until all have left.
    pub(super) fn join(
        &self,
        live: &Arc<Live>,
        route: &Arc<Route>,
        request: impl FnOnce() -> RequestData,
    ) -> Receiver<Push> {
        let mut channels = self.lock();
        let new = || Channel {
            route: Arc::clone(route),
            position: Position {
                globals: Weak::new(),
                number: 1,
            },
            sender: Sender::new(BACKLOG),
            running: false,
        };
        let channel = channels.entry(route.uuid.clone()).or_insert_with(new);
        // A changed Route starts again.
        if channel.route != *route {
            *channel = new();
        }
        if channel.running {
            return channel.sender.subscribe();
        }
        channel.sender = Sender::new(BACKLOG);
        channel.running = true;
        let receiver = channel.sender.subscribe();
        let ticker = Ticker {
            live: Arc::clone(live),
            route: Arc::clone(route),
            position: channel.position.clone(),
            sender: channel.sender.clone(),
            request: request(),
        };
        tokio::spawn(ticker.run());
        receiver
    }
}

struct Ticker {
    live: Arc<Live>,
    route: Arc<Route>,
    position: Position,
    sender: Sender<Push>,
    request: RequestData,
}

impl Ticker {
    /// Until no client listens, or the Route changes.
    async fn run(mut self) {
        let mut ticks = ticks(&self.route);
        loop {
            tokio::select! {
                _ = ticks.tick() => {}
                () = self.sender.closed() => {
                    if self.stop(false) {
                        return;
                    }
                    continue;
                }
            }
            match self.message().await {
                // An error means that all have just left.
                Ok(Some(push)) => drop(self.sender.send(push)),
                Ok(None) => {}
                Err(RouteChanged) => {
                    self.stop(true);
                    return;
                }
            }
        }
    }

    /// Marks the channel as without a ticker, unless a client has just joined it, and leaves the
    /// position there for the next one.
    fn stop(&self, anyway: bool) -> bool {
        let mut channels = self.live.sockets.broadcasts.lock();
        if !anyway && self.sender.receiver_count() > 0 {
            return false;
        }
        let channel = channels.get_mut(&self.route.uuid);
        if let Some(channel) = channel.filter(|c| c.sender.same_channel(&self.sender)) {
            channel.running = false;
            channel.position = self.position.clone();
        }
        true
    }

    /// Rendered once, for all clients.
    async fn message(&mut self) -> Result<Option<Push>, RouteChanged> {
        let shared = self.live.current();
        let route = shared.routes.unchanged(&self.route).ok_or(RouteChanged)?;
        // Other global variables than those counted under mean that there was a reset.
        let globals = Arc::downgrade(&shared.templates.globals);
        if !self.position.globals.ptr_eq(&globals) {
            self.position = Position { globals, number: 1 };
        }
        let number = &mut self.position.number;
        let push = push::next(&shared, route, &self.request, number).await;
        // Making it can take long (a file, a Template). What a reset has overtaken is not sent.
        let current = self.live.current();
        let overtaken = !Arc::ptr_eq(&shared.templates.globals, &current.templates.globals);
        Ok(push.filter(|_| !overtaken))
    }
}

struct RouteChanged;
