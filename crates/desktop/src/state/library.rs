//! Ways to get an Environment into the app, and out of it: copies of Mockoon's, the example,
//! duplicates and `OpenAPI` specifications.

use std::collections::HashSet;
use std::path::PathBuf;

use mockaw_core::openapi::Format;
use mockaw_core::{Environment, Opened};

use super::{Content, Document, Effect, EnvironmentId, View, Workspace};

/// An Environment of Mockoon's that can be copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Mockoon's file, which is only read.
    pub source: PathBuf,
    /// The name of the copy.
    pub file_name: String,
    pub name: String,
    pub uuid: String,
    /// Why it cannot be copied.
    pub problem: Option<String>,
    /// UUIDs of the Routes Mockoon had switched off.
    pub disabled_routes: Vec<String>,
    /// UUIDs of the Folders Mockoon had closed.
    pub collapsed_folders: Vec<String>,
    pub chosen: bool,
}

/// The question whether to copy Mockoon's Environments.
#[derive(Debug, Default)]
pub struct Offer {
    pub searching: bool,
    pub candidates: Vec<Candidate>,
}

/// Work on files for the library.
#[derive(Debug)]
pub enum Job {
    /// `None` looks in the usual places.
    FindMockoon {
        folder: Option<PathBuf>,
        asked: bool,
        /// Counts the searches, so that only the newest one's result is taken.
        search: u64,
    },
    CopyMockoon {
        candidates: Vec<Candidate>,
        into: PathBuf,
    },
    Example {
        into: PathBuf,
    },
    Import {
        specification: PathBuf,
        into: PathBuf,
    },
    Export {
        environment: Box<Environment>,
        to: PathBuf,
        format: Format,
    },
}

/// What came of a [`Job`].
#[derive(Debug)]
pub enum Report {
    Mockoon {
        candidates: Vec<Candidate>,
        asked: bool,
        search: u64,
    },
    /// Files that are now to be opened.
    Added {
        paths: Vec<PathBuf>,
        /// The copied Environments of Mockoon, for what their files do not hold.
        copied: Vec<Candidate>,
        problems: Vec<String>,
    },
    Exported(Result<PathBuf, String>),
}

#[derive(Debug)]
pub enum LibraryAction {
    /// Looks for Mockoon's Environments, in the given folder of Mockoon's or the usual places.
    FindMockoon(Option<PathBuf>),
    Choose(usize),
    CopyChosen,
    DismissOffer,
    Example,
    Duplicate(EnvironmentId, PathBuf),
    Import {
        specification: PathBuf,
        into: PathBuf,
    },
    Export(EnvironmentId, PathBuf, Format),
    Done(Report),
}

/// Good news that goes away by itself.
#[derive(Debug)]
pub struct Note {
    pub words: String,
    /// Counts the notes, to tell one from the next.
    pub number: u64,
}

impl Workspace {
    /// Says what went well, on screen and to screen readers.
    pub(super) fn tell(&mut self, words: String) -> Vec<Effect> {
        self.notes += 1;
        let number = self.notes;
        self.note = Some(super::Note {
            words: words.clone(),
            number,
        });
        let hide = Box::new(super::Action::HideNote(number));
        vec![
            Effect::Later(super::NOTE_TIME, hide),
            Effect::Announce(words),
        ]
    }

    pub(super) fn library(&mut self, action: LibraryAction) -> Vec<Effect> {
        match action {
            LibraryAction::FindMockoon(folder) => {
                self.offer = Some(Offer {
                    searching: true,
                    candidates: Vec::new(),
                });
                vec![self.find_mockoon(folder, true)]
            }
            LibraryAction::Choose(index) => {
                let offer = self.offer.as_mut();
                let candidate = offer.and_then(|o| o.candidates.get_mut(index));
                if let Some(candidate) = candidate.filter(|c| c.problem.is_none()) {
                    candidate.chosen = !candidate.chosen;
                }
                Vec::new()
            }
            LibraryAction::CopyChosen => self.copy_chosen(),
            LibraryAction::DismissOffer => {
                self.offer = None;
                Vec::new()
            }
            LibraryAction::Example => self.job_in_storage(|into| Job::Example { into }),
            LibraryAction::Duplicate(id, path) => self.duplicate(id, path).unwrap_or_default(),
            LibraryAction::Import {
                specification,
                into,
            } => {
                if self.refuse_open(&into) {
                    return Vec::new();
                }
                vec![Effect::Job(Job::Import {
                    specification,
                    into,
                })]
            }
            LibraryAction::Export(id, to, format) => self.export(id, to, format),
            LibraryAction::Done(report) => self.done(report),
        }
    }

    /// Starts a search for Mockoon's Environments, which replaces any that still runs.
    pub(super) fn find_mockoon(&mut self, folder: Option<PathBuf>, asked: bool) -> Effect {
        self.searches += 1;
        Effect::Job(Job::FindMockoon {
            folder,
            asked,
            search: self.searches,
        })
    }

    fn job_in_storage(&mut self, job: impl FnOnce(PathBuf) -> Job) -> Vec<Effect> {
        if let Some(folder) = self.storage_folder() {
            vec![Effect::Job(job(folder))]
        } else {
            let message = "There is no folder to put new Environments in. Set one in Settings.";
            self.messages.push(message.to_owned());
            Vec::new()
        }
    }

    fn copy_chosen(&mut self) -> Vec<Effect> {
        let Some(offer) = self.offer.take() else {
            return Vec::new();
        };
        let candidates: Vec<Candidate> =
            offer.candidates.into_iter().filter(|c| c.chosen).collect();
        if candidates.is_empty() {
            return Vec::new();
        }
        self.job_in_storage(|into| Job::CopyMockoon { candidates, into })
    }

    /// Whether `path` is open already, which the user is then told.
    pub(super) fn refuse_open(&mut self, path: &std::path::Path) -> bool {
        let open = self.environments.iter().any(|e| e.path == path);
        if open {
            let message = format!("{} is already open.", path.display());
            self.messages.push(message);
        }
        open
    }

    /// A copy of an Environment in a new file, with new UUIDs and its own port. `None` if it
    /// cannot be made.
    pub(super) fn duplicate(&mut self, id: EnvironmentId, path: PathBuf) -> Option<Vec<Effect>> {
        if self.refuse_open(&path) {
            return None;
        }
        let position = self.environments.iter().position(|e| e.id == id)?;
        let original = &self.environments[position].document()?.environment;
        // Everything the original holds counts as taken, so the copy renews all of it.
        let mut taken = HashSet::new();
        original.clone().renew_duplicate_uuids(&mut taken);
        let mut copy = original.clone();
        copy.renew_duplicate_uuids(&mut taken);
        copy.name.push_str(" (copy)");
        copy.port = self.free_port();
        Some(self.add_new(position + 1, path, copy))
    }

    /// Lists, selects and writes an Environment that has no file yet.
    pub(super) fn add_new(
        &mut self,
        position: usize,
        path: PathBuf,
        environment: Environment,
    ) -> Vec<Effect> {
        let (id, _) = self.add(position, path);
        self.selected = Some(id);
        self.view = View::Routes;
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let opened = Opened {
            environment,
            repairs: Vec::new(),
            disabled_routes: Vec::new(),
            collapsed_folders: Vec::new(),
        };
        entry.content = Content::Loaded(Box::new(Document::new(opened)));
        let mut effects = self.remember();
        effects.extend(self.write_new(id));
        effects
    }

    fn export(&mut self, id: EnvironmentId, to: PathBuf, format: Format) -> Vec<Effect> {
        if self.refuse_open(&to) {
            return Vec::new();
        }
        let document = self.environment(id).and_then(|e| e.document());
        let Some(document) = document else {
            return Vec::new();
        };
        let environment = Box::new(document.environment.clone());
        vec![Effect::Job(Job::Export {
            environment,
            to,
            format,
        })]
    }

    fn done(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::Mockoon {
                candidates,
                asked,
                search,
            } => {
                if search == self.searches {
                    self.offered(candidates, asked);
                }
                Vec::new()
            }
            Report::Added {
                paths,
                copied,
                problems,
            } => {
                self.messages.extend(problems);
                let count = paths.len();
                // `copied` names the files of `paths`, in the same order.
                for (path, candidate) in paths.iter().zip(&copied) {
                    let disabled = candidate.disabled_routes.clone();
                    let collapsed = candidate.collapsed_folders.clone();
                    self.remembered
                        .disabled_routes
                        .insert(path.clone(), disabled);
                    self.remembered
                        .collapsed_folders
                        .insert(path.clone(), collapsed);
                }
                let mut effects = self.open(paths);
                if !copied.is_empty() && count > 0 {
                    let plural = if count == 1 { "" } else { "s" };
                    effects.extend(self.tell(format!("Copied {count} Environment{plural}")));
                }
                effects
            }
            Report::Exported(Ok(path)) => self.tell(format!("Exported to {}", path.display())),
            Report::Exported(Err(problem)) => {
                self.messages.push(problem);
                Vec::new()
            }
        }
    }

    /// Shows what was found. At the first start, only if there is something to copy.
    fn offered(&mut self, mut candidates: Vec<Candidate>, asked: bool) {
        let open: HashSet<&str> = self
            .environments
            .iter()
            .filter_map(|e| Some(e.document()?.environment.uuid.as_str()))
            .collect();
        for candidate in &mut candidates {
            candidate.chosen =
                candidate.problem.is_none() && !open.contains(candidate.uuid.as_str());
        }
        let wanted = if asked {
            // Closed while the search ran.
            self.offer.is_some()
        } else {
            !candidates.is_empty()
        };
        self.offer = wanted.then_some(Offer {
            searching: false,
            candidates,
        });
    }
}
