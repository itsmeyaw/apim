//! Changes of an open Environment, and all that follows from one: the rows of its list, the save,
//! what is remembered and the update of its Mock Server. Who makes a change says only what it
//! changes.

use super::{Action, BackgroundEffect, Effect, EnvironmentId, SAVE_DELAY, SaveAction, Workspace};

/// What a change touches, other than what is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Changed {
    /// What the Environment File holds. A running Mock Server gets it when it is time to save.
    Content,
    /// The same, by typing that says which requests Routes are for. Which are duplicates is found
    /// out with the save, as that can take longer than a letter may.
    Requests,
    /// The same, but nothing that says which requests a Route is for.
    Inside,
    /// What the file holds, which a running Mock Server gets at once.
    ContentAtOnce,
    /// Which Routes are switched off. The file does not hold it, and a running Mock Server gets it
    /// at once.
    Switches,
}

impl Workspace {
    /// Carries out a change of the Environment `id` and what follows from it. `change` returns
    /// `None` if it changed nothing but the selection, which is noticed here.
    pub(super) fn change(
        &mut self,
        id: EnvironmentId,
        change: impl FnOnce(&mut Self) -> Option<Changed>,
    ) -> Vec<Effect> {
        let before = self.shown(Some(id));
        let changed = change(self);
        let content = changed.is_some_and(|changed| changed != Changed::Switches);
        let switches = changed == Some(Changed::Switches);
        if let Some(document) = self.environment_mut(id).and_then(|e| e.document_mut()) {
            // Rows show much of a Route: its path, mode, Responses and whether it is ever reached.
            match changed {
                Some(Changed::Content | Changed::ContentAtOnce) => document.refresh(),
                Some(Changed::Requests) => document.refresh_later(),
                Some(Changed::Inside | Changed::Switches) => document.list(),
                None => {}
            }
        }
        let mut effects = Vec::new();
        if self.shown(Some(id)) != before {
            effects.extend(self.remember());
        }
        if switches || changed == Some(Changed::ContentAtOnce) {
            effects.extend(self.update_server(id));
        }
        if content {
            effects.extend(self.edited(id));
        }
        effects
    }

    /// Records an edit, which is saved once nothing follows it for a moment.
    fn edited(&mut self, id: EnvironmentId) -> Option<Effect> {
        let entry = self.environment_mut(id)?;
        entry.save.revision += 1;
        let due = Box::new(Action::Save(SaveAction::Due(id, entry.save.revision)));
        Some(BackgroundEffect::Later(SAVE_DELAY, due).into())
    }
}
