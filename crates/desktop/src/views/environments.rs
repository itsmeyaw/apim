//! The column of open Environments and their Mock Servers.

use std::ops::Range;

use mockaw_core::openapi::Format;
use rune::text::measure;
use rune::{
    Color, Cx, El, FileDialogOptions, Icon, Key, KeyEvent, LiveRegion, ScrollFade, Tx, col, el,
    row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, MenuItem};

use crate::Window;
use crate::motion;
use crate::state::{
    Action, Content, Disk, EnvironmentId, FEW, Listed, OpenEnvironment, Server, Workspace,
};
use crate::theme::{Theme, size, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::{
    CARET, MenuAt, OpenMenu, input, late, lucide, mark, menu, more_in_row, on_hover, with_keys,
    working,
};
use crate::views::{
    RING, ROW_PADDING, found_line, library, muted, openapi, preferences, reveal, scrolling, send,
    sentence, update,
};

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

/// The dot before a name.
const DOT: f32 = 8.0;
/// From the edge of a row's words to what is under its name.
const INDENT: f32 = DOT + space::NEAR;
/// The two buttons at the end of a row, which never lie over its words.
const BUTTONS: f32 = 2.0 * size::SMALL + space::TIGHT;
/// The square is heavier than the other icons of its button.
const SQUARE: f32 = 12.0;

/// A state that comes by itself. The others leave it room, so that the address does not move then.
const LONG_STATE: &str = "Restarting";

/// The state of an Environment in words, and the colour that stands for it, if one does.
fn status(environment: &OpenEnvironment, k: &Kit) -> (&'static str, Option<Color>) {
    let c = &k.c;
    let (good, busy, bad) = (c.success.border, c.warning.border, c.danger.border);
    match (&environment.content, &environment.server) {
        (Content::Failed(_), _) => ("Cannot open", Some(bad)),
        (Content::Loading, _) => ("Loading", None),
        (_, Server::Stopped) => ("Stopped", None),
        (_, Server::Starting) => ("Starting", Some(busy)),
        (_, Server::Restarting { slow: true, .. }) => ("Restarting", Some(busy)),
        (_, server) if server.is_up() && environment.needs_restart => ("Needs restart", Some(busy)),
        (_, Server::Running { .. } | Server::Restarting { .. }) => ("Running", Some(good)),
        (_, Server::Stopping) => ("Stopping", Some(busy)),
        (_, Server::Failed(_)) => ("Did not start", Some(bad)),
    }
}

fn dot(color: Option<Color>, k: &Kit) -> El {
    let dot = el().key("dot").size(DOT, DOT).radius(DOT / 2.0);
    match color {
        Some(color) => dot.fill(color),
        None => dot.border(1.5, k.c.border_base),
    }
}

/// What is on for an Environment, each with the icon that stands for it. Recording is last, so that
/// nothing moves when it comes and goes.
fn marks(environment: &OpenEnvironment) -> Vec<(&'static str, &'static Icon)> {
    let on = environment.document().map(|d| &d.environment);
    let recording = ("Recording requests as Routes", &lucide::CIRCLE_DOT);
    let marks = [
        (
            on.is_some_and(|e| e.tls_options.enabled),
            ("TLS", &lucide::LOCK),
        ),
        (
            on.is_some_and(|e| e.proxy_mode),
            ("Proxy Mode", &lucide::SHIELD),
        ),
        (environment.logs.recording, recording),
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

/// What is wrong with an Environment, the most urgent first.
fn troubles(environment: &OpenEnvironment) -> Vec<String> {
    let unsaved = environment.disk.as_ref().map(|disk| match disk {
        Disk::Gone => "Not saved: the file was deleted or moved.".to_owned(),
        Disk::Changed(..) | Disk::Invalid(..) => "Not saved: the file changed on disk.".to_owned(),
    });
    let unread = match &environment.content {
        Content::Failed(reason) => Some(sentence(reason)),
        Content::Loading | Content::Loaded(_) => None,
    };
    let troubles = [unsaved, unread, failure(environment)];
    troubles.into_iter().flatten().collect()
}

/// The button that does what its Mock Server needs next. It is one button all the time, so that it
/// keeps the focus.
fn run_button(environment: &OpenEnvironment, name: &str, selected: bool, k: &Kit) -> Option<El> {
    type Does = fn(EnvironmentId) -> Action;
    let id = environment.id;
    let start = (&lucide::PLAY_FILLED, size::ICON);
    let stop = (&lucide::SQUARE_FILLED, SQUARE);
    let restart = (&lucide::ROTATE_CW, size::ICON);
    let stale = environment.needs_restart;
    let (words, (glyph, points), does): (_, _, Option<Does>) =
        match (&environment.content, &environment.server) {
            (Content::Loading, _) => return None,
            (Content::Failed(_), _) => {
                let again = (&lucide::REFRESH_CW, size::ICON);
                ("Try again to open", again, Some(Action::Retry))
            }
            (_, Server::Stopped | Server::Failed(_)) => ("Start", start, Some(Action::Start)),
            (_, Server::Running { .. }) if stale => ("Restart", restart, Some(Action::Restart)),
            (_, Server::Running { .. }) => ("Stop", stop, Some(Action::Stop)),
            (_, Server::Starting) => ("Starting", start, None),
            (_, Server::Restarting { .. }) if stale => ("Restarting", restart, None),
            (_, Server::Restarting { .. }) => ("Restarting", stop, None),
            (_, Server::Stopping) => ("Stopping", stop, None),
        };
    let busy = does.is_none();
    let kit = k.clone();
    let mut button =
        IconButton::from_el_with(move |color| working(glyph, points, busy, color, &kit))
            .control_size(ControlSize::Small)
            .variant(IconButtonVariant::Ghost)
            .help(format!("{words} {name}"))
            .aria_disabled(busy);
    if let Some(does) = does {
        button = button.on_press(send(move || does(id)));
    }
    let button = button.build(k).busy(busy).key("run");
    // The shortcut is for the selected one.
    let keys = selected && !busy && environment.document().is_some();
    Some(if keys {
        with_keys(button, Command::StartStop)
    } else {
        button
    })
}

/// How a row is shown.
#[derive(Clone, Copy)]
struct Look<'a> {
    selected: bool,
    /// It has a single line, with the port beside the name.
    low: bool,
    /// Its menu is open.
    menu: bool,
    /// What is looked for, in lower case.
    wanted: &'a str,
    /// The colour of a row under the pointer.
    hovered: Color,
}

impl Look<'_> {
    /// Whether the button of the menu lies over the end of the words when it shows. Elsewhere it
    /// has room of its own.
    fn covers(self) -> bool {
        self.low && !self.selected
    }

    /// The `row` with the colour that the ground of a button over it has, also when the focus
    /// brings that.
    fn lit(self, row: El) -> El {
        match (self.covers(), self.menu) {
            (true, true) => row.fill(self.hovered),
            (true, false) => row.group_fill(self.hovered),
            (false, _) => row,
        }
    }
}

/// The buttons at the end of a row. That of the menu shows on hover and on focus away from the
/// selected row; it is always there for the keyboard and for assistive technology.
fn buttons(environment: &OpenEnvironment, name: &str, look: Look<'_>, k: &Kit) -> El {
    let id = environment.id;
    let key = format!("actions-{id:?}");
    let at = MenuAt::Button(key.clone());
    let open = move |window: &mut Window, _: &mut Tx| {
        window.environment_menu = Some((id, at.clone()));
    };
    let actions = more_in_row(format!("Actions for {name}"), look.menu, open, k).key(key);
    let actions = if look.covers() {
        late(vec![actions], look.hovered, true, look.menu)
            .pin(Some(0.0), Some(0.0), None, None)
            .key("late")
    } else {
        on_hover(actions, look.selected || look.menu)
    };
    row()
        .key("buttons")
        .w(BUTTONS)
        .gap(space::TIGHT)
        .justify_end()
        .child(actions)
        .children(run_button(environment, name, look.selected, k))
}

/// A line under a name.
fn line(words: String, color: Color, k: &Kit) -> El {
    text(words).font(k.ty.caption()).color(color).truncate()
}

/// The state, the address and the number of Routes, and under them what is wrong.
fn about(environment: &OpenEnvironment, k: &Kit) -> Vec<El> {
    let c = &k.c;
    let (state, _) = status(environment, k);
    let host = host(environment).map(|host| {
        line(host.clone(), c.text_muted, k)
            .key("host")
            .min_w(0.0)
            .shrink()
            .help_when_truncated(host)
    });
    let count = routes(environment).map(|(count, said)| {
        row()
            .key("routes")
            .min_w(size::SMALL)
            .justify_center()
            .child(
                line(count.to_string(), c.text_muted, k)
                    .key("count")
                    .help(said),
            )
    });
    let state = row()
        .key("where")
        .grow(1.0)
        .min_w(0.0)
        .gap(space::NEAR)
        .child(
            line(state.to_owned(), c.text_muted, k)
                .key("state")
                .min_w(measure(LONG_STATE, &[], k.ty.caption(), None).0)
                .shrink_by(0.0),
        )
        .children(host);
    let first = row()
        .key("about")
        .w_full()
        .pl(INDENT)
        .gap(space::NEAR)
        .child(state)
        .children(count);
    let troubles = troubles(environment);
    let trouble = troubles.first().map(|first| {
        // A message with line breaks is one line here.
        let words: Vec<&str> = first.split_whitespace().collect();
        let words = line(words.join(" "), c.danger.fg, k)
            .key("failure")
            .w_full()
            .help_when_truncated(troubles.join(" "));
        col().key("trouble").w_full().pl(INDENT).child(words)
    });
    std::iter::once(first).chain(trouble).collect()
}

/// How many Routes an Environment has, and that in words. One without any says nothing.
fn routes(environment: &OpenEnvironment) -> Option<(usize, String)> {
    let count = environment.document()?.environment.routes.len();
    match count {
        0 => None,
        1 => Some((1, "1 Route".to_owned())),
        _ => Some((count, format!("{count} Routes"))),
    }
}

/// The host and port of an Environment. Its mark says whether they are for TLS.
fn host(environment: &OpenEnvironment) -> Option<String> {
    let origin = environment.origin()?;
    Some(origin.split_once("://")?.1.to_owned())
}

/// What the line under a name and the marks beside it say, for screen readers.
fn said(environment: &OpenEnvironment, k: &Kit) -> String {
    let marks = marks(environment).into_iter();
    let marks = marks.map(|(words, _)| words.to_owned());
    let (state, _) = status(environment, k);
    let said: Vec<String> = std::iter::once(state.to_owned())
        .chain(host(environment))
        .chain(routes(environment).map(|(_, said)| said))
        .chain(marks)
        .chain(troubles(environment))
        .collect();
    said.join(" · ")
}

/// The first line of a row. The buttons stand over its end, and leave the lines under it whole.
fn title(environment: &OpenEnvironment, name: &str, look: Look<'_>, k: &Kit) -> El {
    let (state, color) = status(environment, k);
    let port = environment.document().filter(|_| look.low).map(|d| {
        // One that was started stays here while the list is in use, and nothing else says so.
        if environment.server == Server::Stopped {
            let port = d.environment.port.to_string();
            line(port, k.c.text_muted, k).shrink_by(0.0)
        } else {
            line(state.to_owned(), k.c.text_muted, k)
                .min_w(0.0)
                .shrink()
                .help_when_truncated(state)
        }
    });
    let marks = marks(environment);
    // The words of what the button covers are still there to read.
    let whole = if look.covers() {
        let marks = marks.iter().map(|(words, _)| *words);
        std::iter::once(name)
            .chain(marks)
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        name.to_owned()
    };
    let marks = marks.into_iter().enumerate();
    let marks = marks.map(|(at, (words, glyph))| {
        // Nearer to each other than to the words before them.
        let nearer = if at > 0 { -space::TIGHT } else { 0.0 };
        mark(glyph, words, k.c.text_muted)
            .shrink_by(0.0)
            .ml(nearer)
            .transition(motion::fades())
    });
    let words = text(name.to_owned())
        .key("server-name")
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
        .truncate()
        .min_w(0.0)
        .shrink()
        .text_decorations(found(name, look.wanted).map(|found| found_line(found, k)))
        .help_when_truncated(whole);
    let buttons = if look.covers() { size::SMALL } else { BUTTONS };
    row()
        .key("title")
        .w_full()
        .h(size::SMALL)
        .pr(buttons + space::NEAR)
        .gap(space::NEAR)
        .items_center()
        .child(dot(color, k))
        .child(words)
        .children(port.map(|port| port.key("port")))
        .children(marks)
}

fn entry(environment: &OpenEnvironment, look: Look<'_>, k: &Kit) -> El {
    let Look { selected, low, .. } = look;
    let id = environment.id;
    let name = environment.name();
    // A row of one line is as high as in every other list, which leaves nothing above its buttons.
    let (above, lines) = if low {
        (0.0, Vec::new())
    } else {
        (space::NEAR, about(environment, k))
    };
    let trigger = col()
        .key("trigger")
        .role("button")
        .label(name.clone())
        .description(said(environment, k))
        .w_full()
        .min_h(size::CONTROL)
        .justify_center()
        .px(ROW_PADDING)
        .py(above)
        .radius(k.radius.md)
        .focus_ring(RING, -RING, k.c.border_focus)
        .focusable(true)
        .press_on_return()
        .on_press(send(move || Action::Select(id)))
        .child(title(environment, &name, look, k).a11y_hidden())
        .children(lines.into_iter().map(El::a11y_hidden));
    let buttons = buttons(environment, &name, look, k)
        .ml(-BUTTONS - ROW_PADDING)
        .mr(ROW_PADDING)
        .mt(above);
    let troubles = troubles(environment);
    let label = if troubles.is_empty() {
        name
    } else {
        format!("{name}: {}", troubles.join(" "))
    };
    let entry = row()
        .role("listitem")
        .label(label)
        .hover_group()
        .w_full()
        .radius(k.radius.md)
        .focus_selected(selected)
        .child(look.lit(trigger))
        .child(buttons)
        .on_secondary_press(move |window: &mut Window, at, _| {
            window.environment_menu = Some((id, MenuAt::Pointer(at)));
        })
        .key(format!("{id:?}"));
    let entry = if low {
        entry.items_center()
    } else {
        entry.items_start()
    };
    if selected {
        entry.fill(k.c.surface_raised)
    } else if look.covers() {
        entry
    } else {
        entry.hover(k.c.hover)
    }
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

/// What can be done with an Environment and `OpenAPI`.
fn openapi_actions(id: EnvironmentId) -> [MenuItem; 3] {
    let export = |label: &str, format| {
        item(label, &lucide::FILE_OUTPUT, move |window, tx| {
            library::choose_export(window, id, format, tx);
        })
    };
    [
        item(
            "Reimport OpenAPI…",
            &lucide::REFRESH_CW,
            move |window, tx| {
                openapi::ask(window, Some(id), tx);
            },
        ),
        export("Export as OpenAPI (JSON)…", Format::PrettyJson),
        export("Export as OpenAPI (YAML)…", Format::Yaml),
    ]
}

/// What can be done with one Environment of the list.
fn actions(window: &Window, id: EnvironmentId) -> Vec<Vec<MenuItem>> {
    let workspace = &window.workspace;
    let environments = &workspace.environments;
    let Some(environment) = environments.iter().find(|e| e.id == id) else {
        return Vec::new();
    };
    let loaded = environment.document().is_some();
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
        &lucide::FOLDER_OPEN,
        move |window, tx| {
            let path = window.workspace.environment(id).map(|e| e.path.clone());
            if let Some(path) = path {
                reveal(window, &path, tx);
            }
        },
    );
    let up = listed("Move up", &lucide::CHEVRON_UP, Listed::Move { down: false });
    let down = listed(
        "Move down",
        &lucide::CHEVRON_DOWN,
        Listed::Move { down: true },
    );
    let close = item("Close", &lucide::X, move |window, tx| {
        window.dispatch(Action::Close(id), tx);
    });
    // The shortcuts are for the selected one.
    let keys = |item: MenuItem, command| match commands::menu_keys(command) {
        Some(keys) if workspace.selected == Some(id) => item.shortcut(keys),
        _ => item,
    };
    let duplicate = keys(duplicate, Command::DuplicateEnvironment);
    let close = keys(close, Command::CloseEnvironment);
    let unread = (!loaded).then_some("The file is not open.");
    let end = |down, why| workspace.beside(id, down).is_none().then_some(why);
    let copy = listed("Copy the URL", &lucide::COPY, Listed::CopyAddress);
    vec![
        vec![off(copy, unread), off(duplicate, unread), show],
        openapi_actions(id).map(|item| off(item, unread)).into(),
        vec![
            off(up, end(false, "It is already first.")),
            off(down, end(true, "It is already last.")),
        ],
        vec![close],
    ]
}

/// How many Mock Servers run, and what starts, restarts or stops them all.
fn all(workspace: &Workspace, k: &Kit) -> El {
    let entries = &workspace.environments;
    let running = entries.iter().filter(|e| e.server.is_up()).count();
    let count = text(format!("{running} of {} running", entries.len()))
        .key("running")
        .font(k.ty.small)
        .color(k.c.text_muted)
        .live_region(LiveRegion::Polite);
    let actions = commands::all(workspace);
    let has = |kind: fn(&Action) -> bool| actions.iter().any(kind);
    let words = if has(|a| matches!(a, Action::Start(_))) {
        "Start all"
    } else if has(|a| matches!(a, Action::Restart(_))) {
        "Restart all"
    } else if running > 0 {
        "Stop all"
    } else {
        "Start all"
    };
    let muted = k.c.text_muted;
    let button = Button::new(words)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .skin_with(move |skin| skin.ink(muted))
        .help("Start, restart or stop every Mock Server")
        .aria_disabled(actions.is_empty())
        .on_press(|window: &mut Window, tx: &mut Tx| {
            commands::run(window, Command::StartStopAll, tx);
        })
        .build(k)
        .key("all");
    row()
        .key("all-servers")
        .w_full()
        .pl(ROW_PADDING)
        .items_center()
        .justify_between()
        .child(count)
        .child(with_keys(button, Command::StartStopAll))
}

/// The bottom of the sidebar: the settings of the app, and its version or what becomes of it.
fn foot(workspace: &Workspace, theme: &Theme) -> El {
    let k = &theme.kit;
    let mut small = k.clone();
    small.ty.ui = k.ty.small;
    let settings = Button::new("Settings")
        .icon(&lucide::SETTINGS)
        .variant(ButtonVariant::GhostMuted)
        .on_press(|window: &mut Window| preferences::open(window))
        .build(&small)
        .px(ROW_PADDING)
        .key("app-settings");
    let version = update::waiting(&workspace.update, theme).unwrap_or_else(|| {
        let version = env!("CARGO_PKG_VERSION");
        text(version)
            .key("version")
            .label(format!("Mockaw {version}"))
            .font(k.ty.small)
            .color(k.c.text_muted)
            .mr(ROW_PADDING)
    });
    row()
        .key("foot")
        .w_full()
        .pt(space::TIGHT)
        .pl(space::NEAR)
        .items_center()
        .justify_between()
        .child(with_keys(settings, Command::Settings))
        .child(version)
}

/// A button that opens the menu of the same `key`.
fn opens(words: &str, icon: &'static Icon, key: &'static str, k: &Kit) -> El {
    let muted = k.c.icon_muted;
    let chevron = row().grow(1.0).justify_end().child(
        rune::icon(&lucide::CHEVRON_DOWN, CARET)
            .color(muted)
            .a11y_hidden(),
    );
    Button::new(words)
        .icon(icon)
        .trailing(chevron)
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window| {
            window.files_menu = Some(MenuAt::Button(key.to_owned()));
        })
        .build(k)
        .px(space::NEAR)
        .w(0.0)
        .grow(1.0)
        .key(key)
}

/// Escape empties the field that finds.
fn clear_find(window: &mut Window, event: &KeyEvent, _: &mut Tx) -> bool {
    let clears = event.key == Key::Escape && !window.find.text.is_empty();
    if clears {
        window.find.replace_text("");
    }
    clears
}

fn find_field(window: &Window, k: &Kit) -> El {
    input(
        &window.find,
        |window: &mut Window| Some(&mut window.find),
        |_, _, _| {},
    )
    .label("Find a Mock Server")
    .placeholder("Name or port")
    .leading_icon(&lucide::SEARCH)
    .leading_icon_size(size::ICON)
    .clear_button()
    .on_action(|window: &mut Window, _| window.find.replace_text(""))
    .on_key(clear_find)
    .width(None)
    .build(k)
    .key("find")
}

/// Whether the name or the port of an Environment has `words` in it, which are in lower case.
fn matches(environment: &OpenEnvironment, words: &str) -> bool {
    let port = environment.document().map(|d| d.environment.port);
    environment.name().to_lowercase().contains(words)
        || port.is_some_and(|port| port.to_string().contains(words))
}

/// Where a name first has `wanted` in it, which is in lower case.
fn found(name: &str, wanted: &str) -> Option<Range<usize>> {
    name.char_indices().find_map(|(start, _)| {
        let mut left = wanted;
        for (at, letter) in name[start..].char_indices() {
            for lower in letter.to_lowercase() {
                left = left.strip_prefix(lower)?;
            }
            if left.is_empty() {
                return Some(start..start + at + letter.len_utf8());
            }
        }
        None
    })
}

/// The rows, or that none of them matches.
fn rows(window: &Window, theme: &Theme) -> Vec<El> {
    let k = &theme.kit;
    let workspace = &window.workspace;
    let many = workspace.environments.len() > FEW;
    let words = window.find.text.trim().to_lowercase();
    let (mut first, mut stopped) = workspace.listed();
    if many {
        first.retain(|e| matches(e, &words));
        stopped.retain(|e| matches(e, &words));
    }
    let menu = window.environment_menu.as_ref().map(|(id, _)| *id);
    let row = |e: &OpenEnvironment, low| {
        let look = Look {
            selected: workspace.selected == Some(e.id),
            low,
            menu: menu == Some(e.id),
            wanted: if many { &words } else { "" },
            hovered: theme.hovered(k.c.bg_deep),
        };
        entry(e, look, k)
    };
    let mut rows: Vec<El> = first.iter().map(|e| row(e, false)).collect();
    if !stopped.is_empty() {
        let title = text("Stopped")
            .font(k.ty.small_medium)
            .color(k.c.text_muted);
        rows.push(title.key("stopped").px(ROW_PADDING).pt(space::NEAR));
    }
    rows.extend(stopped.iter().map(|e| row(e, true)));
    rows
}

/// Notes whether the list is in use with the pointer or, `by` 1, with the keyboard.
fn in_use(window: &mut Window, by: usize, is: bool) {
    window.list_in_use[by] = is;
    let any = window.list_in_use.contains(&true);
    window.workspace.hold_list(any);
}

fn list(rows: Vec<El>, cx: &Cx<Window>) -> El {
    let rows = col()
        .key("environment-rows")
        .w_full()
        .gap(space::TIGHT)
        .children(rows);
    let high = |key| cx.layout_size(key).map_or(0.0, |[_, height]| height);
    let scrolls = high("environment-rows") + 2.0 * space::NEAR > high("environment-list");
    // The bar is beside the rows, not over them.
    let end = if scrolls { space::NEAR } else { 0.0 };
    col()
        .key("environment-list")
        .role("list")
        .label("Open Environments")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pl(space::NEAR)
        .pr(end)
        .py(space::NEAR)
        .scroll_fade(ScrollFade::strength(space::GROUP))
        // What gets the focus is clear of the fade.
        .scroll_margin(space::GROUP)
        .on_hover_change(|window: &mut Window, over, _| in_use(window, 0, over))
        // A click leaves the focus behind, which is not in use until a key is pressed.
        .on_focus_within_change(|window: &mut Window, within, tx| {
            in_use(window, 1, within && tx.focus_visible());
        })
        .on_key(|window: &mut Window, _, _| {
            in_use(window, 1, true);
            false
        })
        .child(rows)
}

pub(super) fn view(window: &Window, cx: &Cx<Window>, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let workspace = &window.workspace;
    let count = workspace.environments.len();
    let add = row()
        .key("add-import")
        .w_full()
        .gap(space::NEAR)
        .child(opens("Add", &lucide::PLUS, library::ADD, k))
        .child(opens("Import", &lucide::FILE_INPUT, library::IMPORT, k));
    let top = col()
        .key("environments-title")
        .w_full()
        .pl(space::NEAR)
        .pt(space::TIGHT)
        .gap(space::NEAR)
        .child(add)
        .children((count > FEW).then(|| find_field(window, k)))
        .children((count > 0).then(|| all(workspace, k)));
    let rows = rows(window, theme);
    let none = (count > 0 && rows.is_empty()).then(|| {
        let words = muted("No Mock Server matches.", theme);
        words.key("no-match").px(space::EDGE).py(space::NEAR)
    });
    let column = col()
        .key("environments")
        .w_full()
        .h_full()
        .child(top)
        .children(none)
        .child(scrolling(list(rows, cx), k))
        .child(foot(workspace, theme));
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

#[cfg(test)]
mod tests {
    use super::found;

    #[test]
    fn what_was_looked_for_is_found_in_a_name_whatever_its_case() {
        for (name, wanted, at) in [
            ("Bookshop API", "shop", Some(4..8)),
            ("Bookshop API", "api", Some(9..12)),
            ("Ääh Öl", "öl", Some(6..9)),
            ("sshop", "shop", Some(1..5)),
            ("Bookshop", "", None),
            ("Bookshop", "shops", None),
        ] {
            assert_eq!(found(name, wanted), at, "{wanted} in {name}");
        }
    }
}
