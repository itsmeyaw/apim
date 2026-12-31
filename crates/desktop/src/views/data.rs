//! The Data Buckets: the list, and the name, documentation and value of the selected one.

use mockaw_core::DataBucket;
use rune::{El, col, el, row, text};
use rune_kit::Kit;

use super::master::{self, Item, Master};
use crate::Window;
use crate::state::{Action, BucketChange, Document, Edit};
use crate::theme::{Theme, space};
use crate::views::widgets::{Code, editor, format_json, input, lens};

fn change(change: BucketChange) -> Action {
    Action::Edit(Edit::Bucket(change))
}

fn fields(window: &Window, theme: &Theme) -> (El, El) {
    let k = &theme.kit;
    let name = input(
        &window.form.bucket.name,
        |window: &mut Window| Some(&mut window.form.bucket.name),
        |window: &mut Window, text, tx| window.dispatch(change(BucketChange::Name(text)), tx),
    )
    .label("Data Bucket name")
    .placeholder("Name")
    .width(None)
    .build(k)
    .key("bucket-name");
    let documentation = input(
        &window.form.bucket.documentation,
        |window: &mut Window| Some(&mut window.form.bucket.documentation),
        |window: &mut Window, text, tx| {
            window.dispatch(change(BucketChange::Documentation(text)), tx);
        },
    )
    .label("Documentation")
    .placeholder("Documentation")
    .width(None)
    .build(k)
    .key("bucket-documentation");
    (name, documentation)
}

/// How a Template reads the Data Bucket with `id`.
fn usage(id: &str, k: &Kit) -> El {
    let words = format!(
        "Templates read it with {{{{data '{id}'}}}}, or {{{{dataRaw '{id}'}}}} inside another Helper."
    );
    text(words)
        .key("bucket-use")
        .font(k.ty.small)
        .color(k.c.text_muted)
        .wrap()
        .w_full()
        .selectable(true)
}

fn detail(
    window: &Window,
    document: &Document,
    bucket: &DataBucket,
    room: Option<[f32; 2]>,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let buckets = &document.environment.data;
    let index = buckets.iter().position(|b| b.uuid == bucket.uuid);
    let place = (bucket.uuid.as_str(), index.unwrap_or(0), buckets.len());
    let edits = (
        (|down| Edit::Bucket(BucketChange::Step(down))) as fn(bool) -> Edit,
        Edit::Bucket(BucketChange::Duplicate),
        Edit::DeleteBucket,
    );
    let actions = master::actions(window, "Data Bucket", place, edits, theme);
    let (name, documentation) = fields(window, theme);
    let top = row()
        .w_full()
        .gap(space::TIGHT)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(name))
        .children(actions);
    let id = text(format!("ID {}", bucket.id))
        .key("bucket-id")
        .font(k.ty.mono)
        .color(k.c.text_muted)
        .selectable(true);
    let value = lens(|window: &mut Window| Some(&mut window.form.bucket.value));
    let format = format_json(
        "format-bucket",
        value,
        |text| change(BucketChange::Value(text)),
        k,
    );
    let bar = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(id)
        .child(el().grow(1.0))
        .child(format);
    let code = Code {
        key: "bucket-value",
        label: "Data Bucket value",
        edit: &window.form.bucket.value,
        language: "json",
        change: |text| change(BucketChange::Value(text)),
        room,
    };
    col()
        .key("bucket")
        .w_full()
        .h_full()
        .px(space::EDGE)
        .py(space::FIELD)
        .gap(space::NEAR)
        .child(top)
        .child(documentation)
        .child(bar)
        .child(usage(&bucket.id, k))
        .child(editor(&code, value, k))
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    room: Option<[f32; 2]>,
    theme: &Theme,
) -> El {
    let items = document.environment.data.iter().map(|bucket| Item {
        uuid: &bucket.uuid,
        name: &bucket.name,
        detail: format!("ID {}", bucket.id),
    });
    let master = Master {
        key: "buckets",
        title: "Data Buckets",
        one: "Data Bucket",
        items: items.collect(),
        selected: document.bucket.as_deref(),
        select: Action::SelectBucket,
        add: || change(BucketChange::Add),
    };
    let detail = document
        .selected_bucket()
        .map(|bucket| detail(window, document, bucket, room, theme));
    let empty = "A Data Bucket holds data that Responses, Templates and CRUD Routes can use.";
    master::view(&master, detail, empty, theme)
}
