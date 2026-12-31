//! The Logs view: the Transactions of the selected Environment, newest first, and one of them in
//! detail. Only the rows in sight are built.

use std::borrow::Cow;

use mockaw_core::Method;
use mockaw_server::{Headers, Transaction};
use rune::{Color, El, LiveRegion, ScrollSpec, Tx, col, row, text};
use rune_kit::code_editor::CodeEditor;
use rune_kit::shell::SplitPane;
use rune_kit::{Button, ButtonVariant};
use serde_json::Value;

use crate::Window;
use crate::form::BodyField;
use crate::state::{
    Action, Document, LogRow, Logs, LogsAction, Notice, OpenEnvironment, Server, local_time,
};
use crate::theme::Theme;
use crate::views::widgets::{Confirm, confirm, input, toggle};
use crate::views::{centered, muted, send};

const LIST: &str = "log-list";
const ROW_HEIGHT: f32 = 44.0;
/// Points of height; longer bodies scroll inside.
const BODY_HEIGHT: f32 = 300.0;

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

fn status_color(status: u16, theme: &Theme) -> Color {
    let c = &theme.kit.c;
    match status {
        200..300 => c.success.fg,
        400..500 => c.warning.fg,
        500.. => c.danger.fg,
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
        .color(method_color(&transaction.method, theme));
    let path = text(target(transaction))
        .font(k.ty.mono)
        .color(k.c.text_base)
        .truncate();
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(method)
        .child(col().grow(1.0).min_w(0.0).child(path))
}

/// When a request came and what became of it.
fn second_line(transaction: &Transaction, theme: &Theme) -> El {
    let k = &theme.kit;
    let small = |words: String, color: Color| text(words).font(k.ty.small).color(color);
    let time = local_time(transaction.time, "%H:%M:%S%.3f");
    let status = transaction.status.to_string();
    let took = took(transaction);
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(small(time, k.c.text_muted))
        .child(small(status, status_color(transaction.status, theme)))
        .child(small(took, k.c.text_muted));
    if transaction.callback.is_some() {
        line.child(small("Callback".to_owned(), k.c.info.fg))
    } else if transaction.proxied {
        line.child(small("Proxied".to_owned(), k.c.info.fg))
    } else if transaction.route.is_none() {
        line.child(small("No Route".to_owned(), k.c.text_muted))
    } else {
        line
    }
}

/// The row at `index` of the list.
fn item(window: &Window, index: usize, theme: &Theme) -> El {
    let k = &theme.kit;
    let logs = window.workspace.selected_environment().map(|e| &e.logs);
    let Some((logs, listed)) = logs.and_then(|logs| Some((logs, logs.rows.get(index)?))) else {
        return col().w_full().h(ROW_HEIGHT);
    };
    let transaction = &listed.transaction;
    let selected = logs.selected().is_some_and(|row| row.id == listed.id);
    let id = listed.id.clone();
    let content = col()
        .w_full()
        .h(ROW_HEIGHT)
        .px(10.0)
        .justify_center()
        .gap(2.0)
        .radius(k.radius.md)
        .role("option")
        .label(format!(
            "{} {} {}",
            transaction.method, transaction.path, transaction.status
        ))
        .focusable(true)
        .focus_selected(selected)
        .on_press(send(move || logs_action(LogsAction::Select(id.clone()))))
        .child(first_line(transaction, theme))
        .child(second_line(transaction, theme));
    if selected {
        content.fill(k.c.surface_raised_hover)
    } else {
        content.hover(k.c.layer_02)
    }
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
        .px(6.0)
        .focus_group()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
}

fn toolbar(window: &Window, logs: &Logs, theme: &Theme) -> El {
    let k = &theme.kit;
    let filter = input(
        &window.form.logs.filter,
        |window: &mut Window| Some(&mut window.form.logs.filter),
        |window: &mut Window, filter, tx| {
            window.dispatch(logs_action(LogsAction::Filter(filter)), tx);
        },
    )
    .label("Filter the requests")
    .placeholder("Filter by path, status, header, body…")
    .clear_button()
    .on_action(|window: &mut Window, tx| {
        window.dispatch(logs_action(LogsAction::Filter(String::new())), tx);
    })
    .width(None)
    .build(k)
    .key("log-filter");
    let count = match logs.rows.len() {
        1 => "1 request".to_owned(),
        count => format!("{count} requests"),
    };
    let record = toggle(
        "Record",
        "record",
        logs.recording,
        |on| logs_action(LogsAction::Record(on)),
        k,
    );
    let some = !logs.rows.is_empty() || !logs.filter.is_empty();
    let clear = some.then(|| {
        let button = Confirm {
            key: "clear-logs".to_owned(),
            label: Some("Clear"),
            name: "Clear the requests",
        };
        confirm(window, button, || logs_action(LogsAction::Clear), k)
    });
    row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(filter))
        .child(muted(count, theme).font(k.ty.small).key("log-count"))
        .child(record)
        .children(clear)
}

fn section(title: impl Into<String>, theme: &Theme) -> El {
    text(title.into())
        .font(theme.kit.ty.small_medium)
        .color(theme.kit.c.text_muted)
}

/// Where the field of a body lives.
type Edit = fn(&mut Window) -> Option<&mut BodyField>;

/// Names and their values, which can be selected and copied.
fn pairs(title: &str, key: &str, pairs: Vec<(String, String)>, theme: &Theme) -> Option<El> {
    let k = &theme.kit;
    if pairs.is_empty() {
        return None;
    }
    let title = format!("{title} ({})", pairs.len());
    let lines = pairs.into_iter().map(|(name, value)| {
        row()
            .w_full()
            .gap(12.0)
            .child(
                col()
                    .w(160.0)
                    .child(text(name).font(k.ty.mono).color(k.c.text_muted).wrap()),
            )
            .child(
                col().grow(1.0).min_w(0.0).child(
                    text(value)
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .wrap()
                        .selectable(true),
                ),
            )
    });
    let block = col().key(key).w_full().gap(4.0);
    Some(block.child(section(title, theme)).children(lines))
}

fn headers(title: &str, key: &str, headers: &Headers, theme: &Theme) -> Option<El> {
    pairs(title, key, headers.pairs().collect(), theme)
}

/// The title of a body, with what was done to it and a way to copy it.
fn body_head(title: &'static str, key: &str, field: &BodyField, edit: Edit, theme: &Theme) -> El {
    let mut head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).child(section(title, theme)));
    if field.decompressed {
        head = head.child(muted("Decompressed", theme));
    }
    if field.edit.is_some() {
        let copy = Button::new("Copy")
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
    head
}

fn body(
    title: &'static str,
    key: &'static str,
    field: Option<&BodyField>,
    edit: Edit,
    theme: &Theme,
) -> Option<El> {
    let k = &theme.kit;
    let field = field?;
    let head = body_head(title, key, field, edit, theme);
    let cut = field.cut.then(|| {
        text("Truncated: only the first 64 KiB were kept")
            .font(k.ty.small_medium)
            .color(k.c.warning.fg)
            .wrap()
    });
    let content = match &field.edit {
        None => muted(
            format!("Binary content, {} bytes, not shown", field.bytes),
            theme,
        ),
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
            col()
                .w_full()
                .padding(4.0)
                .radius(k.radius.md)
                .border(1.0, k.c.border_base)
                .fill(k.c.layer_01)
                .child(editor)
        }
    };
    let block = col().key(key).w_full().gap(6.0);
    Some(block.child(head).children(cut).child(content))
}

/// What answered, with a way to the Route.
fn answered_by(document: Option<&Document>, transaction: &Transaction, theme: &Theme) -> El {
    let line = row().key("answered-by").w_full().gap(8.0).items_center();
    let Some(matched) = &transaction.route else {
        if let Some(name) = &transaction.callback {
            return line.child(muted(format!("Sent by the Callback {name}"), theme));
        }
        let words = if transaction.proxied {
            "Answered by the proxy target"
        } else {
            "No Route answered"
        };
        return line.child(muted(words, theme));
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
            "Go to Route",
            "go-to-route",
            ButtonVariant::Ghost,
            action,
            theme,
        )
    });
    line.child(col().min_w(0.0).child(muted(words, theme)))
        .children(go)
}

/// The status, the time and how long it took.
fn summary(transaction: &Transaction, theme: &Theme) -> El {
    let proxied = if transaction.proxied {
        " · Proxied"
    } else {
        ""
    };
    let words = format!(
        "{} {} · {} · {}{proxied}",
        transaction.status,
        transaction.status_message(),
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
        .gap(8.0)
        .items_center()
        .child(col().min_w(0.0).child(words))
        .children(open)
}

/// The parameters of the path and of the query.
fn parameters(transaction: &Transaction, theme: &Theme) -> impl Iterator<Item = El> {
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
        pairs("Route parameters", "route-params", params, theme),
        pairs("Query parameters", "query-params", query, theme),
    ]
    .into_iter()
    .flatten()
}

/// The request and the answer: their headers, parameters and bodies.
fn exchange(window: &Window, transaction: &Transaction, theme: &Theme) -> Vec<El> {
    let form = &window.form.logs;
    let request_headers = headers(
        "Request headers",
        "request-headers",
        &transaction.request_headers,
        theme,
    );
    let request_body = body(
        "Request body",
        "request-body",
        form.request_body.as_ref(),
        |window| window.form.logs.request_body.as_mut(),
        theme,
    );
    let response_headers = headers(
        "Response headers",
        "response-headers",
        &transaction.response_headers,
        theme,
    );
    let response_body = body(
        "Response body",
        "response-body",
        form.response_body.as_ref(),
        |window| window.form.logs.response_body.as_mut(),
        theme,
    );
    request_headers
        .into_iter()
        .chain(parameters(transaction, theme))
        .chain(request_body)
        .chain(response_headers)
        .chain(response_body)
        .collect()
}

fn detail(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> El {
    let k = &theme.kit;
    let logs = &environment.logs;
    let Some(selected) = logs.selected() else {
        return centered().child(muted("No request is selected.", theme));
    };
    let transaction = &selected.transaction;
    // A Callback was sent by the Mock Server: no Route takes it.
    let create = transaction.callback.is_none().then(|| {
        button(
            "Create a Route",
            "create-route",
            ButtonVariant::Contrast,
            || LogsAction::CreateRoute,
            theme,
        )
    });
    let curl = button(
        "Copy as cURL",
        "copy-curl",
        ButtonVariant::Neutral,
        || LogsAction::CopyAsCurl,
        theme,
    );
    let request = text(format!("{} {}", transaction.method, target(transaction)))
        .key("request-line")
        .font(k.ty.mono)
        .color(k.c.text_base)
        .wrap()
        .selectable(true);
    col()
        .key(format!("detail-{}", selected.id))
        .w_full()
        .h_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(14.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(request)
        .child(summary(transaction, theme))
        .child(answered_by(environment.document(), transaction, theme))
        .child(row().key("actions").gap(8.0).children(create).child(curl))
        .children(logs.notice.as_ref().map(|n| notice_line(n, theme)))
        .children(exchange(window, transaction, theme))
}

pub(super) fn view(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> El {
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
            .child(muted("No requests yet", theme))
            .child(muted(hint, theme))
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
                .child(muted("Nothing matches the filter", theme).px(14.0));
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
    col()
        .key("logs")
        .w_full()
        .h_full()
        .child(toolbar(window, logs, theme))
        .child(col().w_full().grow(1.0).min_h(0.0).child(content))
}
