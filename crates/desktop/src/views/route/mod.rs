//! The editor of the selected Route: its method and path, its Responses with when each is sent,
//! and the parts of the selected one.

mod callbacks;
mod more;
mod response;
mod rules;
mod settings;
mod when;

use mockaw_core::{Method, ResponseMode, Route, RouteType, StreamingMode};
use rune::{El, TextStyle, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SelectOption};

use crate::Window;
use crate::motion::side;
use crate::state::{Action, Document, Edit, RouteField, clean_path};
use crate::theme::{Theme, naming, size, space};
use crate::views::adding::escape_to;
use crate::views::over::MenuTarget;
use crate::views::routes::{method_label, open_menu};
use crate::views::widgets::{
    Choice, MenuAt, Number, Part, act, at, copy_icon, documentation, explain, icon_button, input,
    lucide, more, number, number_lens, options, parts, quiet, quiet_select,
};
use crate::views::{centered, column_title, muted, scrolling, send, strip};

pub(crate) use more::About;
pub(crate) use response::{Tab, reveal};

/// The gap that a field of the kit has between what leads and its text.
const AFTER_LEAD: f32 = 6.0;

fn route_edit(field: RouteField) -> Action {
    Action::Edit(Edit::Route(field))
}

/// The method and the path, which lead all there is about the Route.
fn title(k: &Kit) -> TextStyle {
    TextStyle {
        size: 14.0,
        ..naming(k)
    }
}

/// The method, which only an HTTP Route has a choice of.
fn method(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let color = theme.method(route.method);
    if route.kind != RouteType::Http {
        return text(method_label(route))
            .key("kind")
            .font(title(k))
            .color(color)
            .px(space::NEAR);
    }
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
    let built = quiet_select(window, &choice, change, (k, layer));
    at(built, "value", |value| value.font(title(k)).color(color)).h(size::CONTROL)
}

/// Why the path of a Route cannot be served.
fn path_problem(document: &Document, route: &Route) -> Option<String> {
    let prefix = &document.environment.endpoint_prefix;
    let reason = mockaw_server::path_problem(prefix, &route.endpoint)?;
    Some(format!("Invalid route path: {reason}"))
}

/// Why requests for the Route do not reach it, if the Route itself shows that.
fn path_warning(document: &Document, route: &Route) -> Option<String> {
    let path = &route.endpoint;
    let query = path.find('?').map(|start| &path[start..]);
    if query.is_some_and(|query| query.contains('=')) {
        return Some("A path cannot contain query parameters. Add them to the request.".to_owned());
    }
    if !document.duplicates.contains_key(&route.uuid) {
        return None;
    }
    let Some(taker) = document.taker(route) else {
        let all = "Earlier Routes take all requests to this path, so none gets to this one.";
        return Some(all.to_owned());
    };
    let why = if (taker.kind, &taker.endpoint) != (route.kind, path) {
        let method = method_label(taker);
        format!(
            "An earlier Route, {method} /{}, matches this path",
            taker.endpoint
        )
    } else if route.kind == RouteType::Http {
        "An earlier Route has the same method and path".to_owned()
    } else {
        "An earlier Route has the same path".to_owned()
    };
    Some(format!("{why}, so requests go to that one."))
}

/// Under the path, what keeps requests from it: an error of its own or another Route.
fn path_note(document: &Document, route: &Route, theme: &Theme) -> Option<El> {
    let c = &theme.kit.c;
    let problem = path_problem(document, route).map(|words| (words, c.danger.fg));
    let warning = || path_warning(document, route).map(|words| (words, c.warning.fg));
    let (words, color) = problem.or_else(warning)?;
    let note = text(words)
        .key("warning")
        .font(theme.kit.ty.caption())
        .color(color)
        .wrap()
        .w_full()
        .px(space::EDGE)
        .pb(space::NEAR);
    Some(note)
}

fn path_field(window: &Window, document: &Document, route: &Route, theme: &Theme) -> El {
    let invalid = path_problem(document, route).is_some();
    let k = &theme.kit;
    let slash = text("/")
        .key("slash")
        .font(title(k))
        .color(k.c.text_base)
        .mr(-AFTER_LEAD);
    let field = input(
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
    .text_style(title(k))
    .on_key(escape_to(strip::key(&route.uuid)))
    .height(size::CONTROL)
    .width(None);
    let boxed = invalid || window.form.route.path.text.is_empty();
    quiet(field, boxed, k).key("path")
}

/// Opens the Route in a browser, or says why that cannot be.
fn open_button(window: &Window, k: &Kit) -> El {
    let workspace = &window.workspace;
    let url = workspace.route_url().unwrap_or_default();
    let open = move |window: &mut Window, tx: &mut Tx| {
        if let Err(error) = tx.open_url(&url) {
            let message = format!("Cannot open {url}: {error}.");
            window.dispatch(Action::Failed(message), tx);
        }
    };
    let off = workspace.route_closed();
    icon_button(
        &lucide::EXTERNAL_LINK,
        "Open in browser",
        off.as_deref(),
        open,
        k,
    )
    .key("open-in-browser")
}

/// Method and path, and what can be done with the Route.
fn address(
    window: &Window,
    document: &Document,
    route: &Route,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    const MORE: &str = "route-more";
    let k = &theme.kit;
    let uuid = route.uuid.clone();
    let off = document.disabled.contains(&uuid).then(|| {
        let enabled = uuid.clone();
        let button = Button::new("Enable")
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .on_press(send(move || {
                Action::Edit(Edit::ToggleRoute(enabled.clone()))
            }))
            .build(k)
            .key("enable");
        [muted("Off", theme).key("off"), button]
    });
    let copy = window.workspace.route_address().map(|address| {
        copy_icon(window, "Copy the URL", address, k)
            .size(size::CONTROL, size::CONTROL)
            .radius(k.radius.md)
            .key("copy-url")
    });
    let name = "Actions for this Route".to_owned();
    let open = move |window: &mut Window, _: &mut Tx| {
        let target = MenuTarget::Row(uuid.clone());
        open_menu(window, target, MenuAt::Button(MORE.to_owned()));
    };
    let actions = row()
        .key("route-actions")
        .gap(space::TIGHT)
        .items_center()
        .children(copy)
        .child(open_button(window, k))
        .child(more(name, open, k).key(MORE));
    row()
        .key("address")
        .w_full()
        .h(size::HEADER)
        .pl(space::NEAR)
        .pr(space::APART)
        .gap(space::NEAR)
        .items_center()
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .items_center()
                .child(method(window, route, theme, layer))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(path_field(window, document, route, theme)),
                ),
        )
        .children(off.into_iter().flatten())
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
    let built = quiet_select(window, &choice, change, (&theme.kit, layer));
    explain(built, "response-mode-trigger", words)
}

/// What sends messages without being asked. `build` makes the choice of them.
fn streaming_mode(
    window: &Window,
    route: &Route,
    build: impl FnOnce(&Window, &Choice<'_>, fn(&str) -> Action) -> El,
) -> El {
    let choices = options(&[
        ("", "No streaming"),
        ("UNICAST", "Stream to each client"),
        ("BROADCAST", "Stream to all clients"),
    ]);
    let choice = Choice {
        key: "streaming-mode",
        label: "Streaming",
        options: &choices,
        current: route.streaming_mode.map_or("", StreamingMode::as_str),
    };
    build(window, &choice, |id| {
        let mode = serde_json::from_value::<StreamingMode>(id.into()).ok();
        route_edit(RouteField::StreamingMode(mode))
    })
}

/// How often a Route that streams sends.
fn interval(window: &Window, route: &Route, theme: &Theme) -> [Option<El>; 2] {
    if route.streaming_mode.is_none() {
        return [None, None];
    }
    let interval = Number {
        label: "Streaming interval",
        state: &window.form.route.interval,
        limits: (10, u32::MAX),
        unit: "ms",
    };
    let lens = number_lens(|window: &mut Window| Some(&mut window.form.route.interval));
    let edit = |value| Edit::Route(RouteField::StreamingInterval(value));
    let built = number(&interval, lens, edit, &theme.kit).key("interval");
    let words = "The time between two messages, at least 10 ms.";
    [
        Some(muted("every", theme).key("every")),
        Some(explain(built, "input", words)),
    ]
}

/// The documentation of the Route, and the streaming of a WebSocket.
fn about(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let documentation = documentation(
        "documentation",
        &window.form.route.documentation,
        |window: &mut Window| Some(&mut window.form.route.documentation),
        |text| route_edit(RouteField::Documentation(text)),
        k,
    );
    let streams = (route.kind == RouteType::Ws).then(|| {
        let mode = streaming_mode(window, route, |window, choice, change| {
            quiet_select(window, choice, change, (k, layer))
        });
        let [every, interval] = interval(window, route, theme);
        row()
            .key("streaming")
            .gap(space::NEAR)
            .items_center()
            .child(mode)
            .children(every)
            .children(interval.map(|field| field.h(size::SMALL)))
    });
    row()
        .key("about")
        .w_full()
        .pl(space::NEAR)
        .pr(space::APART)
        .gap(space::NEAR)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(documentation))
        .children(streams)
}

/// The title of the Responses, how one of them is picked, and the button that adds one.
fn responses_bar(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let add = || Action::Edit(Edit::AddResponse);
    let add = act(&lucide::PLUS, "Add Response", None, add, &theme.kit);
    row()
        .key("responses-bar")
        .w_full()
        .pl(space::EDGE)
        .pr(space::APART)
        .gap(space::TIGHT)
        .items_center()
        .child(column_title("Responses", theme).grow(1.0))
        .child(response_mode(window, route, theme, layer))
        .child(add.size(size::SMALL, size::SMALL).key("add-response"))
}

fn tabs(tabs: &[(Tab, Part)], shown: Tab, theme: &Theme) -> El {
    let names: Vec<Part> = tabs.iter().map(|&(_, part)| part).collect();
    let selected = tabs.iter().position(|&(tab, _)| tab == shown);
    let ids: Vec<Tab> = tabs.iter().map(|&(tab, _)| tab).collect();
    let pick = move |window: &mut Window, index: usize, _: &mut Tx| {
        if let Some(&tab) = ids.get(index) {
            window.response_side = side(shown, tab);
            window.response_tab = tab;
        }
    };
    parts(
        ("response-tabs", "Response"),
        &names,
        selected,
        pick,
        &theme.kit,
    )
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    size: Option<[f32; 2]>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let Some(route) = document.selected_route() else {
        return centered().child(muted("No Route is selected.", theme));
    };
    let mut column = col()
        .key("route")
        .w_full()
        .h_full()
        .min_w(0.0)
        .child(address(window, document, route, theme, layer))
        .children(path_note(document, route, theme))
        .child(about(window, route, theme, layer))
        .child(responses_bar(window, route, theme, layer).mt(space::FIELD))
        .child(response::list(window, (document, route), size, theme, layer).mt(space::TIGHT));
    if let Some(response) = document.selected_response() {
        let shown = response::tabs_of(document, route, response);
        let tab = window.response_tab;
        let tab = if shown.iter().any(|&(t, _)| t == tab) {
            tab
        } else {
            Tab::Body
        };
        let wide = size.is_some_and(|[width, _]| width >= rules::WIDE);
        let selected = (document, route, response);
        let controls = response::controls(window, selected, tab, theme, layer);
        column = column
            .child(
                row()
                    .key("parts-bar")
                    .w_full()
                    .mt(space::FIELD)
                    // With what each part has above it, the same room under the tabs in all.
                    .pb(space::TIGHT)
                    .pl(space::EDGE)
                    .pr(space::APART)
                    .items_center()
                    .child(tabs(&shown, tab, theme))
                    .child(el().grow(1.0))
                    .children(controls),
            )
            .child(response::content(
                window,
                selected,
                (tab, wide),
                theme,
                layer,
            ));
    }
    more::view(window, document, route, &theme.kit, layer);
    scrolling(column, &theme.kit)
}
