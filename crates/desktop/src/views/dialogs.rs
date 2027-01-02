//! What lies over the window: questions before edits are lost, the whole lists of notices and the
//! notice that undoes a deletion.

use rune::{El, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, ToastRegion,
    headless,
};

use crate::motion;
use crate::state::{Action, Dismiss, MAX_PROBLEMS, OpenEnvironment, SaveAction, Told};
use crate::theme::{Theme, size, space};
use crate::views::notices::{problems, unrepeated};
use crate::views::routes::method_label;
use crate::views::widgets::{NARROW, WIDER, dialog, lucide, pressable, question};
use crate::views::{commands, logs, muted, read, scrolling_rows, scrolling_within, send};
use crate::{Listing, Window};

/// Two choices at the foot of a dialog; the first is the safe one and has the focus.
fn choices(
    keep: (&str, impl Fn(&mut Window, &mut rune::Tx) + 'static),
    drop: (&str, impl Fn(&mut Window, &mut rune::Tx) + 'static),
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    row()
        .w_full()
        .gap(space::NEAR)
        .justify_end()
        .child(
            Button::new(keep.0)
                .variant(ButtonVariant::Neutral)
                .on_press(keep.1)
                .build(k)
                .autofocus()
                .key("dialog-keep"),
        )
        .child(
            Button::new(drop.0)
                .variant(ButtonVariant::Danger)
                .on_press(drop.1)
                .build(k)
                .key("dialog-drop"),
        )
}

/// The names of the first few `environments`, and how many more there are.
pub(super) fn names<'a>(environments: impl Iterator<Item = &'a OpenEnvironment>) -> String {
    const MOST: usize = 5;
    let mut names: Vec<String> = environments.map(OpenEnvironment::name).collect();
    let more = names.len().saturating_sub(MOST);
    names.truncate(MOST);
    let first = names.join(", ");
    match more {
        0 => first,
        _ => format!("{first} and {more} more"),
    }
}

fn cancel_quit(window: &mut Window, tx: &mut rune::Tx) {
    window.dispatch(Action::Save(SaveAction::CancelQuit), tx);
    tx.cancel_quit();
}

/// Asked when quitting and a file cannot be written.
fn quitting(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let workspace = &window.workspace;
    let open = workspace.quitting && workspace.unsaved().any(|e| e.save.problem.is_some());
    let words = format!(
        "These Environments have unsaved changes: {}.",
        names(workspace.unsaved())
    );
    let leave = |window: &mut Window, tx: &mut rune::Tx| {
        window.dispatch(Action::Save(SaveAction::QuitWithoutSaving), tx);
    };
    let dialog = Dialog::new("quit", "Quit without saving?")
        .description(words)
        .open(open)
        .on_close_tx(cancel_quit)
        .footer(choices(
            ("Cancel", cancel_quit),
            ("Quit without saving", leave),
            theme,
        ));
    question(dialog, theme, layer);
}

/// Asked when an Environment is closed and its file cannot be written.
fn closing(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let blocked = window
        .workspace
        .environments
        .iter()
        .find(|e| e.closing && e.save.problem.is_some());
    let Some(environment) = blocked else {
        return;
    };
    let id = environment.id;
    let words = format!("The changes to {} could not be saved.", environment.name());
    let dialog = Dialog::new("close", "Close without saving?")
        .description(words)
        .open(true)
        .on_close_tx(send(move || Action::Save(SaveAction::KeepOpen(id))))
        .footer(choices(
            (
                "Keep open",
                send(move || Action::Save(SaveAction::KeepOpen(id))),
            ),
            (
                "Close without saving",
                send(move || Action::Save(SaveAction::Discard(id))),
            ),
            theme,
        ));
    question(dialog, theme, layer);
}

/// The list that is open, if there is still something in it and its Environment is selected.
pub(crate) fn listed(window: &Window) -> Option<(&'static str, Vec<Told>)> {
    let selected = window.workspace.selected_environment();
    let of = |id| selected.filter(|environment| environment.id == id);
    let (title, all) = match window.listing? {
        Listing::Messages => {
            let told = unrepeated(&window.workspace.messages).into_iter();
            let told = told.map(|words| Told {
                words: words.clone(),
                full: words.clone(),
            });
            ("Messages", told.collect())
        }
        Listing::Repairs(id) => ("Values replaced on open", of(id)?.repairs.clone()),
        Listing::Problems(id) => {
            let problems = problems(window, of(id)?);
            let newest_first = problems.into_iter().rev();
            let told = newest_first.map(|full| Told::problem(full)).collect();
            ("Problems of the Mock Server", told)
        }
    };
    (!all.is_empty()).then_some((title, all))
}

/// A message, and under it all that it says, if that is more.
fn told(told: Told, theme: &Theme) -> El {
    let k = &theme.kit;
    let line = |words: String, color| text(words).color(color).wrap().selectable(true).w_full();
    let more = told.full != told.words;
    col()
        .w_full()
        .child(line(told.words, k.c.text_base).font(k.ty.ui))
        .children(more.then(|| line(told.full, k.c.text_muted).font(k.ty.caption())))
}

fn listing(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some((title, all)) = listed(window) else {
        return;
    };
    let full = matches!(window.listing, Some(Listing::Problems(_))) && all.len() >= MAX_PROBLEMS;
    let only = full.then(|| {
        let words = format!("Only the newest {MAX_PROBLEMS} are kept.");
        muted(words, theme).font(theme.kit.ty.caption()).key("kept")
    });
    // The newest comes first, and the others keep their keys.
    let keys = (0..all.len()).rev();
    let lines = all.into_iter().zip(keys);
    let lines = lines.map(|(one, key)| told(one, theme).key(format!("told-{key}")));
    let list = col()
        .key("listed")
        .max_h(360.0)
        .gap(space::NEAR)
        .children(lines)
        .children(only);
    let all = Dialog::new("listing", title)
        .width(WIDER)
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.listing = None)
        .child(scrolling_within(read(list, title, &theme.kit), &theme.kit));
    dialog(all, theme, layer);
}

/// Which Environment the selected Route is to be copied into.
fn duplicate_to(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    if !window.duplicating {
        return;
    }
    let k = &theme.kit;
    let route = window.workspace.document().and_then(|d| d.selected_route());
    let words = route.map_or_else(String::new, |route| {
        format!(
            "Copy {} /{} into which Environment?",
            method_label(route),
            route.endpoint
        )
    });
    let targets = commands::targets(&window.workspace).map(|environment| {
        let id = environment.id;
        let name = text(environment.name())
            .font(k.ty.ui)
            .color(k.c.text_base)
            .truncate()
            .help_when_truncated(environment.name());
        let target = row()
            .key(format!("duplicate-to-{id:?}"))
            .role("button")
            .label(environment.name())
            .w_full()
            .h(size::CONTROL)
            .items_center()
            .focusable(true)
            .press_on_return()
            .on_press(move |window: &mut Window, tx: &mut rune::Tx| {
                window.duplicating = false;
                window.dispatch(Action::CopyRoute(id), tx);
            })
            .child(name.a11y_hidden());
        pressable(target, k)
    });
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Neutral)
        .on_press(|window: &mut Window| window.duplicating = false)
        .build(k)
        .autofocus()
        .key("dialog-keep");
    let duplicate = Dialog::new("duplicate-to", "Duplicate Route to Environment")
        .description(words)
        .width(NARROW)
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.duplicating = false)
        .child(scrolling_rows(
            col().key("targets").max_h(320.0).children(targets),
            k,
        ))
        .footer(row().w_full().justify_end().child(cancel));
    dialog(duplicate, theme, layer);
}

/// The most that a notice in the corner takes of the width.
const TOAST: f32 = 420.0;

/// A notice in the corner with what can be done about it, which `close` takes away.
fn toast(
    key: String,
    (words, about): (&str, Option<&String>),
    action: Option<El>,
    close: fn(&mut Window),
    k: &Kit,
) -> El {
    let close = IconButton::new(&lucide::X)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .help("Dismiss")
        .on_press(close)
        .build(k)
        .key("close");
    let title = text(words.to_owned()).font(k.ty.ui).color(k.c.text_base);
    let about_ = about.map(|about| {
        let about = text(about.clone()).font(k.ty.caption());
        about.color(k.c.text_muted).wrap()
    });
    // The notice has both as its name and description.
    let said = col()
        .shrink()
        .min_w(0.0)
        .child(title.wrap())
        .children(about_)
        .a11y_hidden();
    let notice = row()
        .max_w(TOAST)
        .py(space::NEAR)
        .pl(space::FIELD)
        .pr(space::NEAR)
        .gap(space::APART)
        .items_center()
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .child(said)
        .children(action)
        .child(close);
    let toast = headless::Toast::new(key)
        .content(k.elevate(notice, &k.elevation.floating))
        .label(words)
        .description(about.cloned().unwrap_or_default());
    motion::toast(toast.build())
}

fn note(window: &Window, k: &Kit) -> Option<El> {
    let note = window.workspace.note.as_ref()?;
    let key = format!("note-{}", note.number);
    let close = |window: &mut Window| window.workspace.note = None;
    Some(toast(key, (&note.words, None), None, close, k))
}

fn undo(window: &Window, k: &Kit) -> Option<El> {
    let undo = window.workspace.undo.as_ref()?;
    let key = format!("undo-{}", undo.number);
    let back = Button::new("Undo")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(send(|| Action::Undo))
        .build(k)
        .key("undo");
    let close = |window: &mut Window| {
        // Nothing follows from it.
        window.workspace.apply(Action::Dismiss(Dismiss::Undo));
    };
    let about = undo.note.as_ref();
    Some(toast(key, (&undo.words, about), Some(back), close, k))
}

fn toasts(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let k = &theme.kit;
    let shown = [note(window, k), undo(window, k)];
    let mut shown = shown.into_iter().flatten().peekable();
    if shown.peek().is_some() {
        // In the corner of the panel, which has its own distance from the window.
        let inset = Some(space::NEAR + space::APART);
        let region = ToastRegion::new().pin(None, None, inset, inset);
        let region = shown.fold(region, ToastRegion::toast);
        layer.push(region.build(k));
    }
}

/// Asked before secrets go into a file.
fn exporting(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let export = window.confirm_export.as_ref();
    let what = export.map_or_else(String::new, |export| {
        let count = export.transactions.len();
        let requests = match count {
            1 => "1 request".to_owned(),
            _ => format!("all {count} requests"),
        };
        let hidden = if export.filtered {
            ", including any the filter hides"
        } else {
            ""
        };
        let left = match export.sockets {
            0 => String::new(),
            1 => " 1 WebSocket connection is left out.".to_owned(),
            count => format!(" {count} WebSocket connections are left out."),
        };
        format!("This exports {requests}{hidden}.{left}")
    });
    let words = format!(
        "{what} The file contains tokens, cookies, query strings and bodies as they were sent. \
         Anyone who has the file can use them."
    );
    let cancel = |window: &mut Window, _: &mut rune::Tx| window.confirm_export = None;
    let go = |window: &mut Window, tx: &mut rune::Tx| {
        if let Some(export) = window.confirm_export.take() {
            logs::choose_har(export, tx);
        }
    };
    let dialog = Dialog::new("export-sensitive", "Export with sensitive data?")
        .description(words)
        .open(export.is_some())
        .on_close_tx(cancel)
        .footer(choices(
            ("Cancel", cancel),
            ("Export with sensitive data", go),
            theme,
        ));
    question(dialog, theme, layer);
}

pub(super) fn views(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    toasts(window, theme, layer);
    listing(window, theme, layer);
    duplicate_to(window, theme, layer);
    closing(window, theme, layer);
    quitting(window, theme, layer);
    exporting(window, theme, layer);
}
