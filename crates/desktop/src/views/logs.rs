//! The Logs view: the Transactions of the selected Environment, newest first, and one of them in
//! detail. Only the rows in sight are built.

use std::borrow::Cow;

use mockaw_core::Method;
use mockaw_server::{Headers, Transaction};
use rune::{Color, El, Icon, Key, KeyEvent, LiveRegion, ScrollSpec, TextStyle, Tx, col, row, text};
use rune_kit::code_editor::CodeEditor;
use rune_kit::shell::SplitPane;
use rune_kit::{Button, ButtonVariant, Kit, MenuItem, glyphs};
use serde_json::Value;

use crate::Window;
use crate::form::BodyField;
use crate::state::{
    Action, Document, Entry, HarExport, LogRow, Logs, LogsAction, Notice, OpenEnvironment, Server,
    local_time,
};
use crate::theme::{Theme, space};
use crate::views::commands::Command;
use crate::views::routes::METHOD_WIDTH;
use crate::views::widgets::{
    Confirm, MenuAt, OpenMenu, at, beside, caret, confirm, explain, framed, input, lucide, mark,
    marked_toggle, menu, with_icon, with_keys,
};
use crate::views::{
    ROW_PADDING, centered, column_title, library, marked, muted, send, socket_log, title,
};

/// The width of the view from which the toolbar has room for icons.
const TOOLBAR_WITH_ICONS: f32 = 740.0;
const LIST: &str = "log-list";
const ROW_HEIGHT: f32 = 44.0;
/// The most points of width for the names of headers, which holds all but the longest.
const NAMES: f32 = 208.0;
/// Points of height; longer bodies scroll inside.
const BODY_HEIGHT: f32 = 300.0;

fn logs_action(action: LogsAction) -> Action {
    Action::Logs(action)
}

pub(super) fn button(
    (label, icon): (&str, &'static Icon),
    key: &str,
    variant: ButtonVariant,
    action: impl Fn() -> LogsAction + 'static,
    theme: &Theme,
) -> El {
    Button::new(label)
        .icon(icon)
        .variant(variant)
        .on_press(send(move || logs_action(action())))
        .build(&theme.kit)
        .key(key)
}

fn method_color(method: &str, theme: &Theme) -> Color {
    let method = Value::from(method.to_ascii_lowercase());
    theme.method(serde_json::from_value(method).unwrap_or(Method::All))
}

fn status_color(status: u16, theme: &Theme) -> Color {
    let c = &theme.kit.c;
    match status {
        200..300 => c.success.fg,
        400..500 => c.warning.fg,
        // 0: a Callback that got no answer.
        0 | 500.. => c.danger.fg,
        _ => c.text_muted,
    }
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

/// The method and the path of a row.
fn first_line(transaction: &Transaction, theme: &Theme) -> El {
    let k = &theme.kit;
    let method = text(transaction.method.clone())
        .font(k.ty.small_medium)
        .color(method_color(&transaction.method, theme))
        .min_w(METHOD_WIDTH);
    let path = text(target(transaction))
        .font(k.ty.mono)
        .color(k.c.text_base)
        .truncate();
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(method)
        .child(col().grow(1.0).min_w(0.0).child(path))
}

/// What became of a request: in full, its icon and that one's colour, and the words beside it, if
/// the icon alone does not say it plainly.
fn outcome(
    transaction: &Transaction,
    theme: &Theme,
) -> (String, &'static Icon, Color, Option<String>) {
    let c = &theme.kit.c;
    if let Some(name) = &transaction.callback {
        let said = format!("Sent by the Callback {name}");
        let words = format!("Callback {name}");
        (said, &lucide::ARROW_UP_RIGHT, c.info.fg, Some(words))
    } else if transaction.proxied {
        let said = "Answered by the proxy target".to_owned();
        let words = "Proxied".to_owned();
        (said, &lucide::SHIELD, c.info.fg, Some(words))
    } else if let Some(route) = &transaction.route {
        let said = format!("Answered by the Route {}", route.path);
        (said, &lucide::ROUTE, c.text_muted, None)
    } else {
        let said = "No Route answered".to_owned();
        let words = "No Route".to_owned();
        (said, &lucide::ROUTE_OFF, c.text_muted, Some(words))
    }
}

/// When a request came and what became of it.
fn second_line(transaction: &Transaction, theme: &Theme) -> El {
    let k = &theme.kit;
    let small = |words: String, color: Color| text(words).font(k.ty.small).color(color);
    let time = local_time(transaction.time, "%H:%M:%S%.3f");
    let status = match transaction.status {
        0 => "Failed".to_owned(),
        status => status.to_string(),
    };
    let took = took(transaction);
    let (said, glyph, color, words) = outcome(transaction, theme);
    let words = words.map(|words| {
        let words = small(words, color)
            .truncate()
            .help_when_truncated(said.clone());
        col().grow(1.0).min_w(0.0).child(words)
    });
    let outcome = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::TIGHT)
        .items_center()
        .child(mark(glyph, &said, color).key("outcome"))
        .children(words);
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(small(time, k.c.text_muted))
        .child(small(status, status_color(transaction.status, theme)))
        .child(small(took, k.c.text_muted))
        .child(outcome)
}

/// Asks where to write a HAR file.
pub(super) fn choose_har(export: HarExport, tx: &mut Tx) {
    let name = export.file_name();
    library::save_to(tx, "Export Logs as HAR", None, name, move |path| {
        logs_action(LogsAction::Export(Box::new(export), path))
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

/// The menu at `window.logs_menu`.
fn show_menu(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some((only, at)) = &window.logs_menu else {
        return;
    };
    let export = |label: &str, sensitive: bool| {
        let only = only.clone();
        menu_item(label, &lucide::FILE_OUTPUT, move |window, tx| {
            export(window, only.as_deref(), sensitive, tx);
        })
    };
    let exports = vec![
        export("Export as HAR…", false),
        export("Export HAR with sensitive data…", true),
    ];
    // Only in a row's own menu, not under a button that exports.
    let copy = match (only.clone(), at) {
        (Some(id), MenuAt::Pointer(_)) => {
            let copy = menu_item("Copy as cURL", &glyphs::COPY, move |window, tx| {
                // Its detail says what came of it.
                window.dispatch(logs_action(LogsAction::Select(id.clone())), tx);
                window.dispatch(logs_action(LogsAction::CopyAsCurl), tx);
            });
            Some(vec![copy])
        }
        _ => None,
    };
    let open = OpenMenu {
        key: "logs-menu",
        label: "Request actions",
        at,
        close: |window| window.logs_menu = None,
    };
    let groups = copy.into_iter().chain([exports]).collect();
    menu(open, groups, &theme.kit, layer);
}

/// A button that opens the menu that exports, for all requests or the one in the row `only`.
fn export_button(
    (label, icon): (&str, Option<&'static Icon>),
    (key, name): (&str, &str),
    only: Option<String>,
    theme: &Theme,
) -> El {
    let at = MenuAt::Button(key.to_owned());
    with_icon(Button::new(label), icon)
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window| {
            window.logs_menu = Some((only.clone(), at.clone()));
        })
        .build(&theme.kit)
        .label(name.to_owned())
        .key(key)
}

/// The row at `index` of the list.
fn item(window: &Window, index: usize, theme: &Theme) -> El {
    let logs = window.workspace.selected_environment().map(|e| &e.logs);
    let Some((logs, listed)) = logs.and_then(|logs| Some((logs, logs.rows.get(index)?))) else {
        return col().w_full().h(ROW_HEIGHT);
    };
    let selected = logs.selected().is_some_and(|row| row.id == listed.id);
    let (label, said, first, second) = match &listed.entry {
        Entry::Http(t) => (
            format!("{} {} {}", t.method, t.path, t.status),
            outcome(t, theme).0,
            first_line(t, theme),
            second_line(t, theme),
        ),
        Entry::Socket(socket) => {
            let (label, first, second) = socket_log::row_lines(socket, theme);
            (label, String::new(), first, second)
        }
    };
    let id = listed.id.clone();
    let content = col()
        .w_full()
        .h(ROW_HEIGHT)
        .px(ROW_PADDING)
        .justify_center()
        .gap(2.0)
        .role("option")
        .label(label)
        .description(said)
        .focusable(true)
        .on_press(send(move || logs_action(LogsAction::Select(id.clone()))))
        .child(first)
        .child(second);
    let content = match listed.entry {
        Entry::Http(_) => {
            let id = listed.id.clone();
            content.on_secondary_press(move |window: &mut Window, at, _| {
                window.logs_menu = Some((Some(id.clone()), MenuAt::Pointer(at)));
            })
        }
        Entry::Socket(_) => content,
    };
    marked(content, selected, theme)
}

fn list(window: &Window, logs: &Logs, theme: &Theme) -> El {
    let version = (window.workspace.selected, logs.version);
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
    col()
        .key(LIST)
        .role("listbox")
        .label("Requests")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(space::EDGE - ROW_PADDING)
        .focus_group()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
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
    .placeholder("Filter by path, status, header, body…")
    .leading_icon(&glyphs::SEARCH)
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
        with_keys(input.help("Jump here"), Command::Filter)
    })
}

/// How many are listed, in words.
fn count(logs: &Logs) -> String {
    let sockets = logs
        .rows
        .iter()
        .any(|row| matches!(row.entry, Entry::Socket(_)));
    let noun = if sockets { "entries" } else { "requests" };
    match logs.rows.len() {
        1 if sockets => "1 entry".to_owned(),
        1 => "1 request".to_owned(),
        count => format!("{count} {noun}"),
    }
}

fn toolbar(window: &Window, logs: &Logs, width: Option<f32>, theme: &Theme) -> El {
    let k = &theme.kit;
    // As on the tabs above, icons go before words are cut.
    let roomy = width.is_some_and(|width| width >= TOOLBAR_WITH_ICONS);
    let icon = |glyph: &'static Icon| roomy.then_some(glyph);
    let color = if logs.recording {
        k.c.danger.fg
    } else {
        k.c.text_muted
    };
    let dot = icon(&lucide::CIRCLE_DOT).map(|glyph| beside(glyph, color));
    let record = marked_toggle(
        ("Record", dot),
        "record",
        logs.recording,
        |on| logs_action(LogsAction::Record(on)),
        k,
    );
    let words = "While on, new requests that no Route answers become Routes where possible. Turning \
                 it on also starts a stopped Mock Server.";
    let record = explain(record, "record", words);
    let some = !logs.rows.is_empty() || !logs.filter.is_empty();
    let clear = some.then(|| {
        let button = Confirm {
            key: "clear-logs".to_owned(),
            label: Some(("Clear", icon(&lucide::TRASH_2))),
            name: "Clear the requests",
        };
        confirm(window, button, || logs_action(LogsAction::Clear), k)
    });
    let export = some.then(|| {
        let label = ("Export all", icon(&lucide::FILE_OUTPUT));
        export_button(label, ("export-all", "Export all requests"), None, theme)
    });
    row()
        .w_full()
        .px(space::EDGE)
        .py(space::FIELD)
        .gap(space::FIELD)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(filter_with_keys(window, k)),
        )
        .child(muted(count(logs), theme).font(k.ty.small).key("log-count"))
        .child(record)
        .children(clear)
        .children(export)
}

/// Where the field of a body lives.
type Edit = fn(&mut Window) -> Option<&mut BodyField>;

/// The heading of a part of a request or an answer, which folds it. Also says whether it is open.
fn heading(window: &Window, title: &str, key: &'static str, theme: &Theme) -> (El, bool) {
    let k = &theme.kit;
    let open = !window.folded.contains(key);
    let heading = row()
        .key(format!("fold-{key}"))
        .role("button")
        .label(title.to_owned())
        .expanded(open)
        .min_h(24.0)
        // No wider than its words, so that it does not look like a field. Its edge is outside the
        // mark, which stays in line with what is under it.
        .px(space::TIGHT)
        .mx(-space::TIGHT)
        .gap(space::TIGHT)
        .items_center()
        .radius(k.radius.md)
        .hover(k.c.layer_02)
        .focusable(true)
        .press_on_return()
        .on_press(move |window: &mut Window| {
            if !window.folded.remove(key) {
                window.folded.insert(key);
            }
        })
        .child(caret(open, k))
        .child(column_title(title, theme));
    (heading, open)
}

/// Names and their values, which can be selected and copied.
pub(super) fn pairs(
    window: &Window,
    title: &str,
    key: &'static str,
    pairs: Vec<(String, String)>,
    theme: &Theme,
) -> Option<El> {
    let k = &theme.kit;
    if pairs.is_empty() {
        return None;
    }
    let title = format!("{title} ({})", pairs.len());
    let (heading, open) = heading(window, &title, key, theme);
    let pairs = if open { pairs } else { Vec::new() };
    let lines = pairs.into_iter().map(|(name, value)| {
        row()
            .w_full()
            .gap(space::FIELD)
            .child(
                col()
                    .w(0.0)
                    .grow(1.0)
                    .max_w(NAMES)
                    .child(text(name).font(k.ty.mono).color(k.c.text_muted).wrap()),
            )
            .child(
                col().w(0.0).grow(2.0).child(
                    text(value)
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .wrap()
                        .selectable(true),
                ),
            )
    });
    let block = col().key(key).w_full().gap(space::TIGHT);
    Some(block.child(row().w_full().child(heading)).children(lines))
}

pub(super) fn headers(
    window: &Window,
    title: &str,
    key: &'static str,
    headers: &Headers,
    theme: &Theme,
) -> Option<El> {
    pairs(window, title, key, headers.pairs().collect(), theme)
}

/// How long a body is, in words.
fn size(bytes: usize) -> String {
    match bytes {
        1 => "1 byte".to_owned(),
        0..1024 => format!("{bytes} bytes"),
        _ => format!("{} KiB", bytes.div_ceil(1024)),
    }
}

/// The title of a part and its key.
type Part = (&'static str, &'static str);

/// The heading of a body, with what was done to it and a way to copy it. Also says whether the body
/// is open.
fn body_head(
    window: &Window,
    (title, key): Part,
    field: &BodyField,
    edit: Edit,
    theme: &Theme,
) -> (El, bool) {
    let words = format!("{title} ({})", size(field.bytes));
    let (heading, open) = heading(window, &words, key, theme);
    let mut head = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(heading)
        .child(col().grow(1.0));
    if field.decompressed {
        head = head.child(muted("Decompressed", theme));
    }
    if field.edit.is_some() {
        let copy = Button::new("Copy")
            .icon(&glyphs::COPY)
            .variant(ButtonVariant::Ghost)
            .on_press(move |window: &mut Window, tx: &mut Tx| {
                let text = edit(window).and_then(|field| field.edit.as_ref());
                if let Some(text) = text.map(|edit| edit.text.clone()) {
                    tx.copy(text);
                    tx.announce("Copied", LiveRegion::Polite);
                }
            })
            .build(&theme.kit)
            .label(format!("Copy the {}", title.to_lowercase()))
            .key(format!("copy-{key}"));
        head = head.child(copy);
    }
    (head, open)
}

pub(super) fn body(
    window: &Window,
    (title, key): Part,
    field: Option<&BodyField>,
    edit: Edit,
    theme: &Theme,
) -> Option<El> {
    let k = &theme.kit;
    let field = field?;
    let (head, open) = body_head(window, (title, key), field, edit, theme);
    // Said while folded too, as the size in the heading is not the body's.
    let cut = field.cut.then(|| {
        text("Only the first 64 KiB are kept")
            .font(k.ty.small_medium)
            .color(k.c.warning.fg)
            .wrap()
    });
    let content = open.then(|| match &field.edit {
        None => muted(format!("Binary content, {} bytes", field.bytes), theme),
        Some(shown) => {
            let editor = CodeEditor::new(shown)
                .language(field.language)
                .label(title)
                .line_numbers(true)
                .wrap(true)
                .read_only(true)
                .highlight_active_line(false)
                .highlight_matching_brackets(false)
                .indent_with_tab(false)
                .max_height(BODY_HEIGHT)
                .on_edit_opt(move |window: &mut Window| {
                    edit(window).and_then(|field| field.edit.as_mut())
                })
                .build(k)
                .key(format!("editor-{key}"));
            framed(editor, k)
        }
    });
    let block = col().key(key).w_full().gap(space::TIGHT);
    Some(block.child(head).children(cut).children(content))
}

/// What answered, and a way to its Route while that is there.
fn answered_by(
    document: Option<&Document>,
    transaction: &Transaction,
    theme: &Theme,
) -> (El, Option<El>) {
    let line = |words: String| muted(words, theme).key("answered-by");
    let Some(matched) = &transaction.route else {
        if let Some(name) = &transaction.callback {
            return (line(format!("Sent by the Callback {name}")), None);
        }
        let words = if transaction.proxied {
            "Answered by the proxy target"
        } else {
            "No Route answered"
        };
        return (line(words.to_owned()), None);
    };
    let route = document.and_then(|d| {
        let routes = &d.environment.routes;
        routes.iter().find(|r| r.uuid == matched.route_uuid)
    });
    let number = route.and_then(|route| {
        let responses = route.responses.iter();
        responses
            .enumerate()
            .find(|(_, r)| r.uuid == matched.response_uuid)
    });
    let mut words = format!("Route {}", matched.path);
    if let Some((index, response)) = number {
        words = format!("{words}, Response {}", index + 1);
        if !response.label.is_empty() {
            words = format!("{words} ({})", response.label);
        }
    }
    if route.is_none() {
        words.push_str(" (deleted)");
    }
    let go = route.map(|_| {
        let (route, response) = (matched.route_uuid.clone(), matched.response_uuid.clone());
        let action = move || LogsAction::GoToRoute {
            route: route.clone(),
            response: response.clone(),
        };
        button(
            ("Go to Route", &glyphs::ARROW_RIGHT),
            "go-to-route",
            ButtonVariant::Neutral,
            action,
            theme,
        )
    });
    (line(words), go)
}

/// The status, the time and how long it took.
fn summary(transaction: &Transaction, theme: &Theme) -> El {
    let proxied = if transaction.proxied {
        " · Proxied"
    } else {
        ""
    };
    let status = match transaction.status {
        0 => transaction.status_message().to_owned(),
        status => format!("{status} {}", transaction.status_message()),
    };
    let words = format!(
        "{status} · {} · {}{proxied}",
        local_time(transaction.time, "%Y-%m-%d %H:%M:%S%.3f"),
        took(transaction),
    );
    muted(words, theme).key("summary")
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
            ("Open the Route", &glyphs::ARROW_RIGHT),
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
        pairs(window, "Route parameters", "route-params", params, theme),
        pairs(window, "Query parameters", "query-params", query, theme),
    ]
    .into_iter()
    .flatten()
}

/// The request and the answer: their headers, parameters and bodies.
fn exchange(window: &Window, transaction: &Transaction, theme: &Theme) -> Vec<El> {
    let form = &window.form.logs;
    let request_headers = headers(
        window,
        "Request headers",
        "request-headers",
        &transaction.request_headers,
        theme,
    );
    let request_body = body(
        window,
        ("Request body", "request-body"),
        form.request_body.as_ref(),
        |window| window.form.logs.request_body.as_mut(),
        theme,
    );
    let response_headers = headers(
        window,
        "Response headers",
        "response-headers",
        &transaction.response_headers,
        theme,
    );
    let response_body = body(
        window,
        ("Response body", "response-body"),
        form.response_body.as_ref(),
        |window| window.form.logs.response_body.as_mut(),
        theme,
    );
    request_headers
        .into_iter()
        .chain(parameters(window, transaction, theme))
        .chain(request_body)
        .chain(response_headers)
        .chain(response_body)
        .collect()
}

/// The top of a detail: what was asked for, what came of it and what can be done with it.
pub(super) fn head(request: String, lines: [El; 2], actions: Vec<El>, theme: &Theme) -> El {
    let k = &theme.kit;
    let request = text(request)
        .key("request-line")
        .font(TextStyle {
            size: 14.0,
            weight: 600.0,
            line_height: 21.0,
            ..k.ty.mono
        })
        .color(k.c.text_strong)
        .wrap()
        .selectable(true);
    let actions = (!actions.is_empty()).then(|| {
        row()
            .key("actions")
            .pt(space::NEAR)
            .gap(space::NEAR)
            .flex_wrap()
            .children(actions)
    });
    col()
        .key("head")
        .w_full()
        .gap(space::TIGHT)
        .child(request)
        .children(lines)
        .children(actions)
}

/// What the detail of a Transaction is made of, from the top.
fn transaction_detail(
    window: &Window,
    environment: &OpenEnvironment,
    transaction: &Transaction,
    theme: &Theme,
) -> Vec<El> {
    let (answered, go) = answered_by(environment.document(), transaction, theme);
    // The likely next step is the solid button: to the Route that answered, or to make one.
    let variant = if go.is_some() {
        ButtonVariant::Ghost
    } else {
        ButtonVariant::Contrast
    };
    // A Callback was sent by the Mock Server: no Route takes it.
    let create = transaction.callback.is_none().then(|| {
        button(
            ("Create a Route", &glyphs::PLUS),
            "create-route",
            variant,
            || LogsAction::CreateRoute,
            theme,
        )
    });
    let curl = button(
        ("Copy as cURL", &glyphs::COPY),
        "copy-curl",
        ButtonVariant::Neutral,
        || LogsAction::CopyAsCurl,
        theme,
    );
    let logs = &environment.logs;
    let selected = logs.selected().map(|row| row.id.clone());
    let export = export_button(
        ("Export…", Some(&lucide::FILE_OUTPUT)),
        ("export-one", "Export this request as HAR"),
        selected,
        theme,
    );
    let request = format!("{} {}", transaction.method, target(transaction));
    let lines = [summary(transaction, theme), answered];
    let actions = go.into_iter().chain(create).chain([curl, export]).collect();
    std::iter::once(head(request, lines, actions, theme))
        .chain(logs.notice.as_ref().map(|n| notice_line(n, theme)))
        .chain(exchange(window, transaction, theme))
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
    col()
        .key(format!("detail-{}", selected.id))
        .w_full()
        .h_full()
        .min_w(0.0)
        .px(space::EDGE)
        .pb(space::EDGE)
        // The first line is in line with the first row of the list.
        .pt(space::TIGHT)
        .gap(space::GROUP)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(parts)
}

/// What to do for a first request: start the Mock Server, or send it this.
fn first_step(environment: &OpenEnvironment, theme: &Theme) -> Option<El> {
    let k = &theme.kit;
    let id = environment.id;
    match environment.server {
        Server::Stopped | Server::Failed(_) => {
            let start = Button::new("Start")
                .icon(&lucide::PLAY)
                .variant(ButtonVariant::Neutral)
                .on_press(send(move || Action::Start(id)))
                .build(k)
                .label("Start the Mock Server")
                .key("start-from-logs");
            Some(start)
        }
        Server::Running { .. } => {
            let command = environment.sample_command()?;
            let shown = text(command.clone())
                .key("sample-command")
                .font(k.ty.mono)
                .color(k.c.text_base)
                .selectable(true)
                .wrap();
            let copy = Button::new("Copy")
                .icon(&glyphs::COPY)
                .variant(ButtonVariant::Neutral)
                .on_press(move |_: &mut Window, tx: &mut Tx| {
                    tx.copy(command.clone());
                    tx.announce("Copied", LiveRegion::Polite);
                })
                .build(k)
                .label("Copy the command")
                .key("copy-command");
            let line = row()
                .gap(space::FIELD)
                .padding(space::NEAR)
                .pl(space::FIELD)
                .items_center()
                .radius(k.radius.md)
                .fill(k.c.layer_01)
                .child(col().min_w(0.0).shrink().child(shown))
                .child(copy);
            Some(line)
        }
        Server::Starting | Server::Stopping => None,
    }
}

pub(super) fn view(
    window: &Window,
    environment: &OpenEnvironment,
    width: Option<f32>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let logs = &environment.logs;
    let content = if logs.rows.is_empty() && logs.filter.is_empty() && logs.selected().is_none() {
        let hint = if matches!(
            environment.server,
            Server::Starting | Server::Running { .. }
        ) {
            "Requests to the Mock Server appear here."
        } else {
            "Start the Mock Server and send it a request."
        };
        centered()
            .key("no-requests")
            .child(title("No requests yet", theme))
            .child(muted(hint, theme))
            .children(first_step(environment, theme))
    } else {
        let mut rows = col()
            .key("log-column")
            .w_full()
            .h_full()
            .child(list(window, logs, theme));
        if logs.rows.is_empty() {
            rows = col()
                .key("log-column")
                .w_full()
                .h_full()
                .child(muted("Nothing matches the filter", theme).px(space::EDGE));
        }
        SplitPane::horizontal(window.logs_width, rows, detail(window, environment, theme))
            .key("log-columns")
            .min_sizes(240.0, 380.0)
            .label("Resize the request list")
            .tab_stop(true)
            .divider_color(k.c.border_muted)
            .on_change(|window: &mut Window, ratio| window.logs_width = ratio)
            .build(k)
    };
    show_menu(window, theme, layer);
    col()
        .key("logs")
        .w_full()
        .h_full()
        .child(toolbar(window, logs, width, theme))
        .child(col().w_full().grow(1.0).min_h(0.0).child(content))
}
