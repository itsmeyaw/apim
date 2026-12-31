//! Ways to get an Environment into the app, and out of it: copies of Mockoon's, the example,
//! duplicates and `OpenAPI` specifications.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use mockaw_core::openapi::Format;
use mockaw_core::{Environment, Opened, Route, RouteType};
use mockaw_server::is_url;

use super::{Content, Document, Effect, EnvironmentId, View, Workspace};

/// How often a question that waits for another file dialog is tried again.
const RETRY_DIALOG: Duration = Duration::from_millis(500);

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
        /// A path or a URL.
        specification: String,
        into: PathBuf,
    },
    Reimport {
        /// A path or a URL.
        specification: String,
        number: u64,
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
    /// The Environment a specification describes, to be added to an open one.
    Reimport {
        number: u64,
        found: Result<Box<Environment>, String>,
    },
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
        /// A path or a URL.
        specification: String,
        into: PathBuf,
    },
    /// Reads a specification, a path or a URL, to add what is new in it to an open Environment.
    Reimport(EnvironmentId, String),
    /// Adds what the preview lists.
    ApplyReimport,
    DismissReimport,
    Export(EnvironmentId, PathBuf, Format),
    /// The file of this entry is an `OpenAPI` specification, which is imported and not opened.
    Specification(EnvironmentId),
    /// Says something for a moment about files that wait.
    Tell(String),
    /// Another file dialog is open: asks again in a moment where to save.
    AskLater,
    AskDestination,
    Done(Report),
}

/// A reimport on its way, or waiting for the user to look at it.
#[derive(Debug)]
pub struct Reimporting {
    pub id: EnvironmentId,
    /// `None` while the specification is being read.
    pub found: Option<Found>,
    /// Counts the reimports, so that only the newest one's result is taken.
    number: u64,
}

/// What a specification has that an Environment does not.
#[derive(Debug)]
pub struct Found {
    /// What is new, one line for each Route or Response.
    pub lines: Vec<String>,
    /// All the specification describes.
    imported: Box<Environment>,
}

fn route_name(route: &Route) -> String {
    let method = match route.kind {
        RouteType::Http => route.method.as_str().to_uppercase(),
        RouteType::Crud => "CRUD".to_owned(),
        RouteType::Ws => "WS".to_owned(),
    };
    format!("{method} /{}", route.endpoint)
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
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
            } => self.import(specification, into),
            LibraryAction::Reimport(id, specification) => self.reimport(id, specification),
            LibraryAction::ApplyReimport => self.apply_reimport(),
            LibraryAction::DismissReimport => {
                self.reimport = None;
                Vec::new()
            }
            LibraryAction::Export(id, to, format) => self.export(id, to, format),
            LibraryAction::Specification(id) => self.specification(id),
            LibraryAction::Tell(words) => self.tell(words),
            LibraryAction::AskLater => {
                let again = super::Action::Library(LibraryAction::AskDestination);
                vec![Effect::Later(RETRY_DIALOG, Box::new(again))]
            }
            LibraryAction::AskDestination => vec![Effect::AskDestination(None)],
            LibraryAction::Done(report) => self.done(report),
        }
    }

    fn import(&mut self, specification: String, into: PathBuf) -> Vec<Effect> {
        if self.refuse_open(&into) {
            return Vec::new();
        }
        // A URL can take a while, during which nothing else would say that something happens.
        let reading = is_url(&specification).then(|| format!("Reading {specification}…"));
        let mut effects = reading.map_or_else(Vec::new, |words| self.tell(words));
        effects.push(Effect::Job(Job::Import {
            specification,
            into,
        }));
        effects
    }

    /// Takes the entry of a specification off the list again and has it imported.
    fn specification(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(position) = self.environments.iter().position(|e| e.id == id) else {
            return Vec::new();
        };
        let entry = &self.environments[position];
        let (path, before) = (entry.path.clone(), entry.before);
        // Without one opened after it, the selection goes back to where it was.
        let last = position + 1 == self.environments.len();
        if self.selected == Some(id)
            && last
            && let Some(before) = before.filter(|&before| self.environment(before).is_some())
        {
            self.selected = Some(before);
        }
        let mut effects = self.remove(id);
        effects.push(Effect::AskDestination(Some(path)));
        effects
    }

    fn reimport(&mut self, id: EnvironmentId, specification: String) -> Vec<Effect> {
        self.reimports += 1;
        let number = self.reimports;
        self.reimport = Some(Reimporting {
            id,
            found: None,
            number,
        });
        vec![Effect::Job(Job::Reimport {
            specification,
            number,
        })]
    }

    /// Shows what the specification would add.
    fn preview(&mut self, number: u64, found: Result<Box<Environment>, String>) -> Vec<Effect> {
        let waiting = self.reimport.as_ref().filter(|r| r.number == number);
        // Cancelled, or another one was asked for since.
        let Some(id) = waiting.map(|r| r.id) else {
            return Vec::new();
        };
        let imported = match found {
            Ok(imported) => imported,
            Err(problem) => {
                self.reimport = None;
                self.messages.push(problem);
                return Vec::new();
            }
        };
        let document = self.environment(id).and_then(|e| e.document());
        let Some(document) = document else {
            self.reimport = None;
            return Vec::new();
        };
        let environment = &document.environment;
        let plan = environment.plan_reimport((*imported).clone());
        if plan.is_empty() {
            self.reimport = None;
            return self.tell("The specification has nothing new".to_owned());
        }
        let routes = plan.routes.iter();
        let routes = routes.map(|route| format!("New Route {}", route_name(route)));
        let responses = plan.responses.iter().filter_map(|(uuid, response)| {
            let route = environment.routes.iter().find(|r| &r.uuid == uuid)?;
            let status = response.status_code;
            Some(format!("New Response {status} for {}", route_name(route)))
        });
        let lines = routes.chain(responses).collect();
        if let Some(reimport) = &mut self.reimport {
            reimport.found = Some(Found { lines, imported });
        }
        Vec::new()
    }

    fn apply_reimport(&mut self) -> Vec<Effect> {
        let Some(Reimporting {
            id,
            found: Some(found),
            ..
        }) = self.reimport.take()
        else {
            return Vec::new();
        };
        let entry = self.environment_mut(id);
        let Some(document) = entry.and_then(|e| e.document_mut()) else {
            return Vec::new();
        };
        // Planned again: a reload may have changed the Environment since the preview.
        let plan = document.environment.plan_reimport(*found.imported);
        let (routes, responses) = (plan.routes.len(), plan.responses.len());
        document.environment.apply_reimport(plan);
        document.refresh();
        if document.route.is_none() {
            document.select_first_route();
        }
        self.view = View::Routes;
        self.selected = Some(id);
        let mut effects = self.edited(id);
        effects.extend(self.update_server(id));
        effects.extend(self.tell(format!(
            "Added {routes} Route{} and {responses} Response{}",
            plural(routes),
            plural(responses),
        )));
        effects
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
            explained: Vec::new(),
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
            Report::Reimport { number, found } => self.preview(number, found),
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
