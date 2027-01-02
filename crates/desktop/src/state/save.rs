//! Autosave: what of an Environment is not yet in its file, and what follows from that for closing
//! and quitting. The writes themselves happen one at a time outside the state.

use super::{
    BackgroundEffect, Content, Effect, EnvironmentId, FileEffect, WindowEffect, Workspace,
};

/// Why an Environment File does not hold the latest edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Failed(String),
    /// Another program changed or removed the file since it was read. Nothing more is written.
    Changed,
}

/// What is saved, and what ends only once everything is.
#[derive(Debug)]
pub enum SaveAction {
    /// Nothing was edited for a moment after the edit with this number.
    Due(EnvironmentId, u64),
    /// The file of an Environment holds the edits up to this number, or could not be written.
    Saved(EnvironmentId, u64, Result<(), Problem>),
    Retry(EnvironmentId),
    /// Writes everything unsaved now.
    Flush,
    /// Closes, after writing what is unsaved.
    Close(EnvironmentId),
    /// Closes and drops what is unsaved.
    Discard(EnvironmentId),
    KeepOpen(EnvironmentId),
    /// The user asked to quit and there are unsaved edits.
    Quit,
    CancelQuit,
    QuitWithoutSaving,
}

#[derive(Debug, Default)]
pub struct Save {
    /// Counts the edits.
    pub(super) revision: u64,
    /// The last edit that is in the file.
    pub(super) saved: u64,
    /// The last edit that does not wait for its timer.
    due: u64,
    /// The last edit sent to be written.
    writing: Option<u64>,
    /// Writes without looking at what the file holds.
    force: bool,
    /// The file has never been written.
    pub(super) new: bool,
    pub problem: Option<Problem>,
}

impl Save {
    /// Whether there are edits the file does not hold.
    pub fn dirty(&self) -> bool {
        self.revision != self.saved
    }

    /// Gives what is saved a new number, so that it is written again. Returns whether the last edit
    /// still waited for its timer, which does nothing for an old number.
    pub(super) fn write_again(&mut self) -> bool {
        let waited = self.due != self.revision;
        self.revision += 1;
        self.due = self.revision;
        waited
    }
}

impl Workspace {
    /// The Environments with edits their files do not hold.
    pub fn unsaved(&self) -> impl Iterator<Item = &super::OpenEnvironment> {
        self.environments.iter().filter(|e| e.save.dirty())
    }

    /// A write of what is unsaved now, unless the file must not be written.
    fn write(&mut self, id: EnvironmentId) -> Option<Effect> {
        let entry = self.environment_mut(id)?;
        let save = &mut entry.save;
        if !save.dirty() || save.problem == Some(Problem::Changed) {
            return None;
        }
        let Content::Loaded(document) = &entry.content else {
            return None;
        };
        save.writing = Some(save.revision);
        Some(
            FileEffect::Write {
                id,
                path: entry.path.clone(),
                environment: Box::new(document.environment.clone()),
                revision: save.revision,
                force: save.force,
            }
            .into(),
        )
    }

    /// The first write of a new Environment File, which the user chose to create or replace.
    pub(super) fn write_new(&mut self, id: EnvironmentId) -> Option<Effect> {
        let entry = self.environment_mut(id)?;
        entry.save.revision += 1;
        // Written at once: no timer follows.
        entry.save.due = entry.save.revision;
        entry.save.force = true;
        entry.save.new = true;
        self.write(id)
    }

    /// Writes what is unsaved, unless a write is on its way already.
    pub(super) fn write_when_free(&mut self, id: EnvironmentId) -> Option<Effect> {
        let busy = self.environment(id)?.save.writing.is_some();
        (!busy).then(|| self.write(id)).flatten()
    }

    fn write_everything(&mut self, when_free: bool) -> Vec<Effect> {
        let ids: Vec<EnvironmentId> = self.unsaved().map(|e| e.id).collect();
        ids.into_iter()
            .filter_map(|id| {
                if when_free {
                    self.write_when_free(id)
                } else {
                    self.write(id)
                }
            })
            .collect()
    }

    /// What waits for a pause in the edits, other than the save.
    pub(super) fn edits_paused(&mut self, id: EnvironmentId) -> Option<Effect> {
        self.environment_mut(id)?.document_mut()?.settle();
        self.update_server(id)
    }

    fn save_due(&mut self, id: EnvironmentId, revision: u64) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if entry.save.revision != revision {
            return Vec::new();
        }
        entry.save.due = revision;
        let mut effects: Vec<Effect> = self.edits_paused(id).into_iter().collect();
        effects.extend(self.write_when_free(id));
        effects
    }

    fn saved(
        &mut self,
        id: EnvironmentId,
        revision: u64,
        result: Result<(), Problem>,
    ) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let (save, closing) = (&mut entry.save, entry.closing);
        if save.writing == Some(revision) {
            save.writing = None;
        }
        if let Err(problem) = result {
            let reason = match &problem {
                Problem::Failed(reason) => reason.clone(),
                Problem::Changed => "the file was changed by another program".to_owned(),
            };
            let changed = problem == Problem::Changed;
            save.problem = Some(problem);
            let said = format!("{} is not saved: {reason}", entry.name());
            let mut effects = vec![WindowEffect::Announce(said).into()];
            // To show the user what the file holds now.
            if changed {
                effects.push(FileEffect::Check(id, entry.path.clone()).into());
            }
            return effects;
        }
        save.saved = save.saved.max(revision);
        save.problem = None;
        save.force = false;
        save.new = false;
        let mut effects = Vec::new();
        if save.due > save.saved || closing || self.quitting {
            effects.extend(self.write_when_free(id));
        }
        if closing && self.environment(id).is_some_and(|e| !e.save.dirty()) {
            effects.extend(self.remove(id));
        }
        if self.quitting && self.unsaved().next().is_none() {
            effects.push(self.quit_effect());
        }
        effects
    }

    fn close(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if !entry.save.dirty() {
            return self.remove(id);
        }
        entry.closing = true;
        self.write_when_free(id).into_iter().collect()
    }

    fn quit_without_saving(&mut self) -> Vec<Effect> {
        let mut effects: Vec<Effect> = self
            .unsaved()
            .map(|e| BackgroundEffect::Abandon(e.id).into())
            .collect();
        for entry in &mut self.environments {
            entry.save.saved = entry.save.revision;
        }
        effects.push(self.quit_effect());
        effects
    }

    fn discard(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let mut effects = vec![BackgroundEffect::Abandon(id).into()];
        effects.extend(self.remove(id));
        effects
    }

    pub(super) fn save(&mut self, action: SaveAction) -> Vec<Effect> {
        match action {
            SaveAction::Due(id, revision) => self.save_due(id, revision),
            SaveAction::Saved(id, revision, result) => self.saved(id, revision, result),
            SaveAction::Close(id) => self.close(id),
            SaveAction::Discard(id) => self.discard(id),
            SaveAction::KeepOpen(id) => {
                if let Some(entry) = self.environment_mut(id) {
                    entry.closing = false;
                }
                Vec::new()
            }
            SaveAction::Retry(id) => self.write_when_free(id).into_iter().collect(),
            // The last chance: also send what a write on its way does not hold.
            SaveAction::Flush => {
                let mut effects = self.remember();
                effects.extend(self.write_everything(false));
                effects
            }
            SaveAction::Quit => {
                let pending = self.unsaved().next().is_some();
                self.quitting = pending;
                self.write_everything(true)
            }
            SaveAction::CancelQuit => {
                self.quitting = false;
                self.keep_update();
                Vec::new()
            }
            SaveAction::QuitWithoutSaving => self.quit_without_saving(),
        }
    }
}
