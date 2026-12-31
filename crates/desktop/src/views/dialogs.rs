//! What lies over the window: questions before edits are lost, the whole list of repairs and the
//! notice that undoes a deletion.

use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, Toast, ToastRegion};

use crate::Window;
use crate::state::{Action, OpenEnvironment};
use crate::theme::Theme;
use crate::views::routes::method_label;
use crate::views::{commands, send};

/// Two choices at the foot of a dialog; the first is the safe one and has the focus.
fn choices(
    keep: (&str, impl Fn(&mut Window, &mut rune::Tx) + 'static),
    drop: (&str, impl Fn(&mut Window, &mut rune::Tx) + 'static),
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    row()
        .w_full()
        .gap(8.0)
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

fn names<'a>(environments: impl Iterator<Item = &'a OpenEnvironment>) -> String {
    let names: Vec<String> = environments.map(OpenEnvironment::name).collect();
    names.join(", ")
}

fn cancel_quit(window: &mut Window, tx: &mut rune::Tx) {
    window.dispatch(Action::CancelQuit, tx);
    tx.cancel_quit();
}

/// Asked when quitting and a file cannot be written.
fn quitting(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let workspace = &window.workspace;
    let open = workspace.quitting && workspace.unsaved().any(|e| e.save.problem.is_some());
    let words = format!(
        "These Environments have changes that are not saved: {}.",
        names(workspace.unsaved())
    );
    let leave = |window: &mut Window, tx: &mut rune::Tx| {
        window.dispatch(Action::QuitWithoutSaving, tx);
    };
    Dialog::new("quit", "Quit without saving?")
        .description(words)
        .width(420.0)
        .fit()
        .body_padded(true)
        .open(open)
        .on_close_tx(cancel_quit)
        .child(choices(
            ("Cancel", cancel_quit),
            ("Quit without saving", leave),
            theme,
        ))
        .build(&theme.dialog(), layer);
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
    let words = format!("The changes of {} could not be saved.", environment.name());
    Dialog::new("close", "Close without saving?")
        .description(words)
        .width(420.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close_tx(send(move || Action::KeepOpen(id)))
        .child(choices(
            ("Keep open", send(move || Action::KeepOpen(id))),
            ("Close without saving", send(move || Action::Discard(id))),
            theme,
        ))
        .build(&theme.dialog(), layer);
}

fn repairs(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let environment = window.workspace.selected_environment();
    let repairs = environment.map_or(&[][..], |e| &e.repairs);
    let k = &theme.kit;
    let lines = repairs.iter().map(|line| {
        text(line.clone())
            .font(k.ty.small)
            .color(k.c.text_base)
            .wrap()
            .selectable(true)
            .w_full()
    });
    Dialog::new("repairs-all", "Replaced on open")
        .width(560.0)
        .fit()
        .body_padded(true)
        .open(window.repairs_open && !repairs.is_empty())
        .on_close(|window: &mut Window| window.repairs_open = false)
        .child(
            col()
                .key("all-repairs")
                .w_full()
                .max_h(360.0)
                .gap(4.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(lines),
        )
        .build(&theme.dialog(), layer);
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
        Button::new(environment.name())
            .variant(ButtonVariant::Neutral)
            .on_press(move |window: &mut Window, tx: &mut rune::Tx| {
                window.duplicating = false;
                window.dispatch(Action::CopyRoute(id), tx);
            })
            .build(k)
            .key(format!("duplicate-to-{id:?}"))
    });
    Dialog::new("duplicate-to", "Duplicate Route to Environment")
        .description(words)
        .width(420.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.duplicating = false)
        .child(
            col()
                .key("targets")
                .w_full()
                .max_h(320.0)
                .gap(6.0)
                // Room for the edges and focus rings, which the scrolling would cut off.
                .px(3.0)
                .py(3.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(targets),
        )
        .build(&theme.dialog(), layer);
}

fn note(window: &Window, k: &Kit) -> Option<El> {
    let note = window.workspace.note.as_ref()?;
    let toast = Toast::new(format!("note-{}", note.number), note.words.clone())
        .closable()
        .on_close(|window: &mut Window| window.workspace.note = None);
    Some(toast.build(k))
}

fn toasts(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let k = &theme.kit;
    let shown = [note(window, k), undo(window, theme)];
    let mut shown = shown.into_iter().flatten().peekable();
    if shown.peek().is_some() {
        let region = shown.fold(ToastRegion::new(), ToastRegion::toast);
        layer.push(region.build(k));
    }
}

fn undo(window: &Window, theme: &Theme) -> Option<El> {
    let undo = window.workspace.undo.as_ref()?;
    let k = &theme.kit;
    let toast = Toast::new(format!("undo-{}", undo.number), undo.words.clone());
    let toast = match &undo.note {
        Some(note) => toast.description(note.clone()),
        None => toast,
    };
    let toast = toast
        .closable()
        .on_close(|window: &mut Window| {
            // Nothing follows from it.
            window.workspace.apply(Action::DismissUndo);
        })
        .action(k, "Undo", true, |window: &mut Window, tx| {
            window.dispatch(Action::Undo, tx);
        })
        .build(k);
    Some(toast)
}

pub(super) fn views(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    toasts(window, theme, layer);
    repairs(window, theme, layer);
    duplicate_to(window, theme, layer);
    closing(window, theme, layer);
    quitting(window, theme, layer);
}
