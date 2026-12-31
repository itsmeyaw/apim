//! The Callbacks of the Environment: the list, and the request the selected one sends.

use mockaw_core::{Callback, Method};
use rune::{El, ScrollSpec, col, row};
use rune_kit::{SegmentedControl, SelectOption};

use super::body::{self, Body, Changes, Keys};
use super::master::{self, Item, Master};
use crate::Window;
use crate::state::{Action, CallbackChange, Document, Edit, HeaderList};
use crate::theme::{Theme, space};
use crate::views::widgets::{Choice, headers, input, lens, select};
use crate::views::{counted, muted, scrolling};

/// The Environment and the size of the editor's box.
type Shown<'a> = (&'a Document, Option<[f32; 2]>);

fn change(change: CallbackChange) -> Action {
    Action::Edit(Edit::Callback(change))
}

fn method_select(window: &Window, callback: &Callback, theme: &Theme, layer: &mut Vec<El>) -> El {
    let choices: Vec<SelectOption> = Method::NAMES
        .iter()
        .filter(|name| !["", "all"].contains(name))
        .map(|&name| SelectOption::new(name, name.to_uppercase()))
        .collect();
    let choose = |id: &str| {
        let method = serde_json::from_value::<Method>(id.into()).unwrap_or(Method::Post);
        change(CallbackChange::Method(method))
    };
    let choice = Choice {
        key: "callback-method",
        label: "Method",
        options: &choices,
        current: callback.method.as_str(),
    };
    let built = select(window, &choice, choose, &theme.kit, layer);
    col().w(110.0).child(built)
}

/// The Helpers that give what the caller sent.
const FROM_REQUEST: [&str; 14] = [
    "bodyRaw",
    "body",
    "method",
    "ip",
    "urlParam",
    "urlParams",
    "queryParam",
    "queryParamRaw",
    "queryParams",
    "header",
    "headers",
    "cookie",
    "baseUrl",
    "hostname",
];

/// Whether what a caller sends can name the server that is called, as Mockoon warns of.
fn request_picks_host(uri: &str) -> bool {
    let Some((before, template)) = uri.split_once("{{") else {
        return false;
    };
    let lower = before.to_ascii_lowercase();
    let absolute = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    // A relative URL goes to the Mock Server itself, and a written host is followed by its path.
    let fixed =
        before.starts_with('/') || absolute.is_some_and(|rest| rest.contains(['/', '?', '#']));
    let asks_request = template
        .split("{{")
        .filter_map(|part| part.split("}}").next())
        .flat_map(|inside| inside.split(|c: char| !c.is_alphanumeric()))
        .any(|word| FROM_REQUEST.contains(&word));
    !fixed && asks_request
}

/// The name, documentation and address fields.
fn fields(window: &Window, theme: &Theme) -> (El, El, El) {
    let k = &theme.kit;
    let name = input(
        &window.form.callback.name,
        |window: &mut Window| Some(&mut window.form.callback.name),
        |window: &mut Window, text, tx| window.dispatch(change(CallbackChange::Name(text)), tx),
    )
    .label("Callback name")
    .placeholder("Name")
    .width(None)
    .build(k)
    .key("callback-name");
    let documentation = input(
        &window.form.callback.documentation,
        |window: &mut Window| Some(&mut window.form.callback.documentation),
        |window: &mut Window, text, tx| {
            window.dispatch(change(CallbackChange::Documentation(text)), tx);
        },
    )
    .label("Documentation")
    .placeholder("Documentation")
    .width(None)
    .build(k)
    .key("callback-documentation");
    let uri = input(
        &window.form.callback.uri,
        |window: &mut Window| Some(&mut window.form.callback.uri),
        |window: &mut Window, text, tx| window.dispatch(change(CallbackChange::Uri(text)), tx),
    )
    .label("URL")
    .placeholder("URL to call, Templates allowed")
    .width(None)
    .build(k)
    .key("callback-uri");
    (name, documentation, uri)
}

fn request_body(
    window: &Window,
    (document, room): Shown<'_>,
    callback: &Callback,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    if !matches!(callback.method, Method::Post | Method::Put | Method::Patch) {
        let words = "Only POST, PUT and PATCH Callbacks are sent with a body.";
        return muted(words, theme).key("no-body");
    }
    let content_type = body::content_type([&callback.headers, &[]]);
    let shown = Body {
        keys: Keys {
            kind: "callback-body-type",
            text: "callback-body",
            format: "format-callback",
            file: "callback-file",
            send: "callback-send-as-body",
            bucket: "callback-bucket",
        },
        changes: Changes {
            kind: |kind| change(CallbackChange::BodyType(kind)),
            text: |text| change(CallbackChange::Body(text)),
            file: |path| change(CallbackChange::FilePath(path)),
            send: |on| change(CallbackChange::SendFileAsBody(on)),
            bucket: |id| change(CallbackChange::DataBucket(id)),
        },
        kind: callback.body_type,
        text: &window.form.callback.body,
        language: body::language(content_type),
        content_type,
        file: &window.form.callback.file_path,
        send_file: callback.send_file_as_body,
        data_bucket_id: &callback.data_bucket_id,
        environment: &document.environment,
        room,
    };
    let lenses = (
        lens(|window: &mut Window| Some(&mut window.form.callback.body)),
        lens(|window: &mut Window| Some(&mut window.form.callback.file_path)),
    );
    body::view(window, &shown, lenses, theme, layer)
}

fn tabs(callback: &Callback, headers_shown: bool, theme: &Theme) -> El {
    let headers = counted("Headers", callback.headers.len());
    SegmentedControl::new(
        &["Body", headers.as_str()],
        Some(usize::from(headers_shown)),
    )
    .as_tabs()
    .fit()
    .label("Callback")
    .on_pick(|window: &mut Window, index, _| window.callback_headers = index == 1)
    .build(&theme.kit)
    .key("callback-tabs")
}

/// The headers or the body, whichever tab is shown.
fn part(
    window: &Window,
    shown: Shown<'_>,
    callback: &Callback,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let column = col().key("callback-content").grow(1.0);
    if !window.callback_headers {
        return column.child(request_body(window, shown, callback, theme, layer));
    }
    scrolling(column)
        .h(0.0)
        .min_h(160.0)
        .child(headers(window, HeaderList::Callback, &theme.kit))
}

fn detail(
    window: &Window,
    (document, room): Shown<'_>,
    callback: &Callback,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let callbacks = &document.environment.callbacks;
    let index = callbacks.iter().position(|c| c.uuid == callback.uuid);
    let place = (callback.uuid.as_str(), index.unwrap_or(0), callbacks.len());
    let edits = (
        (|down| Edit::Callback(CallbackChange::Step(down))) as fn(bool) -> Edit,
        Edit::Callback(CallbackChange::Duplicate),
        Edit::DeleteCallback,
    );
    let actions = master::actions(window, "Callback", place, edits, theme);
    let (name, documentation, uri) = fields(window, theme);
    let warning = request_picks_host(&callback.uri).then(|| {
        let words = "A Template here lets the request choose where this Callback goes. Use it only \
                     with clients you trust.";
        muted(words, theme)
            .key("open-destination")
            .color(theme.kit.c.warning.fg)
    });
    let top = row()
        .w_full()
        .gap(space::TIGHT)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(name))
        .children(actions);
    let request = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(method_select(window, callback, theme, layer))
        .child(col().grow(1.0).min_w(0.0).child(uri));
    let shown = window.callback_headers;
    let content = part(window, (document, room), callback, theme, layer);
    col()
        .key("callback")
        .w_full()
        .h_full()
        .px(space::EDGE)
        .py(space::FIELD)
        .gap(space::NEAR)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(top)
        .child(documentation)
        .child(request)
        .children(warning)
        .child(row().child(tabs(callback, shown, theme)))
        .child(content)
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    room: Option<[f32; 2]>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let items = document.environment.callbacks.iter().map(|callback| Item {
        uuid: &callback.uuid,
        name: &callback.name,
        detail: format!(
            "{} {}",
            callback.method.as_str().to_uppercase(),
            callback.uri
        ),
    });
    let master = Master {
        key: "callbacks",
        title: "Callbacks",
        one: "Callback",
        items: items.collect(),
        selected: document.callback.as_deref(),
        select: Action::SelectCallback,
        add: || change(CallbackChange::Add),
    };
    let detail = document
        .selected_callback()
        .map(|callback| detail(window, (document, room), callback, theme, layer));
    let empty = "A Callback is a request sent after a Response. Add one, then choose it in the \
                 Callbacks tab of a Response.";
    master::view(&master, detail, empty, theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_templated_host_from_the_request_is_warned_of() {
        for uri in [
            "{{header 'x-url'}}",
            "http://{{queryParam 'host'}}/hook",
            "https://api.{{body 'domain'}}",
            "http://a.test{{urlParam 'rest'}}",
        ] {
            assert!(request_picks_host(uri), "{uri}");
        }
        for uri in [
            "http://a.test/{{body 'id'}}",
            "/{{body 'id'}}",
            "{{getEnvVar 'TARGET'}}/hook",
            "http://a.test",
            "",
        ] {
            assert!(!request_picks_host(uri), "{uri}");
        }
    }
}
