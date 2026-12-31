//! The desktop app.

pub mod state;

mod background;
mod store;
mod theme;
mod views;

use std::path::PathBuf;

use rune::{App, AppSpec, LiveRegion, Tx};

use crate::background::Background;
use crate::state::{Action, Effect, Workspace};

/// Names the app's folder for its own files.
pub const APP_ID: &str = "id.itsmeyaw.mockaw";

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

/// The state of the window.
pub struct Window {
    pub workspace: Workspace,
    background: Option<Background>,
    /// Width of the Environment column, as a share of the window.
    environments_width: f32,
    /// Width of the Route column, as a share of what the Environment column leaves.
    routes_width: f32,
}

impl Window {
    /// Applies `action` and carries out what follows from it.
    pub fn dispatch(&mut self, action: Action, tx: &mut Tx) {
        for effect in self.workspace.apply(action) {
            match effect {
                Effect::Announce(text) => tx.announce(text, LiveRegion::Polite),
                effect => self.send(effect),
            }
        }
    }

    fn send(&mut self, effect: Effect) {
        let sent = self.background.as_ref().map(|b| b.send(effect));
        if let Some(Err(message)) = sent {
            self.workspace.apply(Action::Failed(message));
        }
    }
}

/// The app. `data_folder` is where it keeps its own files, and `files` gives the Environment Files
/// to open besides the remembered ones.
pub fn app(
    data_folder: Option<PathBuf>,
    files: impl FnOnce() -> Vec<PathBuf> + 'static,
) -> App<Window> {
    let spec = AppSpec {
        min_size: Some(MIN_SIZE),
        families: (SANS, "ui-monospace"),
        ..AppSpec::without_init("Mockaw", SIZE, views::root)
    };
    let app = App::new(spec).on_quit(|window, _| {
        if let Some(background) = &mut window.background {
            background.close();
        }
    });
    let handle = app.handle();
    app.init(move || {
        let deliver = move |action| {
            handle.update(move |window: &mut Window, tx| window.dispatch(action, tx));
        };
        let mut window = Window {
            workspace: Workspace::default(),
            background: None,
            environments_width: 0.22,
            routes_width: 0.32,
        };
        match Background::start(data_folder, deliver) {
            Ok(background) => window.background = Some(background),
            Err(error) => {
                let message = format!("Cannot start the background task: {error}");
                window.workspace.apply(Action::Failed(message));
            }
        }
        for effect in window.workspace.apply(Action::Launch(files())) {
            window.send(effect);
        }
        window
    })
}
