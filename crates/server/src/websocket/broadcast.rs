//! `BROADCAST` Routes, WebSocket or HTTP: one ticker for each Route, whose message every client
//! of it gets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mockaw_core::Route;
use tokio::sync::broadcast::{Receiver, Sender};

use super::push::{self, Push};
use super::session::ticks;
use crate::handler::Shared;
use crate::request_data::RequestData;
use crate::server::Live;

/// Messages a slow client may fall behind before it misses some.
const BACKLOG: usize = 16;

struct Channel {
    route: Arc<Route>,
    /// The number of the next message, as Rules count them. Kept while no client listens, until
    /// a reset.
    number: Arc<Mutex<u64>>,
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

    /// Every Route sends its first Response next. Clients and tickers stay.
    pub(super) fn start_over(&self) {
        for channel in self.lock().values() {
            *channel
                .number
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = 1;
        }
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
            number: Arc::new(Mutex::new(1)),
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
            number: Arc::clone(&channel.number),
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
    number: Arc<Mutex<u64>>,
    sender: Sender<Push>,
    request: RequestData,
}

impl Ticker {
    /// Until no client listens, or the Route changes.
    async fn run(self) {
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

    /// Marks the channel as without a ticker, unless a client has just joined it.
    fn stop(&self, anyway: bool) -> bool {
        let mut channels = self.live.sockets.broadcasts.lock();
        if !anyway && self.sender.receiver_count() > 0 {
            return false;
        }
        let channel = channels.get_mut(&self.route.uuid);
        if let Some(channel) = channel.filter(|c| c.sender.same_channel(&self.sender)) {
            channel.running = false;
        }
        true
    }

    /// Rendered once, for all clients.
    async fn message(&self) -> Result<Option<Push>, RouteChanged> {
        let (shared, chosen) = self.choose()?;
        let route = shared.routes.unchanged(&self.route).ok_or(RouteChanged)?;
        let Some(response) = chosen.and_then(|chosen| route.response(chosen)) else {
            return Ok(None);
        };
        Ok(push::render(&shared, route, response, &self.request).await)
    }

    /// The Response of the next message, counting it, and the state it is made with.
    fn choose(&self) -> Result<(Arc<Shared>, Option<usize>), RouteChanged> {
        // Locked while the Response is chosen, so that a reset is not overwritten. The state is
        // read under the lock, so that no number from after a reset meets the state before it.
        let mut number = self.number.lock().unwrap_or_else(PoisonError::into_inner);
        let shared = self.live.current();
        let route = shared.routes.unchanged(&self.route).ok_or(RouteChanged)?;
        let chosen = push::choose(&shared, route, &self.request, *number);
        *number += u64::from(chosen.is_some());
        Ok((shared, chosen))
    }
}

struct RouteChanged;
