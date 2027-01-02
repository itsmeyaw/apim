//! `BROADCAST` Routes, WebSocket or HTTP: one ticker for each Route, whose message every client
//! of it gets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use mockaw_core::Route;
use tokio::sync::broadcast::{self, Receiver, Sender};
use tokio::task::AbortHandle;

use super::follow::{Ended, Follow, ticks};
use super::push::Push;
use crate::template::Globals;

/// Messages a slow client may fall behind before it misses some.
const BACKLOG: usize = 16;

/// Where a Route is in its Responses.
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
    running: Option<Running>,
}

/// A ticker, and what it feeds. Dropping it ends both, so the clients of a channel that is
/// replaced do not wait for ever, and its ticker does not go on if the Route is changed back.
struct Running {
    sender: Sender<Push>,
    ticker: AbortHandle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.ticker.abort();
    }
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
    pub(super) fn join(&self, client: &Follow) -> Result<Receiver<Push>, Ended> {
        let mut channels = self.lock();
        // Looked up under the lock, so that a client from before a change cannot take the channel
        // of the changed Route.
        let now = client.now()?;
        let route = &client.route;
        let new = || Channel {
            route: Arc::clone(route),
            position: Position {
                globals: Weak::new(),
                number: 1,
            },
            running: None,
        };
        let channel = channels.entry(route.uuid.clone()).or_insert_with(new);
        // A changed Route starts again.
        if channel.route != *route {
            *channel = new();
        }
        if let Some(running) = &channel.running {
            return Ok(running.sender.subscribe());
        }
        let (sender, receiver) = broadcast::channel(BACKLOG);
        let mut follow = client.again();
        follow.read_path(&now);
        follow.number = channel.position.number;
        let ticker = Ticker {
            follow,
            globals: channel.position.globals.clone(),
            sender: sender.clone(),
        };
        let ticker = tokio::spawn(ticker.run()).abort_handle();
        channel.running = Some(Running { sender, ticker });
        Ok(receiver)
    }
}

struct Ticker {
    follow: Follow,
    /// Those of its [`Position`].
    globals: Weak<Globals>,
    sender: Sender<Push>,
}

impl Ticker {
    /// Until no client listens, or the Route changes.
    async fn run(mut self) {
        let mut ticks = ticks(&self.follow.route);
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
            if self.send_next().await.is_err() {
                self.stop(true);
                return;
            }
        }
    }

    /// Marks the channel as without a ticker, unless a client has just joined it, and leaves the
    /// position there for the next one.
    fn stop(&self, anyway: bool) -> bool {
        let mut channels = self.follow.live.broadcasts.lock();
        if !anyway && self.sender.receiver_count() > 0 {
            return false;
        }
        let own = |running: &Running| running.sender.same_channel(&self.sender);
        let channel = channels.get_mut(&self.follow.route.uuid);
        if let Some(channel) = channel.filter(|c| c.running.as_ref().is_some_and(own)) {
            channel.running = None;
            channel.position = Position {
                globals: self.globals.clone(),
                number: self.follow.number,
            };
        }
        true
    }

    /// Rendered once, for all clients.
    async fn send_next(&mut self) -> Result<(), Ended> {
        let now = self.follow.now()?;
        let templates = &now.shared.templates;
        // Other global variables than those counted under mean that there was a reset.
        let globals = Arc::downgrade(&templates.globals);
        if !self.globals.ptr_eq(&globals) {
            self.globals = globals;
            self.follow.number = 1;
        }
        if let Some(push) = self.follow.next(&now).await {
            // Making it can take long (a file, a Template). What a reset has overtaken is not
            // sent. An error means that all have just left.
            let send = || drop(self.sender.send(push));
            self.follow.live.unless_reset(&templates.globals, send);
        }
        Ok(())
    }
}
