//! The editor of the selected Route and of one of its Responses.

use mockaw_core::{BodyType, Method, ResponseMode, Route, RouteResponse, RouteType, StreamingMode};
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, SelectOption, SortableAxis, SortableItem, SortableKeyboardMode,
    SortableList, SortableMove,
};

use crate::Window;
use crate::state::{Action, Document, Edit, HeaderList, ResponseField, RouteField, clean_path};
use crate::theme::Theme;
use crate::views::widgets::{
    Choice, Code, Confirm, Number, confirm, editor, headers, input, labelled, lens, number, select,
    toggle,
};
use crate::views::{centered, muted, send};

/// Longer labels are cut in the Response picker, and shown whole in their field.
const LABEL_SHOWN: usize = 32;
const CHIP_HEIGHT: f32 = 32.0;

fn route_edit(field: RouteField) -> Action {
    Action::Edit(Edit::Route(field))
}

fn response_edit(field: ResponseField) -> Action {
    Action::Edit(Edit::Response(field))
}

fn options(choices: &[(&str, &str)]) -> Vec<SelectOption> {
    choices
        .iter()
        .map(|&(id, label)| SelectOption::new(id, label))
        .collect()
}

fn button(label: &str, key: &str, edit: Edit, theme: &Theme) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .on_press(send(move || Action::Edit(edit.clone())))
        .build(&theme.kit)
        .key(key)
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

fn path_field(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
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
    .placeholder("path after the /")
    .width(None)
    .build(k)
    .key("path")
}

fn route_header(
    window: &Window,
    document: &Document,
    route: &Route,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let uuid = route.uuid.clone();
    let method = match route.kind {
        RouteType::Http => method_select(window, route, theme, layer),
        RouteType::Crud => text("CRUD").font(k.ty.body_medium).color(k.c.text_base),
        RouteType::Ws => text("WS").font(k.ty.body_medium).color(k.c.text_base),
    };
    let address = row()
        .key("address")
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().key("kind").child(method))
        .child(text("/").key("slash").font(k.ty.mono).color(k.c.text_muted))
        .child(
            col()
                .key("path-column")
                .grow(1.0)
                .min_w(0.0)
                .child(path_field(window, theme)),
        );
    let target = uuid.clone();
    let enabled = toggle(
        "Enabled",
        "enabled",
        !document.disabled.contains(&uuid),
        move |_| Action::Edit(Edit::ToggleRoute(target.clone())),
        k,
    );
    let delete = Confirm {
        key: format!("delete-route-{uuid}"),
        label: "Delete",
        name: "Delete Route",
    };
    let actions = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).child(enabled))
        .child(button(
            "Duplicate",
            "duplicate",
            Edit::Duplicate(uuid.clone()),
            theme,
        ))
        .child(confirm(
            window,
            delete,
            move || Action::Edit(Edit::Delete(uuid.clone())),
            k,
        ));
    col()
        .key("route-head")
        .w_full()
        .gap(8.0)
        .child(address)
        .child(actions.key("route-actions"))
}

fn documentation(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let field = input(
        &window.form.route.documentation,
        |window: &mut Window| Some(&mut window.form.route.documentation),
        |window: &mut Window, text, tx| {
            window.dispatch(route_edit(RouteField::Documentation(text)), tx);
        },
    )
    .label("Documentation")
    .width(None)
    .build(k)
    .key("documentation");
    labelled("Documentation", field, k)
}

/// The streaming settings of a WebSocket Route.
fn streaming(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let choices = options(&[
        ("", "Off"),
        ("UNICAST", "Unicast"),
        ("BROADCAST", "Broadcast"),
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
    let mode = select(window, &choice, change, k, layer);
    let interval = route.streaming_mode.map(|_| {
        let interval = Number {
            label: "Interval (ms)",
            key: "interval",
            state: &window.form.route.interval,
            limits: (10, u32::MAX),
            lens: |window| &mut window.form.route.interval,
            edit: |value| Edit::Route(RouteField::StreamingInterval(value)),
        };
        number(&interval, k)
    });
    row()
        .w_full()
        .gap(12.0)
        .items_end()
        .child(labelled("Streaming", mode, k).w(160.0))
        .children(interval)
}

fn response_mode(window: &Window, route: &Route, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let mut choices = vec![
        ("", "Default"),
        ("RANDOM", "Random"),
        ("SEQUENTIAL", "Sequential"),
        ("DISABLE_RULES", "Rules off"),
    ];
    if route.kind != RouteType::Ws {
        choices.push(("FALLBACK", "Fallback"));
    }
    let change = |id: &str| {
        let mode = serde_json::from_value::<ResponseMode>(id.into()).ok();
        route_edit(RouteField::ResponseMode(mode))
    };
    let choice = Choice {
        key: "response-mode",
        label: "Response mode",
        options: &options(&choices),
        current: route.response_mode.map_or("", ResponseMode::as_str),
    };
    let field = select(window, &choice, change, k, layer);
    labelled("Response mode", field, k).w(180.0)
}

fn response_name(number: usize, route: &Route, response: &RouteResponse) -> String {
    let mut name = match route.kind {
        RouteType::Crud if response.is_default => format!("{number}. CRUD operations"),
        RouteType::Ws => format!("{number}."),
        RouteType::Http | RouteType::Crud => format!("{number}. {}", response.status_code),
    };
    if !response.label.is_empty() {
        let mut label: String = response.label.chars().take(LABEL_SHOWN).collect();
        if label.len() < response.label.len() {
            label.push('…');
        }
        name = format!("{name} {label}");
    }
    if response.is_default {
        name.push_str(" (default)");
    }
    name
}

/// The Responses of the Route in their order. They can be dragged, or moved with Alt and an arrow.
fn picker(window: &Window, document: &Document, route: &Route, theme: &Theme) -> El {
    let k = &theme.kit;
    let items = (1..).zip(&route.responses).map(|(number, response)| {
        let name = response_name(number, route, response);
        let selected = document.response.as_deref() == Some(response.uuid.as_str());
        let uuid = response.uuid.clone();
        let chip = col()
            .px(10.0)
            .py(5.0)
            .radius(k.radius.md)
            .border(1.0, k.c.border_base)
            .fill(if selected { k.c.layer_03 } else { k.c.layer_01 })
            .child(text(name.clone()).font(k.ty.ui).color(k.c.text_base));
        SortableItem::new(response.uuid.clone(), name, chip)
            .selected(selected)
            .draggable(!(route.kind == RouteType::Crud && response.is_default))
            .on_press(send(move || Action::SelectResponse(uuid.clone())))
    });
    let list = SortableList::new("responses")
        .label("Responses")
        .axis(SortableAxis::Horizontal)
        .scrollable(true)
        .items(items)
        .keyboard_mode(SortableKeyboardMode::AltArrowsOnly)
        .state(&window.responses_sortable, |window: &mut Window| {
            &mut window.responses_sortable
        })
        .on_move_tx(|window: &mut Window, moved: SortableMove, tx: &mut Tx| {
            window.dispatch(Action::SelectResponse(moved.item_id), tx);
            let edit = Edit::MoveResponse(moved.to_index);
            window.dispatch(Action::Edit(edit), tx);
        })
        .build(k);
    // A row that scrolls sideways does not take its height from what it holds.
    col().w_full().h(CHIP_HEIGHT).child(list.h_full())
}

fn responses(
    window: &Window,
    document: &Document,
    route: &Route,
    response: Option<&RouteResponse>,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let mut actions = row().w_full().gap(8.0).items_center().child(button(
        "Add Response",
        "add-response",
        Edit::AddResponse,
        theme,
    ));
    if let Some(response) = response {
        let crud = document.is_crud_default(response);
        actions = actions.child(button(
            "Duplicate Response",
            "duplicate-response",
            Edit::DuplicateResponse,
            theme,
        ));
        if !response.is_default && route.kind != RouteType::Crud {
            actions = actions.child(button(
                "Set as default",
                "set-default",
                Edit::SetDefaultResponse,
                theme,
            ));
        }
        if route.responses.len() > 1 && !crud {
            let delete = Confirm {
                key: format!("delete-response-{}", response.uuid),
                label: "Delete Response",
                name: "Delete Response",
            };
            let action = || Action::Edit(Edit::DeleteResponse);
            actions = actions.child(confirm(window, delete, action, k));
        }
    }
    col()
        .w_full()
        .gap(6.0)
        .child(section("Responses", theme))
        .child(picker(window, document, route, theme))
        .child(actions)
}

fn section(name: &str, theme: &Theme) -> El {
    text(name.to_owned())
        .font(theme.kit.ty.small_medium)
        .color(theme.kit.c.text_muted)
}

fn summary(window: &Window, has_status: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let label = input(
        &window.form.response.label,
        |window: &mut Window| Some(&mut window.form.response.label),
        |window: &mut Window, text, tx| {
            window.dispatch(response_edit(ResponseField::Label(text)), tx);
        },
    )
    .label("Label")
    .width(None)
    .build(k)
    .key("response-label");
    let status = has_status.then(|| {
        let status = Number {
            label: "Status",
            key: "status",
            state: &window.form.response.status,
            limits: (100, 999),
            lens: |window| &mut window.form.response.status,
            edit: |value| {
                let status = u16::try_from(value).unwrap_or(u16::MAX);
                Edit::Response(ResponseField::Status(status))
            },
        };
        number(&status, k)
    });
    let latency = Number {
        label: "Latency (ms)",
        key: "latency",
        state: &window.form.response.latency,
        limits: (0, u32::MAX),
        lens: |window| &mut window.form.response.latency,
        edit: |value| Edit::Response(ResponseField::Latency(value)),
    };
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(
            col()
                .key("label-column")
                .grow(1.0)
                .min_w(0.0)
                .child(labelled("Label", label, k)),
        )
        .children(status.map(|status| status.key("status-field")))
        .child(number(&latency, k).key("latency-field"))
}

fn bucket_select(
    window: &Window,
    document: &Document,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let none = SelectOption::new("", "None");
    let buckets = document.environment.data.iter();
    let choices: Vec<SelectOption> = std::iter::once(none)
        .chain(buckets.map(|b| SelectOption::new(b.id.clone(), b.name.clone())))
        .collect();
    let change = |id: &str| response_edit(ResponseField::DataBucket(id.to_owned()));
    let choice = Choice {
        key: "bucket",
        label: "Data Bucket",
        options: &choices,
        current: &response.data_bucket_id,
    };
    let field = select(window, &choice, change, k, layer);
    labelled("Data Bucket", field, k)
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
    col()
        .w_full()
        .gap(12.0)
        .child(bucket_select(window, document, response, theme, layer))
        .child(labelled("Id property", key, k))
}

fn choose_file(_: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Choose the file to answer with".into(),
        ..FileDialogOptions::default()
    };
    tx.open_file(options, |window: &mut Window, answer, tx| {
        let action = match answer {
            Ok(Some(path)) => response_edit(ResponseField::FilePath(path.display().to_string())),
            Ok(None) => return,
            Err(error) => Action::Failed(format!(
                "Cannot show the file dialog: {error}. You can type the path."
            )),
        };
        window.dispatch(action, tx);
    });
}

fn file(window: &Window, response: &RouteResponse, theme: &Theme) -> El {
    let k = &theme.kit;
    let path = input(
        &window.form.response.file_path,
        |window: &mut Window| Some(&mut window.form.response.file_path),
        |window: &mut Window, text, tx| {
            window.dispatch(response_edit(ResponseField::FilePath(text)), tx);
        },
    )
    .label("File path")
    .placeholder("Absolute, or from the folder of the Environment File")
    .width(None)
    .build(k)
    .key("file-path");
    let browse = Button::new("Browse…")
        .variant(ButtonVariant::Neutral)
        .on_press(choose_file)
        .build(k)
        .key("browse");
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(path))
        .child(browse);
    let as_body = (!response.file_path.is_empty()).then(|| {
        toggle(
            "Send as body",
            "send-as-body",
            response.send_file_as_body,
            |on| response_edit(ResponseField::SendFileAsBody(on)),
            k,
        )
    });
    col()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(labelled("File", line, k))
        .children(as_body)
}

/// The language a body is highlighted as: by the content type it is served with, as in Mockoon.
fn language(document: &Document, response: &RouteResponse) -> &'static str {
    let lists = [&response.headers, &document.environment.headers];
    let content_type = lists
        .into_iter()
        .flatten()
        .find(|h| h.key.eq_ignore_ascii_case("content-type"))
        .map_or_else(|| "text/html".to_owned(), |h| h.value.to_lowercase());
    ["json", "html", "xml", "css"]
        .into_iter()
        .find(|language| content_type.contains(language))
        .unwrap_or("text")
}

fn body(
    window: &Window,
    document: &Document,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let kinds = options(&[
        ("INLINE", "Inline"),
        ("FILE", "File"),
        ("DATABUCKET", "Data Bucket"),
    ]);
    let change = |id: &str| {
        let kind = serde_json::from_value::<BodyType>(id.into()).unwrap_or(BodyType::Inline);
        response_edit(ResponseField::BodyType(kind))
    };
    let choice = Choice {
        key: "body-type",
        label: "Body type",
        options: &kinds,
        current: response.body_type.as_str(),
    };
    let kind = select(window, &choice, change, k, layer);
    let content = match response.body_type {
        BodyType::Inline => {
            let body = Code {
                key: "body",
                label: "Body",
                edit: &window.form.response.body,
                language: language(document, response),
                change: |text| response_edit(ResponseField::Body(text)),
            };
            let body_lens = lens(|window: &mut Window| Some(&mut window.form.response.body));
            editor(&body, body_lens, k)
        }
        BodyType::File => file(window, response, theme),
        BodyType::DataBucket => bucket_select(window, document, response, theme, layer),
    };
    col()
        .w_full()
        .gap(8.0)
        .child(labelled("Body type", kind, k).w(180.0))
        .child(content)
}

fn response_fields(
    window: &Window,
    document: &Document,
    (route, response): (&Route, &RouteResponse),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let crud_default = document.is_crud_default(response);
    // WebSocket messages have no status, and a CRUD Route picks its own for what it serves.
    let has_status = route.kind != RouteType::Ws && !crud_default;
    let content = if crud_default {
        crud(window, document, response, theme, layer)
    } else {
        body(window, document, response, theme, layer)
    };
    let rules = response.rules.len();
    let rules = (rules > 0).then(|| {
        let noun = if rules == 1 { "Rule" } else { "Rules" };
        muted(format!("{rules} {noun}"), theme).key("rules")
    });
    let headers = (route.kind != RouteType::Ws).then(|| {
        col()
            .w_full()
            .gap(6.0)
            .child(section("Response headers", theme))
            .child(headers(window, HeaderList::Response, k))
    });
    col()
        .w_full()
        .gap(16.0)
        .child(summary(window, has_status, theme).key("summary"))
        .children(rules)
        .child(content.key("content"))
        .children(headers.map(|headers| headers.key("response-headers")))
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme, layer: &mut Vec<El>) -> El {
    let Some(route) = document.selected_route() else {
        return centered().child(muted("No Route is selected.", theme));
    };
    let response = document.selected_response();
    let streaming = (route.kind == RouteType::Ws).then(|| streaming(window, route, theme, layer));
    col()
        .key("route")
        .w_full()
        .h_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(route_header(window, document, route, theme, layer))
        .child(documentation(window, theme).key("documentation-field"))
        .children(streaming.map(|fields| fields.key("streaming")))
        .child(response_mode(window, route, theme, layer).key("response-mode-field"))
        .child(responses(window, document, route, response, theme).key("response-list"))
        .children(response.map(|r| {
            response_fields(window, document, (route, r), theme, layer).key("response-fields")
        }))
}
