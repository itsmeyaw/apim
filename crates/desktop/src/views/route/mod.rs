//! The editor of the selected Route: its method and path, the Responses to pick from, and the
//! selected one in tabs.

mod callbacks;
mod response;
mod rules;
mod settings;

use mockaw_core::{Method, ResponseMode, Route, RouteType, StreamingMode};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, SegmentedControl, SelectOption};

use crate::Window;
use crate::motion::{side, sliding};
use crate::state::{Action, Document, Edit, RouteField, clean_path};
use crate::theme::{Theme, space};
use crate::views::commands::Command;
use crate::views::widgets::{
    Choice, Confirm, Number, act, confirm, explain, input, lucide, number, number_lens, options,
    select, toggle, with_keys,
};
use crate::views::{Room, centered, muted};

pub(crate) use response::Tab;

/// The narrowest the path field is made.
const LEAST_PATH: f32 = 150.0;

/// From this height on, the gaps between the groups take a step more of the scale.
const TALL: f32 = 600.0;

/// Brings two that are one thing closer than the [`space::NEAR`] of their row.
const JOINED: f32 = space::TIGHT - space::NEAR;

/// Takes another thing further off than the [`space::NEAR`] of its row.
const APART: f32 = space::FIELD - space::NEAR;

fn route_edit(field: RouteField) -> Action {
    Action::Edit(Edit::Route(field))
}

fn method_select(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let choices: Vec<SelectOption> = Method::NAMES
        .iter()
        .filter(|name| !name.is_empty())
        .map(|&name| SelectOption::new(name, name.to_uppercase()))
        .collect();
    let change = |id: &str| {
        let method = serde_json::from_value::<Method>(id.into()).unwrap_or(Method::Get);
        route_edit(RouteField::Method(method))
    };
    let choice = Choice {
        key: "method",
        label: "Method",
        options: &choices,
        current: route.method.as_str(),
    };
    select(window, &choice, change, &theme.kit, layer)
}

/// Why the path of a Route cannot be served.
fn path_problem(route: &Route) -> Option<String> {
    (route.kind == RouteType::Http)
        .then(|| mockaw_server::path_problem(&route.endpoint))
        .flatten()
}

/// Why requests for the Route do not reach it, if the Route itself shows that.
fn path_warning(document: &Document, route: &Route) -> Option<String> {
    let path = &route.endpoint;
    let query = path.find('?').map(|start| &path[start..]);
    if query.is_some_and(|query| query.contains('=')) {
        return Some("A path cannot contain query parameters. Add them to the request.".to_owned());
    }
    let duplicate = if route.kind == RouteType::Http {
        "An earlier Route has the same method and path, so requests go to that one."
    } else {
        "An earlier Route has the same path, so requests go to that one."
    };
    document.is_duplicate_route().then(|| duplicate.to_owned())
}

/// Under the path, what keeps requests from it: an error of its own or another Route.
fn path_note(document: &Document, route: &Route, theme: &Theme) -> Option<El> {
    let c = &theme.kit.c;
    let problem = path_problem(route).map(|words| (words, c.danger.fg));
    let warning = || path_warning(document, route).map(|words| (words, c.warning.fg));
    let (words, color) = problem.or_else(warning)?;
    let note = text(words)
        .key("warning")
        .font(theme.kit.ty.caption())
        .color(color)
        .wrap()
        .w_full();
    Some(note)
}

fn path_field(window: &Window, invalid: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let slash = text("/")
        .key("slash")
        .font(k.ty.ui_compact)
        .color(k.c.text_muted);
    input(
        &window.form.route.path,
        |window: &mut Window| Some(&mut window.form.route.path),
        |window: &mut Window, typed, tx: &mut Tx| {
            // Cleaned here as well, so that the caret stays where it was.
            let path = &mut window.form.route.path;
            let clean = clean_path(&typed);
            if clean != typed {
                let caret = clean_path(typed.get(..path.focus).unwrap_or(&typed)).len();
                path.replace_text(clean.as_str());
                path.set_selection(caret, caret);
            }
            window.dispatch(route_edit(RouteField::Path(clean)), tx);
        },
    )
    .label("Path")
    .placeholder("Path, with :params and *")
    .invalid(invalid)
    .leading(slash)
    .width(None)
    .build(k)
    .key("path")
}

/// Opens the Route in a browser, while that can answer.
fn open_button(window: &Window, theme: &Theme) -> Option<El> {
    let url = window.workspace.route_url()?;
    let button = Button::new("Open")
        .icon(&lucide::EXTERNAL_LINK)
        .variant(ButtonVariant::Ghost)
        .help("Open in browser")
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            if let Err(error) = tx.open_url(&url) {
                let message = format!("Cannot open {url}: {error}.");
                window.dispatch(Action::Failed(message), tx);
            }
        })
        .build(&theme.kit)
        .label("Open in browser")
        .key("open-in-browser");
    Some(button)
}

/// Method, path, on or off, open, copy and delete.
fn address(
    window: &Window,
    document: &Document,
    route: &Route,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let uuid = route.uuid.clone();
    let method = match route.kind {
        RouteType::Http => col()
            .w(110.0)
            .child(method_select(window, route, theme, layer)),
        RouteType::Crud => text("CRUD").font(k.ty.body_medium).color(k.c.text_base),
        RouteType::Ws => text("WS").font(k.ty.body_medium).color(k.c.text_base),
    };
    let target = uuid.clone();
    let enabled = toggle(
        "Enabled",
        "enabled",
        !document.disabled.contains(&uuid),
        move |_| Action::Edit(Edit::ToggleRoute(target.clone())),
        k,
    );
    let target = uuid.clone();
    let copy = move || Action::Edit(Edit::Duplicate(target.clone()));
    let delete = Confirm {
        key: format!("delete-route-{uuid}"),
        label: None,
        name: "Delete Route",
    };
    let remove = move || Action::Edit(Edit::Delete(uuid.clone()));
    let invalid = path_problem(route).is_some();
    let duplicate = act(&lucide::COPY_PLUS, "Duplicate Route", None, copy, k).key("duplicate");
    // They go to a line of their own together when the path would get too narrow.
    let actions = row()
        .key("route-actions")
        .pl(APART)
        .grow(1.0)
        .gap(space::NEAR)
        .justify_end()
        .items_center()
        .child(enabled)
        .children(open_button(window, theme))
        .child(with_keys(duplicate, Command::DuplicateRoute))
        .child(with_keys(
            confirm(window, delete, remove, k),
            Command::DeleteRoute,
        ));
    row()
        .key("address")
        .w_full()
        .gap(space::NEAR)
        .flex_wrap()
        .items_center()
        .child(col().key("kind").mr(JOINED).child(method))
        .child(
            col()
                .key("path-column")
                .grow(100.0)
                .min_w(LEAST_PATH)
                .child(path_field(window, invalid, theme)),
        )
        .child(actions)
}

fn response_mode(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let mut choices = vec![
        ("", "Default mode", "Rules pick"),
        ("RANDOM", "Random", "no Rules"),
        ("SEQUENTIAL", "Sequential", "in turn"),
        ("DISABLE_RULES", "Rules off", "default only"),
    ];
    if route.kind != RouteType::Ws {
        choices.push(("FALLBACK", "Fallback", "or next Route"));
    }
    let choices: Vec<SelectOption> = choices
        .into_iter()
        .map(|(id, words, detail)| SelectOption::new(id, words).detail(detail))
        .collect();
    let words = match route.response_mode {
        None => "The first Response whose Rules match is sent, else the default one.",
        Some(ResponseMode::Random) => "Responses are picked at random. Rules are ignored.",
        Some(ResponseMode::Sequential) => "The Responses are sent in turn. Rules are ignored.",
        Some(ResponseMode::DisableRules) => "Only the default Response is sent.",
        Some(ResponseMode::Fallback) if route.kind == RouteType::Ws => {
            "If no Rules match, nothing is sent."
        }
        Some(ResponseMode::Fallback) => {
            "If no Rules match, this Route is passed over: a later Route, or the proxy if Proxy \
             Mode is on, may answer."
        }
    };
    let change = |id: &str| {
        let mode = serde_json::from_value::<ResponseMode>(id.into()).ok();
        route_edit(RouteField::ResponseMode(mode))
    };
    let choice = Choice {
        key: "response-mode",
        label: "Response mode",
        options: &choices,
        current: route.response_mode.map_or("", ResponseMode::as_str),
    };
    let built = select(window, &choice, change, &theme.kit, layer);
    col()
        .w(150.0)
        .child(explain(built, "response-mode-trigger", words))
}

/// The documentation of the Route and how it picks a Response.
fn about(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let documentation = input(
        &window.form.route.documentation,
        |window: &mut Window| Some(&mut window.form.route.documentation),
        |window: &mut Window, text, tx| {
            window.dispatch(route_edit(RouteField::Documentation(text)), tx);
        },
    )
    .label("Documentation")
    .placeholder("Documentation")
    .width(None)
    .build(&theme.kit)
    .key("documentation");
    row()
        .key("about")
        .w_full()
        .gap(space::FIELD)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(documentation))
        .child(response_mode(window, route, theme, layer))
}

/// The streaming settings of a WebSocket or HTTP Route.
fn streaming(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let choices = options(&[
        ("", "No streaming"),
        ("UNICAST", "Stream to each client"),
        ("BROADCAST", "Stream to all clients"),
    ]);
    let change = |id: &str| {
        let mode = serde_json::from_value::<StreamingMode>(id.into()).ok();
        route_edit(RouteField::StreamingMode(mode))
    };
    let choice = Choice {
        key: "streaming-mode",
        label: "Streaming",
        options: &choices,
        current: route.streaming_mode.map_or("", StreamingMode::as_str),
    };
    let mode = col()
        .w(220.0)
        .child(select(window, &choice, change, k, layer));
    let interval = route.streaming_mode.map(|_| {
        let interval = Number {
            label: "Streaming interval",
            state: &window.form.route.interval,
            limits: (10, u32::MAX),
            unit: "ms",
        };
        let lens = number_lens(|window: &mut Window| Some(&mut window.form.route.interval));
        let edit = |value| Edit::Route(RouteField::StreamingInterval(value));
        let built = number(&interval, lens, edit, k).key("interval");
        explain(
            built,
            "input",
            "The time between two messages, at least 10 ms.",
        )
    });
    let every = route
        .streaming_mode
        .map(|_| muted("every", theme).key("every").mr(JOINED));
    let ignored = (route.kind == RouteType::Http).then(|| {
        muted("Mockoon ignores this on HTTP Routes.", theme)
            .key("mockoon")
            .font(k.ty.small)
    });
    row()
        .key("streaming")
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(mode)
        .children(every)
        .children(interval)
        .children(ignored)
}

/// Given `width`, a long name gets more than an equal share of it rather than being cut.
fn tabs(tabs: &[(Tab, String)], shown: Tab, width: Option<f32>, theme: &Theme) -> El {
    let titles: Vec<&str> = tabs.iter().map(|(_, title)| title.as_str()).collect();
    let selected = tabs.iter().position(|&(tab, _)| tab == shown);
    let ids: Vec<Tab> = tabs.iter().map(|&(tab, _)| tab).collect();
    SegmentedControl::new(&titles, selected)
        .as_tabs()
        .width(width)
        .label("Response")
        .on_pick(move |window: &mut Window, index, _| {
            if let Some(&tab) = ids.get(index) {
                window.response_side = side(shown, tab);
                window.response_tab = tab;
            }
        })
        .build(&sliding(&theme.kit))
        .key("response-tabs")
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    (room, size, _): Room,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let Some(route) = document.selected_route() else {
        return centered().child(muted("No Route is selected.", theme));
    };
    let address = col()
        .w_full()
        .gap(space::TIGHT)
        .child(address(window, document, route, theme, layer))
        .children(path_note(document, route, theme));
    // An HTTP Route seldom streams, so its setting is in the Settings tab.
    let streaming = (route.kind == RouteType::Ws).then(|| streaming(window, route, theme, layer));
    let tall = size.is_some_and(|[_, height]| height >= TALL);
    let (response_gap, content_gap) = if tall {
        (space::PART, space::GROUP)
    } else {
        (space::GROUP, space::EDGE)
    };
    let mut column = col()
        .key("route")
        .w_full()
        .h_full()
        .min_w(0.0)
        .px(space::EDGE)
        .py(space::FIELD)
        .gap(space::NEAR)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(address)
        .child(about(window, route, theme, layer))
        .children(streaming)
        .child(
            response::picker(window, document, route, theme, layer).mt(response_gap - space::NEAR),
        );
    if let Some(response) = document.selected_response() {
        let shown = response::tabs_of(document, route, response);
        let tab = window.response_tab;
        let tab = if shown.iter().any(|&(t, _)| t == tab) {
            tab
        } else {
            Tab::Body
        };
        let selected = (document, route, response);
        let width = size.map(|[width, _]| width - 2.0 * space::EDGE);
        column = column
            .child(response::summary(window, selected, theme, layer))
            .child(tabs(&shown, tab, width, theme).mt(content_gap - space::NEAR))
            .child(response::content(
                window,
                selected,
                (tab, room),
                theme,
                layer,
            ));
    }
    column
}
