//! Autosave: what of an Environment is not yet in its file, and what follows from that for closing
//! and quitting. The writes themselves happen one at a time outside the state.

use super::{Action, Content, Effect, EnvironmentId, SAVE_DELAY, Workspace};

/// Why an Environment File does not hold the latest edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Failed(String),
    /// Another program changed or removed the file since it was read. Nothing more is written.
    Changed,
}

#[derive(Debug, Default)]
pub struct Save {
    /// Counts the edits.
    pub(super) revision: u64,
    /// The last edit that is in the file.
    pub(super) saved: u64,
    /// The last edit nothing followed for a while.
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
}

impl Workspace {
    /// The Environments with edits their files do not hold.
    pub fn unsaved(&self) -> impl Iterator<Item = &super::OpenEnvironment> {
        self.environments.iter().filter(|e| e.save.dirty())
    }

    /// Records an edit. `listened` is what a running Mock Server listened on before it.
    pub(super) fn edited(
        &mut self,
        id: EnvironmentId,
        listened: Option<&(String, u16, mockaw_core::TlsOptions)>,
    ) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if entry.serving() && entry.listens_on().as_ref() != listened {
            entry.needs_restart = true;
        }
        entry.save.revision += 1;
        let due = Box::new(Action::SaveDue(id, entry.save.revision));
        vec![Effect::Later(SAVE_DELAY, due)]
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
        Some(Effect::Write {
            id,
            path: entry.path.clone(),
            environment: Box::new(document.environment.clone()),
            revision: save.revision,
            force: save.force,
        })
    }

    /// The first write of a new Environment File, which the user chose to create or replace.
    pub(super) fn write_new(&mut self, id: EnvironmentId) -> Option<Effect> {
        let entry = self.environment_mut(id)?;
        entry.save.revision += 1;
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

    fn save_due(&mut self, id: EnvironmentId, revision: u64) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if entry.save.revision != revision {
            return Vec::new();
        }
        entry.save.due = revision;
        let mut effects: Vec<Effect> = self.update_server(id).into_iter().collect();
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
            let mut effects = vec![Effect::Announce(said)];
            // To show the user what the file holds now.
            if changed {
                effects.push(Effect::Check(id, entry.path.clone()));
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
            effects.push(Effect::Quit);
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
        let mut effects: Vec<Effect> = self.unsaved().map(|e| Effect::Abandon(e.id)).collect();
        for entry in &mut self.environments {
            entry.save.saved = entry.save.revision;
        }
        effects.push(Effect::Quit);
        effects
    }

    fn discard(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let mut effects = vec![Effect::Abandon(id)];
        effects.extend(self.remove(id));
        effects
    }

    pub(super) fn save(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::SaveDue(id, revision) => self.save_due(id, revision),
            Action::Saved(id, revision, result) => self.saved(id, revision, result),
            Action::Close(id) => self.close(id),
            Action::Discard(id) => self.discard(id),
            Action::KeepOpen(id) => {
                if let Some(entry) = self.environment_mut(id) {
                    entry.closing = false;
                }
                Vec::new()
            }
            Action::RetrySave(id) => self.write_when_free(id).into_iter().collect(),
            // The last chance: also send what a write on its way does not hold.
            Action::Flush => {
                let mut effects = self.remember();
                effects.extend(self.write_everything(false));
                effects
            }
            Action::Quit => {
                let pending = self.unsaved().next().is_some();
                self.quitting = pending;
                self.write_everything(true)
            }
            Action::CancelQuit => {
                self.quitting = false;
                Vec::new()
            }
            Action::QuitWithoutSaving => self.quit_without_saving(),
            _ => Vec::new(),
        }
    }
}
