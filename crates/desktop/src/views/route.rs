//! The selected Route: its Responses and the body of the selected one. Read only.

use mockaw_core::{BodyType, Header, Route, RouteResponse};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::SegmentedControl;
use rune_kit::code_editor::CodeView;

use crate::Window;
use crate::state::{Action, Document};
use crate::theme::Theme;
use crate::views::{centered, muted, routes};

/// Longer labels are cut in the Response picker, and shown whole under it.
const LABEL_SHOWN: usize = 32;

fn title(route: &Route, theme: &Theme) -> El {
    let k = &theme.kit;
    let heading = row()
        .w_full()
        .gap(10.0)
        .items_center()
        .child(
            text(routes::method_label(route))
                .key("route-method")
                .font(k.ty.body_medium)
                .color(theme.method(route.method)),
        )
        .child(
            text(format!("/{}", route.endpoint))
                .key("route-path")
                .font(k.ty.mono)
                .color(k.c.text_base)
                .wrap()
                .selectable(true)
                .grow(1.0),
        );
    let documentation = (!route.documentation.is_empty())
        .then(|| muted(route.documentation.clone(), theme).key("documentation"));
    col()
        .w_full()
        .gap(4.0)
        .child(heading)
        .children(documentation)
}

fn section(name: &str, theme: &Theme) -> El {
    text(name.to_owned())
        .font(theme.kit.ty.small_medium)
        .color(theme.kit.c.text_muted)
}

fn response_name(number: usize, response: &RouteResponse) -> String {
    let mut name = format!("{number}. {}", response.status_code);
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

fn responses(route: &Route, selected: Option<&str>, theme: &Theme) -> El {
    let names: Vec<String> = (1..)
        .zip(&route.responses)
        .map(|(number, response)| response_name(number, response))
        .collect();
    let uuids: Vec<String> = route.responses.iter().map(|r| r.uuid.clone()).collect();
    let current = uuids
        .iter()
        .position(|uuid| Some(uuid.as_str()) == selected);
    SegmentedControl::new(&names, current)
        .label("Responses")
        .fit()
        .scrolls(true)
        .on_pick(move |window: &mut Window, index, tx| {
            if let Some(uuid) = uuids.get(index) {
                window.dispatch(Action::SelectResponse(uuid.clone()), tx);
            }
        })
        .build(&theme.kit)
        .key("responses")
}

fn headers(headers: &[Header], theme: &Theme) -> El {
    let k = &theme.kit;
    let lines = headers.iter().map(|header| {
        row()
            .w_full()
            .gap(12.0)
            .child(
                text(header.key.clone())
                    .font(k.ty.mono)
                    .color(k.c.text_muted)
                    .truncate()
                    .w(180.0),
            )
            .child(
                text(header.value.clone())
                    .font(k.ty.mono)
                    .color(k.c.text_base)
                    .wrap()
                    .selectable(true)
                    .grow(1.0),
            )
    });
    let none = headers.is_empty().then(|| muted("No headers", theme));
    col()
        .key("headers")
        .w_full()
        .gap(4.0)
        .child(section("Headers", theme))
        .children(lines)
        .children(none)
}

fn body(response: &RouteResponse, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let content = match response.body_type {
        BodyType::Inline if response.body.is_empty() => muted("The body is empty.", theme),
        BodyType::Inline => col()
            .w_full()
            .padding(4.0)
            .radius(k.radius.md)
            .border(1.0, k.c.border_base)
            .fill(k.c.layer_01)
            .child(
                CodeView::new(&response.body)
                    .line_numbers(true)
                    .language("json")
                    .build(k)
                    .key("body"),
            ),
        BodyType::File => muted(format!("From the file {}", response.file_path), theme),
        BodyType::DataBucket => {
            let buckets = &document.environment.data;
            let bucket = buckets.iter().find(|b| b.id == response.data_bucket_id);
            let name = bucket.map_or("none chosen", |b| b.name.as_str());
            muted(format!("From the Data Bucket: {name}"), theme)
        }
    };
    col()
        .w_full()
        .gap(6.0)
        .child(section("Body", theme))
        .child(content)
}

pub(super) fn view(document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let Some(route) = document.selected_route() else {
        return centered().child(muted("No Route is selected.", theme));
    };
    let response = document.selected_response();
    let mut view = col()
        .key("route")
        .w_full()
        .h_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(title(route, theme))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(section("Responses", theme))
                .child(responses(route, document.response.as_deref(), theme)),
        );
    let Some(response) = response else {
        return view.child(muted("This Route has no Response.", theme));
    };
    let mut facts = format!(
        "Status {} · Latency {} ms",
        response.status_code, response.latency
    );
    let rules = response.rules.len();
    if rules > 0 {
        let noun = if rules == 1 { "Rule" } else { "Rules" };
        facts = format!("{facts} · {rules} {noun}");
    }
    let label =
        (!response.label.is_empty()).then(|| muted(response.label.clone(), theme).key("label"));
    view = view
        .children(label)
        .child(text(facts).key("facts").font(k.ty.ui).color(k.c.text_base))
        .child(headers(&response.headers, theme))
        .child(body(response, document, theme));
    view
}
