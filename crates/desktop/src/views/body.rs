//! What a Response answers with, or a Callback sends: a typed body, a file or a Data Bucket.

use mockaw_core::{BodyType, Environment, Header};
use rune::{El, TextEdit, col, el, row, text};
use rune_kit::SelectOption;

use crate::Window;
use crate::state::Action;
use crate::theme::Theme;
use crate::views::widgets::{
    Choice, Code, Lens, PathField, editor, format_json, labelled, options, path_field, select,
    toggle,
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
    pub(super) file: &'a TextEdit,
    pub(super) send_file: bool,
    pub(super) data_bucket_id: &'a str,
    pub(super) environment: &'a Environment,
    /// The size of the editor's box.
    pub(super) room: Option<[f32; 2]>,
}

/// The language a body is highlighted as: by the content type it is served with, as in Mockoon.
pub(super) fn language(headers: [&[Header]; 2]) -> &'static str {
    let content_type = headers
        .into_iter()
        .flatten()
        .find(|h| h.key.eq_ignore_ascii_case("content-type"))
        .map_or_else(|| "text/html".to_owned(), |h| h.value.to_lowercase());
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
    select(window, &choice, change, &theme.kit, layer)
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
        .gap(8.0)
        .items_start()
        .child(labelled("File", path_field(&field, edit, k), k))
        .children(send_as_body)
}

/// The type of the body and, below it, what that type needs. A typed body fills what is left.
pub(super) fn view(
    window: &Window,
    body: &Body<'_>,
    lenses: (impl Lens, impl Lens),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let (text_lens, file_lens) = lenses;
    let mut bar = row()
        .key("body-bar")
        .w_full()
        .gap(8.0)
        .items_center()
        .child(
            col()
                .w(160.0)
                .child(kind_select(window, body, theme, layer)),
        );
    let content = match body.kind {
        BodyType::Inline => {
            let format = format_json(body.keys.format, text_lens.clone(), body.changes.text, k);
            let language = text(body.language)
                .key("language")
                .font(k.ty.small)
                .color(k.c.text_muted);
            bar = bar.child(el().grow(1.0)).child(language).child(format);
            let code = Code {
                key: body.keys.text,
                label: "Body",
                edit: body.text,
                language: body.language,
                change: body.changes.text,
                room: body.room,
            };
            editor(&code, text_lens, k)
        }
        BodyType::File => file(body, file_lens, theme),
        BodyType::DataBucket => {
            let shown = (body.keys.bucket, body.data_bucket_id, body.changes.bucket);
            bucket_select(window, body.environment, shown, theme, layer)
        }
    };
    col()
        .key("body-column")
        .w_full()
        .grow(1.0)
        .gap(8.0)
        .child(bar)
        .child(content)
}
