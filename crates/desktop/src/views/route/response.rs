//! The list of Responses with when each is sent, and the parts of the selected one.

use mockaw_core::{Method, Route, RouteResponse, RouteType};
use rune::{El, Key, KeyEvent, PointerPress, Tx, col, memo, row, text};
use rune_kit::headless::filter_combobox_options;
use rune_kit::{ComboboxOption, Kit, Select};

use super::{About, callbacks, more, rules, settings, when};
use crate::Window;
use crate::motion;
use crate::state::{Action, Document, Edit, HeaderList, ResponseField};
use crate::theme::{Theme, naming, size, space};
use crate::views::adding::escape_to;
use crate::views::body::{self, Body, Changes, Keys, bucket_select};
use crate::views::over::Menu;
use crate::views::routes::METHOD_WIDTH;
use crate::views::status::CODES;
use crate::views::widgets::{
    Combo, MenuAt, Part, at, combo, explain, halves, headers, in_row, input, labelled, late, lens,
    more_in_row, query, quiet,
};
use crate::views::{marked, muted, scrolling, send};

/// The list of Responses is no higher than this, and scrolls. So much of a row is seen at its end
/// that it shows that it goes on.
const MOST: f32 = 204.0;
/// The same in a low window.
const LESS: f32 = 172.0;
/// The column of the status, with room for the mark that it can be changed.
const STATUS_WIDTH: f32 = 40.0;
/// The column of the name, in a narrow editor, a usual one and a wide one. What is in a row does
/// not change it, so that the sentences start in one line.
const NAME_WIDTHS: [f32; 3] = [128.0, 152.0, 192.0];
/// From this height of the editor on, the list shows a few more Responses.
const TALL: f32 = 520.0;
/// What is typed after a pause of so many seconds begins another search.
const PAUSE: f64 = 1.0;
/// The key of the list.
const LIST: &str = "responses";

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

/// The key of the row of a Response.
fn key(uuid: &str) -> String {
    format!("response-{uuid}")
}

/// Brings the row of a Response into sight.
pub(crate) fn reveal(uuid: &str, tx: &mut Tx) {
    tx.scroll_into_view_in(LIST, key(uuid));
}

/// What stands for the name of a Response without one.
fn unnamed(route: &Route, response: &RouteResponse) -> &'static str {
    match route.kind {
        RouteType::Ws => "Message",
        RouteType::Crud if response.is_default => "CRUD operations",
        RouteType::Http | RouteType::Crud => {
            let code = CODES.iter().find(|(code, _)| *code == response.status_code);
            code.map_or("Custom status", |(_, name)| name)
        }
    }
}

fn name_of<'a>(route: &Route, response: &'a RouteResponse) -> &'a str {
    match response.label.as_str() {
        "" => unnamed(route, response),
        label => label,
    }
}

/// The status of a Response. WebSocket messages have none, and a CRUD Route picks its own for what
/// it serves.
fn status_of(route: &Route, response: &RouteResponse) -> Option<u16> {
    let own = match route.kind {
        RouteType::Http => true,
        RouteType::Crud => !response.is_default,
        RouteType::Ws => false,
    };
    own.then_some(response.status_code)
}

fn open_menu(window: &mut Window, uuid: &str, at: MenuAt, tx: &mut Tx) {
    // The menu is about the one that is shown.
    window.dispatch(Action::SelectResponse(uuid.to_owned()), tx);
    window.menu = Some((Menu::Part(About::Response), at));
}

/// The name of the selected Response, as a field.
fn name_field(window: &Window, uuid: &str, unnamed: &'static str, k: &Kit) -> El {
    let field = input(
        &window.form.response.label,
        |window: &mut Window| Some(&mut window.form.response.label),
        |window: &mut Window, text, tx| {
            window.dispatch(response_edit(ResponseField::Label(text)), tx);
        },
    )
    .label("Name of the Response")
    .placeholder(unnamed)
    .on_key(escape_to(key(uuid)))
    .text_style(k.ty.ui_medium)
    .height(size::SMALL)
    .width(None);
    // Its words are in line with those of the other rows.
    quiet(field, false, k)
        .mx(-space::NEAR)
        .key("response-label")
}

/// Holds a control that is higher than the line it is in, which it must not push apart.
fn in_line(control: El, k: &Kit) -> El {
    let line = k.ty.ui.line_height;
    control.my((line - size::SMALL) / 2.0)
}

/// The cells of the row of a Response: its status, unless it is a WebSocket message, and its name.
/// Those of the selected one can be changed.
fn cells(
    window: &Window,
    (route, response): (&Route, &RouteResponse),
    (selected, name_width): (bool, f32),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> [Option<El>; 2] {
    let k = &theme.kit;
    let unnamed = unnamed(route, response);
    let code = (route.kind != RouteType::Ws).then(|| {
        let code = status_of(route, response).map(|code| {
            if selected {
                in_line(status(window, code, theme, layer), k)
            } else {
                text(code.to_string()).font(k.ty.mono).color(k.c.text_base)
            }
        });
        col().w(STATUS_WIDTH).children(code)
    });
    let name = if selected {
        in_line(name_field(window, &response.uuid, unnamed, k), k)
    } else {
        let name = name_of(route, response);
        let words = text(name.to_owned()).font(k.ty.ui).color(k.c.text_base);
        words.truncate().help_when_truncated(name.to_owned())
    };
    [code, Some(col().w(name_width).child(name))]
}

/// When a Response is sent, in two lines at most. The lines are the same while the button of the
/// menu is there, so that no row gets higher.
fn sentence(when: &str, k: &Kit) -> El {
    let words = text(when.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .wrap()
        .max_lines(2)
        .help_when_truncated(when.to_owned())
        .a11y_hidden();
    // The room of that button. It is inside the share, which it must not make wider.
    let words = col().w_full().pr(space::GROUP).child(words);
    col().w(0.0).grow(1.0).min_w(0.0).child(words)
}

/// The button for the menu of the Response that is `said` so, after the sentence.
fn menu_button(
    window: &Window,
    response: &RouteResponse,
    said: &str,
    selected: bool,
    theme: &Theme,
) -> El {
    let key = menu_key(response);
    let (uuid, at) = (response.uuid.clone(), MenuAt::Button(key.clone()));
    let press = move |window: &mut Window, tx: &mut Tx| open_menu(window, &uuid, at.clone(), tx);
    let name = format!("Actions for the Response {said}");
    let button = in_row(
        more_in_row(name, more::is_open(window, &key), press, &theme.kit),
        &key,
    );
    late(vec![button], theme.row(selected), false, selected)
}

/// The Response at `index`, which is sent `when` it says.
fn line(
    window: &Window,
    (document, route): (&Document, &Route),
    (index, when, name_width): (usize, &str, f32),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> Option<El> {
    let response = route.responses.get(index)?;
    if document.response.as_ref() == Some(&response.uuid) {
        // It has fields, and a list of codes that opens in `layer`.
        let shown = (response, when, name_width, true);
        return Some(line_of(window, route, shown, theme, layer));
    }
    let key = key(&response.uuid);
    let version = (
        (status_of(route, response), name_of(route, response), when),
        route.kind == RouteType::Ws,
        name_width.to_bits(),
        more::is_open(window, &menu_key(response)),
        theme.look,
    );
    Some(memo(key, version, || {
        let shown = (response, when, name_width, false);
        line_of(window, route, shown, theme, &mut Vec::new())
    }))
}

/// The key of the button for the menu of a Response.
fn menu_key(response: &RouteResponse) -> String {
    format!("actions-{}", response.uuid)
}

/// The row of a Response. While it is not `selected` it is kept until something of the version in
/// [`line`] changes, so that has to have all that it shows.
fn line_of(
    window: &Window,
    route: &Route,
    (response, when, name_width, selected): (&RouteResponse, &str, f32, bool),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let said = said(route, response);
    let (shown, secondary) = (response.uuid.clone(), response.uuid.clone());
    let row = row()
        .key(key(&response.uuid))
        .role("option")
        .label(format!("Response {said}"))
        .description(when.to_owned())
        .focusable(true)
        .press_on_return()
        .hover_group()
        .w_full()
        .min_h(size::CONTROL)
        .px(space::NEAR)
        .py(space::TIGHT)
        .gap(space::NEAR)
        .items_start()
        .on_press(send(move || Action::SelectResponse(shown.clone())))
        .on_secondary_press(move |window: &mut Window, at: PointerPress, tx: &mut Tx| {
            open_menu(window, &secondary, MenuAt::Pointer(at), tx);
        })
        .children(
            cells(
                window,
                (route, response),
                (selected, name_width),
                theme,
                layer,
            )
            .into_iter()
            .flatten(),
        )
        .child(sentence(when, k))
        .child(menu_button(window, response, &said, selected, theme));
    marked(row, selected, theme)
}

/// What is said of a Response to tell it from the others.
fn said(route: &Route, response: &RouteResponse) -> String {
    let name = name_of(route, response);
    status_of(route, response).map_or_else(|| name.to_owned(), |status| format!("{status} {name}"))
}

/// Goes to the first Response whose status or name begins with what is typed.
fn find(window: &mut Window, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Key::Text(text) = &event.key else {
        return false;
    };
    let now = tx.clock();
    let before = window.typed.take().filter(|(_, at)| now - at < PAUSE);
    let mut typed = before.map_or_else(String::new, |(typed, _)| typed);
    if typed.is_empty() && text.trim().is_empty() {
        // A space presses the row.
        return false;
    }
    typed.push_str(&text.to_lowercase());
    let route = (window.workspace.document()).and_then(Document::selected_route);
    let found = route.and_then(|route| {
        let begins = |words: &str| words.to_lowercase().starts_with(&typed);
        let mut shown = when::lines(route)
            .into_iter()
            .filter_map(|(index, _)| route.responses.get(index?));
        shown.find(|r| begins(&said(route, r)) || begins(name_of(route, r)))
    });
    if let Some(response) = found {
        tx.focus_when_shown_and_reveal(key(&response.uuid), true);
    }
    window.typed = Some((typed, now));
    true
}

/// The Responses in the order they are tried, in an editor of this `size`, once it is known.
pub(super) fn list(
    window: &Window,
    (document, route): (&Document, &Route),
    size: Option<[f32; 2]>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let tall = size.is_none_or(|[_, height]| height >= TALL);
    let [narrow, usual, wide] = NAME_WIDTHS;
    let name_width = match size {
        Some([width, _]) if width <= 480.0 => narrow,
        Some([width, _]) if width >= rules::WIDE => wide,
        _ => usual,
    };
    let mut lines = Vec::new();
    for (index, when) in when::lines(route) {
        lines.extend(match index {
            Some(index) => line(
                window,
                (document, route),
                (index, &when, name_width),
                theme,
                layer,
            ),
            None => Some(
                muted(when, theme)
                    .key("past")
                    .px(space::NEAR)
                    .py(space::TIGHT),
            ),
        });
    }
    let list = col()
        .key(LIST)
        .role("listbox")
        .label("Responses")
        .focus_group()
        .focus_group_wrap(false)
        .on_key(find)
        .w_full()
        .max_h(if tall { MOST } else { LESS })
        .px(space::NEAR)
        .gap(space::TIGHT)
        .children(lines);
    scrolling(list, &theme.kit)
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
    let k = &theme.kit;
    let choices = status_choices(current, query(window, "status"));
    let current = current.to_string();
    let trigger = Select::new::<&str>("status-value", &[])
        .current(Some(&current))
        .label("Status")
        .trigger(k);
    let trigger = at(trigger, "value", |value| value.font(k.ty.mono))
        .ml(-space::TIGHT)
        .pl(space::TIGHT)
        .pr(0.0)
        .gap(space::TIGHT);
    let list = Combo {
        key: "status",
        label: "Status",
        options: &choices,
        rank: status_order,
        current: &current,
        trigger,
        menu_width: 320.0,
    };
    let choose = |id: &str| {
        let status = id.parse().ok()?;
        Some(response_edit(ResponseField::Status(status)))
    };
    combo(window, list, choose, k, layer)
}

/// The tabs this Response has.
pub(super) fn tabs_of(
    document: &Document,
    route: &Route,
    response: &RouteResponse,
) -> Vec<(Tab, Part)> {
    let crud = document.is_crud_default(response);
    let ws = route.kind == RouteType::Ws;
    let body = match route.kind {
        RouteType::Ws => "Message",
        _ if crud => "Data",
        _ => "Body",
    };
    let mut tabs = vec![(Tab::Body, (body, None))];
    if !ws {
        tabs.push((Tab::Headers, ("Headers", Some(response.headers.len()))));
    }
    if !crud {
        tabs.push((Tab::Rules, ("Rules", Some(response.rules.len()))));
        if !ws {
            let sent = Some(response.callbacks.len());
            tabs.push((Tab::Callbacks, ("Callbacks", sent)));
        }
        tabs.push((Tab::Settings, ("Settings", None)));
    }
    tabs
}

fn bucket_change() -> fn(String) -> Action {
    |id| response_edit(ResponseField::DataBucket(id))
}

/// What a CRUD Route answers, as `server/src/crud.rs` has it.
const OPERATIONS: [(Method, bool, &str); 9] = [
    (Method::Get, false, "All items"),
    (Method::Get, true, "One item"),
    (Method::Post, false, "Add an item"),
    (Method::Put, false, "Replace all"),
    (Method::Put, true, "Replace an item"),
    (Method::Patch, false, "Merge into all"),
    (Method::Patch, true, "Change an item"),
    (Method::Delete, false, "Delete all"),
    (Method::Delete, true, "Delete an item"),
];

fn operations(route: &Route, theme: &Theme) -> El {
    let k = &theme.kit;
    let lines = OPERATIONS.iter().map(|&(method, one, words)| {
        let path = format!("/{}{}", route.endpoint, if one { "/:id" } else { "" });
        let share = || col().w(0.0).grow(1.0).min_w(0.0);
        row()
            .w_full()
            .gap(space::NEAR)
            .child(
                text(method.as_str().to_uppercase())
                    .font(naming(k))
                    .color(theme.method(method))
                    .w(METHOD_WIDTH),
            )
            .child(share().child(text(path).font(k.ty.mono).color(k.c.text_base).truncate()))
            .child(share().child(muted(words, theme)))
    });
    col()
        .key("operations")
        .w_full()
        .gap(space::NEAR)
        .children(lines)
}

/// The settings of the Response a CRUD Route serves its Data Bucket with, and what that answers.
fn crud(
    window: &Window,
    (document, route, response): Selected<'_>,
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
    .text_style(k.ty.mono)
    .height(size::CONTROL)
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
        .child(halves(
            labelled("Data Bucket", bucket, k),
            labelled("Id property", key, k),
        ))
        .child(operations(route, theme))
}

fn typed_body<'a>(window: &'a Window, (document, _, response): Selected<'a>) -> Body<'a> {
    let environment = &document.environment;
    let content_type = body::content_type([&response.headers, &environment.headers]);
    Body {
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
    }
}

/// What is at the end of the line of the parts.
pub(super) fn controls(
    window: &Window,
    selected: Selected<'_>,
    tab: Tab,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> Option<El> {
    let (document, _, response) = selected;
    (tab == Tab::Body && !document.is_crud_default(response)).then(|| {
        let text = lens(|window: &mut Window| Some(&mut window.form.response.body));
        let body = typed_body(window, selected);
        body::controls(window, &body, text, theme, layer)
    })
}

/// A part that scrolls on its own, over the whole width.
fn scrolled(content: El, k: &Kit) -> El {
    let column = col().w_full().h(0.0).grow(1.0).min_h(128.0);
    let column = column
        .px(space::EDGE)
        .pt(space::NEAR)
        .pb(space::EDGE)
        .child(content);
    scrolling(column, k)
}

pub(super) fn content(
    window: &Window,
    selected: Selected<'_>,
    (tab, wide): (Tab, bool),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let (document, route, response) = selected;
    let content = match tab {
        Tab::Body if document.is_crud_default(response) => {
            scrolled(crud(window, selected, theme, layer), k)
        }
        Tab::Body => {
            let lenses = (
                lens(|window: &mut Window| Some(&mut window.form.response.body)),
                lens(|window: &mut Window| Some(&mut window.form.response.file_path)),
            );
            let body = typed_body(window, selected);
            body::content(window, &body, lenses, theme, layer)
        }
        Tab::Headers => scrolled(headers(window, HeaderList::Response, k), k),
        Tab::Rules => scrolled(
            rules::view(window, (route, response), wide, theme, layer),
            k,
        ),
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
