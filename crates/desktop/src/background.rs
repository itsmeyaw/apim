//! Everything that blocks or needs tokio: files and Mock Servers. One thread owns one runtime, and
//! results go back as [`Action`]s.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{io, mem};

use mockaw_core::Environment;
use mockaw_server::{Event, MockServer, Options};
use tokio::runtime::Builder;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{spawn, spawn_blocking};

use crate::state::{Action, Effect, EnvironmentId, MAX_PROBLEMS};
use crate::store;

/// How long requests in progress get when a Mock Server stops.
const STOP_LIMIT: Duration = Duration::from_secs(1);

/// Takes results to the window. Called from any thread, so it must not block.
type Deliver = Arc<dyn Fn(Action) + Send + Sync>;

enum Command {
    Run(Box<Environment>, Box<Options>),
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
    let mut servers: HashMap<EnvironmentId, UnboundedSender<Command>> = HashMap::new();
    while let Some(effect) = effects.recv().await {
        match effect {
            // Awaited, so that reads and writes of the list stay in order.
            Effect::ReadList => {
                let folder = folder.clone();
                let read = spawn_blocking(move || store::read(folder.as_deref())).await;
                deliver(read.unwrap_or_else(|error| Action::Failed(error.to_string())));
            }
            Effect::SaveList(paths) => {
                let Some(folder) = folder.clone() else {
                    continue;
                };
                let written = spawn_blocking(move || store::write(&folder, &paths)).await;
                let written = written.unwrap_or_else(|error| Err(error.to_string()));
                if let Err(message) = written {
                    deliver(Action::Failed(message));
                }
            }
            Effect::Load(id, path) => {
                let deliver = Arc::clone(&deliver);
                spawn(async move {
                    let opened = spawn_blocking(move || load(&path)).await;
                    let opened = opened.unwrap_or_else(|error| Err(error.to_string()));
                    deliver(Action::Loaded(id, opened.map(Box::new)));
                });
            }
            Effect::Start {
                id,
                environment,
                folder,
                disabled_routes,
            } => {
                let options = Options {
                    folder,
                    disabled_routes,
                    ..Options::default()
                };
                let command = Command::Run(environment, Box::new(options));
                send_to_server(&mut servers, id, command, &deliver);
            }
            Effect::Stop(id) => send_to_server(&mut servers, id, Command::Stop, &deliver),
            // The window's own work.
            Effect::Announce(_) => {}
        }
    }
}

fn load(path: &Path) -> Result<mockaw_core::Opened, String> {
    Environment::open(path).map_err(|error| error.to_string())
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
        if let Some(running) = server.take() {
            running.stop(STOP_LIMIT).await;
        }
        match command {
            Command::Run(environment, options) => {
                let events = problems(id, Arc::clone(&deliver));
                // In a task of its own, so that a panic becomes an error on this Environment.
                let started = spawn(MockServer::start(*environment, *options, events)).await;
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
        }
    }
    if let Some(running) = server {
        running.stop(STOP_LIMIT).await;
    }
}

/// Passes on each different error once, up to a limit: one can come with every request.
fn problems(id: EnvironmentId, deliver: Deliver) -> impl Fn(Event) + Send + Sync + 'static {
    let seen = Mutex::new(HashSet::new());
    move |event| {
        let Event::Error { message, route } = event else {
            return;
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
