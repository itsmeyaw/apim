//! The Data Buckets: the list, and the name, documentation and value of the selected one.

use mockaw_core::DataBucket;
use rune::{El, col, el, row, text};
use rune_kit::Kit;

use super::setup::thing_header;
use crate::Window;
use crate::state::{Action, BucketChange, Document, Edit, View};
use crate::theme::{Theme, space};
use crate::views::widgets::{Code, copy_icon, documentation, editor, format_json, lens};
use crate::views::{centered, muted};

fn change(change: BucketChange) -> Action {
    Action::Edit(Edit::Bucket(change))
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

/// How a Template of a Response reads `bucket`, or its id if that does not find it.
fn usage(window: &Window, buckets: &[DataBucket], bucket: &DataBucket, k: &Kit) -> El {
    let id = &bucket.id;
    let code = |words: String| {
        text(words)
            .font(k.ty.mono)
            .color(k.c.text_base)
            .selectable(true)
    };
    let label = |words: &str| {
        text(words.to_owned())
            .font(k.ty.small)
            .color(k.c.text_muted)
    };
    let line = row()
        .key("bucket-use")
        .min_w(0.0)
        .gap(space::TIGHT)
        .items_center();
    if !found_by_its_id(buckets, bucket) {
        return line.child(label("ID")).child(code(id.clone()));
    }
    let template = format!("{{{{data '{id}'}}}}");
    let inside = format!("Inside another Helper: (dataRaw '{id}')");
    line.help(inside.clone())
        .description(inside)
        .child(label("In a Template:"))
        .child(code(template.clone()))
        .child(copy_icon(window, "Copy the Template", template, k).key("copy-bucket-use"))
}

fn detail(window: &Window, document: &Document, bucket: &DataBucket, theme: &Theme) -> El {
    let k = &theme.kit;
    let fields = &window.form.bucket;
    let header = thing_header(
        (View::Data, document),
        ("bucket-name", &fields.name),
        |window: &mut Window| Some(&mut window.form.bucket.name),
        |text| change(BucketChange::Name(text)),
        theme,
    );
    let documentation = documentation(
        "bucket-documentation",
        &fields.documentation,
        |window: &mut Window| Some(&mut window.form.bucket.documentation),
        |text| change(BucketChange::Documentation(text)),
        &theme.kit,
    );
    let value = lens(|window: &mut Window| Some(&mut window.form.bucket.value));
    let format = format_json(
        ("format-bucket", "bucket-value"),
        &fields.value.text,
        value,
        |text| change(BucketChange::Value(text)),
        k,
    );
    let bar = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(usage(window, &document.environment.data, bucket, k))
        .child(el().grow(1.0))
        .children(format);
    let code = Code {
        key: "bucket-value",
        label: "Data Bucket value",
        edit: &fields.value,
        language: "json",
        change: |text| change(BucketChange::Value(text)),
    };
    let content = col()
        .w_full()
        .grow(1.0)
        .pt(space::FIELD)
        .gap(space::NEAR)
        .child(bar.px(space::EDGE))
        .child(editor(&code, value, k));
    col()
        .key("bucket")
        .w_full()
        .h_full()
        .child(header)
        .child(
            col()
                .w_full()
                .pl(space::NEAR)
                .pr(space::APART)
                .child(documentation),
        )
        .child(content)
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme) -> El {
    let Some(bucket) = document.selected_bucket() else {
        let empty = "A Data Bucket holds data that Responses, Templates and CRUD Routes can use.";
        return centered().child(muted(empty, theme));
    };
    detail(window, document, bucket, theme)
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
