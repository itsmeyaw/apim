//! Setup: what an Environment has besides its Routes. Its pages are picked in the list on the left.

use rune::{El, col, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use crate::state::{Action, Document, View};
use crate::theme::{Theme, size, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::lucide;
use crate::views::{ROW_PADDING, group, marked, scrolling, send};
use crate::{Tx, Window};

fn line(
    key: String,
    name: &str,
    selected: bool,
    action: impl Fn() -> Action + 'static,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let words = text(name.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .truncate()
        .help_when_truncated(name.to_owned());
    let row = col()
        .key(key)
        .label(name.to_owned())
        .w_full()
        .h(size::CONTROL)
        .px(ROW_PADDING)
        .justify_center()
        .focusable(true)
        .press_on_return()
        .on_press(send(action))
        .role("listitem")
        .child(words);
    marked(row, selected, theme)
}

fn add(key: &str, name: &str, command: Command, theme: &Theme) -> El {
    IconButton::new(&lucide::PLUS)
        .control_size(ControlSize::Small)
        .variant(IconButtonVariant::GhostMuted)
        .help(name.to_owned())
        .on_press(move |window: &mut Window, tx: &mut Tx| commands::run(window, command, tx))
        .build(&theme.kit)
        .key(key.to_owned())
}

/// The pages: what there is one of, then each Data Bucket and each Callback.
pub(super) fn list(shown: View, document: &Document, theme: &Theme) -> El {
    let pages = [View::Settings, View::Headers, View::Proxy].map(|page| {
        let key = format!("page-{}", page.title());
        let show = move || Action::Show(page);
        line(key, page.title(), shown == page, show, theme)
    });
    let buckets = document.environment.data.iter().map(|bucket| {
        let uuid = bucket.uuid.clone();
        let selected = shown == View::Data && document.bucket.as_ref() == Some(&uuid);
        let key = format!("buckets-{uuid}");
        let show = move || Action::SelectBucket(uuid.clone());
        line(key, &bucket.name, selected, show, theme)
    });
    let callbacks = document.environment.callbacks.iter().map(|callback| {
        let uuid = callback.uuid.clone();
        let selected = shown == View::Callbacks && document.callback.as_ref() == Some(&uuid);
        let key = format!("callbacks-{uuid}");
        let show = move || Action::SelectCallback(uuid.clone());
        line(key, &callback.name, selected, show, theme)
    });
    let bucket = add(
        "add-buckets",
        "Add a Data Bucket",
        Command::AddDataBucket,
        theme,
    );
    let callback = add(
        "add-callbacks",
        "Add a Callback",
        Command::AddCallback,
        theme,
    );
    let part = |rows: Vec<El>| col().w_full().gap(space::TIGHT).children(rows);
    let list = col()
        .key("setup-list")
        .role("list")
        .label("Setup")
        .w_full()
        .h_full()
        .px(space::EDGE - ROW_PADDING)
        .py(space::NEAR)
        .gap(space::APART)
        .child(part(pages.into()))
        .child(part(
            std::iter::once(group("Data Buckets", bucket, theme))
                .chain(buckets)
                .collect(),
        ))
        .child(part(
            std::iter::once(group("Callbacks", callback, theme))
                .chain(callbacks)
                .collect(),
        ));
    scrolling(list, &theme.kit)
}
