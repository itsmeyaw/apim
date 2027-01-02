//! The Logs view: the Transactions of the selected Environment, newest first, and one of them in
//! detail. Only the rows in sight are built.

use std::borrow::Cow;

use mockaw_core::Method;
use mockaw_server::{Headers, Transaction, callback_path};
use rune::{Color, El, Icon, Key, KeyEvent, TextStyle, Tx, col, row, text};
use rune_kit::code_editor::CodeEditor;
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, MenuItem};
use serde_json::Value;

use crate::Window;
use crate::form::BodyField;
use crate::motion::{self, side};
use crate::state::{
    Action, Document, Entry, HarExport, LogRow, Logs, LogsAction, Notice, OpenEnvironment, Server,
    ServerAction, after_prefix, local_time,
};
use crate::theme::{Theme, naming, size, space, syntax};
use crate::views::commands::Command;
use crate::views::file_question::FileQuestion;
use crate::views::widgets::{
    Copy, MenuAt, OpenMenu, at, blank, caret, copy, copy_icon_of, copy_line, input, lucide, menu,
    more, parts, says, with_keys,
};
use crate::views::{
    ROW_PADDING, Widths, beside, centered, marked, muted, pane_header, pane_title, scrolling,
    scrolling_within, send, socket_log,
};

const LIST: &str = "log-list";
/// A row of two lines.
const ROW: f32 = 44.0;
/// A row and the space to the next one.
const ROW_HEIGHT: f32 = ROW + space::TIGHT;
/// The column of the method and the time, which holds `OPTIONS` and `14:32:08`.
const FIRST: f32 = 56.0;
/// The most points of width for the names of headers, which holds all but the longest.
const NAMES: f32 = 208.0;
/// No less than the width of a letter of the systems' fonts for code.
const LETTER: f32 = 7.3;
/// What a tab keeps of the height; all of the detail scrolls instead.
const TAB_LEAST: f32 = 128.0;
/// The kit's space between the edge of an editor and its text, which here has no edge.
const EDITOR_PADDING: f32 = 10.0;
/// The same above and below the text.
const EDITOR_PADDING_Y: f32 = 8.0;

fn logs_action(action: LogsAction) -> Action {
    Action::Logs(action)
}

fn button(
    label: &str,
    key: &str,
    variant: ButtonVariant,
    action: impl Fn() -> LogsAction + 'static,
    theme: &Theme,
) -> El {
    Button::new(label)
        .variant(variant)
        .on_press(send(move || logs_action(action())))
        .build(&theme.kit)
        .key(key)
}

fn method_color(method: &str, theme: &Theme) -> Color {
    let method = Value::from(method.to_ascii_lowercase());
    theme.method(serde_json::from_value(method).unwrap_or(Method::All))
}

fn target(transaction: &Transaction) -> String {
    // A Callback's path already has its query.
    if transaction.query.is_empty() || transaction.callback.is_some() {
        transaction.path.clone()
    } else {
        format!("{}?{}", transaction.path, transaction.query)
    }
}

fn took(transaction: &Transaction) -> String {
    match transaction.duration.as_millis() {
        0 => "<1 ms".to_owned(),
        millis => format!("{millis} ms"),
    }
}

/// What a row says: what was asked for and how it was answered, then when and what became of it.
pub(super) struct Lines<'a> {
    pub(super) method: (&'a str, Color),
    pub(super) path: String,
    /// What the row shows of the path, if not all of it.
    pub(super) short: Option<String>,
    pub(super) status: Option<El>,
    pub(super) time: String,
    pub(super) became: (String, Color),
}

/// `target` without the path prefix of the Environment, if it has that. Routes are named so too.
pub(super) fn without_prefix(target: &str, prefix: &str) -> Option<String> {
    if prefix.trim_matches('/').is_empty() {
        return None;
    }
    let (path, query) = target.split_at(target.find('?').unwrap_or(target.len()));
    after_prefix(path, prefix).map(|rest| format!("/{rest}{query}"))
}

/// The two lines of a row.
pub(super) fn lines(said: Lines<'_>, k: &Kit) -> [El; 2] {
    let Lines {
        method: (method, color),
        path,
        short,
        status,
        time,
        became,
    } = said;
    let line = || row().w_full().gap(space::NEAR).items_center();
    let method = text(method.to_owned())
        .font(naming(k))
        .color(color)
        .min_w(FIRST);
    let shown = text(short.clone().unwrap_or_else(|| path.clone()))
        .font(k.ty.mono)
        .color(k.c.text_base)
        .truncate();
    let path = if short.is_some() {
        shown.help(path)
    } else {
        shown.help_when_truncated(path)
    };
    let time = text(time)
        .font(k.ty.small)
        .color(k.c.text_muted)
        .min_w(FIRST);
    let (words, color) = became;
    let words = text(words.clone())
        .key("outcome")
        .font(k.ty.small)
        .color(color)
        .truncate()
        .help_when_truncated(words);
    let rest = |words| col().grow(1.0).min_w(0.0).child(words);
    [
        line().child(method).child(rest(path)).children(status),
        line().child(time).child(rest(words)),
    ]
}

/// The Route that answered and the number and name of its Response, as far as they are still there.
fn answer<'a>(
    document: Option<&'a Document>,
    transaction: &Transaction,
) -> Option<(&'a str, Option<(usize, &'a str)>)> {
    let matched = transaction.route.as_ref()?;
    let mut routes = document?.environment.routes.iter();
    let route = routes.find(|route| route.uuid == matched.route_uuid)?;
    let mut responses = route.responses.iter().enumerate();
    let response = responses.find(|(_, r)| r.uuid == matched.response_uuid);
    let response = response.map(|(index, r)| (index + 1, r.label.as_str()));
    Some((route.uuid.as_str(), response))
}

/// The name of the Response that was sent, or the words of its status.
fn answered_with(answer: Option<(usize, &str)>, transaction: &Transaction) -> String {
    match answer {
        Some((_, label)) if !label.is_empty() => label.to_owned(),
        _ => transaction.status_message().to_owned(),
    }
}

/// What became of a request: in full, and in the few words of its row.
fn outcome(document: Option<&Document>, transaction: &Transaction) -> (String, String) {
    if let Some(name) = &transaction.callback {
        let said = format!("Sent by the Callback {name}");
        (said, format!("Callback {name}"))
    } else if transaction.proxied {
        let said = "Answered by the proxy target".to_owned();
        (said, "Proxied".to_owned())
    } else if let Some(route) = &transaction.route {
        let said = format!("Answered by the Route {}", route.path);
        let words = match answer(document, transaction) {
            Some((_, response)) => answered_with(response, transaction),
            None => "Route deleted".to_owned(),
        };
        (said, words)
    } else {
        ("No Route answered".to_owned(), "No Route".to_owned())
    }
}

/// Whether nothing of the Mock Server took the request.
fn nobody(transaction: &Transaction) -> bool {
    transaction.route.is_none() && transaction.callback.is_none() && !transaction.proxied
}

/// Asks where to write a HAR file.
pub(super) fn choose_har(export: HarExport, tx: &mut Tx) {
    let name = export.file_name();
    FileQuestion::new_file("Export Logs as HAR", name).ask(tx, move |window, path, tx| {
        let action = logs_action(LogsAction::Export(Box::new(export), path));
        window.dispatch(action, tx);
    });
}

/// Exports every kept request, or the one in the row `only`.
fn export(window: &mut Window, only: Option<&str>, sensitive: bool, tx: &mut Tx) {
    let Some(export) = window.workspace.har_export(only, sensitive) else {
        return;
    };
    if export.transactions.is_empty() {
        let message = "There are no HTTP requests to export. A HAR file cannot hold WebSocket \
                       connections.";
        window.dispatch(Action::Failed(message.to_owned()), tx);
    } else if sensitive {
        window.confirm_export = Some(export);
    } else {
        choose_har(export, tx);
    }
}

/// An item of the menu of the Logs view, which closes it.
fn menu_item(
    label: &str,
    icon: &'static Icon,
    run: impl Fn(&mut Window, &mut Tx) + 'static,
) -> MenuItem {
    MenuItem::new(label)
        .icon(icon)
        .on_select_tx(move |window: &mut Window, tx: &mut Tx| {
            window.logs_menu = None;
            run(window, tx);
        })
}

/// The two ways to export every kept request, or the one in the row `only`.
fn exports([plain, sensitive]: [&str; 2], only: Option<&str>) -> Vec<MenuItem> {
    let item = |label: &str, sensitive: bool| {
        let only = only.map(str::to_owned);
        menu_item(label, &lucide::FILE_OUTPUT, move |window, tx| {
            export(window, only.as_deref(), sensitive, tx);
        })
    };
    vec![item(plain, false), item(sensitive, true)]
}

/// The deletion at the end of the menu: the first choice arms it, the second carries it out.
fn clear_item(window: &Window) -> MenuItem {
    const KEY: &str = "clear-logs";
    if window.workspace.armed(KEY) {
        return menu_item("Confirm clear", &lucide::TRASH_2, |window, tx| {
            window.dispatch(logs_action(LogsAction::Clear), tx);
        })
        .danger(true);
    }
    MenuItem::new("Clear")
        .icon(&lucide::TRASH_2)
        .danger(true)
        .close_on_select(false)
        .on_select_tx(|window: &mut Window, tx: &mut Tx| {
            window.dispatch(Action::Arm(KEY.to_owned()), tx);
        })
}

/// What can be done with all requests.
fn all_items(window: &Window, logs: &Logs) -> Vec<Vec<MenuItem>> {
    let on = logs.recording;
    let (label, icon) = if on {
        ("Stop recording", &lucide::SQUARE)
    } else {
        ("Record requests as Routes", &lucide::CIRCLE_DOT)
    };
    let record = menu_item(label, icon, move |window, tx| {
        window.dispatch(logs_action(LogsAction::Record(!on)), tx);
    })
    .help(
        "While on, new requests that no Route answers become Routes where possible. Turning it on \
         also starts a stopped Mock Server.",
    );
    let mut groups = vec![vec![record]];
    if logs.kept > 0 {
        let names = ["Export all as HAR…", "Export all with sensitive data…"];
        groups.extend([exports(names, None), vec![clear_item(window)]]);
    }
    groups
}

/// What can be done with the request in the row `id`, besides what has a button beside the menu.
fn one_items(logs: &Logs, id: &str, at: &MenuAt) -> Vec<Vec<MenuItem>> {
    let mut rows = logs.rows.iter().chain(logs.selected());
    let found = rows.find(|row| row.id == id).and_then(LogRow::transaction);
    let Some(transaction) = found else {
        return Vec::new();
    };
    // The detail says what comes of it, so it shows that request.
    let act = |label: &str, icon: &'static Icon, action: fn() -> LogsAction| {
        let id = id.to_owned();
        menu_item(label, icon, move |window, tx| {
            window.dispatch(logs_action(LogsAction::Select(id.clone())), tx);
            window.dispatch(logs_action(action()), tx);
        })
    };
    let in_row = matches!(at, MenuAt::Pointer(_));
    let curl = in_row.then(|| act("Copy as cURL", &lucide::COPY, || LogsAction::CopyAsCurl));
    // A Callback was sent by the Mock Server: no Route takes it.
    let create = (transaction.callback.is_none() && (in_row || !nobody(transaction)))
        .then(|| act("Create a Route", &lucide::PLUS, || LogsAction::CreateRoute));
    let acts: Vec<MenuItem> = curl.into_iter().chain(create).collect();
    let names = ["Export as HAR…", "Export HAR with sensitive data…"];
    [acts, exports(names, Some(id))]
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect()
}

/// The menu at `window.logs_menu`.
fn show_menu(window: &Window, logs: &Logs, theme: &Theme, layer: &mut Vec<El>) {
    let Some((only, at)) = &window.logs_menu else {
        return;
    };
    let (label, groups) = match only {
        Some(id) => ("Request actions", one_items(logs, id, at)),
        None => ("Actions for all requests", all_items(window, logs)),
    };
    let open = OpenMenu {
        key: "logs-menu",
        label,
        at,
        close: |window| window.logs_menu = None,
    };
    menu(open, groups, &theme.kit, layer);
}

/// The button that opens the menu for all requests, or for the one in the row `only`.
fn more_button((key, name): (&str, &str), only: Option<String>, k: &Kit) -> El {
    let at = MenuAt::Button(key.to_owned());
    let open = move |window: &mut Window, _: &mut Tx| {
        window.logs_menu = Some((only.clone(), at.clone()));
    };
    more(name.to_owned(), open, k).key(key)
}

fn path_prefix(document: Option<&Document>) -> &str {
    document.map_or("", |document| &document.environment.endpoint_prefix)
}

/// What a screen reader calls the row of a request, what it says of it, and its two lines.
fn http_row(
    document: Option<&Document>,
    transaction: &Transaction,
    theme: &Theme,
) -> (String, String, [El; 2]) {
    let k = &theme.kit;
    let (said, words) = outcome(document, transaction);
    let color = if nobody(transaction) {
        k.c.warning.fg
    } else {
        k.c.text_muted
    };
    // 0: a Callback that got no answer.
    let (status, ink) = match transaction.status {
        0 => ("Failed".to_owned(), k.c.danger.fg),
        status => (status.to_string(), k.c.text_base),
    };
    let path = target(transaction);
    let short = if transaction.callback.is_some() {
        callback_path(&path)
    } else {
        without_prefix(&path, path_prefix(document))
    };
    let said_in_row = Lines {
        method: (
            &transaction.method,
            method_color(&transaction.method, theme),
        ),
        path,
        short,
        status: Some(text(status).font(k.ty.mono).color(ink)),
        time: local_time(transaction.time, "%H:%M:%S"),
        became: (words, color),
    };
    let lines = lines(said_in_row, k);
    let label = format!(
        "{} {} {}",
        transaction.method, transaction.path, transaction.status
    );
    (label, said, lines)
}

/// The row at `index` of the list.
fn item(window: &Window, index: usize, theme: &Theme) -> El {
    let space = col().w_full().h(ROW_HEIGHT);
    let environment = window.workspace.selected_environment();
    let logs = environment.map(|e| &e.logs);
    let Some((logs, listed)) = logs.and_then(|logs| Some((logs, logs.rows.get(index)?))) else {
        return space;
    };
    let selected = logs.selected().is_some_and(|row| row.id == listed.id);
    let document = window.workspace.document();
    let (label, said, lines) = match &listed.entry {
        Entry::Http(transaction) => http_row(document, transaction, theme),
        Entry::Socket(socket) => socket_log::row_lines(socket, path_prefix(document), theme),
    };
    let id = listed.id.clone();
    let content = col()
        .key(format!("entry-{id}"))
        .w_full()
        .h(ROW)
        .px(ROW_PADDING)
        .justify_center()
        .role("option")
        .label(label)
        .description(said)
        .focusable(true)
        .on_press(send(move || logs_action(LogsAction::Select(id.clone()))))
        .children(lines);
    let content = match listed.entry {
        Entry::Http(_) => {
            let id = listed.id.clone();
            content.on_secondary_press(move |window: &mut Window, at, _| {
                window.logs_menu = Some((Some(id.clone()), MenuAt::Pointer(at)));
            })
        }
        Entry::Socket(_) => content,
    };
    space.child(marked(content, selected, theme))
}

/// The listed request that has the keyboard.
pub(crate) fn focused_request(window: &Window, tx: &Tx) -> Option<String> {
    let id = tx.focused()?.strip_prefix("entry-")?;
    let logs = &window.workspace.selected_environment()?.logs;
    logs.rows
        .iter()
        .any(|row| row.id == id)
        .then(|| id.to_owned())
}

/// Gives the keyboard to another request if the one with this `id` fell out of the list: the last
/// one in sight, as the oldest fall out and the list is not to scroll by itself. Without one it
/// goes to what is over the list.
pub(crate) fn keep_focus(window: &Window, id: &str, tx: &mut Tx) {
    let Some(environment) = window.workspace.selected_environment() else {
        return;
    };
    let logs = &environment.logs;
    if logs.rows.iter().any(|row| row.id == id) {
        return;
    }
    let ring = tx.focus_visible();
    if logs.rows.is_empty() {
        let over = if logs.is_empty() {
            "logs-actions"
        } else {
            "log-filter"
        };
        tx.focus(over, ring);
        return;
    }
    tx.read_scroll_offset(LIST, move |window: &mut Window, at, tx| {
        let environment = window.workspace.selected_environment();
        let (Some(at), Some(environment)) = (at, environment) else {
            return;
        };
        let end = at.offset[1] + at.viewport[1];
        let rows = environment.logs.rows.iter();
        let in_sight = rows.scan(ROW, |bottom, row| {
            let shown = *bottom <= end;
            *bottom += ROW_HEIGHT;
            shown.then_some(row)
        });
        if let Some(row) = in_sight.last() {
            tx.focus(format!("entry-{}", row.id), ring);
        }
    });
}

fn list(window: &Window, logs: &Logs, theme: &Theme) -> El {
    let k = &theme.kit;
    let prefix = path_prefix(window.workspace.document());
    let version = (window.workspace.selected, logs.version, prefix);
    let theme = theme.clone();
    let rows = col()
        .w_full()
        .virtual_rows(
            logs.rows.len(),
            ROW_HEIGHT,
            |window: &Window, index| {
                let logs = window.workspace.selected_environment().map(|e| &e.logs);
                let row = logs.and_then(|logs| logs.rows.get(index));
                Cow::Borrowed(row.map_or("", |row: &LogRow| row.id.as_str()))
            },
            move |window: &Window, index| item(window, index, &theme),
        )
        .virtual_rows_version(version);
    scrolling(
        col()
            .key(LIST)
            .role("listbox")
            .label("Requests")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(space::EDGE - ROW_PADDING)
            .pb(space::NEAR)
            // At its top it shows what is new; further down what is read stays in place.
            .scroll_anchor_off_top()
            .focus_group()
            .child(rows),
        k,
    )
}

/// Escape empties the filter.
fn clear_filter(window: &mut Window, event: &KeyEvent, tx: &mut Tx) -> bool {
    let clears = event.key == Key::Escape && !window.form.logs.filter.text.is_empty();
    if clears {
        window.dispatch(logs_action(LogsAction::Filter(String::new())), tx);
    }
    clears
}

fn filter_field(window: &Window, k: &Kit) -> El {
    input(
        &window.form.logs.filter,
        |window: &mut Window| Some(&mut window.form.logs.filter),
        |window: &mut Window, filter, tx| {
            window.dispatch(logs_action(LogsAction::Filter(filter)), tx);
        },
    )
    .label("Filter the requests")
    .placeholder("Filter")
    .leading_icon(&lucide::SEARCH)
    .leading_icon_size(size::ICON)
    .clear_button()
    .on_action(|window: &mut Window, tx| {
        window.dispatch(logs_action(LogsAction::Filter(String::new())), tx);
    })
    .on_key(clear_filter)
    .width(None)
    .build(k)
    .key("log-filter")
}

fn filter_with_keys(window: &Window, k: &Kit) -> El {
    at(filter_field(window, k), "input", |input| {
        with_keys(input.help("Path, status, header or body"), Command::Filter)
    })
}

/// The button that opens the menu for all requests.
fn more_for_all(k: &Kit) -> El {
    let name = ("logs-actions", "Record, export or clear the requests");
    more_button(name, None, k)
}

/// The words of a button, its name and what it does.
type End = (&'static str, &'static str, fn() -> LogsAction);

/// A line under the filter that says what is so, with a button that ends it.
fn state_line(key: &str, words: String, (button, name, action): End, theme: &Theme) -> El {
    let k = &theme.kit;
    let mut quiet = k.clone();
    (quiet.ty.ui_medium, quiet.ty.small_medium) = (k.ty.small, k.ty.small);
    quiet.c.text_base = k.c.text_accent;
    let button = Button::new(button)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(send(move || logs_action(action())))
        .build(&quiet)
        .label(name.to_owned())
        .key(format!("{key}-end"));
    row()
        .key(key.to_owned())
        .w_full()
        .pl(space::EDGE)
        .pr(space::NEAR)
        .pb(space::TIGHT)
        .items_center()
        .gap(space::NEAR)
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .child(muted(words, theme).font(k.ty.small)),
        )
        .child(button)
}

/// The filter, the menu and the requests.
fn column(window: &Window, logs: &Logs, theme: &Theme) -> El {
    let k = &theme.kit;
    let filter = col()
        .grow(1.0)
        .min_w(0.0)
        .child(filter_with_keys(window, k));
    let tools = row()
        .w_full()
        .h(size::HEADER)
        .px(space::NEAR)
        .gap(space::TIGHT)
        .items_center()
        .child(filter)
        .child(more_for_all(k));
    let recording = logs.recording.then(|| {
        let words = "Recording requests as Routes".to_owned();
        let stop: End = ("Stop", "Stop recording", || LogsAction::Record(false));
        state_line("recording", words, stop, theme)
    });
    let filtered = (!logs.filter.trim().is_empty()).then(|| {
        let words = format!("{} of {}", logs.rows.len(), logs.kept);
        let clear: End = ("Clear", "Clear the filter", || {
            LogsAction::Filter(String::new())
        });
        state_line("log-count", words, clear, theme)
    });
    let rows = if logs.rows.is_empty() {
        muted("Nothing matches the filter", theme).px(space::EDGE)
    } else {
        list(window, logs, theme)
    };
    col()
        .key("log-column")
        .w_full()
        .h_full()
        .child(tools)
        .children(recording)
        .children(filtered)
        .child(rows)
}

/// Where the field of a body lives.
type Edit = fn(&mut Window) -> Option<&mut BodyField>;

/// The title of a part of a request or an answer and its key.
type Part = (&'static str, &'static str);

/// The heading of a part, which folds it, with how much is in it and a button that copies it. Also
/// says whether it is open.
fn heading(
    window: &Window,
    (title, key): Part,
    much: String,
    copy: Option<El>,
    theme: &Theme,
) -> (El, bool) {
    let k = &theme.kit;
    let open = !window.folded.contains(key);
    let fold = row()
        .key(format!("fold-{key}"))
        .role("button")
        .label(format!("{title} ({much})"))
        .expanded(open)
        .h(size::SMALL)
        // No wider than its words, so that it does not look like a field. Its edge is outside the
        // mark, which stays in line with what is under it.
        .px(space::TIGHT)
        .mx(-space::TIGHT)
        .gap(space::TIGHT)
        .items_center()
        .radius(k.radius.sm)
        .hover(k.c.hover)
        .focusable(true)
        .press_on_return()
        .on_press(move |window: &mut Window| {
            if !window.folded.remove(key) {
                window.folded.insert(key);
            }
        })
        .child(caret(open, k))
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
        .child(text(much).font(k.ty.small).color(k.c.text_muted));
    let heading = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(fold)
        .children(copy);
    (heading, open)
}

/// Names and their values, which can be selected and copied.
fn pairs(window: &Window, part: Part, pairs: Vec<(String, String)>, theme: &Theme) -> Option<El> {
    let k = &theme.kit;
    let (title, key) = part;
    if pairs.is_empty() {
        return None;
    }
    let lines = pairs.iter().map(|(name, value)| format!("{name}: {value}"));
    let lines = lines.collect::<Vec<_>>().join("\n");
    let from = part_name(window, key);
    let copied = from.clone();
    let press = send(move || Action::Copy {
        from: from.clone(),
        text: lines.clone(),
    });
    let name = format!("Copy the {}", title.to_lowercase());
    let copy = copy_icon_of(window, &name, &copied, press, k).key(format!("copy-{key}"));
    let (heading, open) = heading(window, part, pairs.len().to_string(), Some(copy), theme);
    // The values start after the longest name.
    let longest = pairs.iter().map(|(name, _)| name.chars().count()).max();
    let longest = u16::try_from(longest.unwrap_or(0)).unwrap_or(u16::MAX);
    let names = (f32::from(longest) * LETTER).min(NAMES);
    let pairs = if open { pairs } else { Vec::new() };
    let lines = pairs.into_iter().map(|(name, value)| {
        let name = text(name)
            .font(k.ty.mono)
            .color(k.c.text_muted)
            .wrap_anywhere();
        let value = text(value)
            .font(k.ty.mono)
            .color(k.c.text_base)
            .wrap_anywhere()
            .selectable(true);
        row()
            .w_full()
            .gap(space::APART)
            .child(col().w(names).child(name))
            .child(col().w(0.0).grow(1.0).child(value))
    });
    let lines = col().w_full().children(lines);
    let block = col().key(key).w_full().gap(space::TIGHT);
    Some(block.child(heading).children(open.then_some(lines)))
}

pub(super) fn headers(window: &Window, part: Part, headers: &Headers, theme: &Theme) -> Option<El> {
    pairs(window, part, headers.pairs().collect(), theme)
}

/// How long a body is, in words.
fn size(bytes: usize) -> String {
    match bytes {
        1 => "1 byte".to_owned(),
        0..1024 => format!("{bytes} bytes"),
        _ => format!("{} KiB", bytes.div_ceil(1024)),
    }
}

/// What tells that `part` of the selected entry was copied.
fn part_name(window: &Window, part: &str) -> String {
    let logs = window.workspace.selected_environment().map(|e| &e.logs);
    logs.map_or_else(String::new, |logs| logs.part(part))
}

/// A body that can be read, without an edge: its text is in line with its title.
fn shown_body(title: &str, key: &str, field: &BodyField, edit: Edit, k: &Kit) -> Option<El> {
    // Without the edge and the surface of a field.
    let mut bare = k.clone();
    bare.elevation = bare.elevation.clone().with_input([]);
    bare.c.bg_base = Color::TRANSPARENT;
    (bare.c.hover, bare.c.surface_hover) = (Color::TRANSPARENT, Color::TRANSPARENT);
    let editor = CodeEditor::new(field.edit.as_ref()?)
        .language(field.language)
        .label(title)
        .line_numbers(false)
        .rows(1)
        .wrap(true)
        .read_only(true)
        .highlight_active_line(false)
        .highlight_matching_brackets(false)
        .indent_with_tab(false)
        .style(k.ty.mono)
        .syntax_theme(syntax(k).0)
        .on_edit_opt(move |window: &mut Window| edit(window).and_then(|field| field.edit.as_mut()))
        .build(&bare)
        .key(format!("editor-{key}"));
    let editor = editor.my(-EDITOR_PADDING_Y);
    // Cut off, so that the padding does not lie over the button that folds it.
    let text = col().mx(-EDITOR_PADDING).clip_rounded(0.0);
    Some(text.child(editor))
}

pub(super) fn body(
    window: &Window,
    part: Part,
    field: Option<&BodyField>,
    edit: Edit,
    theme: &Theme,
) -> Option<El> {
    let k = &theme.kit;
    let (title, key) = part;
    let field = field?;
    let copy = field.edit.is_some().then(|| {
        let from = part_name(window, key);
        let copied = from.clone();
        let press = move |window: &mut Window, tx: &mut Tx| {
            let text = edit(window).and_then(|field| field.edit.as_ref());
            if let Some(text) = text.map(|edit| edit.text.clone()) {
                let from = from.clone();
                window.dispatch(Action::Copy { from, text }, tx);
            }
        };
        let name = format!("Copy the {}", title.to_lowercase());
        copy_icon_of(window, &name, &copied, press, k).key(format!("copy-{key}"))
    });
    let mut much = size(field.bytes);
    if field.decompressed {
        much.push_str(", decompressed");
    }
    let (heading, open) = heading(window, part, much, copy, theme);
    // Said while folded too, as the size in the heading is not the body's.
    let cut = field.cut.then(|| {
        text("Only the first 64 KiB are kept")
            .font(k.ty.small_medium)
            .color(k.c.warning.fg)
            .wrap()
    });
    let content = open.then(|| {
        shown_body(title, key, field, edit, k)
            .unwrap_or_else(|| muted(format!("Binary content, {} bytes", field.bytes), theme))
    });
    let block = col().key(key).w_full().gap(space::TIGHT);
    Some(block.child(heading).children(cut).children(content))
}

/// A way to the Route that answered, while that is there.
fn go_to_route(
    document: Option<&Document>,
    transaction: &Transaction,
    theme: &Theme,
) -> Option<El> {
    answer(document, transaction)?;
    let matched = transaction.route.as_ref()?;
    let (route, response) = (matched.route_uuid.clone(), matched.response_uuid.clone());
    Some(route_button(
        ("Go to Route", "go-to-route"),
        (route, response),
        theme,
    ))
}

/// A button that shows a Route and its Response, by their UUIDs.
pub(super) fn route_button(
    (label, key): (&str, &str),
    (route, response): (String, String),
    theme: &Theme,
) -> El {
    let action = move || LogsAction::GoToRoute {
        route: route.clone(),
        response: response.clone(),
    };
    button(label, key, ButtonVariant::Neutral, action, theme)
}

/// What came of a request, as one sentence or two, and the same in more detail.
fn summary(document: Option<&Document>, transaction: &Transaction) -> (String, String) {
    let status = match transaction.status {
        0 => format!("{} after", transaction.status_message()),
        status => format!("{status} {} in", transaction.status_message()),
    };
    let time = local_time(transaction.time, "%H:%M:%S");
    let (mut who, _) = outcome(document, transaction);
    let mut more = local_time(transaction.time, "%Y-%m-%d %H:%M:%S%.3f");
    if let Some(matched) = &transaction.route {
        more = format!("{more}, Route {}", matched.path);
        who = match answer(document, transaction) {
            Some((_, response)) => {
                if let Some((number, _)) = response {
                    more = format!("{more}, Response {number}");
                }
                format!("Answered by {}", answered_with(response, transaction))
            }
            None => "Answered by a Route that was deleted".to_owned(),
        };
    }
    let took = took(transaction);
    (format!("{status} {took} at {time}. {who}."), more)
}

/// What the last action on a Transaction came to.
fn notice_line(notice: &Notice, theme: &Theme) -> El {
    let k = &theme.kit;
    let open = notice.route.clone().map(|(route, response)| {
        let action = move || LogsAction::GoToRoute {
            route: route.clone(),
            response: response.clone(),
        };
        button(
            "Open the Route",
            "open-route",
            ButtonVariant::Ghost,
            action,
            theme,
        )
    });
    let words = text(notice.words.clone())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap();
    row()
        .key("notice")
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(col().min_w(0.0).child(words))
        .children(open)
}

/// The parameters of the path and of the query.
fn parameters(
    window: &Window,
    transaction: &Transaction,
    theme: &Theme,
) -> impl Iterator<Item = El> {
    let route = transaction.route.as_ref();
    let params = route.map_or_else(Vec::new, |route| route.params.clone());
    let query = match transaction.query_params() {
        Value::Object(map) => map
            .into_iter()
            .map(|(name, value)| match value {
                Value::String(value) => (name, value),
                value => (name, value.to_string()),
            })
            .collect(),
        _ => Vec::new(),
    };
    [
        pairs(window, ("Route parameters", "route-params"), params, theme),
        pairs(window, ("Query parameters", "query-params"), query, theme),
    ]
    .into_iter()
    .flatten()
}

/// The headers of the request, its parameters and its body.
fn request(window: &Window, transaction: &Transaction, theme: &Theme) -> Vec<El> {
    let part = ("Headers", "request-headers");
    let headers = headers(window, part, &transaction.request_headers, theme);
    let body = body(
        window,
        ("Body", "request-body"),
        window.form.logs.request_body.as_ref(),
        |window| window.form.logs.request_body.as_mut(),
        theme,
    );
    std::iter::once(headers.unwrap_or_else(|| muted("No headers", theme)))
        .chain(parameters(window, transaction, theme))
        .chain([body.unwrap_or_else(|| muted("No body", theme))])
        .collect()
}

/// The headers of the answer and its body.
fn response(window: &Window, transaction: &Transaction, theme: &Theme) -> Vec<El> {
    let part = ("Headers", "response-headers");
    let headers = headers(window, part, &transaction.response_headers, theme);
    let body = body(
        window,
        ("Body", "response-body"),
        window.form.logs.response_body.as_ref(),
        |window| window.form.logs.response_body.as_mut(),
        theme,
    );
    vec![
        headers.unwrap_or_else(|| muted("No headers", theme)),
        body.unwrap_or_else(|| muted("No body", theme)),
    ]
}

/// The `parts` of a side of the exchange, which scroll under what is above them.
pub(super) fn scrolled(parts: Vec<El>, k: &Kit) -> El {
    let parts = col()
        .w_full()
        .pb(space::EDGE)
        .gap(space::GROUP)
        .children(parts);
    let column = col().h(0.0).grow(1.0).min_h(TAB_LEAST).child(parts);
    scrolling_within(column, k)
}

/// The two tabs of an exchange, in their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd)]
pub(crate) enum Half {
    #[default]
    Request,
    Response,
}

/// The request and the answer, one of them at a time. Which one stays when another request is
/// selected.
fn exchange(window: &Window, transaction: &Transaction, theme: &Theme) -> El {
    let k = &theme.kit;
    // A Callback that got no answer has only the one side.
    if transaction.status == 0 {
        return scrolled(request(window, transaction, theme), k);
    }
    let half = window.log_half;
    let pick = |window: &mut Window, index: usize, _: &mut Tx| {
        let half = if index == 0 {
            Half::Request
        } else {
            Half::Response
        };
        window.log_side = side(window.log_half, half);
        window.log_half = half;
    };
    let tabs = parts(
        ("exchange-tabs", "Request and response"),
        &[("Request", None), ("Response", None)],
        Some(usize::from(half == Half::Response)),
        pick,
        k,
    );
    let (key, shown) = match half {
        Half::Request => ("request", request(window, transaction, theme)),
        Half::Response => ("response", response(window, transaction, theme)),
    };
    let frame = col().key("exchange").w_full().grow(1.0);
    col()
        .w_full()
        .grow(1.0)
        // As much as under the tabs of a Response.
        .gap(space::APART)
        .child(row().child(tabs))
        .child(motion::tab(frame, window.log_side, key, scrolled(shown, k)))
}

/// The top of a detail: what was asked for, what came of it in a few words and, as a tooltip, in
/// more, and what can be done with it.
pub(super) fn head(
    (method, color): (&str, Color),
    path: String,
    (summary, more): (String, String),
    actions: Vec<El>,
    theme: &Theme,
) -> El {
    /// A little larger than in the list, as it is the title of the pane.
    const LARGE: f32 = 14.0;
    let k = &theme.kit;
    let font = TextStyle {
        size: LARGE,
        ..naming(k)
    };
    let path = text(path)
        .key("request-path")
        .font(font)
        .color(k.c.text_strong)
        .wrap_anywhere()
        .selectable(true);
    let request = row()
        .key("request-line")
        .w_full()
        .gap(space::NEAR)
        .items_start()
        .child(text(method.to_owned()).font(font).color(color))
        .child(col().grow(1.0).w(0.0).child(path));
    let summary = muted(summary, theme)
        .key("summary")
        .min_w(0.0)
        .shrink()
        .help(more.clone())
        .description(more);
    let actions = (!actions.is_empty()).then(|| {
        row()
            .key("actions")
            .pt(space::NEAR)
            .gap(space::NEAR)
            .items_center()
            .flex_wrap()
            .children(actions)
    });
    col()
        .key("head")
        .w_full()
        .gap(space::TIGHT)
        .child(request)
        .child(row().child(summary))
        .children(actions)
}

/// What the detail of a Transaction is made of, from the top.
fn transaction_detail(
    window: &Window,
    environment: &OpenEnvironment,
    transaction: &Transaction,
    theme: &Theme,
) -> Vec<El> {
    let k = &theme.kit;
    let document = environment.document();
    // The likely next step: to the Route that answered, or to make one. Else that is in the menu.
    let next = go_to_route(document, transaction, theme).or_else(|| {
        nobody(transaction).then(|| {
            let create = || LogsAction::CreateRoute;
            let submit = ButtonVariant::Submit;
            button("Create a Route", "create-route", submit, create, theme)
        })
    });
    let logs = &environment.logs;
    let look = Copy {
        label: "Copy as cURL",
        variant: ButtonVariant::Neutral,
        from: &logs.part("curl"),
    };
    let curl = send(|| logs_action(LogsAction::CopyAsCurl));
    let curl = copy(window, look, curl, k).key("copy-curl");
    let selected = logs.selected().map(|row| row.id.clone());
    let more = more_button(("request-actions", "More for this request"), selected, k);
    let head = head(
        (
            &transaction.method,
            method_color(&transaction.method, theme),
        ),
        target(transaction),
        summary(document, transaction),
        next.into_iter().chain([curl, more]).collect(),
        theme,
    );
    std::iter::once(head)
        .chain(logs.notice.as_ref().map(|n| notice_line(n, theme)))
        .chain([exchange(window, transaction, theme)])
        .collect()
}

fn detail(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> El {
    let Some(selected) = environment.logs.selected() else {
        return centered().child(muted("Select a request to see it here.", theme));
    };
    let parts = match &selected.entry {
        Entry::Http(t) => transaction_detail(window, environment, t, theme),
        Entry::Socket(s) => socket_log::detail(window, environment.document(), s, theme),
    };
    scrolling(
        col()
            .key(format!("detail-{}", selected.id))
            .w_full()
            .h_full()
            .min_w(0.0)
            .px(space::EDGE)
            // Its title is in the middle of a header, as that of the list beside it.
            .pt((size::HEADER - theme.kit.ty.ui.line_height) / 2.0)
            .gap(space::GROUP)
            .children(parts),
        &theme.kit,
    )
}

/// What to do for a first request: start the Mock Server, or send it this.
fn first_step(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> Option<El> {
    let k = &theme.kit;
    let id = environment.id;
    match environment.server {
        Server::Stopped | Server::Failed(_) => {
            let start = Button::new("Start")
                .variant(ButtonVariant::Submit)
                .on_press(send(move || Action::Server(ServerAction::Start(id))))
                .build(k)
                .label("Start the Mock Server")
                .key("start-from-logs");
            Some(start)
        }
        Server::Running { .. } | Server::Restarting { .. } => {
            let command = environment.sample_command()?;
            let shown = text(command.clone())
                .key("sample-command")
                .font(k.ty.mono)
                .color(k.c.text_base)
                .selectable(true)
                .wrap();
            let copy = copy_line(window, "Copy", command, k)
                .label("Copy the command")
                .key("copy-command");
            let line = row()
                .gap(space::NEAR)
                .items_center()
                .child(col().min_w(0.0).shrink().child(shown))
                .child(copy);
            Some(line)
        }
        Server::Starting | Server::Stopping => None,
    }
}

/// What is shown before the first request.
fn no_requests(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> El {
    let k = &theme.kit;
    let hint = if environment.server.is_up() || environment.server == Server::Starting {
        "Send one to see it here."
    } else {
        "Start the Mock Server and send it one."
    };
    let words = says("No requests yet", [muted(hint, theme)], theme);
    let step = first_step(window, environment, theme);
    let step = step.map(|step| row().child(step));
    let block = blank(std::iter::once(words).chain(step));
    col()
        .key("no-requests")
        .w_full()
        .h_full()
        .child(pane_header(
            pane_title("Logs", theme),
            vec![more_for_all(k)],
        ))
        .child(block.h(0.0).grow(1.0))
}

pub(super) fn view(
    window: &Window,
    environment: &OpenEnvironment,
    widths: &Widths,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let logs = &environment.logs;
    show_menu(window, logs, theme, layer);
    let content = if logs.is_empty() {
        no_requests(window, environment, theme)
    } else {
        let detail = detail(window, environment, theme);
        beside(column(window, logs, theme), detail, widths, theme)
    };
    col().key("logs").w_full().h_full().child(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_leaves_out_only_the_whole_prefix() {
        for (target, shown) in [
            ("/api/v1/orders", "/orders"),
            ("/api/v1/books?path=/api/v1", "/books?path=/api/v1"),
            ("/api/v1", "/"),
            ("/api/v1?page=2", "/?page=2"),
            ("/API/v1/orders", "/orders"),
        ] {
            let short = without_prefix(target, "api/v1");
            assert_eq!(short.as_deref(), Some(shown), "{target}");
        }
        for target in [
            "/api/v10/x",
            "/api",
            "/other/api/v1/x",
            "http://a.test/api/v1/x",
        ] {
            assert_eq!(without_prefix(target, "api/v1"), None, "{target}");
        }
        assert_eq!(without_prefix("/orders", ""), None);
    }

    #[test]
    fn a_row_of_a_callback_shows_the_path_of_its_address() {
        for (address, shown) in [
            ("http://localhost:4000/hooks/orders", "/hooks/orders"),
            ("https://a.test/hook?id=1#top", "/hook?id=1"),
        ] {
            assert_eq!(callback_path(address).as_deref(), Some(shown), "{address}");
        }
        for address in [
            "http://a.test",
            "http://a.test/",
            "http://a.test?id=1",
            "a.test/hook",
            "ftp://a.test/hook",
            "",
        ] {
            assert_eq!(callback_path(address), None, "{address}");
        }
    }
}
