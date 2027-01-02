//! Asking the user for a file or a folder with the system's dialog. It need not block the window,
//! so something else may be open or selected by the time of the answer.

use std::path::PathBuf;

use rune::{FileDialogChoiceResult, FileDialogKind, FileDialogOptions, FileDialogRequest, Tx};

use crate::Window;
use crate::state::{Action, LibraryAction};

/// How Rune refuses a dialog while one is open.
const IS_OPEN: &str = "a file dialog is already open";

/// The file types of an `OpenAPI` specification.
pub(crate) const SPECIFICATION: &[&str] = &["json", "yaml", "yml"];

/// What became of a question.
pub(crate) enum Answer {
    Chosen(Vec<PathBuf>),
    /// Cancelled, or the user was told why nothing comes of it.
    Nothing,
    /// Not asked, as another file dialog is open.
    Busy,
}

/// A question for a file or a folder.
pub(crate) struct FileQuestion {
    request: FileDialogRequest,
    way_round: &'static str,
    still_wanted: Box<dyn Fn(&Window) -> bool>,
}

impl FileQuestion {
    fn new(request: fn(FileDialogOptions) -> FileDialogRequest, title: &str) -> Self {
        Self {
            request: request(FileDialogOptions {
                title: title.into(),
                ..FileDialogOptions::default()
            }),
            way_round: "",
            still_wanted: Box::new(|_| true),
        }
    }

    pub(crate) fn file(title: &str) -> Self {
        Self::new(FileDialogRequest::open, title)
    }

    pub(crate) fn files(title: &str) -> Self {
        Self::new(FileDialogRequest::open_files, title)
    }

    pub(crate) fn folder(title: &str) -> Self {
        Self::new(FileDialogRequest::open_folder, title)
    }

    /// Asks where to write a file, for which `name` is suggested.
    pub(crate) fn new_file(title: &str, name: String) -> Self {
        let mut question = Self::new(FileDialogRequest::save, title);
        question.request.options.file_name = Some(name);
        question
    }

    /// The folder that the dialog shows first.
    pub(crate) fn directory(mut self, directory: Option<PathBuf>) -> Self {
        self.request.options.directory = directory;
        self
    }

    pub(crate) fn types(mut self, name: &str, extensions: &[&str]) -> Self {
        self.request.options = self.request.options.filter(name, extensions);
        self
    }

    /// A sentence that says what else the user can do if the dialog cannot be shown.
    pub(crate) fn way_round(mut self, words: &'static str) -> Self {
        self.way_round = words;
        self
    }

    /// Takes the answer only if `still_wanted` holds then, as it has to when this is asked: so
    /// something changed in between if it does not, which the user is told. Without this the
    /// answer is always taken, which is right where `take` carries all that it changes.
    pub(crate) fn only_if(mut self, still_wanted: impl Fn(&Window) -> bool + 'static) -> Self {
        self.still_wanted = Box::new(still_wanted);
        self
    }

    /// Asks, and gives `take` the file or folder that was chosen, if one was.
    pub(crate) fn ask(
        self,
        tx: &mut Tx,
        take: impl FnOnce(&mut Window, PathBuf, &mut Tx) + 'static,
    ) {
        self.ask_for_all(tx, |window, paths, tx| {
            if let Some(path) = paths.into_iter().next() {
                take(window, path, tx);
            }
        });
    }

    /// Like [`Self::ask`], for more than one file.
    pub(crate) fn ask_for_all(
        self,
        tx: &mut Tx,
        take: impl FnOnce(&mut Window, Vec<PathBuf>, &mut Tx) + 'static,
    ) {
        self.ask_to_the_end(tx, |window, answer, tx| match answer {
            Answer::Chosen(paths) => take(window, paths, tx),
            Answer::Nothing => {}
            Answer::Busy => {
                let words = "Close the open file dialog first".to_owned();
                window.dispatch(Action::Library(LibraryAction::Tell(words)), tx);
            }
        });
    }

    /// Asks, and calls `end` whatever becomes of the question, for who waits for that.
    pub(crate) fn ask_to_the_end(
        self,
        tx: &mut Tx,
        end: impl FnOnce(&mut Window, Answer, &mut Tx) + 'static,
    ) {
        let Self {
            request,
            way_round,
            still_wanted,
        } = self;
        let what = match request.kind {
            FileDialogKind::Folder => "folder",
            FileDialogKind::Open | FileDialogKind::Save => "file",
        };
        let answered = move |window: &mut Window, result: FileDialogChoiceResult, tx: &mut Tx| {
            let problem = match result {
                Ok(Some(choice)) if still_wanted(window) => {
                    return end(window, Answer::Chosen(choice.paths), tx);
                }
                Ok(Some(_)) => format!(
                    "The {what} you chose was not used, because something changed in Mockaw while \
                     the file dialog was open."
                ),
                Ok(None) => return end(window, Answer::Nothing, tx),
                Err(error) if error.0 == IS_OPEN => return end(window, Answer::Busy, tx),
                Err(error) => format!("Cannot show the file dialog: {error}. {way_round}")
                    .trim_end()
                    .to_owned(),
            };
            window.dispatch(Action::Failed(problem), tx);
            end(window, Answer::Nothing, tx);
        };
        tx.show_file_dialog(request, answered);
    }
}
