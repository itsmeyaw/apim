//! What lies over the window: its dialogs and its menu. What is drawn, and whether commands and
//! dropped files have to wait, both follow from [`dialogs`]. Each view builds its own [`Menu`].

use rune::El;
use rune_kit::{Dialog, IconButtonVariant};

use crate::state::{EnvironmentId, HarExport, Offer, OpenEnvironment, Reimporting, Told};
use crate::theme::{Theme, size};
use crate::views::openapi::{self, Source};
use crate::views::palette::{self, Palette};
use crate::views::preferences::{self, PreferenceFields};
use crate::views::widgets::at;
use crate::views::{About, dialogs as views, library, update};
use crate::{Window, motion};

/// What the menu of the list of Routes is about.
#[derive(Clone, Debug)]
pub(crate) enum MenuTarget {
    /// New Routes and Folders at the root.
    Add,
    /// The Route or Folder with this UUID.
    Row(String),
}

/// The menu that is open.
#[derive(Clone, Debug)]
pub(crate) enum Menu {
    Routes(MenuTarget),
    /// Of a part of the Route editor.
    Part(About),
    /// Of Add or Import.
    Files,
    Environment(EnvironmentId),
    /// Of all open Routes.
    Tabs,
    /// Of the Data Bucket or the Callback that is shown.
    Setup,
    /// Of this row of the Logs, or of all requests.
    Logs(Option<String>),
}

/// Closes the menu that is open, whichever it is.
pub(crate) fn close_menu(window: &mut Window) {
    window.menu = None;
}

/// A dialog that is open, with what it shows.
enum Open<'a> {
    Offer(&'a Offer),
    Source(&'a Source),
    Reimport(&'a Reimporting),
    Preferences(&'a PreferenceFields),
    Listing(&'static str, Vec<Told>),
    DuplicateTo,
    Closing(&'a OpenEnvironment),
    Quitting,
    Exporting(&'a HarExport),
    Update,
    Palette(&'a Palette),
}

/// How many dialogs there are. The test has a row for each.
const DIALOGS: usize = 11;

/// Each dialog if it is open, the topmost last.
fn dialogs(window: &Window) -> [Option<Open<'_>>; DIALOGS] {
    let workspace = &window.workspace;
    let unwritten = |e: &OpenEnvironment| e.save.problem.is_some();
    let mut environments = workspace.environments.iter();
    // One that has no edits loses nothing, whatever became of its file.
    let quitting = workspace.quitting && workspace.unsaved().any(unwritten);
    [
        workspace.offer.as_ref().map(Open::Offer),
        window.specification.as_ref().map(Open::Source),
        workspace.reimport.as_ref().map(Open::Reimport),
        window.preferences.as_ref().map(Open::Preferences),
        views::listed(window).map(|(title, told)| Open::Listing(title, told)),
        window.duplicating.then_some(Open::DuplicateTo),
        environments
            .find(|e| e.closing && unwritten(e))
            .map(Open::Closing),
        window.confirm_export.as_ref().map(Open::Exporting),
        workspace.update.open.then_some(Open::Update),
        window.palette.as_ref().map(Open::Palette),
        // Quit is carried out behind all of them, so its question comes over them.
        quitting.then_some(Open::Quitting),
    ]
}

/// Whether a dialog waits for an answer, so that nothing else is to be done.
pub(crate) fn dialog_open(window: &Window) -> bool {
    dialogs(window).iter().any(Option::is_some)
}

/// Draws the dialogs that are open, and the notices in the corner, over what is in `layer`.
pub(super) fn draw(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let below = layer.len();
    let open = dialogs(window).into_iter().flatten();
    // The notices can still be used over these.
    let (under, over): (Vec<_>, Vec<_>) = open.partition(|open| {
        matches!(
            open,
            Open::Offer(_) | Open::Source(_) | Open::Reimport(_) | Open::Preferences(_)
        )
    });
    for open in under {
        show(window, open, theme, layer);
    }
    views::toasts(window, theme, layer);
    for open in over {
        show(window, open, theme, layer);
    }
    motion::dialogs(layer, below);
}

fn show(window: &Window, open: Open<'_>, theme: &Theme, layer: &mut Vec<El>) {
    let at_top = matches!(open, Open::Palette(_));
    let dialog = match open {
        Open::Offer(offer) => library::offer(offer, theme),
        Open::Source(source) => openapi::source(window, source, theme),
        Open::Reimport(reimporting) => openapi::preview(window, reimporting, theme),
        Open::Preferences(fields) => preferences::view(window, fields, theme, layer),
        Open::Listing(title, told) => views::listing(window, title, told, theme),
        Open::DuplicateTo => views::duplicate_to(window, theme),
        Open::Closing(environment) => views::closing(environment, theme),
        Open::Quitting => views::quitting(window, theme),
        Open::Exporting(export) => views::exporting(export, theme),
        Open::Update => update::dialog(window, theme),
        Open::Palette(palette) => palette::view(window, palette, theme),
    };
    put(dialog, theme, layer);
    if at_top {
        palette::keep_at_top(layer);
    }
}

/// Puts `dialog` in `layer`, as high as what it holds.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place that draws a dialog"
)]
fn put(dialog: Dialog, theme: &Theme, layer: &mut Vec<El>) {
    let below = layer.len();
    dialog
        .open(true)
        .fit()
        // Clear of the window buttons of macOS, which are in the strip.
        .layer_margin(size::STRIP)
        .close_variant(IconButtonVariant::GhostMuted)
        .build(&theme.dialog(), layer);
    for over in layer.drain(below..).collect::<Vec<_>>() {
        // What is above the buttons has space under it already.
        layer.push(at(over, "footer", |footer| footer.pt(0.0)));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use mockaw_core::Environment;
    use rune::{App, AppSpec, Env, Key, KeyEvent, Mods, Runtime, Tx};

    use crate::state::{
        Action, DiskAction, Edit, EnvironmentId, HarExport, LibraryAction, OnDisk, Problem,
        Remembered, SaveAction, UpdateAction, View, Workspace,
    };
    use crate::views::commands::{self, COMMANDS, Command};
    use crate::views::over::{Menu, MenuTarget};
    use crate::views::{About, MenuAt, openapi, preferences};
    use crate::{Listing, Window};

    /// Two Environments with values that were replaced. The first is selected and has a Route.
    fn workspace() -> Workspace {
        let mut workspace = Workspace::default();
        workspace.apply(Action::Launch(Vec::new()));
        workspace.apply(Action::ListRead {
            remembered: Remembered {
                paths: ["/shop.json", "/bank.json"].map(PathBuf::from).into(),
                ..Remembered::default()
            },
            problem: None,
            writable: true,
        });
        let ids: Vec<EnvironmentId> = workspace.environments.iter().map(|e| e.id).collect();
        for &id in &ids {
            let json = r#"{"port":"x","routes":[{"uuid":"1","type":"http","method":"get",
                "endpoint":"hello","responses":[{"uuid":"2","default":true}]}]}"#;
            let opened = Environment::parse_or_repair(json).unwrap();
            workspace.apply(Action::Loaded(id, Ok(Box::new(opened))));
        }
        workspace.apply(Action::Select(ids[0]));
        let route = workspace.document().unwrap().environment.routes[0]
            .uuid
            .clone();
        workspace.apply(Action::SelectRoute(route));
        workspace
    }

    /// A window without the background, which writes and reads the files.
    fn window() -> Runtime<Window> {
        let spec = AppSpec::without_init(crate::TITLE, crate::SIZE, crate::views::root);
        let app = App::new(spec).on_file_drag(crate::file_dragged);
        let app = app.init(|| Window::new(workspace()));
        let mut rt = app.headless_runtime(crate::SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn step(rt: &mut Runtime<Window>) {
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
    }

    fn act(rt: &mut Runtime<Window>, act: impl FnOnce(&mut Window, &mut Tx)) {
        rt.update(act);
        step(rt);
    }

    fn press(rt: &mut Runtime<Window>, key: Key) {
        let mods = Mods::NONE;
        rt.key(KeyEvent { key, mods });
        step(rt);
    }

    fn run(rt: &mut Runtime<Window>, command: Command) {
        // As the system's menu bar does, whatever is over the window.
        act(rt, |window, tx| commands::run(window, command, tx));
    }

    fn id(window: &Window, index: usize) -> EnvironmentId {
        window.workspace.environments[index].id
    }

    /// Changes the first Environment, whose file then cannot be written.
    fn not_saved(window: &mut Window, tx: &mut Tx, then: SaveAction) {
        window.dispatch(Action::Edit(Edit::AddResponse), tx);
        window.dispatch(Action::Save(then), tx);
        fail(window, tx);
    }

    fn fail(window: &mut Window, tx: &mut Tx) {
        let failed = Err(Problem::Failed("the disk is full".to_owned()));
        let saved = SaveAction::Saved(id(window, 0), 1, failed);
        window.dispatch(Action::Save(saved), tx);
    }

    type Open = fn(&mut Window, &mut Tx);

    fn leave_out(window: &mut Window) {
        let first = &mut window.workspace.environments[0];
        first.left_out = vec!["a status code".to_owned()];
    }

    /// Each dialog by its title, and what opens it. That of a list is there for two of them.
    const DIALOGS: [(&str, Open); super::DIALOGS + 1] = [
        ("Copy from Mockoon", |window, tx| {
            let find = LibraryAction::FindMockoon(None);
            window.dispatch(Action::Library(find), tx);
        }),
        ("Import OpenAPI from a URL", |window, tx| {
            openapi::ask(window, None, tx);
        }),
        ("Reimport OpenAPI", |window, tx| {
            let reimport = LibraryAction::Reimport(id(window, 0), "/api.yaml".to_owned());
            window.dispatch(Action::Library(reimport), tx);
        }),
        ("Settings", |window, _| preferences::open(window)),
        ("Values replaced on open", |window, _| {
            window.listing = Some(Listing::Repairs(id(window, 0)));
        }),
        ("Left out by the import", |window, _| {
            leave_out(window);
            window.listing = Some(Listing::LeftOut(id(window, 0)));
        }),
        ("Duplicate Route to Environment", |window, tx| {
            commands::run(window, Command::DuplicateRouteTo, tx);
        }),
        ("Close without saving?", |window, tx| {
            let close = SaveAction::Close(id(window, 0));
            not_saved(window, tx, close);
        }),
        ("Quit without saving?", |window, tx| {
            not_saved(window, tx, SaveAction::Quit);
        }),
        ("Export with sensitive data?", |window, _| {
            window.confirm_export = Some(HarExport {
                transactions: Vec::new(),
                origin: String::new(),
                sensitive: true,
                sockets: 0,
                one: false,
                filtered: false,
            });
        }),
        ("Software Update", |window, tx| {
            window.dispatch(Action::AppUpdate(UpdateAction::Ask), tx);
        }),
        ("Command Palette", |window, tx| {
            commands::run(window, Command::Palette, tx);
        }),
    ];

    /// The dialogs that are drawn.
    fn drawn(rt: &Runtime<Window>) -> Vec<&'static str> {
        let drawn = |title| {
            ["dialog", "alertdialog"]
                .iter()
                .any(|role| rt.find_by_role(role, title).is_ok())
        };
        let titles = DIALOGS.iter().map(|&(title, _)| title);
        titles.filter(|&title| drawn(title)).collect()
    }

    fn told(rt: &Runtime<Window>) -> Option<&str> {
        let note = rt.state.workspace.note.as_ref();
        note.map(|note| note.words.as_str())
    }

    #[test]
    fn nothing_is_done_behind_a_dialog_until_it_is_closed() {
        for (title, open) in DIALOGS {
            let mut rt = window();
            act(&mut rt, open);
            assert_eq!(drawn(&rt), [title]);

            rt.drag_files(vec![PathBuf::from("/a.json")], Some((600.0, 300.0)));
            step(&mut rt);
            assert_eq!(
                told(&rt),
                Some("Close the dialog before you drop files"),
                "{title}"
            );
            let passes = |command| match command {
                Command::Quit => true,
                // Closes itself.
                Command::Palette => title == "Command Palette",
                _ => false,
            };
            let first = rt.state.workspace.selected;
            act(&mut rt, |window, tx| {
                for entry in COMMANDS.iter().filter(|entry| !passes(entry.command)) {
                    commands::run(window, entry.command, tx);
                    let workspace = &window.workspace;
                    let now = (workspace.selected, workspace.view);
                    assert_eq!(now, (first, View::Routes), "{} behind {title}", entry.title);
                }
            });
            assert_eq!(drawn(&rt), [title]);

            press(&mut rt, Key::Escape);
            assert_eq!(drawn(&rt), [""; 0], "{title}");
            run(&mut rt, Command::NextEnvironment);
            assert_ne!(rt.state.workspace.selected, first, "after {title}");
        }
    }

    #[test]
    fn a_dialog_closes_with_its_button_and_with_a_press_outside() {
        for (title, open) in DIALOGS {
            let mut rt = window();
            act(&mut rt, open);
            rt.pointer_down(1090.0, 710.0);
            rt.pointer_up(1090.0, 710.0);
            step(&mut rt);
            assert_eq!(drawn(&rt), [""; 0], "outside {title}");

            let mut rt = window();
            act(&mut rt, open);
            // A question has its first choice for that, and the palette has no title.
            if title != "Command Palette" && rt.find_by_role("dialog", title).is_ok() {
                rt.click("header/close");
                step(&mut rt);
                assert_eq!(drawn(&rt), [""; 0], "the button of {title}");
            }
        }
    }

    #[test]
    fn the_question_of_quit_is_over_what_was_open_and_leaves_it() {
        const QUIT: &str = "Quit without saving?";
        for (title, open) in DIALOGS.into_iter().filter(|&(title, _)| title != QUIT) {
            let mut rt = window();
            act(&mut rt, |window, tx| {
                window.dispatch(Action::Edit(Edit::AddResponse), tx);
            });
            act(&mut rt, open);
            run(&mut rt, Command::Quit);
            assert!(rt.state.workspace.quitting, "{title}");
            act(&mut rt, fail);
            // Only the topmost dialog can be reached.
            assert_eq!(drawn(&rt), [QUIT], "over {title}");

            // The keyboard is on Cancel.
            press(&mut rt, Key::Enter);
            assert!(!rt.state.workspace.quitting, "over {title}");
            assert_eq!(drawn(&rt), [title]);
            press(&mut rt, Key::Escape);
            assert_eq!(drawn(&rt), [""; 0], "{title}");
        }
    }

    #[test]
    fn the_command_of_the_palette_closes_it() {
        let mut rt = window();
        run(&mut rt, Command::Palette);
        assert_eq!(drawn(&rt), ["Command Palette"]);
        run(&mut rt, Command::Palette);
        assert_eq!(drawn(&rt), [""; 0]);
    }

    #[test]
    fn an_environment_without_edits_stops_no_command_while_the_others_are_saved_to_quit() {
        let mut rt = window();
        act(&mut rt, |window, tx| {
            let gone = DiskAction::Found(OnDisk::Gone);
            window.dispatch(Action::Disk(id(window, 1), gone), tx);
            window.dispatch(Action::Edit(Edit::AddResponse), tx);
            commands::run(window, Command::Quit, tx);
        });
        assert!(rt.state.workspace.quitting);
        assert_eq!(drawn(&rt), [""; 0]);
        let first = rt.state.workspace.selected;
        run(&mut rt, Command::NextEnvironment);
        assert_ne!(rt.state.workspace.selected, first);
    }

    #[test]
    fn every_command_closes_the_menu() {
        let mut rt = window();
        rt.update(|window, tx| {
            let menus = [
                Menu::Routes(MenuTarget::Add),
                Menu::Part(About::Response),
                Menu::Files,
                Menu::Environment(id(window, 0)),
                Menu::Tabs,
                Menu::Setup,
                Menu::Logs(None),
            ];
            for menu in menus {
                window.menu = Some((menu.clone(), MenuAt::Button("any".to_owned())));
                commands::run(window, Command::StartStopAll, tx);
                assert!(window.menu.is_none(), "{menu:?}");
            }
        });
    }

    #[test]
    fn a_list_does_not_come_back_with_its_environment() {
        type List = fn(EnvironmentId) -> Listing;
        let lists: [(&str, List); 2] = [
            ("Values replaced on open", Listing::Repairs),
            ("Left out by the import", Listing::LeftOut),
        ];
        for (title, list) in lists {
            let mut rt = window();
            act(&mut rt, |window, _| {
                leave_out(window);
                window.listing = Some(list(id(window, 0)));
            });
            assert_eq!(drawn(&rt), [title]);
            for index in [1, 0] {
                act(&mut rt, |window, tx| {
                    window.dispatch(Action::Select(id(window, index)), tx);
                });
                assert_eq!(drawn(&rt), [""; 0], "nobody asked for it");
            }
        }
    }
}
