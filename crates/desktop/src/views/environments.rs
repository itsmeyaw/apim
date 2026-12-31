//! The column of open Environments.

use rune::{Color, El, FileDialogOptions, PointerPress, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, ListRow, Menu, MenuItem, context_menu,
};

use crate::Window;
use crate::state::{Action, Content, EnvironmentId, Listed, OpenEnvironment, Server};
use crate::theme::Theme;
use crate::views::{column_title, library, reveal, send};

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

/// The width of an entry's menu and close buttons.
const BUTTONS: f32 = 60.0;

/// An entry's menu and close buttons. Away from the selected row they show on hover and on focus;
/// they are always there for the keyboard and for assistive technology.
fn buttons(id: EnvironmentId, name: &str, selected: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let close = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::GhostMuted)
        .label(format!("Close {name}"))
        .on_press(send(move || Action::Close(id)))
        .build(k)
        .key("close");
    let actions = Button::new("⋯")
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            window.environment_menu = Some((id, pressed_at(tx)));
        })
        .build(k)
        .label(format!("Actions for {name}"))
        .key("actions");
    let shown = |button: El| {
        if selected {
            button
        } else {
            button.group_opacity(0.0, 1.0)
        }
    };
    // On the line of the name, taking no width from the status under it, which must not wrap.
    row()
        .ml(-BUTTONS)
        .self_start()
        .items_center()
        .child(shown(actions))
        .child(shown(close))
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
    if let Some(document) = environment.document() {
        let environment = &document.environment;
        let marks = [
            (environment.tls_options.enabled, "TLS"),
            (environment.proxy_mode, "Proxy"),
        ];
        let marks: Vec<&str> = marks
            .iter()
            .filter_map(|&(on, m)| on.then_some(m))
            .collect();
        // On a line of their own: the column is too narrow for one.
        if !marks.is_empty() {
            detail.push('\n');
            detail.push_str(&marks.join(" · "));
        }
    }
    if environment.disk.is_some() {
        detail.push_str(" · Changed on disk");
    }
    let buttons = buttons(id, &name, selected, theme);
    let title = name.clone();
    ListRow::new(name)
        .title_with(move |font, color| {
            let title = text(title).font(font).color(color).truncate();
            title.w_full().pr(BUTTONS - 16.0)
        })
        .description(detail)
        .leading(dot(color))
        .trailing(buttons)
        .selected(selected)
        .on_press(send(move || Action::Select(id)))
        .build(k)
        .hover_group()
        .on_secondary_press(move |window: &mut Window, at, _| {
            window.environment_menu = Some((id, at));
        })
        .key(format!("{id:?}"))
}

fn port(environment: &OpenEnvironment, configured: u16) -> u16 {
    match environment.server {
        Server::Running { port } => port,
        _ => configured,
    }
}

/// Where a menu opens: at the pointer, or near the top of the column for a press from the
/// keyboard, which has no point.
fn pressed_at(tx: &Tx) -> PointerPress {
    let point = tx.press_point();
    PointerPress {
        x: point.map_or(12.0, |p| p.window_x),
        y: point.map_or(72.0, |p| p.window_y),
    }
}

fn open_menu(window: &mut Window, tx: &mut Tx) {
    window.files_menu = Some(pressed_at(tx));
}

/// An item of an Environment's menu, which closes it.
fn item(label: &str, run: impl Fn(&mut Window, &mut Tx) + 'static) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |window: &mut Window, tx: &mut Tx| {
        window.environment_menu = None;
        run(window, tx);
    })
}

/// What can be done with one Environment of the list.
fn actions(window: &Window, id: EnvironmentId) -> Vec<Vec<MenuItem>> {
    let environments = &window.workspace.environments;
    let Some(position) = environments.iter().position(|e| e.id == id) else {
        return Vec::new();
    };
    let loaded = environments[position].document().is_some();
    let listed = |label: &str, change: Listed| {
        item(label, move |window, tx| {
            window.dispatch(Action::Listed(id, change), tx);
        })
    };
    let duplicate = item("Duplicate…", move |window, tx| {
        library::choose_copy(window, id, false, tx);
    });
    let show = item("Show in file manager", move |window, tx| {
        let path = window.workspace.environment(id).map(|e| e.path.clone());
        if let Some(path) = path {
            reveal(window, &path, tx);
        }
    });
    let up = listed("Move up", Listed::Move { down: false });
    let down = listed("Move down", Listed::Move { down: true });
    let close = item("Close", move |window, tx| {
        window.dispatch(Action::Close(id), tx);
    });
    vec![
        vec![
            listed("Copy address", Listed::CopyAddress).disabled(!loaded),
            duplicate.disabled(!loaded),
            show,
        ],
        vec![
            up.disabled(position == 0),
            down.disabled(position + 1 == environments.len()),
        ],
        vec![close],
    ]
}

/// The heading of the column and what adds Environments to it.
fn title(window: &Window, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let heading = column_title("Environments", theme).truncate();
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
    let column = col()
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
        );
    let menu = window.environment_menu;
    let at = menu.map(|(_, at)| at);
    let mut built = context_menu("environment-menu", column, at)
        .label("Environment actions")
        .on_close(|window: &mut Window| window.environment_menu = None);
    let groups = menu.map(|(id, _)| actions(window, id));
    for (number, group) in groups.into_iter().flatten().enumerate() {
        if number > 0 {
            built = built.separator();
        }
        built = group.into_iter().fold(built, Menu::item);
    }
    built.build(k, layer)
}
