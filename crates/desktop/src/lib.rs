//! The desktop app.

pub mod form;
#[cfg(windows)]
pub mod install;
#[cfg(windows)]
mod product;
pub mod state;

mod background;
mod files;
mod jobs;
mod mockoon;
mod store;
mod theme;
mod views;
mod watch;

use std::collections::HashMap;
use std::path::PathBuf;

pub use background::Places;
pub use mockaw_core::APP_ID;
use mockaw_server::AdminApi;
pub use mockoon::mockoon_folders;
use rune::{
    App, AppHandle, AppSpec, CloseResponse, ColorScheme, LiveRegion, PointerPress, QuitReason,
    QuitResponse, TextEdit, Tx,
};
use rune_kit::{ComboboxState, SelectState, SortableState};

use crate::background::Background;
use crate::form::Form;
use crate::state::{Action, Effect, ThemeChoice, WatchMode, Workspace};
use crate::views::Tab;
use crate::views::preferences::PreferenceFields;

const SIZE: (f32, f32) = (1100.0, 720.0);
const MIN_SIZE: (f32, f32) = (900.0, 560.0);

/// The system's own fonts: none are built into the app.
const SANS: &str = if cfg!(target_os = "macos") {
    "System Font"
} else if cfg!(windows) {
    "Segoe UI"
} else {
    "Cantarell, Ubuntu, Noto Sans, DejaVu Sans, Liberation Sans"
};

/// What an open menu is about.
#[derive(Clone, Debug)]
enum MenuTarget {
    /// New Routes and Folders at the root.
    Add,
    /// The Route or Folder with this UUID.
    Row(String),
}

#[derive(Debug)]
struct RowMenu {
    target: MenuTarget,
    at: PointerPress,
}

/// The Folder whose name is being typed, and the name it had.
struct Renaming {
    uuid: String,
    edit: TextEdit,
    original: String,
}

/// The state of the window.
pub struct Window {
    pub workspace: Workspace,
    /// The text in the editable fields.
    pub form: Form,
    background: Option<Background>,
    menu: Option<RowMenu>,
    renaming: Option<Renaming>,
    /// Which lists of choices are open.
    selects: HashMap<String, SelectState>,
    /// The searchable lists of choices.
    comboboxes: HashMap<&'static str, ComboboxState>,
    /// Which part of the selected Response is shown.
    response_tab: Tab,
    /// Whether the selected Callback shows its headers, not its body.
    callback_headers: bool,
    /// Drags in the Route list.
    sortable: SortableState,
    repairs_open: bool,
    /// The menu of the Environment column, while it is open.
    files_menu: Option<PointerPress>,
    /// The fields of the settings dialog, while it is open.
    preferences: Option<PreferenceFields>,
    /// Width of the list of requests, as a share of the Logs view.
    logs_width: f32,
}

impl Window {
    fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            form: Form::default(),
            background: None,
            menu: None,
            renaming: None,
            selects: HashMap::new(),
            comboboxes: HashMap::new(),
            response_tab: Tab::default(),
            callback_headers: false,
            sortable: SortableState::default(),
            repairs_open: false,
            files_menu: None,
            preferences: None,
            logs_width: 0.4,
        }
    }

    /// Applies `action` and carries out what follows from it.
    pub fn dispatch(&mut self, action: Action, tx: &mut Tx) {
        let effects = self.workspace.apply(action);
        self.form.sync(&self.workspace);
        for effect in effects {
            match effect {
                Effect::Announce(text) => tx.announce(text, LiveRegion::Polite),
                Effect::Copy(text) => tx.copy(text),
                Effect::Quit => tx.quit(),
                Effect::Theme(theme) => tx.set_color_scheme(match theme {
                    ThemeChoice::System => ColorScheme::System,
                    ThemeChoice::Dark => ColorScheme::Dark,
                    ThemeChoice::Light => ColorScheme::Light,
                }),
                effect => self.send(effect),
            }
        }
    }

    /// Whether the app can end now. Otherwise the unsaved files are written first, and the app
    /// ends once they are.
    fn may_quit(&mut self, tx: &mut Tx) -> bool {
        let saved = self.workspace.unsaved().next().is_none();
        if !saved {
            self.dispatch(Action::Quit, tx);
        }
        saved
    }

    fn send(&mut self, effect: Effect) {
        let sent = self.background.as_ref().map(|b| b.send(effect));
        if let Some(Err(message)) = sent {
            self.workspace.apply(Action::Failed(message));
        }
    }
}

/// Passes what the background reports to the window.
fn deliver(handle: AppHandle<Window>) -> impl Fn(Action) + Send + Sync + 'static {
    move |action| {
        // Does not redraw for what is not on screen.
        handle.update_if(move |window: &mut Window, tx| {
            let redraw = window.workspace.changes_the_window(&action);
            window.dispatch(action, tx);
            redraw
        });
    }
}

/// What the window starts with: the settings, read before the first frame so that it is drawn in
/// the chosen theme.
fn workspace(places: &Places) -> Workspace {
    let (settings, problem) = store::read_settings(places.data.as_deref());
    // One token for as long as the app runs, so that a client keeps working over restarts.
    let mut admin = AdminApi::default();
    let token = admin.ensure_token().ok().and(admin.token);
    Workspace::configured(settings, places.data.clone(), token, problem)
}

/// What was asked for when the app was started.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    /// Environment Files to open besides the remembered ones.
    pub files: Vec<PathBuf>,
    /// Whether their Mock Servers start as soon as they are read.
    pub start: bool,
}

/// The app.
pub fn app(places: Places, launch: impl FnOnce() -> Launch + 'static) -> App<Window> {
    let spec = AppSpec {
        min_size: Some(MIN_SIZE),
        families: (SANS, "ui-monospace"),
        ..AppSpec::without_init("Mockaw", SIZE, views::root)
    };
    let app = App::new(spec)
        .on_close_request(|window: &mut Window, tx| {
            if window.may_quit(tx) {
                CloseResponse::Close
            } else {
                CloseResponse::Defer
            }
        })
        .on_quit_request_with_reason(|window: &mut Window, reason, tx| {
            // The system does not wait for an answer when the session ends.
            if reason == QuitReason::SessionEnd || window.may_quit(tx) {
                QuitResponse::Quit
            } else {
                QuitResponse::Defer
            }
        })
        .on_quit(|window, _| {
            for effect in window.workspace.apply(Action::Flush) {
                window.send(effect);
            }
            if let Some(background) = &mut window.background {
                background.close();
            }
        })
        // macOS: "Open With" and files dropped on the Dock icon.
        .on_open_files(|window: &mut Window, paths, tx| {
            window.dispatch(Action::Open(paths.to_vec()), tx);
        });
    let handle = app.handle();
    app.init(move || {
        let deliver = deliver(handle);
        let mut window = Window::new(workspace(&places));
        let watching = window.workspace.settings.watch != WatchMode::Off;
        match Background::start(places, watching, deliver) {
            Ok(background) => window.background = Some(background),
            Err(error) => {
                let message = format!("Cannot start the background task: {error}");
                window.workspace.apply(Action::Failed(message));
            }
        }
        let Launch { files, start } = launch();
        if start {
            window
                .workspace
                .apply(Action::StartWhenLoaded(files.clone()));
        }
        for effect in window.workspace.apply(Action::Launch(files)) {
            window.send(effect);
        }
        window
    })
}
