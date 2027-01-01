//! The Callbacks of the Environment: the list, and the request the selected one sends.

use mockaw_core::{Callback, Method};
use rune::{El, TextStyle, Tx, col, el, row};
use rune_kit::{Kit, SelectOption};

use super::body::{self, Body, Changes, Keys};
use super::setup::{documentation, thing_header};
use crate::Window;
use crate::motion::{self, side};
use crate::state::{Action, CallbackChange, Document, Edit, HeaderList, View};
use crate::theme::{self, Theme, space};
use crate::views::widgets::{Choice, at, headers, input, lens, parts, select};
use crate::views::{centered, muted, scrolling};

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
    let font = TextStyle {
        weight: 500.0,
        ..theme::in_field(&theme.kit)
    };
    let color = theme.method(callback.method);
    let built = at(built, "value", |mut value| {
        if let Some(word) = value.children.first_mut() {
            *word = std::mem::replace(word, el()).font(font).color(color);
        }
        value
    });
    col().w(110.0).child(built)
}

/// Whether what a caller sends may name the server that is called, as Mockoon warns of.
fn request_picks_host(uri: &str) -> bool {
    let Some((before, _)) = uri.split_once("{{") else {
        return false;
    };
    let lower = before.to_ascii_lowercase();
    let absolute = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    // A relative URL goes to the Mock Server itself, and a written host is followed by its path.
    let fixed =
        before.starts_with('/') || absolute.is_some_and(|rest| rest.contains(['/', '?', '#']));
    !fixed && mockaw_server::reads_request(uri)
}

/// Where the request goes.
fn address(window: &Window, k: &Kit) -> El {
    input(
        &window.form.callback.uri,
        |window: &mut Window| Some(&mut window.form.callback.uri),
        |window: &mut Window, text, tx| window.dispatch(change(CallbackChange::Uri(text)), tx),
    )
    .label("URL")
    .placeholder("URL to call, Templates allowed")
    .text_style(theme::in_field(k))
    .width(None)
    .build(k)
    .key("callback-uri")
}

/// Whether the Callback is sent with a body.
fn has_body(callback: &Callback) -> bool {
    matches!(callback.method, Method::Post | Method::Put | Method::Patch)
}

fn request_body<'a>(
    window: &'a Window,
    (document, room): Shown<'a>,
    callback: &'a Callback,
) -> Body<'a> {
    let content_type = body::content_type([&callback.headers, &[]]);
    Body {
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
    }
}

fn tabs(callback: &Callback, headers_shown: bool, theme: &Theme) -> El {
    let names = [("Body", None), ("Headers", Some(callback.headers.len()))];
    let pick = |window: &mut Window, index: usize, _: &mut Tx| {
        let headers = index == 1;
        window.callback_side = side(window.callback_headers, headers);
        window.callback_headers = headers;
    };
    parts(
        ("callback-tabs", "Callback"),
        &names,
        Some(usize::from(headers_shown)),
        pick,
        &theme.kit,
    )
}

/// The headers or the body, whichever tab is shown.
fn part(
    window: &Window,
    shown: Shown<'_>,
    callback: &Callback,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let column = col().grow(1.0);
    let (key, content) = if window.callback_headers {
        let headers = headers(window, HeaderList::Callback, &theme.kit);
        let column = column
            .h(0.0)
            .min_h(128.0)
            .px(space::EDGE)
            .pt(space::NEAR)
            .pb(space::EDGE);
        ("headers", scrolling(column.child(headers), &theme.kit))
    } else if has_body(callback) {
        let lenses = (
            lens(|window: &mut Window| Some(&mut window.form.callback.body)),
            lens(|window: &mut Window| Some(&mut window.form.callback.file_path)),
        );
        let body = request_body(window, shown, callback);
        ("body", body::content(window, &body, lenses, theme, layer))
    } else {
        let words = "Only POST, PUT and PATCH Callbacks are sent with a body.";
        let words = muted(words, theme)
            .key("no-body")
            .px(space::EDGE)
            .mt(space::NEAR);
        ("body", column.child(words))
    };
    let frame = col().key("callback-content").w_full().grow(1.0);
    motion::tab(frame, window.callback_side, key, content)
}

/// The request that the Callback sends: its method and URL, and its body or its headers.
fn request(
    window: &Window,
    (document, room): Shown<'_>,
    callback: &Callback,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let warning = request_picks_host(&callback.uri).then(|| {
        let words = "This URL's Template reads the request, so a client may choose where the \
                     Callback goes. Use it only with clients you trust.";
        muted(words, theme)
            .key("open-destination")
            .color(theme.kit.c.warning.fg)
    });
    let request = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(method_select(window, callback, theme, layer))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(address(window, &theme.kit)),
        );
    let shown = window.callback_headers;
    let controls = (!shown && has_body(callback)).then(|| {
        let text = lens(|window: &mut Window| Some(&mut window.form.callback.body));
        let body = request_body(window, (document, room), callback);
        body::controls(window, &body, text, theme, layer)
    });
    let content = part(window, (document, room), callback, theme, layer);
    let bar = row()
        .key("bar")
        .w_full()
        .pt(space::NEAR)
        // With what each part has above it, the same room under the tabs as in a Route.
        .pb(space::TIGHT)
        .items_center()
        .child(tabs(callback, shown, theme))
        .child(el().grow(1.0))
        .children(controls);
    let lines = col()
        .w_full()
        .px(space::EDGE)
        .pt(space::FIELD)
        .gap(space::NEAR)
        .child(request)
        .children(warning)
        .child(bar);
    // What is under the tabs goes from edge to edge.
    col().w_full().grow(1.0).child(lines).child(content)
}

fn detail(
    window: &Window,
    (document, room): Shown<'_>,
    callback: &Callback,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let fields = &window.form.callback;
    let header = thing_header(
        (View::Callbacks, document),
        ("callback-name", &fields.name),
        |window: &mut Window| Some(&mut window.form.callback.name),
        |text| change(CallbackChange::Name(text)),
        theme,
    );
    let documentation = documentation(
        "callback-documentation",
        &fields.documentation,
        |window: &mut Window| Some(&mut window.form.callback.documentation),
        |text| change(CallbackChange::Documentation(text)),
        theme,
    );
    let content = request(window, (document, room), callback, theme, layer);
    scrolling(
        col()
            .key("callback")
            .w_full()
            .h_full()
            .child(header)
            .child(documentation)
            .child(content),
        &theme.kit,
    )
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    room: Option<[f32; 2]>,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let Some(callback) = document.selected_callback() else {
        let empty = "A Callback is a request sent after a Response. Add one, then choose it in the \
                     Callbacks tab of a Response.";
        return centered().child(muted(empty, theme));
    };
    detail(window, (document, room), callback, theme, layer)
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
            "{{hostname}}",
            "http://{{concat (header 'x-host') '.test'}}",
        ] {
            assert!(request_picks_host(uri), "{uri}");
        }
        for uri in [
            "http://a.test/{{body 'id'}}",
            "/{{body 'id'}}",
            "{{getEnvVar 'TARGET'}}/hook",
            "http://a.test",
            "",
            // The name of a request Helper as the argument of another is not a call of it.
            "https://{{getEnvVar 'hostname'}}",
            "{{getEnvVar 'body'}}/hook",
            "{{getVar 'header'}}",
        ] {
            assert!(!request_picks_host(uri), "{uri}");
        }
    }
}
