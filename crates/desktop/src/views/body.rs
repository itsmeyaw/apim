//! What a Response answers with, or a Callback sends: a typed body, a file or a Data Bucket.

use mockaw_core::{BodyType, Environment, Header};
use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SelectOption};
use serde_json::Value;

use crate::Window;
use crate::state::Action;
use crate::theme::{Theme, space};
use crate::views::reveal;
use crate::views::widgets::{
    Choice, Code, Lens, PathField, editor, format_json, labelled, lucide, options, path_field,
    quiet_select, select, toggle,
};

/// The keys of the controls, which differ between the views.
#[derive(Clone, Copy)]
pub(super) struct Keys {
    pub(super) kind: &'static str,
    pub(super) text: &'static str,
    pub(super) format: &'static str,
    pub(super) file: &'static str,
    pub(super) send: &'static str,
    pub(super) bucket: &'static str,
}

/// What a change of each control sends.
#[derive(Clone, Copy)]
pub(super) struct Changes {
    pub(super) kind: fn(BodyType) -> Action,
    pub(super) text: fn(String) -> Action,
    pub(super) file: fn(String) -> Action,
    pub(super) send: fn(bool) -> Action,
    pub(super) bucket: fn(String) -> Action,
}

pub(super) struct Body<'a> {
    pub(super) keys: Keys,
    pub(super) changes: Changes,
    pub(super) kind: BodyType,
    pub(super) text: &'a TextEdit,
    pub(super) language: &'static str,
    /// As the headers have it, or else what the server sends without one.
    pub(super) content_type: &'a str,
    pub(super) file: &'a TextEdit,
    pub(super) send_file: bool,
    pub(super) data_bucket_id: &'a str,
    pub(super) environment: &'a Environment,
    /// The size of the editor's box, once it is known.
    pub(super) room: Option<[f32; 2]>,
}

/// The content type a body is served with: the first `Content-Type` of the headers, or else what
/// the server sends without one.
pub(super) fn content_type(headers: [&[Header]; 2]) -> &str {
    let mut headers = headers.into_iter().flatten();
    let found = headers.find(|h| h.key.eq_ignore_ascii_case("content-type"));
    found.map_or("text/html", |h| h.value.as_str())
}

/// The language a body is highlighted as: by the content type it is served with, as in Mockoon.
pub(super) fn language(content_type: &str) -> &'static str {
    let content_type = content_type.to_lowercase();
    ["json", "html", "xml", "css"]
        .into_iter()
        .find(|language| content_type.contains(language))
        .unwrap_or("text")
}

pub(super) fn bucket_select(
    window: &Window,
    environment: &Environment,
    (key, current, change): (&str, &str, fn(String) -> Action),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let none = SelectOption::new("", "None");
    let buckets = environment.data.iter();
    let choices: Vec<SelectOption> = std::iter::once(none)
        .chain(buckets.map(|b| SelectOption::new(b.id.clone(), b.name.clone())))
        .collect();
    let choice = Choice {
        key,
        label: "Data Bucket",
        options: &choices,
        current,
    };
    let change = move |id: &str| change(id.to_owned());
    select(window, &choice, change, &theme.kit, layer)
}

fn kind_select(window: &Window, body: &Body<'_>, theme: &Theme, layer: &mut Vec<El>) -> El {
    let kinds = options(&[
        ("INLINE", "Inline body"),
        ("FILE", "File"),
        ("DATABUCKET", "Data Bucket"),
    ]);
    let change = body.changes.kind;
    let change = move |id: &str| {
        let kind = serde_json::from_value::<BodyType>(id.into()).unwrap_or(BodyType::Inline);
        change(kind)
    };
    let choice = Choice {
        key: body.keys.kind,
        label: "Body type",
        options: &kinds,
        current: body.kind.as_str(),
    };
    quiet_select(window, &choice, change, (&theme.kit, layer))
}

/// Whether the body is written to be JSON, whatever it is sent as.
fn is_json(body: &Body<'_>) -> bool {
    body.language == "json" || body.text.text.trim_start().starts_with(['{', '['])
}

/// Says that a body meant as JSON cannot be read as it, and as what it goes out. A body with a
/// Template is only known once it is rendered.
fn json_note(body: &Body<'_>, theme: &Theme) -> Option<El> {
    let written = body.text.text.trim_start();
    // shortcut: a body above 256 KiB is not checked, as this runs for every frame that is built.
    let checked = is_json(body) && !written.is_empty() && written.len() <= 256 * 1024;
    if !checked || written.contains("{{") || serde_json::from_str::<Value>(written).is_ok() {
        return None;
    }
    let sent = body.content_type;
    let words = format!("Not valid JSON. It is sent as written, with Content-Type {sent}.");
    let k = &theme.kit;
    let note = text(words)
        .key("invalid-json")
        .font(k.ty.small)
        .color(k.c.warning.fg)
        .wrap()
        .w_full()
        .px(space::EDGE)
        .py(space::NEAR)
        .fill(k.c.warning.bg);
    Some(note)
}

/// Shows the body's file, unless its path is only known while a request is answered.
fn show_button(path: &str, k: &Kit) -> Option<El> {
    let known = !path.is_empty() && !path.contains("{{");
    let path = path.to_owned();
    let button = Button::new("Show in file manager")
        .icon(&lucide::FOLDER_OPEN)
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            let environment = window.workspace.selected_environment();
            if let Some(found) = environment.map(|e| e.folder().join(&path)) {
                reveal(window, &found, tx);
            }
        })
        .build(k)
        .key("show-file");
    known.then_some(button)
}

fn file(body: &Body<'_>, edit: impl Lens, theme: &Theme) -> El {
    let k = &theme.kit;
    let field = PathField {
        key: body.keys.file,
        label: "File path",
        edit: body.file,
        change: body.changes.file,
    };
    let send = body.changes.send;
    let send_as_body = (!body.file.text.is_empty())
        .then(|| toggle("Send as body", body.keys.send, body.send_file, send, k));
    col()
        .key("file")
        .w_full()
        .gap(space::NEAR)
        .items_start()
        .child(labelled("File path", path_field(&field, edit, k), k))
        .children(show_button(&body.file.text, k))
        .children(send_as_body)
}

/// The type of the body, and the button that lays out a typed one. Both are in the line with the
/// tabs over it.
pub(super) fn controls(
    window: &Window,
    body: &Body<'_>,
    text: impl Lens,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let Keys {
        format,
        text: editor,
        ..
    } = body.keys;
    let typed = body.kind == BodyType::Inline && !body.text.text.trim().is_empty();
    let format = (typed && is_json(body)).then(|| {
        let change = body.changes.text;
        format_json((format, editor), &body.text.text, text, change, &theme.kit)
    });
    row()
        .key("body-bar")
        .gap(space::TIGHT)
        .items_center()
        .children(format.flatten())
        .child(kind_select(window, body, theme, layer))
}

/// What the type of the body needs. A typed body fills what is left, from edge to edge.
pub(super) fn content(
    window: &Window,
    body: &Body<'_>,
    (text_lens, file_lens): (impl Lens, impl Lens),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let column = col().key("body-column").w_full().grow(1.0);
    let form = |fields: El| col().w_full().px(space::EDGE).pt(space::NEAR).child(fields);
    match body.kind {
        BodyType::Inline => {
            let code = Code {
                key: body.keys.text,
                label: "Body",
                edit: body.text,
                language: body.language,
                change: body.changes.text,
                room: body.room,
            };
            column
                .child(editor(&code, text_lens, &theme.kit))
                .children(json_note(body, theme))
        }
        BodyType::File => column.child(form(file(body, file_lens, theme))),
        BodyType::DataBucket => {
            let shown = (body.keys.bucket, body.data_bucket_id, body.changes.bucket);
            let bucket = bucket_select(window, body.environment, shown, theme, layer);
            column.child(form(col().max_w(256.0).child(labelled(
                "Data Bucket",
                bucket,
                &theme.kit,
            ))))
        }
    }
}
