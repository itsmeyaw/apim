//! Getting Environments into the app and out of it: the menus of Add and Import, the
//! question whether to copy Mockoon's, and the screen shown while nothing is open.

use std::path::{Path, PathBuf};

use mockaw_core::openapi::Format;
use mockaw_server::is_url;
use rune::{El, FileDialogOptions, Icon, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, CheckboxColors, Dialog, Kit, MenuItem};

use crate::Window;
use crate::state::{
    Action, Candidate, DiskAction, EnvironmentId, ImportStep, LibraryAction, Offer,
};
use crate::theme::{Theme, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::{
    self, MenuAt, OpenMenu, WIDER, Way, blank, dialog, logo, lucide, says, ways,
};
use crate::views::{hint, muted, openapi, scrolling_rows, send};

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

pub(super) fn choose_export(window: &mut Window, id: EnvironmentId, format: Format, tx: &mut Tx) {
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

/// An item of the menu of Add or of Import.
type Choice = (&'static str, &'static Icon, Command);

/// The keys of the two buttons that bring Environments in, which say which menu is open.
pub(super) const ADD: &str = "add-environment";
pub(super) const IMPORT: &str = "import-environment";

const ADD_MENU: [Choice; 3] = {
    use Command as C;
    [
        ("New Environment…", &lucide::PLUS, C::NewEnvironment),
        ("Open a file…", &lucide::FOLDER_OPEN, C::OpenEnvironment),
        ("Add the example", &lucide::FLASK_CONICAL, C::AddExample),
    ]
};

const IMPORT_MENU: [Choice; 3] = {
    use Command as C;
    [
        ("OpenAPI…", &lucide::FILE_CODE, C::ImportOpenApi),
        ("OpenAPI from a URL…", &lucide::LINK, C::ImportOpenApiUrl),
        (
            "Copy from Mockoon…",
            &lucide::FILE_INPUT,
            C::CopyFromMockoon,
        ),
    ]
};

/// The menu at `window.files_menu`.
pub(super) fn menu(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some(at) = &window.files_menu else {
        return;
    };
    let (label, ways) = match at {
        MenuAt::Button(button) if button == IMPORT => ("Import", IMPORT_MENU),
        _ => ("Add", ADD_MENU),
    };
    let items = ways.map(|(words, icon, command)| {
        let item = MenuItem::new(words).icon(icon).on_select_tx(
            move |window: &mut Window, tx: &mut Tx| commands::run(window, command, tx),
        );
        match commands::menu_keys(command) {
            Some(keys) => item.shortcut(keys),
            None => item,
        }
    });
    let menu = OpenMenu {
        key: "files-menu",
        label,
        at,
        close: |window| window.files_menu = None,
    };
    widgets::menu(menu, vec![items.into()], &theme.kit, layer);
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
    let about = hint(&detail, theme);
    let about = match candidate.problem {
        Some(_) => about.color(k.c.danger.fg),
        None => about,
    };
    let words = col().mt(-above).child(name).child(about);
    let box_ = Checkbox::new(candidate.chosen)
        .label(candidate.name.clone())
        .description(detail)
        .content(words)
        .gap(space::NEAR)
        .disabled(candidate.problem.is_some())
        .on_toggle_tx(library(move || LibraryAction::Choose(index)))
        .build(k)
        .items_start()
        .w_full()
        .padding(space::NEAR)
        .pt(space::NEAR + above)
        .radius(k.radius.md)
        .key(format!("candidate-{index}"));
    if candidate.problem.is_some() {
        box_
    } else {
        k.interactive(box_)
    }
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
        "Copies them into Mockaw. Mockoon's files stay unchanged."
    };
    let list = scrolling_rows(
        col().key("candidates").max_h(320.0).children(
            candidates
                .iter()
                .enumerate()
                .map(|(index, c)| candidate(index, c, theme)),
        ),
        &theme.kit,
    );
    let any = candidates.iter().any(|c| c.problem.is_none());
    let footer = offer_footer(any.then_some(chosen), theme);
    let offer = Dialog::new("mockoon", "Copy from Mockoon")
        .description(words)
        .width(WIDER)
        .body_padded(true)
        .open(true)
        .on_close_tx(library(|| LibraryAction::DismissOffer))
        .child(list)
        .footer(footer);
    dialog(offer, theme, layer);
}

/// The buttons under the candidates, of which so many are `chosen`, if any can be.
fn offer_footer(chosen: Option<usize>, theme: &Theme) -> El {
    let k = &theme.kit;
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
        .children(chosen.map(|chosen| copy_button(chosen, k)))
}

fn copy_button(chosen: usize, k: &Kit) -> El {
    let words = match chosen {
        0 => "Copy".to_owned(),
        1 => "Copy 1 Environment".to_owned(),
        count => format!("Copy {count} Environments"),
    };
    let button = Button::new(words)
        .variant(ButtonVariant::Submit)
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

/// The size of the app's mark on the first screen.
const MARK: f32 = 48.0;

/// What can be done while nothing is open.
const WAYS: [Way; 4] = [
    Way {
        key: "new-first",
        icon: &lucide::PLUS,
        name: "New Environment…",
        about: "Starts empty, in a file you choose",
        command: Command::NewEnvironment,
    },
    Way {
        key: "open-first",
        icon: &lucide::FOLDER_OPEN,
        name: "Open a file…",
        about: "An Environment File or an OpenAPI specification",
        command: Command::OpenEnvironment,
    },
    Way {
        key: "example-first",
        icon: &lucide::FLASK_CONICAL,
        name: "Try the example",
        about: "A small API that is ready to run",
        command: Command::AddExample,
    },
    Way {
        key: "mockoon-first",
        icon: &lucide::FILE_INPUT,
        name: "Copy from Mockoon…",
        about: "Mockoon's own files stay unchanged",
        command: Command::CopyFromMockoon,
    },
];

/// The first screen, and the screen after the last Environment was closed.
pub(super) fn welcome(theme: &Theme) -> El {
    let about = "An Environment is one mock API with its Routes and Responses. It is a file, and \
                 runs on a port of your computer.";
    blank([
        logo(MARK),
        says("No Environment is open", [muted(about, theme)], theme),
        ways(&WAYS, theme),
        muted("You can also drop files on this window.", theme),
    ])
    .key("nothing-open")
}
