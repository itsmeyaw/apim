//! Watching the folders of the open Environment Files. Nothing polls: the system reports changes,
//! and the writer task is then asked to look at the files concerned.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune_fs_watch::{RecursiveMode, Result as WatchResult, WatchEvent, Watcher};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, timeout_at};

use crate::state::{Action, EnvironmentId, FileEffect};

/// How long after a change the file is read. A program that writes in steps, or deletes and then
/// creates, is mostly done by then.
const QUIET: Duration = Duration::from_millis(200);

pub(crate) enum Message {
    Add(EnvironmentId, PathBuf),
    Remove(EnvironmentId),
    Enable(bool),
    Changed(WatchResult<WatchEvent>),
    Stop,
}

/// `path` with the links of its folder followed, so that it compares with what the system reports.
fn resolved(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) => {
            fs::canonicalize(folder).map_or_else(|_| path.to_owned(), |folder| folder.join(name))
        }
        _ => path.to_owned(),
    }
}

struct File {
    path: PathBuf,
    /// The names a change can be reported under: the path, and what a symbolic link leads to.
    names: Vec<PathBuf>,
}

impl File {
    fn new(path: PathBuf) -> Self {
        let mut names = vec![resolved(&path)];
        names.extend(
            fs::canonicalize(&path)
                .ok()
                .filter(|real| *real != names[0]),
        );
        Self { path, names }
    }

    fn folders(&self) -> impl Iterator<Item = &Path> {
        self.names.iter().filter_map(|name| name.parent())
    }
}

pub(crate) struct Watching {
    messages: UnboundedSender<Message>,
    writes: UnboundedSender<FileEffect>,
    report: Box<dyn Fn(Action) + Send>,
    files: HashMap<EnvironmentId, File>,
    watcher: Option<Watcher>,
    folders: HashSet<PathBuf>,
    enabled: bool,
    /// The files to look at when it has been quiet.
    pending: HashSet<EnvironmentId>,
}

impl Watching {
    /// `messages` is the sender of the receiver given to [`Watching::run`].
    pub(crate) fn new(
        messages: UnboundedSender<Message>,
        writes: UnboundedSender<FileEffect>,
        enabled: bool,
        report: impl Fn(Action) + Send + 'static,
    ) -> Self {
        Self {
            messages,
            writes,
            report: Box::new(report),
            files: HashMap::new(),
            watcher: None,
            folders: HashSet::new(),
            enabled,
            pending: HashSet::new(),
        }
    }

    pub(crate) async fn run(mut self, mut received: UnboundedReceiver<Message>) {
        let mut due = None;
        loop {
            let message = match due {
                Some(at) => {
                    let Ok(message) = timeout_at(at, received.recv()).await else {
                        self.look();
                        due = None;
                        continue;
                    };
                    message
                }
                None => received.recv().await,
            };
            match message {
                Some(Message::Add(id, path)) => self.add(id, path),
                Some(Message::Remove(id)) => {
                    self.files.remove(&id);
                    self.sync();
                }
                Some(Message::Enable(enabled)) => {
                    self.enabled = enabled;
                    self.sync();
                    // Changes made while not watching.
                    self.pending.extend(self.files.keys().filter(|_| enabled));
                }
                Some(Message::Changed(event)) => self.changed(event),
                Some(Message::Stop) | None => return,
            }
            if !self.enabled {
                // Changes seen before watching was turned off.
                self.pending.clear();
            }
            if due.is_none() && !self.pending.is_empty() {
                due = Some(Instant::now() + QUIET);
            }
        }
    }

    fn add(&mut self, id: EnvironmentId, path: PathBuf) {
        if self.files.get(&id).is_some_and(|file| file.path == path) {
            return;
        }
        self.files.insert(id, File::new(path));
        self.sync();
        // It may have changed between the reading and the watching.
        if self.enabled {
            self.pending.insert(id);
        }
    }

    /// Makes the watched folders those of the open files.
    fn sync(&mut self) {
        let wanted: HashSet<PathBuf> = if self.enabled {
            let folders = self.files.values().flat_map(File::folders);
            folders.map(Path::to_path_buf).collect()
        } else {
            HashSet::new()
        };
        if wanted.is_empty() {
            self.watcher = None;
            self.folders.clear();
            return;
        }
        if self.watcher.is_none() {
            let messages = self.messages.clone();
            let changed = move |event| drop(messages.send(Message::Changed(event)));
            match Watcher::new(changed) {
                Ok(watcher) => self.watcher = Some(watcher),
                Err(error) => return self.cannot(&error),
            }
        }
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        for folder in self.folders.difference(&wanted) {
            // It is not watched any more either way.
            drop(watcher.unwatch(folder));
        }
        let mut failed = None;
        for folder in wanted.difference(&self.folders) {
            // A folder that a checkout removes and makes again stays watched.
            if let Err(error) = watcher.watch_when_present(folder, RecursiveMode::NonRecursive) {
                failed = Some(error);
            }
        }
        self.folders = wanted;
        if let Some(error) = failed {
            self.cannot(&error);
        }
    }

    fn cannot(&self, error: &rune_fs_watch::Error) {
        let message = format!(
            "Cannot watch the files for changes: {error}. Mockaw notices them at the next save."
        );
        (self.report)(Action::Failed(message));
    }

    fn changed(&mut self, event: WatchResult<WatchEvent>) {
        // After an error or with events lost, any file may have changed.
        let paths = event.ok().filter(|event| !event.rescan).map(|e| e.paths);
        let paths: Option<Vec<PathBuf>> =
            paths.map(|all| all.iter().map(|p| resolved(p)).collect());
        for (&id, file) in &self.files {
            // A change of a folder above a file counts for the file.
            let touched = paths.as_ref().is_none_or(|paths| {
                file.names
                    .iter()
                    .any(|name| paths.iter().any(|path| name.starts_with(path)))
            });
            if touched {
                self.pending.insert(id);
            }
        }
    }

    fn look(&mut self) {
        for id in self.pending.drain() {
            let Some(file) = self.files.get(&id) else {
                continue;
            };
            let check = FileEffect::Check(id, file.path.clone());
            // The writer task is gone only when the app ends.
            drop(self.writes.send(check));
        }
    }
}
