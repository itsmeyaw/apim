//! Getting Environments into the app and out of it: the menu of the Environment column, the
//! question whether to copy Mockoon's, and the screen shown while nothing is open.

use std::path::{Path, PathBuf};

use mockaw_core::openapi::Format;
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, CheckboxColors, Dialog, MenuItem, context_menu};

use crate::Window;
use crate::state::{Action, Candidate, DiskAction, EnvironmentId, LibraryAction, Offer};
use crate::theme::{Theme, space};
use crate::views::{centered, environments, hint, muted, openapi, preferences, send, title};

fn library(
    action: impl Fn() -> LibraryAction + 'static,
) -> impl Fn(&mut Window, &mut Tx) + 'static {
    send(move || Action::Library(action()))
}

pub(super) fn dialog_failed(window: &mut Window, error: &dyn std::fmt::Display, tx: &mut Tx) {
    let message = format!("Cannot show the file dialog: {error}.");
    window.dispatch(Action::Failed(message), tx);
}

/// How Rune refuses a file dialog while one is open.
const DIALOG_IS_OPEN: &str = "a file dialog is already open";

/// Asks where to write a file, then sends what `chosen` makes of the answer.
pub(super) fn save_to(
    tx: &mut Tx,
    title: &str,
    directory: Option<PathBuf>,
    file_name: String,
    chosen: impl FnOnce(PathBuf) -> Action + 'static,
) {
    let options = FileDialogOptions {
        title: title.into(),
        directory,
        file_name: Some(file_name),
        ..FileDialogOptions::default()
    };
    tx.save_file(options, |window: &mut Window, answer, tx| match answer {
        Ok(Some(path)) => window.dispatch(chosen(path), tx),
        Ok(None) => {}
        Err(error) => dialog_failed(window, &error, tx),
    });
}

/// The folder and the name without its extension of an open Environment's file.
fn file_of(window: &Window, id: EnvironmentId) -> Option<(Option<PathBuf>, String)> {
    let path = &window.workspace.environment(id)?.path;
    let folder = path.parent().map(Path::to_path_buf);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    Some((folder, stem.into_owned()))
}

/// Asks for a new file for a copy of an Environment, in the folder of the original.
pub(super) fn choose_copy(window: &mut Window, id: EnvironmentId, keep_mine: bool, tx: &mut Tx) {
    let Some((folder, stem)) = file_of(window, id) else {
        return;
    };
    let name = format!("{stem}-{}.json", if keep_mine { "mine" } else { "copy" });
    save_to(tx, "Save a Copy", folder, name, move |path| {
        if keep_mine {
            Action::Disk(id, DiskAction::SaveCopy(path))
        } else {
            Action::Library(LibraryAction::Duplicate(id, path))
        }
    });
}

pub(super) fn choose_export(window: &mut Window, format: Format, tx: &mut Tx) {
    let Some(id) = window.workspace.selected else {
        return;
    };
    let Some((folder, stem)) = file_of(window, id) else {
        return;
    };
    let extension = match format {
        Format::Json | Format::PrettyJson => "openapi.json",
        Format::Yaml => "openapi.yaml",
    };
    let name = format!("{stem}.{extension}");
    save_to(tx, "Export as OpenAPI", folder, name, move |path| {
        Action::Library(LibraryAction::Export(id, path, format))
    });
}

pub(super) fn choose_specification(_: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import an OpenAPI Specification".into(),
        ..FileDialogOptions::default()
    }
    .filter("OpenAPI", &["json", "yaml", "yml"]);
    tx.open_file(options, |window: &mut Window, answer, tx| match answer {
        Ok(Some(specification)) => import(window, specification, tx),
        Ok(None) => {}
        Err(error) => dialog_failed(window, &error, tx),
    });
}

/// Imports a specification, after those that are waiting.
pub(crate) fn import(window: &mut Window, specification: PathBuf, tx: &mut Tx) {
    if window.specifications.contains(&specification) {
        return;
    }
    window.specifications.push_back(specification);
    if window.specifications.len() == 1 {
        ask_destination(window, tx);
    }
}

/// Asks where to save the Environment made from the first specification that waits.
pub(crate) fn ask_destination(window: &mut Window, tx: &mut Tx) {
    let Some(specification) = window.specifications.front() else {
        return;
    };
    let stem = specification.file_stem().unwrap_or_default();
    let options = FileDialogOptions {
        title: "Save the New Environment".into(),
        directory: window.workspace.storage_folder(),
        file_name: Some(format!("{}.json", stem.to_string_lossy())),
        ..FileDialogOptions::default()
    };
    tx.save_file(options, |window: &mut Window, answer, tx| {
        if matches!(&answer, Err(error) if error.0 == DIALOG_IS_OPEN) {
            let waiting = window.specifications.front().cloned();
            if waiting != window.told_waiting {
                let name = waiting.as_deref().and_then(Path::file_name);
                let name = name.unwrap_or_default().to_string_lossy();
                let words = format!("{name} waits until the open file dialog is closed");
                window.told_waiting = waiting;
                window.dispatch(Action::Library(LibraryAction::Tell(words)), tx);
            }
            window.dispatch(Action::Library(LibraryAction::AskLater), tx);
            return;
        }
        window.told_waiting = None;
        let specification = window.specifications.pop_front();
        match answer {
            Ok(into) => {
                if let Some((specification, into)) = specification.zip(into) {
                    let specification = specification.display().to_string();
                    let action = LibraryAction::Import {
                        specification,
                        into,
                    };
                    window.dispatch(Action::Library(action), tx);
                }
            }
            Err(error) => dialog_failed(window, &error, tx),
        }
        ask_destination(window, tx);
    });
}

/// The menu at `window.files_menu`, opened by `trigger`.
pub(super) fn menu(window: &Window, trigger: El, theme: &Theme, layer: &mut Vec<El>) -> El {
    let open = window.workspace.document().and(window.workspace.selected);
    let none_open = open.is_none();
    let item = |label: &str, run: fn(&mut Window, &mut Tx)| {
        MenuItem::new(label).on_select_tx(move |window: &mut Window, tx: &mut Tx| {
            window.files_menu = None;
            run(window, tx);
        })
    };
    let mut built = context_menu("files-menu", trigger, window.files_menu)
        .item(item("Copy from Mockoon…", |window, tx| {
            let find = Action::Library(LibraryAction::FindMockoon(None));
            window.dispatch(find, tx);
        }))
        .item(item("Import OpenAPI…", choose_specification))
        .item(item("Import OpenAPI from a URL…", |window, tx| {
            openapi::ask(window, None, tx);
        }))
        .item(
            item("Reimport OpenAPI…", |window, tx| {
                if let Some(id) = window.workspace.selected {
                    openapi::ask(window, Some(id), tx);
                }
            })
            .disabled(none_open),
        )
        .item(item("Add the example", |window, tx| {
            window.dispatch(Action::Library(LibraryAction::Example), tx);
        }))
        .separator()
        .item(
            item("Duplicate Environment…", |window, tx| {
                if let Some(id) = window.workspace.selected {
                    choose_copy(window, id, false, tx);
                }
            })
            .disabled(none_open),
        )
        .item(
            item("Export as OpenAPI (JSON)…", |window, tx| {
                choose_export(window, Format::PrettyJson, tx);
            })
            .disabled(none_open),
        )
        .item(
            item("Export as OpenAPI (YAML)…", |window, tx| {
                choose_export(window, Format::Yaml, tx);
            })
            .disabled(none_open),
        )
        .separator()
        .item(item("Settings…", |window, _| preferences::open(window)));
    built = built.on_close(|window: &mut Window| window.files_menu = None);
    built.build(&theme.kit, layer)
}

fn choose_mockoon_folder(_: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Mockoon's Data Folder".into(),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, |window: &mut Window, answer, tx| match answer {
        Ok(Some(folder)) => {
            let find = Action::Library(LibraryAction::FindMockoon(Some(folder)));
            window.dispatch(find, tx);
        }
        Ok(None) => {}
        Err(error) => dialog_failed(window, &error, tx),
    });
}

fn candidate(index: usize, candidate: &Candidate, theme: &Theme) -> El {
    let k = &theme.kit;
    let detail = match &candidate.problem {
        Some(problem) => format!("Cannot be copied: {problem}"),
        None => candidate.source.display().to_string(),
    };
    let name = text(candidate.name.clone())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap();
    // Centres the box on the name, as switches are on theirs.
    let above = (k.ty.ui.line_height - CheckboxColors::kit(k).size) / 2.0;
    let words = col()
        .mt(-above)
        .gap(2.0)
        .child(name)
        .child(hint(&detail, theme));
    Checkbox::new(candidate.chosen)
        .label(candidate.name.clone())
        .description(detail)
        .content(words)
        .gap(space::NEAR)
        .disabled(candidate.problem.is_some())
        .on_toggle_tx(library(move || LibraryAction::Choose(index)))
        .build(k)
        .items_start()
        .pt(above)
        .key(format!("candidate-{index}"))
}

/// The question whether to copy Mockoon's Environments.
pub(super) fn offer(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some(Offer {
        searching,
        candidates,
    }) = &window.workspace.offer
    else {
        return;
    };
    let chosen = candidates.iter().filter(|c| c.chosen).count();
    let words = if *searching {
        "Looking for Mockoon…"
    } else if candidates.is_empty() {
        "No Mockoon Environments found. If Mockoon keeps its data in another folder, as the \
         portable version does, choose that folder."
    } else {
        "Mockaw copies the Environments you pick into its own folder. Mockoon's files stay as they \
         are, and later changes are not shared."
    };
    let list = col()
        .key("candidates")
        .w_full()
        .max_h(280.0)
        .gap(space::FIELD)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(
            candidates
                .iter()
                .enumerate()
                .map(|(index, c)| candidate(index, c, theme)),
        );
    let footer = offer_footer(chosen, theme);
    Dialog::new("mockoon", "Copy from Mockoon")
        .description(words)
        .width(560.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close_tx(library(|| LibraryAction::DismissOffer))
        .child(list)
        .footer(footer)
        .build(&theme.dialog(), layer);
}

fn offer_footer(chosen: usize, theme: &Theme) -> El {
    let k = &theme.kit;
    let copy = match chosen {
        1 => "Copy 1 Environment".to_owned(),
        count => format!("Copy {count} Environments"),
    };
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(
            Button::new("Choose folder…")
                .variant(ButtonVariant::Neutral)
                .help("Choose Mockoon's data folder")
                .on_press(choose_mockoon_folder)
                .build(k)
                .key("mockoon-folder"),
        )
        .child(col().grow(1.0))
        .child(
            Button::new("Not now")
                .variant(ButtonVariant::Neutral)
                .on_press(library(|| LibraryAction::DismissOffer))
                .build(k)
                .autofocus()
                .key("offer-dismiss"),
        )
        .child(
            Button::new(copy)
                .variant(ButtonVariant::Contrast)
                .disabled(chosen == 0)
                .on_press(library(|| LibraryAction::CopyChosen))
                .build(k)
                .key("offer-copy"),
        )
}

/// The first screen, and the screen after the last Environment was closed.
pub(super) fn welcome(theme: &Theme) -> El {
    let k = &theme.kit;
    let button = |label: &str, key: &str, variant, run: fn(&mut Window, &mut Tx)| {
        Button::new(label)
            .variant(variant)
            .on_press(run)
            .build(k)
            .w(200.0)
            .key(key)
    };
    let buttons = col()
        .gap(space::NEAR)
        .items_center()
        .child(button(
            "New Environment…",
            "new-first",
            ButtonVariant::Contrast,
            environments::choose_new_file,
        ))
        .child(button(
            "Open a file…",
            "open-first",
            ButtonVariant::Neutral,
            environments::choose_files,
        ))
        .child(button(
            "Try the example",
            "example-first",
            ButtonVariant::Neutral,
            |window, tx| window.dispatch(Action::Library(LibraryAction::Example), tx),
        ))
        .child(button(
            "Copy from Mockoon…",
            "mockoon-first",
            ButtonVariant::Ghost,
            |window, tx| {
                let find = Action::Library(LibraryAction::FindMockoon(None));
                window.dispatch(find, tx);
            },
        ));
    centered()
        .key("nothing-open")
        .child(title("No Environment is open", theme))
        .child(muted(
            "An Environment is one mock API with its Routes and Responses.",
            theme,
        ))
        .child(buttons.py(space::NEAR))
        .child(muted(
            "You can also drop files on this window: Environment Files and OpenAPI specifications.",
            theme,
        ))
}
