//! Everything that blocks or needs tokio: files and Mock Servers. One thread owns one runtime, and
//! results go back as [`Action`]s.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{io, mem};

use mockaw_core::Environment;
use mockaw_server::{Event, MockServer, Options};
use tokio::runtime::Builder;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{spawn, spawn_blocking};
use tokio::time::sleep;

use crate::files::Files;
use crate::state::{
    Action, DiskAction, Effect, EnvironmentId, LibraryAction, MAX_PROBLEMS, Problem,
};
use crate::watch::{self, Watching};
use crate::{jobs, store};

/// How long requests in progress get when a Mock Server stops.
const STOP_LIMIT: Duration = Duration::from_secs(1);

/// Where the app finds what is on this computer.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// Where the app keeps its own files. `None` without a home folder.
    pub data: Option<PathBuf>,
    /// Where Mockoon keeps its settings.
    pub mockoon: Vec<PathBuf>,
}

/// Takes results to the window. Called from any thread, so it must not block.
type Deliver = Arc<dyn Fn(Action) + Send + Sync>;

enum Command {
    Run(Box<Environment>, Box<Options>),
    Update(Box<Environment>, Vec<String>),
    Stop,
}

pub(crate) struct Background {
    effects: Option<UnboundedSender<Effect>>,
    thread: Option<JoinHandle<()>>,
}

impl Background {
    pub(crate) fn start(
        places: Places,
        watching: bool,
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
            .spawn(move || runtime.block_on(run(received, places, watching, deliver)))?;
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

async fn run(
    mut effects: UnboundedReceiver<Effect>,
    places: Places,
    watching: bool,
    deliver: Deliver,
) {
    let files = Files::default();
    let (writes, received) = unbounded_channel();
    let writing = spawn(write(
        received,
        places.clone(),
        files.clone(),
        Arc::clone(&deliver),
    ));
    let (to_watcher, watched) = watch_files(&writes, watching, &deliver);
    // Sends to the watcher, which ends only when told to below.
    let watch = |message| drop(to_watcher.send(message));
    let mut servers: HashMap<EnvironmentId, UnboundedSender<Command>> = HashMap::new();
    while let Some(effect) = effects.recv().await {
        match effect {
            // Awaited, so that the list is read before anything is written.
            Effect::ReadList => {
                let folder = places.data.clone();
                let read = spawn_blocking(move || store::read(folder.as_deref())).await;
                deliver(read.unwrap_or_else(|error| Action::Failed(error.to_string())));
            }
            effect @ (Effect::SaveList(_)
            | Effect::SaveSettings(_)
            | Effect::Check(..)
            | Effect::Known(..)
            | Effect::Job(_)) => send_to_writer(&writes, effect, &deliver),
            Effect::Write { id, ref path, .. } => {
                let added = watch::Message::Add(id, path.clone());
                send_to_writer(&writes, effect, &deliver);
                watch(added);
            }
            Effect::Load(id, path) => {
                watch(watch::Message::Add(id, path.clone()));
                load(id, path, &files, &deliver);
            }
            Effect::Forget(id, path) => {
                watch(watch::Message::Remove(id));
                files.forget(&path);
            }
            Effect::Watching(enabled) => watch(watch::Message::Enable(enabled)),
            Effect::Later(delay, action) => later(delay, *action, &deliver),
            effect @ (Effect::Start { .. } | Effect::Update { .. } | Effect::Stop(_)) => {
                to_server(&mut servers, effect, &deliver);
            }
            // The window's own work.
            Effect::Announce(_) | Effect::Quit | Effect::Theme(_) => {}
        }
    }
    watch(watch::Message::Stop);
    if watched.await.is_err() {
        deliver(Action::Failed("The watcher task failed".to_owned()));
    }
    // Everything that was sent gets written before the app ends.
    drop(writes);
    if writing.await.is_err() {
        deliver(Action::Failed("The writer task failed".to_owned()));
    }
}

/// Passes an effect about a Mock Server on to its task.
fn to_server(
    servers: &mut HashMap<EnvironmentId, UnboundedSender<Command>>,
    effect: Effect,
    deliver: &Deliver,
) {
    let (id, command) = match effect {
        Effect::Start {
            id,
            environment,
            options,
        } => (id, Command::Run(environment, options)),
        Effect::Update {
            id,
            environment,
            disabled_routes,
        } => (id, Command::Update(environment, disabled_routes)),
        Effect::Stop(id) => (id, Command::Stop),
        _ => return,
    };
    send_to_server(servers, id, command, deliver);
}

/// Starts the task that watches the open files.
fn watch_files(
    writes: &UnboundedSender<Effect>,
    enabled: bool,
    deliver: &Deliver,
) -> (UnboundedSender<watch::Message>, tokio::task::JoinHandle<()>) {
    let (messages, received) = unbounded_channel();
    let deliver = Arc::clone(deliver);
    let report = move |action| deliver(action);
    let watching = Watching::new(messages.clone(), writes.clone(), enabled, report);
    (messages, spawn(watching.run(received)))
}

fn send_to_writer(writes: &UnboundedSender<Effect>, effect: Effect, deliver: &Deliver) {
    if writes.send(effect).is_err() {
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

/// Reads and writes Environment Files and the app's own files, one at a time and in the order
/// asked, so that a look at a file never sees half of the app's own write.
async fn write(
    mut writes: UnboundedReceiver<Effect>,
    places: Places,
    files: Files,
    deliver: Deliver,
) {
    while let Some(effect) = writes.recv().await {
        let (places, files) = (places.clone(), files.clone());
        let write = match &effect {
            Effect::Write { id, revision, .. } => Some((*id, *revision)),
            _ => None,
        };
        let done = spawn_blocking(move || file_work(effect, &places, &files)).await;
        match done {
            Ok(Some(action)) => deliver(action),
            Ok(None) => {}
            Err(error) => deliver(match write {
                // Or the Environment would wait for this write for ever.
                Some((id, revision)) => {
                    let problem = Problem::Failed(error.to_string());
                    Action::Saved(id, revision, Err(problem))
                }
                None => Action::Failed(error.to_string()),
            }),
        }
    }
}

fn file_work(effect: Effect, places: &Places, files: &Files) -> Option<Action> {
    let folder = places.data.as_deref();
    match effect {
        Effect::SaveList(remembered) => {
            let written = store::write(folder?, &remembered);
            written.err().map(Action::Failed)
        }
        Effect::SaveSettings(settings) => {
            let written = store::write_settings(folder?, &settings);
            written.err().map(Action::Failed)
        }
        Effect::Write {
            id,
            path,
            environment,
            revision,
            force,
        } => {
            let written = files.save(&path, &environment, force);
            Some(Action::Saved(id, revision, written))
        }
        Effect::Check(id, path) => {
            let found = files.check(&path)?;
            Some(Action::Disk(id, DiskAction::Found(found)))
        }
        Effect::Known(path, stamp) => {
            files.expect(&path, stamp);
            None
        }
        Effect::Job(job) => {
            let report = jobs::run(job, &places.mockoon);
            Some(Action::Library(LibraryAction::Done(report)))
        }
        _ => None,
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
