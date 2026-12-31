//! The column of open Environments.

use rune::{Color, El, FileDialogOptions, PointerPress, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, ListRow};

use crate::Window;
use crate::state::{Action, Content, OpenEnvironment, Server};
use crate::theme::Theme;
use crate::views::{library, send};

pub(super) fn choose_files(_: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Open Environment Files".into(),
        ..FileDialogOptions::default()
    }
    .filter("Environment Files", &["json"]);
    tx.open_files(options, |window: &mut Window, answer, tx| {
        let action = match answer {
            Ok(Some(paths)) => Action::Open(paths),
            Ok(None) => return,
            Err(error) => Action::Failed(format!(
                "Cannot show the file dialog: {error}. You can name files on the command line."
            )),
        };
        window.dispatch(action, tx);
    });
}

pub(super) fn choose_new_file(window: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "New Environment".into(),
        directory: window.workspace.storage_folder(),
        file_name: Some("new-environment.json".into()),
        ..FileDialogOptions::default()
    }
    .filter("Environment Files", &["json"]);
    tx.save_file(options, |window: &mut Window, answer, tx| {
        let action = match answer {
            Ok(Some(path)) => Action::Create(path),
            Ok(None) => return,
            Err(error) => Action::Failed(format!("Cannot show the file dialog: {error}.")),
        };
        window.dispatch(action, tx);
    });
}

/// The state of an entry, in words and as the colour of its dot.
pub(super) fn status(environment: &OpenEnvironment, theme: &Theme) -> (&'static str, Color) {
    let c = &theme.kit.c;
    match (&environment.content, &environment.server) {
        (Content::Failed(_), _) => ("Cannot open", c.danger.fg),
        (Content::Loading, _) => ("Loading", c.text_faint),
        (_, Server::Stopped) => ("Stopped", c.text_faint),
        (_, Server::Starting) => ("Starting", c.warning.fg),
        (_, Server::Running { .. }) if environment.needs_restart => ("Needs restart", c.warning.fg),
        (_, Server::Running { .. }) => ("Running", c.success.fg),
        (_, Server::Stopping) => ("Stopping", c.warning.fg),
        (_, Server::Failed(_)) => ("Did not start", c.danger.fg),
    }
}

pub(super) fn dot(color: Color) -> El {
    el().size(8.0, 8.0).radius(4.0).fill(color)
}

fn entry(environment: &OpenEnvironment, selected: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let id = environment.id;
    let name = environment.name();
    let (state, color) = status(environment, theme);
    let mut detail = match environment.document() {
        Some(document) => format!(
            "{state} · :{}",
            port(environment, document.environment.port)
        ),
        None => state.to_owned(),
    };
    if environment.disk.is_some() {
        detail.push_str(" · Changed on disk");
    }
    let close = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::GhostMuted)
        .label(format!("Close {name}"))
        .on_press(send(move || Action::Close(id)))
        .build(k)
        .key("close");
    ListRow::new(name)
        .description(detail)
        .leading(dot(color))
        .trailing(close)
        .selected(selected)
        .on_press(send(move || Action::Select(id)))
        .build(k)
        .key(format!("{id:?}"))
}

fn port(environment: &OpenEnvironment, configured: u16) -> u16 {
    match environment.server {
        Server::Running { port } => port,
        _ => configured,
    }
}

fn open_menu(window: &mut Window, tx: &mut Tx) {
    let point = tx.press_point();
    // A press from the keyboard has no point.
    window.files_menu = Some(PointerPress {
        x: point.map_or(12.0, |p| p.window_x),
        y: point.map_or(72.0, |p| p.window_y),
    });
}

/// The heading of the column and what adds Environments to it.
fn title(window: &Window, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let heading = text("Environments")
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
        .truncate();
    let more = Button::new("⋯")
        .variant(ButtonVariant::GhostMuted)
        .on_press(open_menu)
        .build(k)
        .label("Import, export and settings")
        .key("more");
    let files = row()
        .w_full()
        .gap(8.0)
        .child(
            Button::new("New…")
                .variant(ButtonVariant::Neutral)
                .help("Create an Environment File")
                .on_press(choose_new_file)
                .build(k)
                .key("new"),
        )
        .child(
            Button::new("Open…")
                .variant(ButtonVariant::Neutral)
                .help("Open Environment Files")
                .on_press(choose_files)
                .build(k)
                .key("open"),
        )
        .child(col().grow(1.0))
        .child(library::menu(window, more, theme, layer));
    col()
        .key("environments-title")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .child(heading)
        .child(files)
}

pub(super) fn view(window: &Window, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let workspace = &window.workspace;
    let entries = workspace
        .environments
        .iter()
        .map(|e| entry(e, workspace.selected == Some(e.id), theme));
    col()
        .key("environments")
        .w_full()
        .h_full()
        .fill(k.c.layer_01)
        .child(title(window, theme, layer))
        .child(
            col()
                .key("environment-list")
                .role("list")
                .label("Open Environments")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(6.0)
                .gap(2.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(entries),
        )
}
