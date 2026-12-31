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

/// Whether `data` with the Data Bucket's id finds it: it takes the first whose id that is or
/// whose name holds it.
fn found_by_its_id(buckets: &[DataBucket], bucket: &DataBucket) -> bool {
    let wanted = bucket.id.to_lowercase();
    let first = buckets
        .iter()
        .find(|other| other.id == bucket.id || other.name.to_lowercase().contains(&wanted));
    let writable = !wanted.is_empty() && !wanted.contains('\'');
    writable && first.is_some_and(|first| first.uuid == bucket.uuid)
}

/// How a Template of a Response reads the Data Bucket with `id`.
fn usage(id: &str, k: &Kit) -> El {
    let words = format!(
        "A Response Template reads it with {{{{data '{id}'}}}}, or (dataRaw '{id}') inside another \
         Helper."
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
        &window.form.bucket.value.text,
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
        .children(found_by_its_id(&document.environment.data, bucket).then(|| usage(&bucket.id, k)))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(uuid: &str, id: &str, name: &str) -> DataBucket {
        let mut bucket = DataBucket::new();
        (bucket.uuid, bucket.id, bucket.name) = (uuid.into(), id.into(), name.into());
        bucket
    }

    // server/src/template/helpers/state.rs `named`: the id, or part of the name in any case, and
    // `find_bucket` takes the first.
    #[test]
    fn a_data_bucket_is_read_by_its_id_only_if_no_earlier_one_takes_it() {
        let mine = bucket("2", "user", "people");
        let taken = [bucket("1", "aaaa", "All Users"), mine.clone()];
        assert!(!found_by_its_id(&taken, &mine));
        let free = [bucket("1", "aaaa", "orders"), mine.clone()];
        assert!(found_by_its_id(&free, &mine));
        for id in ["", "it's"] {
            let odd = bucket("1", id, "odd");
            assert!(!found_by_its_id(std::slice::from_ref(&odd), &odd), "{id}");
        }
    }
}
