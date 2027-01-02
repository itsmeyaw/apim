//! Imports of `OpenAPI` specifications. Where to save the new Environment is asked about one at a
//! time, and not while an import still runs: so a file that one is about to make is not chosen
//! again and replaced.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mockaw_server::is_url;

use super::{
    Action, BackgroundEffect, Effect, EnvironmentId, FileEffect, Job, LibraryAction, WindowEffect,
    Workspace,
};

/// How often a question that waits for another file dialog is tried again.
const RETRY_DIALOG: Duration = Duration::from_millis(500);
/// How long an import runs before the user is told that the next one waits for it.
const MOMENT: Duration = Duration::from_secs(1);
/// How long the next question waits for an import that does not report. Longer than reading a
/// specification and what it refers to may take.
const GIVE_UP: Duration = Duration::from_secs(180);

/// A step in asking where to save what specifications describe.
#[derive(Debug)]
pub enum ImportStep {
    /// Asks about this specification, a path or a URL, after those that wait.
    Ask(String),
    /// The file chosen for the first that waits, or none.
    Answered(Option<PathBuf>),
    /// Another file dialog is open.
    Busy,
    /// Asks again after [`ImportStep::Busy`].
    Again,
    /// Says why the next one waits, if an import still runs.
    Slow,
    /// Stops waiting for the import with this number.
    GiveUp(u64),
}

#[derive(Debug, Default)]
pub(super) struct Imports {
    /// Specifications whose new Environment File is still to be asked about.
    waiting: VecDeque<String>,
    /// The question about the first of them is open.
    asking: bool,
    /// Imports that have not reported.
    running: Vec<Running>,
    /// What was last said about the wait.
    told: Option<String>,
    started: u64,
}

#[derive(Debug)]
struct Running {
    into: PathBuf,
    number: u64,
    /// The queue goes on without it. Its file stays taken.
    given_up: bool,
}

fn later(delay: Duration, step: ImportStep) -> Effect {
    let action = Action::Library(LibraryAction::Queue(step));
    BackgroundEffect::Later(delay, Box::new(action)).into()
}

impl Workspace {
    pub(super) fn queue(&mut self, step: ImportStep) -> Vec<Effect> {
        match step {
            ImportStep::Ask(specification) => {
                if !self.imports.waiting.contains(&specification) {
                    self.imports.waiting.push_back(specification);
                }
                self.ask_next()
            }
            ImportStep::Answered(into) => {
                self.imports.asking = false;
                self.imports.told = None;
                let specification = self.imports.waiting.pop_front();
                let chosen = specification.zip(into);
                let mut effects = chosen.map_or_else(Vec::new, |(specification, into)| {
                    self.import(specification, into)
                });
                effects.extend(self.ask_next());
                effects
            }
            ImportStep::Busy => {
                let mut effects = self.say_waits("until the open file dialog is closed");
                effects.push(later(RETRY_DIALOG, ImportStep::Again));
                effects
            }
            ImportStep::Again => {
                self.imports.asking = false;
                self.ask_next()
            }
            ImportStep::Slow => {
                if self.imports.asking || !self.import_runs() {
                    return Vec::new();
                }
                self.say_waits("until the running import is done")
            }
            ImportStep::GiveUp(number) => {
                let running = self.imports.running.iter_mut();
                for import in running.filter(|r| r.number == number) {
                    import.given_up = true;
                }
                self.ask_next()
            }
        }
    }

    fn import_runs(&self) -> bool {
        self.imports.running.iter().any(|r| !r.given_up)
    }

    fn ask_next(&mut self) -> Vec<Effect> {
        if self.imports.asking {
            return Vec::new();
        }
        let Some(specification) = self.imports.waiting.front().cloned() else {
            return Vec::new();
        };
        if self.import_runs() {
            return vec![later(MOMENT, ImportStep::Slow)];
        }
        self.imports.asking = true;
        vec![WindowEffect::AskDestination(specification).into()]
    }

    /// Says once why the first that waits does so.
    fn say_waits(&mut self, until: &str) -> Vec<Effect> {
        let Some(specification) = self.imports.waiting.front() else {
            return Vec::new();
        };
        let name = Path::new(specification).file_name().unwrap_or_default();
        let words = format!("{} waits {until}", name.to_string_lossy());
        if self.imports.told.as_ref() == Some(&words) {
            return Vec::new();
        }
        self.imports.told = Some(words.clone());
        self.tell(words)
    }

    /// Takes the entry of a specification off the list again and has it imported.
    pub(super) fn specification(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(position) = self.environments.iter().position(|e| e.id == id) else {
            return Vec::new();
        };
        let entry = &self.environments[position];
        let (specification, before) = (entry.path.display().to_string(), entry.before);
        // Without one opened after it, the selection goes back to where it was.
        let last = position + 1 == self.environments.len();
        if self.selected == Some(id)
            && last
            && let Some(before) = before.filter(|&before| self.environment(before).is_some())
        {
            self.select(Some(before));
        }
        let mut effects = self.remove(id);
        effects.extend(self.queue(ImportStep::Ask(specification)));
        effects
    }

    /// Makes the Environment File `into` from a specification, a path or a URL.
    pub(super) fn import(&mut self, specification: String, into: PathBuf) -> Vec<Effect> {
        if self.refuse_open(&into) {
            return Vec::new();
        }
        if self.imports.running.iter().any(|r| r.into == into) {
            let message = format!(
                "Cannot import {specification}: another import is still writing {}, so choose \
                 another name",
                into.display()
            );
            self.messages.push(message);
            return Vec::new();
        }
        self.imports.started += 1;
        let number = self.imports.started;
        self.imports.running.push(Running {
            into: into.clone(),
            number,
            given_up: false,
        });
        // A URL can take a while, during which nothing else would say that something happens.
        let reading = is_url(&specification).then(|| format!("Reading {specification}…"));
        let mut effects = reading.map_or_else(Vec::new, |words| self.tell(words));
        effects.push(
            FileEffect::Job(Job::Import {
                specification,
                into,
            })
            .into(),
        );
        effects.push(later(GIVE_UP, ImportStep::GiveUp(number)));
        effects
    }

    /// The import that was to make `into` is over, well or badly.
    pub(super) fn imported(
        &mut self,
        into: PathBuf,
        result: Result<Vec<String>, String>,
    ) -> Vec<Effect> {
        self.imports.running.retain(|r| r.into != into);
        let mut effects = match result {
            Ok(left_out) => {
                let effects = self.open(vec![into]);
                // Which is the one just opened.
                if let Some(id) = self.selected {
                    self.set_left_out(id, left_out);
                }
                effects
            }
            Err(problem) => {
                self.messages.push(problem);
                Vec::new()
            }
        };
        effects.extend(self.ask_next());
        effects
    }
}
