//! Getting Environments into the app and out of it: the menu of the Environment column, the
//! question whether to copy Mockoon's, and the screen shown while nothing is open.

use std::path::{Path, PathBuf};

use mockaw_core::openapi::Format;
use mockaw_server::is_url;
use rune::{El, FileDialogOptions, Icon, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, CheckboxColors, Dialog, Kit, MenuItem, glyphs};

use crate::Window;
use crate::state::{
    Action, Candidate, DiskAction, EnvironmentId, ImportStep, LibraryAction, Offer,
};
use crate::theme::{Theme, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::{self, OpenMenu, lucide};
use crate::views::{centered, environments, hint, muted, openapi, send, title};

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
        Ok(Some(specification)) => import(window, specification.display().to_string(), tx),
        Ok(None) => {}
        Err(error) => dialog_failed(window, &error, tx),
    });
}

/// Asks where to save the Environment made from a specification, after those that wait.
pub(super) fn import(window: &mut Window, specification: String, tx: &mut Tx) {
    let step = ImportStep::Ask(specification);
    window.dispatch(Action::Library(LibraryAction::Queue(step)), tx);
}

/// Asks where to save the Environment that `specification`, a path or a URL, describes.
pub(crate) fn ask_destination(window: &mut Window, specification: &str, tx: &mut Tx) {
    let name = if is_url(specification) {
        openapi::file_name(specification)
    } else {
        let stem = Path::new(specification).file_stem().unwrap_or_default();
        format!("{}.json", stem.to_string_lossy())
    };
    let options = FileDialogOptions {
        title: "Save the New Environment".into(),
        directory: window.workspace.storage_folder(),
        file_name: Some(name),
        ..FileDialogOptions::default()
    };
    tx.save_file(options, |window: &mut Window, answer, tx| {
        let step = match answer {
            Err(error) if error.0 == DIALOG_IS_OPEN => ImportStep::Busy,
            Ok(into) => ImportStep::Answered(into),
            Err(error) => {
                dialog_failed(window, &error, tx);
                ImportStep::Answered(None)
            }
        };
        window.dispatch(Action::Library(LibraryAction::Queue(step)), tx);
    });
}

/// The menu of the Environment column, in groups.
const MENU: [&[(&str, &Icon, Command)]; 3] = {
    use Command as C;
    [
        &[
            (
                "Copy from Mockoon…",
                &lucide::FILE_INPUT,
                C::CopyFromMockoon,
            ),
            ("Import OpenAPI…", &lucide::FILE_INPUT, C::ImportOpenApi),
            (
                "Import OpenAPI from a URL…",
                &lucide::LINK,
                C::ImportOpenApiUrl,
            ),
            ("Reimport OpenAPI…", &lucide::REFRESH_CW, C::ReimportOpenApi),
            ("Add the example", &lucide::FLASK_CONICAL, C::AddExample),
        ],
        &[
            (
                "Duplicate Environment…",
                &lucide::COPY_PLUS,
                C::DuplicateEnvironment,
            ),
            (
                "Export as OpenAPI (JSON)…",
                &lucide::FILE_OUTPUT,
                C::ExportJson,
            ),
            (
                "Export as OpenAPI (YAML)…",
                &lucide::FILE_OUTPUT,
                C::ExportYaml,
            ),
        ],
        &[("Settings…", &lucide::SETTINGS, C::Settings)],
    ]
};

/// The menu at `window.files_menu`.
pub(super) fn menu(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let item = |&(label, icon, command): &(&str, &'static Icon, Command)| {
        let mut item = MenuItem::new(label).icon(icon).on_select_tx(
            move |window: &mut Window, tx: &mut Tx| {
                commands::run(window, command, tx);
            },
        );
        if let Some(keys) = commands::menu_keys(command) {
            item = item.shortcut(keys);
        }
        if commands::available(&window.workspace, command) {
            item
        } else {
            item.help("No readable Environment is selected.")
                .aria_disabled(true)
        }
    };
    let Some(at) = &window.files_menu else {
        return;
    };
    let groups = MENU.map(|group| group.iter().map(item).collect());
    let menu = OpenMenu {
        key: "files-menu",
        label: "Import, export and settings",
        at,
        close: |window| window.files_menu = None,
    };
    widgets::menu(menu, groups.into(), &theme.kit, layer);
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
        .child(copy_button(copy, chosen, k))
}

fn copy_button(words: String, chosen: usize, k: &Kit) -> El {
    let button = Button::new(words)
        .variant(ButtonVariant::Contrast)
        .aria_disabled(chosen == 0)
        .on_press(library(|| LibraryAction::CopyChosen))
        .build(k)
        .key("offer-copy");
    if chosen == 0 {
        button.help("No Environment is chosen.")
    } else {
        button
    }
}

/// The first screen, and the screen after the last Environment was closed.
pub(super) fn welcome(theme: &Theme) -> El {
    let k = &theme.kit;
    let button = |label: &str, key: &str, icon, variant, run: fn(&mut Window, &mut Tx)| {
        Button::new(label)
            .icon(icon)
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
            &glyphs::PLUS,
            ButtonVariant::Contrast,
            environments::choose_new_file,
        ))
        .child(button(
            "Open a file…",
            "open-first",
            &glyphs::FOLDER_OPEN,
            ButtonVariant::Neutral,
            environments::choose_files,
        ))
        .child(button(
            "Try the example",
            "example-first",
            &lucide::FLASK_CONICAL,
            ButtonVariant::Neutral,
            |window, tx| window.dispatch(Action::Library(LibraryAction::Example), tx),
        ))
        .child(button(
            "Copy from Mockoon…",
            "mockoon-first",
            &lucide::FILE_INPUT,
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
