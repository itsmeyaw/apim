//! Follows a Route for as long as a client is connected to it: what is sent next, or that the
//! Route has changed or the Mock Server stopped. WebSocket connections, streaming Routes and the
//! tickers of `BROADCAST` Routes use it.

use std::sync::Arc;
use std::time::Duration;

use hyper::body::Bytes;
use mockaw_core::{Route, StreamingMode};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at};

use super::push::{self, Push};
use crate::events::Event;
use crate::handler::Shared;
use crate::request_data::RequestData;
use crate::routing::Compiled;
use crate::server::Live;

/// Why nothing more is sent.
pub(super) enum Ended {
    /// The Route is gone or is not what it was.
    Changed,
    Stopped,
}

/// A Route as it is served at one moment.
pub(super) struct Now {
    pub(super) shared: Arc<Shared>,
    route: Arc<Compiled>,
}

pub(super) struct Follow {
    pub(super) live: Arc<Live>,
    /// As it was when the client connected.
    pub(super) route: Arc<Route>,
    request: RequestData,
    /// The Route is looked up in here alone, so a change after a look is always told of.
    environment: watch::Receiver<Arc<Shared>>,
    stopping: watch::Receiver<bool>,
    /// The number of the next request, as Rules count them.
    pub(super) number: u64,
}

/// What is sent without being asked for.
pub(super) enum Source {
    /// Nothing: messages get replies.
    Replies,
    Own(Interval),
    Shared(broadcast::Receiver<Push>),
}

pub(super) enum Unasked {
    Tick,
    Broadcast(Push),
}

/// A reply that may have to wait for the latency of its Response.
pub(super) struct Reply {
    /// As it was when the message came.
    now: Now,
    /// The place of the Response in the Route.
    chosen: usize,
    request: RequestData,
}

impl Follow {
    pub(super) fn new(live: &Arc<Live>, route: &Arc<Route>, request: RequestData) -> Self {
        Self {
            environment: live.follow(),
            stopping: live.stopping.clone(),
            live: Arc::clone(live),
            route: Arc::clone(route),
            request,
            number: 1,
        }
    }

    /// The same Route for the same request, from the first number on.
    pub(super) fn again(&self) -> Self {
        Self::new(&self.live, &self.route, self.request.again())
    }

    pub(super) fn now(&self) -> Result<Now, Ended> {
        let shared = Arc::clone(&self.environment.borrow());
        let route = shared.routes.find(&self.route.uuid);
        let same = |found: &Arc<Route>| Arc::ptr_eq(found, &self.route) || *found == self.route;
        let route = route.filter(|found| same(found.route()));
        let route = Arc::clone(route.ok_or(Ended::Changed)?);
        Ok(Now { shared, route })
    }

    /// Starts what the Route sends without being asked for.
    pub(super) fn listen(&self) -> Result<Source, Ended> {
        match self.route.streaming_mode {
            None => self.now().map(|_| Source::Replies),
            Some(StreamingMode::Unicast) => self.now().map(|_| Source::Own(ticks(&self.route))),
            // Looks at the Route itself.
            Some(StreamingMode::Broadcast) => self.live.broadcasts.join(self).map(Source::Shared),
        }
    }

    /// Waits for the next of `source`. Nothing is lost if this is given up.
    pub(super) async fn unasked(&mut self, source: &mut Source) -> Result<Unasked, Ended> {
        loop {
            tokio::select! {
                biased;
                () = stopped(&mut self.stopping) => return Err(Ended::Stopped),
                // The same Route, but the one that the next looks find.
                Ok(()) = self.environment.changed() => {
                    self.route = Arc::clone(self.now()?.route.route());
                }
                unasked = source.next() => return unasked,
            }
        }
    }

    /// What to send for it, if anything.
    pub(super) async fn push(&mut self, unasked: Unasked) -> Result<Option<Push>, Ended> {
        match unasked {
            Unasked::Broadcast(push) => Ok(Some(push)),
            Unasked::Tick => {
                let now = self.now()?;
                self.read_path(&now);
                Ok(self.next(&now).await)
            }
        }
    }

    /// What the next request gets, counting it if the Route has a Response for it.
    pub(super) async fn next(&mut self, now: &Now) -> Option<Push> {
        push::next(&now.shared, &now.route, &self.request, &mut self.number).await
    }

    /// Chooses the reply to a message, and says how long to wait before sending it.
    pub(super) fn reply_to(&mut self, message: Bytes) -> Result<Option<(Duration, Reply)>, Ended> {
        let now = self.now()?;
        self.read_path(&now);
        let request = self.request.with_message(message);
        let chosen = push::choose(&now.shared, &now.route, &request, self.number);
        let response = chosen.and_then(|chosen| Some((chosen, now.route.response(chosen)?)));
        let Some((chosen, response)) = response else {
            return Ok(None);
        };
        self.number += 1;
        let wait = Duration::from_millis(response.latency);
        let reply = Reply {
            now,
            chosen,
            request,
        };
        Ok(Some((wait, reply)))
    }

    /// A WebSocket's parameters are those of the path that the Route has now: the prefix of the
    /// Environment can change under it.
    pub(super) fn read_path(&mut self, now: &Now) {
        if self.request.socket_path().is_some() {
            let params = now.route.template_params(self.request.head.uri.path());
            self.request.set_params(params);
        }
    }

    /// Over when the Mock Server stops.
    pub(super) async fn stopped(&mut self) {
        stopped(&mut self.stopping).await;
    }

    pub(super) fn report(&self, event: Event) {
        self.live.current().report(event);
    }

    /// Reports a problem with the Route, also when it has changed.
    pub(super) fn report_error(&self, message: String) {
        let shared = self.live.current();
        match shared.routes.find(&self.route.uuid) {
            Some(route) => shared.report_route(route, message),
            None => shared.report(Event::Error {
                message,
                route: None,
            }),
        }
    }
}

impl Reply {
    /// Of the message it answers.
    pub(super) fn message_len(&self) -> usize {
        self.request.raw().len()
    }

    /// Before a wait: what was parsed can be many times as large as the message.
    pub(super) fn forget_parsed(&mut self) {
        self.request.forget_parsed();
    }

    pub(super) async fn push(&self) -> Option<Push> {
        let Now { shared, route } = &self.now;
        push::render(shared, route, route.response(self.chosen)?, &self.request).await
    }
}

impl Source {
    /// Waits for ever when there is nothing.
    async fn next(&mut self) -> Result<Unasked, Ended> {
        match self {
            Source::Replies => std::future::pending().await,
            Source::Own(ticks) => {
                ticks.tick().await;
                Ok(Unasked::Tick)
            }
            Source::Shared(broadcast) => loop {
                match broadcast.recv().await {
                    Ok(push) => return Ok(Unasked::Broadcast(push)),
                    // A client this slow misses some.
                    Err(RecvError::Lagged(_)) => {}
                    // A change ended it, even if the Route is by now what it was.
                    Err(RecvError::Closed) => return Err(Ended::Changed),
                }
            },
        }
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
async fn stopped(stopping: &mut watch::Receiver<bool>) {
    // An error means that it is gone, which is stopped too.
    drop(stopping.wait_for(|&stop| stop).await);
}
