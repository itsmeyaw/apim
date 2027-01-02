//! Changes other programs make to open Environment Files. What the user has not saved is never
//! dropped, and their version, once it is found, never written over, without a choice by the user.

use std::path::PathBuf;

use mockaw_core::{MISSING, Opened, Stamp};

use super::told::repairs;
use super::{
    Content, Document, Effect, EnvironmentId, FileEffect, Problem, Server, WatchMode, WindowEffect,
    Workspace,
};

/// What a look at an Environment File found.
#[derive(Debug)]
pub enum OnDisk {
    /// What the app last read or wrote.
    Same,
    Gone,
    Changed(Stamp, Result<Box<Opened>, String>),
}

/// What an Environment File holds instead, until the user decides.
#[derive(Debug)]
pub enum Disk {
    Changed(Stamp, Box<Opened>),
    /// Why it cannot be read.
    Invalid(Stamp, String),
    Gone,
}

#[derive(Debug)]
pub enum DiskAction {
    Found(OnDisk),
    /// Writes what the app holds over the file.
    KeepMine,
    /// Drops the unsaved edits and takes what the file holds.
    TakeTheirs,
    /// Writes what the app holds to another file, then takes theirs.
    SaveCopy(PathBuf),
}

impl Workspace {
    pub(super) fn disk(&mut self, id: EnvironmentId, action: DiskAction) -> Vec<Effect> {
        match action {
            DiskAction::Found(found) => self.found(id, found),
            DiskAction::KeepMine => self.keep_mine(id),
            DiskAction::TakeTheirs => self.take_theirs(id),
            DiskAction::SaveCopy(path) => self.save_copy(id, path),
        }
    }

    fn found(&mut self, id: EnvironmentId, found: OnDisk) -> Vec<Effect> {
        let ask = self.settings.watch == WatchMode::Ask;
        let off = self.settings.watch == WatchMode::Off;
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let document = match &entry.content {
            Content::Loaded(document) => document,
            // What is being read may be older than what was found: looked at again after it.
            Content::Loading => {
                if !matches!(found, OnDisk::Same) {
                    self.recheck.insert(id);
                }
                return Vec::new();
            }
            // A file that could not be opened is read again when it changes.
            Content::Failed(_) => {
                let OnDisk::Changed(stamp, read) = found else {
                    return Vec::new();
                };
                let mut effects = vec![FileEffect::Known(entry.path.clone(), stamp).into()];
                effects.extend(self.loaded(id, read));
                return effects;
            }
        };
        match found {
            OnDisk::Same => self.settled(id),
            // Looked at before watching was turned off: the next save notices it.
            _ if off && !entry.save.dirty() && entry.disk.is_none() => Vec::new(),
            // A new file that could not be written was never there.
            OnDisk::Gone if entry.save.new && entry.save.problem != Some(Problem::Changed) => {
                Vec::new()
            }
            // What was in its place is gone, so nothing is lost by writing it.
            OnDisk::Gone if entry.save.new => {
                let mut effects = vec![FileEffect::Known(entry.path.clone(), MISSING).into()];
                effects.extend(self.settled(id));
                effects
            }
            OnDisk::Gone => self.hold(id, Disk::Gone),
            OnDisk::Changed(stamp, Err(reason)) => self.hold(id, Disk::Invalid(stamp, reason)),
            OnDisk::Changed(stamp, Ok(theirs)) => {
                if theirs.environment == document.environment {
                    let mut effects = vec![FileEffect::Known(entry.path.clone(), stamp).into()];
                    effects.extend(self.settled(id));
                    effects
                } else if ask || entry.save.dirty() {
                    self.hold(id, Disk::Changed(stamp, theirs))
                } else {
                    self.take(id, stamp, *theirs)
                }
            }
        }
    }

    /// The file holds what is expected again, so nothing is held back.
    fn settled(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let held = entry.disk.take().is_some();
        if !held && entry.save.problem != Some(Problem::Changed) {
            return Vec::new();
        }
        entry.save.problem = None;
        self.write_when_free(id).into_iter().collect()
    }

    /// Stops writing the file until the user decides.
    fn hold(&mut self, id: EnvironmentId, disk: Disk) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let said = match &disk {
            Disk::Changed(..) => "was changed on disk",
            Disk::Invalid(..) => "can no longer be read from disk",
            Disk::Gone => "was deleted or moved on disk",
        };
        let said = format!("The file of {} {said}", entry.name());
        entry.save.problem = Some(Problem::Changed);
        let new = entry.disk.replace(disk).is_none();
        new.then_some(WindowEffect::Announce(said).into())
            .into_iter()
            .collect()
    }

    /// Replaces the Environment with what the file holds, keeping the selection.
    fn take(&mut self, id: EnvironmentId, stamp: Stamp, mut theirs: Opened) -> Vec<Effect> {
        let undo = self.undo.take().filter(|undo| undo.id != id);
        self.undo = undo;
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        entry.disk = None;
        entry.save.problem = None;
        entry.save.saved = entry.save.revision;
        entry.repairs = repairs(&mut theirs);
        let mut document = Document::new(theirs);
        if let Content::Loaded(old) = &entry.content {
            document.carry_over(old);
        }
        entry.content = Content::Loaded(Box::new(document));
        let name = entry.name();
        let serving = matches!(entry.server, Server::Running { .. });
        entry.stale |= entry.server.is_starting();
        let mut effects = vec![FileEffect::Known(entry.path.clone(), stamp).into()];
        // Mockoon restarts a running server with the new content.
        if serving {
            effects.extend(self.start(id, true));
        }
        effects.extend(self.tell(format!("Reloaded {name} from disk")));
        effects.extend(self.remember());
        effects
    }

    fn keep_mine(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let Some(disk) = entry.disk.take() else {
            return Vec::new();
        };
        entry.save.problem = None;
        // An unsaved edit keeps its number: its timer, which also updates the Mock Server, goes by it.
        let waited = !entry.save.dirty() && entry.save.write_again();
        let mut effects = Vec::new();
        match disk {
            // Only the version the user was told of is written over.
            Disk::Changed(stamp, _) | Disk::Invalid(stamp, _) => {
                effects.push(FileEffect::Known(entry.path.clone(), stamp).into());
            }
            Disk::Gone => effects.push(FileEffect::Known(entry.path.clone(), MISSING).into()),
        }
        effects.extend(self.write_when_free(id));
        if waited {
            effects.extend(self.update_server(id));
        }
        effects
    }

    fn take_theirs(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        match entry.disk.take() {
            Some(Disk::Changed(stamp, theirs)) => self.take(id, stamp, *theirs),
            other => {
                entry.disk = other;
                Vec::new()
            }
        }
    }

    fn save_copy(&mut self, id: EnvironmentId, path: PathBuf) -> Vec<Effect> {
        let Some(mut effects) = self.duplicate(id, path) else {
            return Vec::new();
        };
        if let Some(entry) = self.environment_mut(id) {
            // The edits are in the copy now.
            entry.save.saved = entry.save.revision;
        }
        effects.extend(self.take_theirs(id));
        effects
    }
}
