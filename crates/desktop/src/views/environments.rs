//! The column of open Environments.

use rune::{Color, El, FileDialogOptions, Icon, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, MenuItem, glyphs};

use crate::Window;
use crate::state::{Action, Content, Disk, EnvironmentId, Listed, OpenEnvironment, Server};
use crate::theme::{Theme, space};
use crate::views::commands::Command;
use crate::views::widgets::{MenuAt, OpenMenu, at_end, lucide, mark, menu, more, with_keys};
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

/// The state of an entry in words, and the icon and colour that stand for it.
pub(super) fn status(
    environment: &OpenEnvironment,
    theme: &Theme,
) -> (&'static str, &'static Icon, Color) {
    let c = &theme.kit.c;
    let (danger, busy) = (
        (&lucide::MONITOR_X, c.danger.fg),
        (&lucide::MONITOR_DOT, c.warning.fg),
    );
    let (words, (icon, color)) = match (&environment.content, &environment.server) {
        (Content::Failed(_), _) => ("Cannot open", danger),
        (Content::Loading, _) => ("Loading", (&lucide::MONITOR, c.text_faint)),
        (_, Server::Stopped) => ("Stopped", (&lucide::MONITOR, c.text_faint)),
        (_, Server::Starting) => ("Starting", busy),
        (_, Server::Restarting { slow: true, .. }) => ("Restarting", busy),
        (_, server) if server.is_up() && environment.needs_restart => ("Needs restart", busy),
        (_, Server::Running { .. } | Server::Restarting { .. }) => {
            ("Running", (&lucide::MONITOR_CHECK, c.success.fg))
        }
        (_, Server::Stopping) => ("Stopping", busy),
        (_, Server::Failed(_)) => ("Did not start", danger),
    };
    (words, icon, color)
}

/// The width of an entry's menu and close buttons.
const BUTTONS: f32 = 48.0;

/// An entry's menu and close buttons. Away from the selected row they show on hover and on focus;
/// they are always there for the keyboard and for assistive technology.
fn buttons(id: EnvironmentId, name: &str, selected: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let close = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Close {name}"))
        .on_press(send(move || Action::Close(id)))
        .build(k)
        .key("close");
    // The shortcut closes the selected one.
    let close = if selected {
        with_keys(close, Command::CloseEnvironment)
    } else {
        close
    };
    let key = format!("actions-{id:?}");
    let at = MenuAt::Button(key.clone());
    let open = move |window: &mut Window, _: &mut Tx| {
        window.environment_menu = Some((id, at.clone()));
    };
    let actions = more(format!("Actions for {name}"), open, k).key(key);
    let shown = |button: El| {
        if selected {
            button
        } else {
            button.group_opacity(0.0, 1.0)
        }
    };
    row().child(shown(actions)).child(shown(close))
}

/// What is on for an Environment, each with the icon and colour that stand for it.
fn marks(
    environment: &OpenEnvironment,
    theme: &Theme,
) -> Vec<(&'static str, &'static Icon, Color)> {
    let c = &theme.kit.c;
    let on = environment.document().map(|d| &d.environment);
    let marks = [
        (
            on.is_some_and(|e| e.tls_options.enabled),
            ("TLS", &glyphs::LOCK, c.warning.fg),
        ),
        (
            on.is_some_and(|e| e.proxy_mode),
            ("Proxy Mode", &lucide::SHIELD, c.info.fg),
        ),
        (
            environment.logs.recording,
            (
                "Recording requests as Routes",
                &lucide::CIRCLE_DOT,
                c.danger.fg,
            ),
        ),
    ];
    let marks = marks.into_iter();
    marks.filter_map(|(on, mark)| on.then_some(mark)).collect()
}

/// Why the Mock Server did not start, in the words of its row and of the notice.
pub(super) fn failure(environment: &OpenEnvironment) -> Option<String> {
    match &environment.server {
        Server::Failed(reason) => Some(format!("{reason}.")),
        _ => None,
    }
}

/// What else about an Environment asks for a look.
fn attention(environment: &OpenEnvironment, state: &'static str) -> Vec<&'static str> {
    let restart = environment.server.is_up() && environment.needs_restart;
    let disk = environment.disk.as_ref().map(|disk| match disk {
        Disk::Gone => "File deleted or moved",
        Disk::Changed(..) | Disk::Invalid(..) => "Changed on disk",
    });
    restart.then_some(state).into_iter().chain(disk).collect()
}

/// The lines under the name of an Environment, and what they say to screen readers.
fn about(environment: &OpenEnvironment, theme: &Theme) -> (Vec<El>, String) {
    let c = &theme.kit.c;
    let (state, glyph, color) = status(environment, theme);
    let marks = marks(environment, theme);
    let failure = failure(environment);
    let attention = attention(environment, state);
    let host = environment.origin();
    // The scheme is what the lock says.
    let host = host.as_deref().and_then(|origin| origin.split_once("://"));
    let host = host.map_or(state, |(_, host)| host).to_owned();
    let said: Vec<&str> = std::iter::once(state)
        .chain((host != state).then_some(host.as_str()))
        .chain(marks.iter().map(|(name, ..)| *name))
        .chain(failure.as_deref())
        .chain(attention.iter().copied().filter(|&words| words != state))
        .collect();
    let said = said.join(" · ");
    let icons = std::iter::once((state, glyph, color)).chain(marks);
    let line = row()
        .w_full()
        .gap(space::TIGHT)
        .items_center()
        .children(icons.map(|(name, glyph, color)| mark(glyph, name, color)))
        .child(
            detail(host.clone(), theme)
                .key("host")
                .min_w(0.0)
                .help_when_truncated(host),
        );
    let failure = failure.map(|failure| {
        // A message with line breaks is one line here.
        let words: Vec<&str> = failure.split_whitespace().collect();
        detail(words.join(" "), theme)
            .color(c.danger.fg)
            .w_full()
            .help_when_truncated(failure)
            .key("failure")
    });
    let attention = (!attention.is_empty()).then(|| {
        detail(attention.join(" · "), theme)
            .color(c.warning.fg)
            .key("attention")
    });
    let lines = std::iter::once(line).chain(failure).chain(attention);
    (lines.collect(), said)
}

fn entry(environment: &OpenEnvironment, selected: bool, theme: &Theme) -> El {
    let id = environment.id;
    let name = environment.name();
    let label = match failure(environment) {
        Some(failure) => format!("{name}: {failure}"),
        None => name.clone(),
    };
    // The buttons stand over the end of the name, and leave the lines under it whole.
    let title = text(name.clone()).pr(BUTTONS);
    let select = move || Action::Select(id);
    let trigger =
        views::entry(&name, title, about(environment, theme), select, theme).key("trigger");
    let buttons = buttons(id, &name, selected, theme)
        .ml(-BUTTONS - ROW_PADDING)
        .mr(ROW_PADDING)
        .mt(6.0);
    let entry = row()
        .role("listitem")
        .label(label)
        .hover_group()
        .w_full()
        .items_start()
        .child(trigger)
        .child(buttons)
        .on_secondary_press(move |window: &mut Window, at, _| {
            window.environment_menu = Some((id, MenuAt::Pointer(at)));
        })
        .key(format!("{id:?}"));
    marked(entry, selected, theme)
}

/// An item of an Environment's menu, which closes it.
fn item(
    label: &str,
    icon: &'static Icon,
    run: impl Fn(&mut Window, &mut Tx) + 'static,
) -> MenuItem {
    MenuItem::new(label)
        .icon(icon)
        .on_select_tx(move |window: &mut Window, tx: &mut Tx| {
            window.environment_menu = None;
            run(window, tx);
        })
}

/// A menu item that does nothing, with the reason why, stays in reach of the keyboard.
fn off(item: MenuItem, why: Option<&str>) -> MenuItem {
    match why {
        Some(why) => item.help(why).aria_disabled(true),
        None => item,
    }
}

/// What can be done with one Environment of the list.
fn actions(window: &Window, id: EnvironmentId) -> Vec<Vec<MenuItem>> {
    let environments = &window.workspace.environments;
    let Some(position) = environments.iter().position(|e| e.id == id) else {
        return Vec::new();
    };
    let loaded = environments[position].document().is_some();
    let listed = |label: &str, icon, change: Listed| {
        item(label, icon, move |window, tx| {
            window.dispatch(Action::Listed(id, change), tx);
        })
    };
    let duplicate = item("Duplicate…", &lucide::COPY_PLUS, move |window, tx| {
        library::choose_copy(window, id, false, tx);
    });
    let show = item(
        "Show in file manager",
        &glyphs::FOLDER_OPEN,
        move |window, tx| {
            let path = window.workspace.environment(id).map(|e| e.path.clone());
            if let Some(path) = path {
                reveal(window, &path, tx);
            }
        },
    );
    let up = listed("Move up", &glyphs::CHEVRON_UP, Listed::Move { down: false });
    let down = listed(
        "Move down",
        &glyphs::CHEVRON_DOWN,
        Listed::Move { down: true },
    );
    let close = item("Close", &glyphs::CLOSE, move |window, tx| {
        window.dispatch(Action::Close(id), tx);
    });
    let unread = (!loaded).then_some("The file is not open.");
    let count = environments.len();
    let copy = listed("Copy address", &glyphs::COPY, Listed::CopyAddress);
    vec![
        vec![off(copy, unread), off(duplicate, unread), show],
        vec![
            off(up, at_end(false, position, count)),
            off(down, at_end(true, position, count)),
        ],
        vec![close],
    ]
}

/// The heading of the column and what adds Environments to it.
fn title(theme: &Theme) -> El {
    let k = &theme.kit;
    let heading = column_title("Environments", theme).truncate();
    let open = |window: &mut Window, _: &mut Tx| {
        window.files_menu = Some(MenuAt::Button("more".to_owned()));
    };
    let menu = more("Import, export and settings".to_owned(), open, k).key("more");
    let files = row()
        .gap(space::NEAR)
        .child(with_keys(
            Button::new("New…")
                .icon(&glyphs::PLUS)
                .variant(ButtonVariant::Neutral)
                .help("Create an Environment File")
                .on_press(choose_new_file)
                .build(k)
                .key("new"),
            Command::NewEnvironment,
        ))
        .child(with_keys(
            Button::new("Open…")
                .icon(&glyphs::FOLDER_OPEN)
                .variant(ButtonVariant::Neutral)
                .help("Open Environment Files")
                .on_press(choose_files)
                .build(k)
                .key("open"),
            Command::OpenEnvironment,
        ));
    let heading = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(heading)
        .child(menu);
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
        .child(title(theme))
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
    library::menu(window, theme, layer);
    if let Some((id, at)) = &window.environment_menu {
        let open = OpenMenu {
            key: "environment-menu",
            label: "Environment actions",
            at,
            close: |window| window.environment_menu = None,
        };
        menu(open, actions(window, *id), k, layer);
    }
    column
}
