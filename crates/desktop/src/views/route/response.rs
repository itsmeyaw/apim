//! The Response picker with what can be done to the selected one, its status line and its tabs.

use mockaw_core::{ResponseMode, Route, RouteResponse, RouteType};
use rune::{El, Icon, col, row};
use rune_kit::headless::filter_combobox_options;
use rune_kit::{ComboboxOption, Kit, glyphs};

use super::{APART, JOINED, callbacks, rules, settings};
use crate::Window;
use crate::motion;
use crate::state::{Action, Document, Edit, HeaderList, ResponseField};
use crate::theme::{Theme, space};
use crate::views::body::{self, Body, Changes, Keys, bucket_select};
use crate::views::status::CODES;
use crate::views::widgets::{
    Combo, Confirm, Number, act, at_end, combo, confirm, explain, headers, input, labelled, lens,
    lucide, number, number_lens, query,
};
use crate::views::{counted, muted, scrolling_within};

/// What is shown of the selected Response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tab {
    #[default]
    Body,
    Headers,
    Rules,
    Callbacks,
    Settings,
}

/// The Environment with its selected Route and Response.
pub(super) type Selected<'a> = (&'a Document, &'a Route, &'a RouteResponse);

pub(super) fn response_edit(field: ResponseField) -> Action {
    Action::Edit(Edit::Response(field))
}

fn response_name(number: usize, route: &Route, response: &RouteResponse) -> String {
    let mut name = match route.kind {
        RouteType::Crud if response.is_default => format!("{number}. CRUD operations"),
        RouteType::Ws => format!("{number}."),
        RouteType::Http | RouteType::Crud => format!("{number}. {}", response.status_code),
    };
    if !response.label.is_empty() {
        name = format!("{name} {}", response.label);
    }
    if response.is_default {
        name.push_str(" (default)");
    }
    name
}

/// Add, copy, make default, move and delete.
fn actions(window: &Window, document: &Document, route: &Route, theme: &Theme) -> Vec<El> {
    let k = &theme.kit;
    let edit = |edit: Edit| move || Action::Edit(edit.clone());
    let add = act(
        &glyphs::PLUS,
        "Add Response",
        None,
        edit(Edit::AddResponse),
        k,
    );
    let mut actions = vec![add.key("add-response")];
    let Some(response) = document.selected_response() else {
        return actions;
    };
    let index = route.responses.iter().position(|r| r.uuid == response.uuid);
    let index = index.unwrap_or(0);
    // A CRUD Route's Default Response stays first.
    let fixed = document.is_crud_default(response);
    let movable = |to: usize| {
        let target = route.responses.get(to);
        !fixed && target.is_some_and(|r| !document.is_crud_default(r))
    };
    let count = route.responses.len();
    let off = |down, to: Option<usize>| {
        let why = || at_end(down, index, count).unwrap_or("The CRUD operations cannot be moved.");
        (!to.is_some_and(movable)).then(why)
    };
    let copy = edit(Edit::DuplicateResponse);
    let copy = act(&lucide::COPY_PLUS, "Duplicate Response", None, copy, k);
    actions.push(copy.key("duplicate-response"));
    let star = if response.is_default {
        &glyphs::STAR_FILLED
    } else {
        &glyphs::STAR
    };
    actions.push(set_default(route, response, star, k).key("set-default"));
    let up = index.checked_sub(1);
    let off_up = off(false, up);
    let up = edit(Edit::MoveResponse(up.unwrap_or(0)));
    let up = act(&glyphs::CHEVRON_UP, "Move Response up", off_up, up, k);
    actions.push(up.key("response-up"));
    let off_down = off(true, Some(index + 1));
    let down = edit(Edit::MoveResponse(index + 1));
    let down = act(
        &glyphs::CHEVRON_DOWN,
        "Move Response down",
        off_down,
        down,
        k,
    );
    actions.push(down.key("response-down"));
    if route.responses.len() > 1 && !fixed {
        let delete = Confirm {
            key: format!("delete-response-{}", response.uuid),
            label: None,
            name: "Delete Response",
        };
        let remove = || Action::Edit(Edit::DeleteResponse);
        actions.push(confirm(window, delete, remove, k));
    }
    actions
}

/// The button that makes the Response the Default Response, saying what that one is for.
fn set_default(route: &Route, response: &RouteResponse, star: &'static Icon, k: &Kit) -> El {
    let off = if route.kind == RouteType::Crud {
        Some("A CRUD Route's default is always its CRUD operations.")
    } else if response.is_default {
        Some(match route.response_mode {
            None => "It is the default already, sent when no Rules match.",
            Some(_) => "It is the default already.",
        })
    } else {
        None
    };
    let make = || Action::Edit(Edit::SetDefaultResponse);
    let button = act(star, "Set as default", off, make, k);
    if off.is_some() {
        return button;
    }
    let what = match route.response_mode {
        None => "It is sent when no Rules match.",
        Some(ResponseMode::DisableRules) => "With Rules off, it is always sent.",
        Some(_) => "This Response mode ignores which one is default.",
    };
    button
        .help(format!("Set as default. {what}"))
        .description(what)
}

/// The Responses in a list that can be searched, with the actions beside it.
pub(super) fn picker(
    window: &Window,
    document: &Document,
    route: &Route,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let choices: Vec<ComboboxOption> = (1..)
        .zip(&route.responses)
        .map(|(number, r)| ComboboxOption::new(r.uuid.clone(), response_name(number, route, r)))
        .collect();
    let list = Combo {
        key: "response",
        label: "Response",
        options: &choices,
        rank: filter_combobox_options,
        current: document.response.as_deref().unwrap_or(""),
        width: None,
        menu_width: None,
    };
    let choose = |uuid: &str| Some(Action::SelectResponse(uuid.to_owned()));
    // The picked Response leads what is under it.
    let mut kit = theme.kit.clone();
    kit.ty.ui_compact.weight = 500.0;
    let list = combo(window, &list, choose, &kit, layer);
    row()
        .key("responses")
        .w_full()
        .gap(space::TIGHT)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).mr(space::NEAR).child(list))
        .children(actions(window, document, route, theme))
}

/// Every code with its name, and the typed or current one when it has none.
fn status_choices(current: u16, typed: &str) -> Vec<ComboboxOption> {
    let option =
        |code: u16, name: &str| ComboboxOption::new(code.to_string(), format!("{code} {name}"));
    let mut choices: Vec<ComboboxOption> = CODES
        .iter()
        .map(|&(code, name)| option(code, name))
        .collect();
    let typed = typed
        .trim()
        .parse()
        .ok()
        .filter(|code| (100..=999).contains(code));
    for code in [Some(current), typed].into_iter().flatten() {
        let id = code.to_string();
        if choices.iter().all(|choice| choice.id != id) {
            choices.push(option(code, "(custom)"));
        }
    }
    choices
}

/// The codes that begin with what was typed, lowest first, then what only holds its letters. The
/// kit alone ranks a short name above a lower code.
fn status_order(options: &[ComboboxOption], typed: &str) -> Vec<usize> {
    let typed = typed.trim();
    let begins = |index: usize| {
        let option = options.get(index);
        !typed.is_empty() && option.is_some_and(|option| option.id.starts_with(typed))
    };
    let mut order = filter_combobox_options(options, typed);
    order.sort_by_key(|&index| {
        let begins = begins(index);
        (!begins, if begins { index } else { 0 })
    });
    order
}

fn status(window: &Window, current: u16, theme: &Theme, layer: &mut Vec<El>) -> El {
    let choices = status_choices(current, query(window, "status"));
    let current = current.to_string();
    let list = Combo {
        key: "status",
        label: "Status",
        options: &choices,
        rank: status_order,
        current: &current,
        width: Some(200.0),
        menu_width: Some(320.0),
    };
    let choose = |id: &str| {
        let status = id.parse().ok()?;
        Some(response_edit(ResponseField::Status(status)))
    };
    combo(window, &list, choose, &theme.kit, layer)
}

/// Status, latency and label.
pub(super) fn summary(
    window: &Window,
    (document, route, response): Selected<'_>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    // WebSocket messages have no status, and a CRUD Route picks its own for what it serves.
    let has_status = route.kind != RouteType::Ws && !document.is_crud_default(response);
    let status = has_status.then(|| status(window, response.status_code, theme, layer));
    let latency = Number {
        label: "Latency",
        state: &window.form.response.latency,
        limits: (0, u32::MAX),
        unit: "ms",
    };
    let latency_lens = number_lens(|window: &mut Window| Some(&mut window.form.response.latency));
    let latency_edit = |value| Edit::Response(ResponseField::Latency(value));
    let latency_field = number(&latency, latency_lens, latency_edit, k).key("latency");
    // server/src/websocket/session.rs delays replies only, and a streaming Route sends none.
    let wait = match (route.kind, route.streaming_mode) {
        (RouteType::Ws, None) => "Delays the reply that this Response gives to a message.",
        (RouteType::Ws, Some(_)) => "Not used while this Route streams.",
        _ => "Delays this Response. The Environment's latency comes on top.",
    };
    let label = input(
        &window.form.response.label,
        |window: &mut Window| Some(&mut window.form.response.label),
        |window: &mut Window, text, tx| {
            window.dispatch(response_edit(ResponseField::Label(text)), tx);
        },
    )
    .label("Label")
    .placeholder("Label")
    .width(None)
    .build(k)
    .key("response-label");
    row()
        .key("summary")
        .w_full()
        .gap(space::NEAR)
        .flex_wrap()
        .items_center()
        .children(status.map(|status| status.mr(APART)))
        .child(
            muted(if has_status { "after" } else { "Latency" }, theme)
                .key("after")
                .mr(JOINED),
        )
        .child(explain(latency_field, "input", wait).mr(APART))
        // Goes to a line of its own when there is no room for a few words.
        .child(col().grow(1.0).min_w(140.0).child(label))
}

/// The tabs this Response has, and their names with how much each holds.
pub(super) fn tabs_of(
    document: &Document,
    route: &Route,
    response: &RouteResponse,
) -> Vec<(Tab, String)> {
    let crud = document.is_crud_default(response);
    let ws = route.kind == RouteType::Ws;
    let mut tabs = vec![(Tab::Body, "Body".to_owned())];
    if !ws {
        tabs.push((Tab::Headers, counted("Headers", response.headers.len())));
    }
    if !crud {
        tabs.push((Tab::Rules, counted("Rules", response.rules.len())));
        if !ws {
            let sent = response.callbacks.len();
            tabs.push((Tab::Callbacks, counted("Callbacks", sent)));
        }
        // A streaming HTTP Route answers differently, which should be seen from any tab.
        let streams = route.kind == RouteType::Http && route.streaming_mode.is_some();
        let settings = if streams {
            "Settings (streaming)"
        } else {
            "Settings"
        };
        tabs.push((Tab::Settings, settings.to_owned()));
    }
    tabs
}

fn bucket_change() -> fn(String) -> Action {
    |id| response_edit(ResponseField::DataBucket(id))
}

/// The settings of the Response a CRUD Route serves its Data Bucket with.
fn crud(
    window: &Window,
    document: &Document,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let shown = ("bucket", response.data_bucket_id.as_str(), bucket_change());
    let bucket = bucket_select(window, &document.environment, shown, theme, layer);
    let key = input(
        &window.form.response.crud_key,
        |window: &mut Window| Some(&mut window.form.response.crud_key),
        |window: &mut Window, text, tx| {
            window.dispatch(response_edit(ResponseField::CrudKey(text)), tx);
        },
    )
    .label("Id property")
    .width(None)
    .build(k)
    .key("crud-key");
    let words = "In a list, a request for one item picks the object with the path's id in this \
                 property, such as id or data.id.";
    let key = explain(key, "input", words);
    let words = "The data that this CRUD Route serves and changes.";
    let bucket = explain(bucket, "bucket-trigger", words);
    col()
        .w_full()
        .gap(space::FIELD)
        .child(labelled("Data Bucket", bucket, k).max_w(360.0))
        .child(labelled("Id property", key, k).max_w(360.0))
}

fn typed_body(
    window: &Window,
    (document, _, response): Selected<'_>,
    room: Option<[f32; 2]>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let environment = &document.environment;
    let content_type = body::content_type([&response.headers, &environment.headers]);
    let shown = Body {
        keys: Keys {
            kind: "body-type",
            text: "body",
            format: "format",
            file: "file-path",
            send: "send-as-body",
            bucket: "bucket",
        },
        changes: Changes {
            kind: |kind| response_edit(ResponseField::BodyType(kind)),
            text: |text| response_edit(ResponseField::Body(text)),
            file: |path| response_edit(ResponseField::FilePath(path)),
            send: |on| response_edit(ResponseField::SendFileAsBody(on)),
            bucket: bucket_change(),
        },
        kind: response.body_type,
        text: &window.form.response.body,
        language: body::language(content_type),
        content_type,
        file: &window.form.response.file_path,
        send_file: response.send_file_as_body,
        data_bucket_id: &response.data_bucket_id,
        environment,
        room,
    };
    let lenses = (
        lens(|window: &mut Window| Some(&mut window.form.response.body)),
        lens(|window: &mut Window| Some(&mut window.form.response.file_path)),
    );
    body::view(window, &shown, lenses, theme, layer)
}

/// A tab that scrolls on its own.
fn scrolled(content: El, k: &Kit) -> El {
    scrolling_within(col().h(0.0).grow(1.0).min_h(160.0).child(content), k)
}

pub(super) fn content(
    window: &Window,
    selected: Selected<'_>,
    (tab, room): (Tab, Option<[f32; 2]>),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let (document, route, response) = selected;
    let content = match tab {
        Tab::Body if document.is_crud_default(response) => {
            scrolled(crud(window, document, response, theme, layer), k)
        }
        Tab::Body => col()
            .w_full()
            .grow(1.0)
            .child(typed_body(window, selected, room, theme, layer)),
        Tab::Headers => scrolled(headers(window, HeaderList::Response, k), k),
        Tab::Rules => scrolled(rules::view(window, route, response, theme, layer), k),
        Tab::Callbacks => scrolled(callbacks::view(window, document, response, theme, layer), k),
        Tab::Settings => scrolled(settings::view(window, route, response, theme, layer), k),
    };
    let frame = col().key("tab-content").w_full().grow(1.0);
    motion::tab(frame, window.response_side, format!("{tab:?}"), content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_without_a_name_is_offered_once() {
        let custom = |current, typed| {
            let choices = status_choices(current, typed);
            choices.len() - CODES.len()
        };
        assert_eq!(custom(200, "41"), 0);
        assert_eq!(custom(200, "418"), 0);
        assert_eq!(custom(299, "299"), 1);
        assert_eq!(custom(299, "599"), 2);
        assert_eq!(custom(200, "1000"), 0);
    }
}
