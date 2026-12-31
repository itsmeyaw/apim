//! The column of open Environments.

use rune::{Color, El, FileDialogOptions, PointerPress, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Menu, MenuItem, context_menu,
};

use crate::Window;
use crate::state::{Action, Content, EnvironmentId, Listed, OpenEnvironment, Server};
use crate::theme::{Theme, space};
use crate::views::widgets::more;
use crate::views::{self, ROW_PADDING, column_title, detail, library, marked, reveal, send};

pub(super) fn choose_files(_: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Open Environment Files".into(),
        ..FileDialogOptions::default()
    }
    .filter(
        "Environment Files and OpenAPI specifications",
        &["json", "yaml", "yml"],
    );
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

/// The width of an entry's menu and close buttons.
const BUTTONS: f32 = 48.0;

const DOT: f32 = 8.0;

pub(super) fn dot(color: Color) -> El {
    el().size(DOT, DOT).radius(DOT / 2.0).fill(color)
}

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
    let open = move |window: &mut Window, tx: &mut Tx| {
        window.environment_menu = Some((id, pressed_at(tx)));
    };
    let actions = more(format!("Actions for {name}"), open, k).key("actions");
    let shown = |button: El| {
        if selected {
            button
        } else {
            button.group_opacity(0.0, 1.0)
        }
    };
    row().child(shown(actions)).child(shown(close))
}

/// The state of an entry with its port, then what its server does besides, then its file.
fn about(environment: &OpenEnvironment, state: &str) -> (String, Option<String>) {
    let Some(document) = environment.document() else {
        return (state.to_owned(), None);
    };
    let shown = &document.environment;
    let marks = [
        (shown.tls_options.enabled, "TLS"),
        (shown.proxy_mode, "Proxy"),
        (environment.disk.is_some(), "Changed on disk"),
    ];
    let marks: Vec<&str> = marks
        .iter()
        .filter_map(|&(on, mark)| on.then_some(mark))
        .collect();
    let state = format!("{state} · :{}", port(environment, shown.port));
    // On a line of their own: the column is too narrow for one.
    (state, (!marks.is_empty()).then(|| marks.join(" · ")))
}

fn entry(environment: &OpenEnvironment, selected: bool, theme: &Theme) -> El {
    let id = environment.id;
    let name = environment.name();
    let (state, color) = status(environment, theme);
    let (state, marks) = about(environment, state);
    let said = match &marks {
        Some(marks) => format!("{state} · {marks}"),
        None => state.clone(),
    };
    let state = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(dot(color))
        .child(detail(state, theme));
    // In line with the state, past the dot.
    let marks = marks.map(|marks| detail(marks, theme).pl(DOT + space::NEAR));
    let lines = std::iter::once(state).chain(marks).collect();
    // The buttons stand over the end of the name, and leave the lines under it whole.
    let title = text(name.clone()).pr(BUTTONS);
    let select = move || Action::Select(id);
    let trigger = views::entry(&name, title, (lines, said), select, theme).key("trigger");
    let buttons = buttons(id, &name, selected, theme)
        .ml(-BUTTONS - ROW_PADDING)
        .mr(ROW_PADDING)
        .mt(6.0);
    let entry = row()
        .role("listitem")
        .label(name)
        .hover_group()
        .w_full()
        .items_start()
        .child(trigger)
        .child(buttons)
        .on_secondary_press(move |window: &mut Window, at, _| {
            window.environment_menu = Some((id, at));
        })
        .key(format!("{id:?}"));
    marked(entry, selected, theme)
}

fn port(environment: &OpenEnvironment, configured: u16) -> u16 {
    match environment.server {
        Server::Running { port } => port,
        _ => configured,
    }
}

/// Where a menu opens: at the pointer, or near the top of the column for a press from the
/// keyboard, which has no point.
pub(super) fn pressed_at(tx: &Tx) -> PointerPress {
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
    let menu = more("Import, export and settings".to_owned(), open_menu, k).key("more");
    let files = row()
        .gap(space::NEAR)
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
        );
    let files = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(files)
        .child(library::menu(window, menu, theme, layer));
    col()
        .key("environments-title")
        .w_full()
        .px(space::EDGE)
        .py(space::FIELD)
        .gap(space::NEAR)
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
                .px(space::EDGE - ROW_PADDING)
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
