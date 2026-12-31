//! What the window shows about updates of the app (docs/adr/0005). The work is in [`crate::update`].

use std::time::Duration;

use super::{Action, Effect, Workspace};

/// How often a running app asks itself whether the daily check is due. An hour, not a day, as a
/// timer does not run on while the computer sleeps.
const LOOK: Duration = Duration::from_hours(1);

/// How this copy was installed, and so who may replace it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// The app replaces itself.
    Itself,
    Homebrew,
    Scoop,
    Deb,
    /// The user put these files there, as with the portable `.zip`.
    Manual,
    /// On a disk image, translocated, or somewhere this user cannot write.
    Unwritable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: Option<String>,
}

/// What the update feed holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Newer(Release),
    Current,
    /// An older version than this one, which is never installed.
    Older(String),
    /// Nothing for this system.
    NoDownload,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Idle,
    /// Asked by the user. A check the app makes by itself shows nothing while it runs.
    Checking,
    Current,
    Failed(String),
    Available(Release),
    /// With the share that has arrived, in percent, once it is known.
    Downloading(Release, Option<u8>),
    /// Downloaded and checked, and waiting for the user to agree to the restart.
    Ready(Release),
    Installing(Release),
}

#[derive(Debug, Default)]
pub struct Update {
    /// `None` for a build without a key, which cannot check for updates.
    pub install: Option<Install>,
    pub step: Step,
    /// Whether the dialog is open.
    pub open: bool,
    /// Whether the notice was closed.
    pub hidden: bool,
    /// Counts the downloads, so that a cancelled one says nothing more.
    attempt: u64,
}

#[derive(Debug)]
pub enum UpdateAction {
    /// The app started.
    Launched,
    /// Time to look whether the daily check is due.
    Due,
    /// The user asked to check.
    Ask,
    Checked {
        manual: bool,
        found: Result<Found, String>,
    },
    Show,
    Close,
    HideNotice,
    Download,
    Progress(u64, u8),
    Downloaded(u64, Result<Release, String>),
    Cancel,
    /// The user agreed to the restart.
    Install,
    /// The installer waits for the app to end. `Ok(true)` asks the app to start itself again.
    HandedOff(Result<bool, String>),
    /// The last update did not start, and the version before it was put back.
    Restored(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum UpdateEffect {
    /// Looks whether the last update was put back.
    Restored,
    Check {
        manual: bool,
    },
    Download(u64),
    Cancel,
    HandOff,
}

fn found(found: Result<Found, String>) -> Step {
    match found {
        Ok(Found::Newer(release)) => Step::Available(release),
        Ok(Found::Current) => Step::Current,
        Ok(Found::Older(version)) => Step::Failed(format!(
            "The update server offers Mockaw {version}, which is older than this one. Nothing was \
             changed."
        )),
        Ok(Found::NoDownload) => Step::Failed(
            "The latest release has no download for this system. Nothing was changed.".to_owned(),
        ),
        Err(reason) => Step::Failed(reason),
    }
}

impl Workspace {
    /// The end of the app, or the start of the installer if the user agreed to an update.
    pub(super) fn quit_effect(&mut self) -> Effect {
        if matches!(self.update.step, Step::Installing(_)) {
            self.quitting = false;
            Effect::AppUpdate(UpdateEffect::HandOff)
        } else {
            Effect::Quit
        }
    }

    pub(super) fn check_automatically(&self) -> Option<Effect> {
        let due = self.update.install.is_some() && self.settings.check_for_updates;
        due.then_some(Effect::AppUpdate(UpdateEffect::Check { manual: false }))
    }

    fn checked(&mut self, manual: bool, result: Result<Found, String>) {
        let update = &mut self.update;
        if manual {
            if update.step == Step::Checking {
                update.step = found(result);
            }
            return;
        }
        // Silent unless there is news, and never in the way of what the user started.
        let quiet = matches!(
            update.step,
            Step::Idle | Step::Current | Step::Failed(_) | Step::Available(_)
        );
        if quiet && let Ok(Found::Newer(release)) = result {
            let next = Step::Available(release);
            update.hidden &= update.step == next;
            update.step = next;
        }
    }

    fn ask(&mut self) -> Vec<Effect> {
        let update = &mut self.update;
        update.open = true;
        let busy = matches!(
            update.step,
            Step::Checking | Step::Downloading(..) | Step::Ready(_) | Step::Installing(_)
        );
        if busy || update.install.is_none() {
            return Vec::new();
        }
        update.step = Step::Checking;
        vec![Effect::AppUpdate(UpdateEffect::Check { manual: true })]
    }

    fn download(&mut self) -> Vec<Effect> {
        let update = &mut self.update;
        let Step::Available(release) = &update.step else {
            return Vec::new();
        };
        if update.install != Some(Install::Itself) {
            return Vec::new();
        }
        update.step = Step::Downloading(release.clone(), None);
        update.attempt += 1;
        vec![Effect::AppUpdate(UpdateEffect::Download(update.attempt))]
    }

    fn downloaded(&mut self, attempt: u64, result: Result<Release, String>) {
        let update = &mut self.update;
        if attempt != update.attempt || !matches!(update.step, Step::Downloading(..)) {
            return;
        }
        match result {
            Ok(release) => {
                update.step = Step::Ready(release);
                update.hidden = false;
            }
            Err(reason) => {
                update.step = Step::Failed(reason);
                update.open = true;
            }
        }
    }

    /// Unsaved edits are written first. The installer starts once they are.
    fn install(&mut self) -> Vec<Effect> {
        let Step::Ready(release) = &self.update.step else {
            return Vec::new();
        };
        self.update.step = Step::Installing(release.clone());
        if self.unsaved().next().is_none() {
            return vec![self.quit_effect()];
        }
        self.save(Action::Quit)
    }

    /// Takes back the agreement to restart, when the app is not to quit after all.
    pub(super) fn keep_update(&mut self) {
        if let Step::Installing(release) = &self.update.step {
            self.update.step = Step::Ready(release.clone());
        }
    }

    fn handed_off(&mut self, result: Result<bool, String>) -> Vec<Effect> {
        match result {
            Ok(relaunch) => {
                // Or the quit that follows would start the installer again.
                self.update.step = Step::Idle;
                self.update.open = false;
                vec![if relaunch {
                    Effect::Relaunch
                } else {
                    Effect::Quit
                }]
            }
            Err(reason) => {
                self.update.step = Step::Failed(reason);
                self.update.open = true;
                Vec::new()
            }
        }
    }

    fn cancel(&mut self) -> Vec<Effect> {
        let Step::Downloading(release, _) = &self.update.step else {
            return Vec::new();
        };
        self.update.step = Step::Available(release.clone());
        vec![Effect::AppUpdate(UpdateEffect::Cancel)]
    }

    pub(super) fn update(&mut self, action: UpdateAction) -> Vec<Effect> {
        use UpdateAction as A;
        match action {
            A::Launched => {
                let Some(install) = self.update.install else {
                    return Vec::new();
                };
                let restored = (install == Install::Itself)
                    .then_some(Effect::AppUpdate(UpdateEffect::Restored));
                let mut effects: Vec<Effect> = restored.into_iter().collect();
                effects.extend(self.update(A::Due));
                effects
            }
            A::Due => {
                let mut effects: Vec<Effect> = self.check_automatically().into_iter().collect();
                let due = Box::new(Action::AppUpdate(A::Due));
                effects.push(Effect::Later(LOOK, due));
                effects
            }
            A::Ask => self.ask(),
            A::Checked { manual, found } => {
                self.checked(manual, found);
                Vec::new()
            }
            A::Show => {
                self.update.open = true;
                Vec::new()
            }
            A::Close => {
                self.update.open = false;
                Vec::new()
            }
            A::HideNotice => {
                self.update.hidden = true;
                Vec::new()
            }
            A::Download => self.download(),
            A::Progress(attempt, percent) => {
                if attempt == self.update.attempt
                    && let Step::Downloading(_, shown) = &mut self.update.step
                {
                    *shown = Some(percent);
                }
                Vec::new()
            }
            A::Downloaded(attempt, result) => {
                self.downloaded(attempt, result);
                Vec::new()
            }
            A::Cancel => self.cancel(),
            A::Install => self.install(),
            A::HandedOff(result) => self.handed_off(result),
            A::Restored(words) => {
                self.messages.push(words);
                Vec::new()
            }
        }
    }
}
