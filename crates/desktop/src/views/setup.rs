//! Setup: what an Environment has besides its Routes. Its pages are picked in the list on the left.

use mockaw_core::Environment;
use rune::{El, TextEdit, col, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, MenuItem};

use crate::state::{Action, BucketChange, CallbackChange, Document, Edit, View};
use crate::theme::{Theme, size, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::{
    Lens, MenuAt, OpenMenu, at_end, delete_choice, input, lucide, menu, more, quiet,
};
use crate::views::{ROW_PADDING, group, marked, pane_header, pane_title, scrolling, send};
use crate::{Tx, Window};

/// The most points of width for the name of a Data Bucket or a Callback.
const NAME: f32 = 384.0;

/// Above the first row, which so is in line with the title of the page beside it.
const TOP: f32 = (size::HEADER - size::CONTROL) / 2.0;

/// The Data Bucket or the Callback that is shown.
struct Thing<'a> {
    one: &'static str,
    uuid: &'a str,
    name: &'a str,
    /// Its place among the others, and how many there are.
    index: usize,
    count: usize,
    step: fn(bool) -> Edit,
    duplicate: Edit,
    delete: Edit,
}

fn thing(shown: View, document: &Document) -> Option<Thing<'_>> {
    let Environment {
        data, callbacks, ..
    } = &document.environment;
    match shown {
        View::Data => {
            let bucket = document.selected_bucket()?;
            Some(Thing {
                one: "Data Bucket",
                uuid: &bucket.uuid,
                name: &bucket.name,
                index: data.iter().position(|b| b.uuid == bucket.uuid)?,
                count: data.len(),
                step: |down| Edit::Bucket(BucketChange::Step(down)),
                duplicate: Edit::Bucket(BucketChange::Duplicate),
                delete: Edit::DeleteBucket,
            })
        }
        View::Callbacks => {
            let callback = document.selected_callback()?;
            Some(Thing {
                one: "Callback",
                uuid: &callback.uuid,
                name: &callback.name,
                index: callbacks.iter().position(|c| c.uuid == callback.uuid)?,
                count: callbacks.len(),
                step: |down| Edit::Callback(CallbackChange::Step(down)),
                duplicate: Edit::Callback(CallbackChange::Duplicate),
                delete: Edit::DeleteCallback,
            })
        }
        _ => None,
    }
}

/// An item of the menu, which closes it.
fn choice(label: &str, edit: Edit) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |window: &mut Window, tx: &mut Tx| {
        window.setup_menu = None;
        window.dispatch(Action::Edit(edit.clone()), tx);
    })
}

/// The menu at `window.setup_menu`, which is about the thing that is shown.
fn show_menu(
    window: &Window,
    shown: View,
    document: &Document,
    theme: &Theme,
    layer: &mut Vec<El>,
) {
    let (Some(at), Some(thing)) = (&window.setup_menu, thing(shown, document)) else {
        return;
    };
    let step = |label: &str, down: bool| {
        let item = choice(label, (thing.step)(down));
        match at_end(down, thing.index, thing.count) {
            Some(why) => item.aria_disabled(true).help(why),
            None => item,
        }
    };
    let groups = vec![
        vec![choice("Duplicate", thing.duplicate.clone()).icon(&lucide::COPY_PLUS)],
        vec![
            step("Move up", false).icon(&lucide::CHEVRON_UP),
            step("Move down", true).icon(&lucide::CHEVRON_DOWN),
        ],
        vec![delete_choice(
            window,
            format!("delete-{}", thing.uuid),
            |words| choice(words, thing.delete.clone()),
        )],
    ];
    let open = OpenMenu {
        key: "setup-menu",
        label: &format!("{} actions", thing.one),
        at,
        close: |window| window.setup_menu = None,
    };
    menu(open, groups, &theme.kit, layer);
}

/// The header of a page that there is one of.
pub(super) fn page_header(page: View, theme: &Theme) -> El {
    pane_header(pane_title(page.title(), theme), Vec::new())
}

/// The header of a Data Bucket or a Callback: its name, which can be changed in place, and its menu.
pub(super) fn thing_header(
    (shown, document): (View, &Document),
    (key, name): (&str, &TextEdit),
    lens: impl Lens,
    change: fn(String) -> Action,
    theme: &Theme,
) -> El {
    const MENU: &str = "thing-actions";
    let k = &theme.kit;
    let thing = thing(shown, document);
    let (one, called) = thing.map_or(("", ""), |thing| (thing.one, thing.name));
    let style = k.ty.ui_medium.lh(k.ty.ui_compact.line_height);
    let field = input(name, lens, move |window: &mut Window, text, tx| {
        window.dispatch(change(text), tx);
    })
    .label(format!("{one} name"))
    .placeholder("Name")
    .text_style(style)
    .width(None);
    let field = quiet(field, name.text.is_empty(), k).key(key.to_owned());
    // Its words, not its edge, are in line with what is under it.
    let field = col().w_full().max_w(NAME).ml(-space::NEAR).child(field);
    let open = |window: &mut Window, _: &mut Tx| {
        window.setup_menu = Some(MenuAt::Button(MENU.to_owned()));
    };
    let more = more(format!("Actions for the {one} {called}"), open, k).key(MENU);
    pane_header(col().child(field), vec![more])
}

/// What a Data Bucket or a Callback is for, in its own words, under its name.
pub(super) fn documentation(
    key: &str,
    edit: &TextEdit,
    lens: impl Lens,
    change: fn(String) -> Action,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let field = input(edit, lens, move |window: &mut Window, text, tx| {
        window.dispatch(change(text), tx);
    })
    .label("Documentation")
    .placeholder("Documentation")
    .width(None);
    let mut faint = k.clone();
    faint.c.text_base = k.c.text_muted;
    let field = quiet(field, edit.text.is_empty(), &faint).key(key.to_owned());
    col().w_full().px(space::NEAR).child(field)
}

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

/// The [`line`] of a Data Bucket or a Callback. A secondary press shows it and opens its menu.
fn thing_line(
    key: String,
    name: &str,
    selected: bool,
    action: impl Fn() -> Action + Clone + 'static,
    theme: &Theme,
) -> El {
    let select = action.clone();
    line(key, name, selected, action, theme).on_secondary_press(
        move |window: &mut Window, at, tx: &mut Tx| {
            window.dispatch(select(), tx);
            window.setup_menu = Some(MenuAt::Pointer(at));
        },
    )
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
pub(super) fn list(
    window: &Window,
    shown: View,
    document: &Document,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    show_menu(window, shown, document, theme, layer);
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
        thing_line(key, &bucket.name, selected, show, theme)
    });
    let callbacks = document.environment.callbacks.iter().map(|callback| {
        let uuid = callback.uuid.clone();
        let selected = shown == View::Callbacks && document.callback.as_ref() == Some(&uuid);
        let key = format!("callbacks-{uuid}");
        let show = move || Action::SelectCallback(uuid.clone());
        thing_line(key, &callback.name, selected, show, theme)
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
        .pt(TOP)
        .pb(space::NEAR)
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
