//! Everything that blocks or needs tokio: files and Mock Servers. One thread owns one runtime, and
//! results go back as [`Action`]s.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{io, mem};

use mockaw_core::Environment;
use mockaw_server::{Event, MockServer, Options, Transactions};
use tokio::runtime::{Builder, Handle};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{spawn, spawn_blocking};
use tokio::time::sleep;

use crate::files::Files;
use crate::state::{Action, Effect, EnvironmentId, LogsAction, MAX_PROBLEMS, Problem};
use crate::store;

/// How long requests in progress get when a Mock Server stops.
const STOP_LIMIT: Duration = Duration::from_secs(1);

/// New Transactions are told of at most this often, so that many requests do not flood the window.
const ARRIVALS: Duration = Duration::from_millis(50);

/// Takes results to the window. Called from any thread, so it must not block.
type Deliver = Arc<dyn Fn(Action) + Send + Sync>;

enum Command {
    Run(Box<Environment>, Box<Options>, Arc<Transactions>),
    Update(Box<Environment>, Vec<String>),
    Stop,
}

pub(crate) struct Background {
    effects: Option<UnboundedSender<Effect>>,
    thread: Option<JoinHandle<()>>,
}

impl Background {
    /// `folder` is where the app keeps its own files.
    pub(crate) fn start(
        folder: Option<PathBuf>,
        deliver: impl Fn(Action) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        // A few workers serve Mock Servers on one machine; the default is one for each core.
        let runtime = Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()?;
        let (effects, received) = unbounded_channel();
        let deliver: Deliver = Arc::new(deliver);
        let thread = thread::Builder::new()
            .name("mockaw-background".to_owned())
            .spawn(move || runtime.block_on(run(received, folder, deliver)))?;
        Ok(Self {
            effects: Some(effects),
            thread: Some(thread),
        })
    }

    pub(crate) fn send(&self, effect: Effect) -> Result<(), String> {
        let sent = self.effects.as_ref().map(|effects| effects.send(effect));
        match sent {
            Some(Ok(())) => Ok(()),
            _ => Err("The background task has ended. Restart Mockaw.".to_owned()),
        }
    }

    /// Waits for the work already sent, such as saving the list, then closes every Mock Server.
    pub(crate) fn close(&mut self) {
        drop(mem::take(&mut self.effects));
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("mockaw: the background thread failed");
        }
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.close();
    }
}

async fn run(mut effects: UnboundedReceiver<Effect>, folder: Option<PathBuf>, deliver: Deliver) {
    let files = Files::default();
    let (writes, received) = unbounded_channel();
    let writing = spawn(write(
        received,
        folder.clone(),
        files.clone(),
        Arc::clone(&deliver),
    ));
    let mut servers: HashMap<EnvironmentId, UnboundedSender<Command>> = HashMap::new();
    while let Some(effect) = effects.recv().await {
        match effect {
            // Awaited, so that the list is read before anything is written.
            Effect::ReadList => {
                let folder = folder.clone();
                let read = spawn_blocking(move || store::read(folder.as_deref())).await;
                deliver(read.unwrap_or_else(|error| Action::Failed(error.to_string())));
            }
            Effect::SaveList(_) | Effect::Write { .. } | Effect::WriteFile(..) => {
                if writes.send(effect).is_err() {
                    deliver(Action::Failed("The writer task failed".to_owned()));
                }
            }
            Effect::Load(id, path) => load(id, path, &files, &deliver),
            Effect::Later(delay, action) => later(delay, *action, &deliver),
            Effect::Start {
                id,
                environment,
                folder,
                disabled_routes,
                transactions,
            } => {
                let options = Options {
                    folder,
                    disabled_routes,
                    ..Options::default()
                };
                let command = Command::Run(environment, Box::new(options), transactions);
                send_to_server(&mut servers, id, command, &deliver);
            }
            Effect::Update {
                id,
                environment,
                disabled_routes,
            } => {
                let command = Command::Update(environment, disabled_routes);
                send_to_server(&mut servers, id, command, &deliver);
            }
            Effect::Stop(id) => send_to_server(&mut servers, id, Command::Stop, &deliver),
            // The window's own work.
            Effect::Announce(_) | Effect::Copy(_) | Effect::Quit => {}
        }
    }
    // Everything that was sent gets written before the app ends.
    drop(writes);
    if writing.await.is_err() {
        deliver(Action::Failed("The writer task failed".to_owned()));
    }
}

fn later(delay: Duration, action: Action, deliver: &Deliver) {
    let deliver = Arc::clone(deliver);
    spawn(async move {
        sleep(delay).await;
        deliver(action);
    });
}

fn load(id: EnvironmentId, path: PathBuf, files: &Files, deliver: &Deliver) {
    let (files, deliver) = (files.clone(), Arc::clone(deliver));
    spawn(async move {
        let opened = spawn_blocking(move || files.load(&path)).await;
        let opened = opened.unwrap_or_else(|error| Err(error.to_string()));
        deliver(Action::Loaded(id, opened.map(Box::new)));
    });
}

/// Writes Environment Files, the files they answer with and the list, one at a time and in the
/// order asked.
async fn write(
    mut writes: UnboundedReceiver<Effect>,
    folder: Option<PathBuf>,
    files: Files,
    deliver: Deliver,
) {
    while let Some(effect) = writes.recv().await {
        match effect {
            Effect::SaveList(remembered) => {
                let Some(folder) = folder.clone() else {
                    continue;
                };
                let written = spawn_blocking(move || store::write(&folder, &remembered)).await;
                let written = written.unwrap_or_else(|error| Err(error.to_string()));
                if let Err(message) = written {
                    deliver(Action::Failed(message));
                }
            }
            Effect::Write {
                id,
                path,
                environment,
                revision,
                force,
            } => {
                let files = files.clone();
                let written = spawn_blocking(move || files.save(&path, &environment, force)).await;
                let written =
                    written.unwrap_or_else(|error| Err(Problem::Failed(error.to_string())));
                deliver(Action::Saved(id, revision, written));
            }
            Effect::WriteFile(path, bytes) => {
                let target = path.clone();
                let written = spawn_blocking(move || std::fs::write(target, bytes)).await;
                let written = written
                    .map_err(io::Error::other)
                    .and_then(|written| written);
                if let Err(error) = written {
                    let path = path.display();
                    deliver(Action::Failed(format!("Cannot write {path}: {error}")));
                }
            }
            _ => {}
        }
    }
}

/// Each Environment has its own task, so that a slow one holds up nothing else.
fn send_to_server(
    servers: &mut HashMap<EnvironmentId, UnboundedSender<Command>>,
    id: EnvironmentId,
    command: Command,
    deliver: &Deliver,
) {
    let new = || {
        let (commands, received) = unbounded_channel();
        spawn(serve(id, received, Arc::clone(deliver)));
        commands
    };
    let commands = servers.entry(id).or_insert_with(new);
    if let Err(returned) = commands.send(command) {
        // The task failed: its server is gone with it. A new one takes over.
        let commands = new();
        if commands.send(returned.0).is_err() {
            deliver(Action::ServerProblem(
                id,
                "The server task failed".to_owned(),
            ));
        }
        servers.insert(id, commands);
    }
}

async fn serve(id: EnvironmentId, mut commands: UnboundedReceiver<Command>, deliver: Deliver) {
    let mut server: Option<MockServer> = None;
    while let Some(command) = commands.recv().await {
        if let Command::Update(environment, disabled_routes) = command {
            update(id, server.as_ref(), *environment, disabled_routes, &deliver);
            continue;
        }
        if let Some(running) = server.take() {
            running.stop(STOP_LIMIT).await;
        }
        match command {
            Command::Run(environment, options, transactions) => {
                let events = events(id, Arc::clone(&deliver));
                // In a task of its own, so that a panic becomes an error on this Environment.
                let start = MockServer::start_with(*environment, *options, events, transactions);
                let started = spawn(start).await;
                let result = match started {
                    Ok(Ok(started)) => {
                        let port = started.address().port();
                        server = Some(started);
                        Ok(port)
                    }
                    Ok(Err(error)) => Err(error.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                deliver(Action::Started(id, result));
            }
            Command::Stop => deliver(Action::Stopped(id)),
            // Handled above, without stopping.
            Command::Update(..) => {}
        }
    }
    if let Some(running) = server {
        running.stop(STOP_LIMIT).await;
    }
}

fn update(
    id: EnvironmentId,
    server: Option<&MockServer>,
    environment: Environment,
    disabled_routes: Vec<String>,
    deliver: &Deliver,
) {
    let updated = server.map(|server| server.update(environment, disabled_routes));
    if let Some(Err(error)) = updated {
        let problem = format!("The changes are not served: {error}");
        deliver(Action::ServerProblem(id, problem));
    }
}

/// What one Mock Server reports: that there are Transactions, gathered over a short while, and each
/// different error once, up to a limit, as one can come with every request.
fn events(id: EnvironmentId, deliver: Deliver) -> impl Fn(Event) + Send + Sync + 'static {
    let seen = Mutex::new(HashSet::new());
    let waiting = Arc::new(AtomicBool::new(false));
    let runtime = Handle::current();
    move |event| {
        let (message, route) = match event {
            Event::Transaction(_) => {
                if !waiting.swap(true, Ordering::AcqRel) {
                    let (deliver, waiting) = (Arc::clone(&deliver), Arc::clone(&waiting));
                    runtime.spawn(async move {
                        sleep(ARRIVALS).await;
                        waiting.store(false, Ordering::Release);
                        deliver(Action::Logs(LogsAction::Arrived(id)));
                    });
                }
                return;
            }
            Event::Cleared => return deliver(Action::Logs(LogsAction::Purged(id))),
            Event::Error { message, route } => (message, route),
            // Not Transactions, so the Logs view has nothing to show for them.
            Event::WebSocketOpened(_)
            | Event::WebSocketMessage { .. }
            | Event::WebSocketClosed { .. } => return,
        };
        let problem = match route {
            Some(route) => format!("{}: {message}", route.path),
            None => message,
        };
        let new = seen
            .lock()
            .is_ok_and(|mut seen| seen.len() < MAX_PROBLEMS && seen.insert(problem.clone()));
        if new {
            deliver(Action::ServerProblem(id, problem));
        }
    }
}
