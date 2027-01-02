//! Getting Environments into the app and out of it: the menus of Add and Import, the
//! question whether to copy Mockoon's, and the screen shown while nothing is open.

use std::path::{Path, PathBuf};

use mockaw_core::openapi::Format;
use mockaw_server::is_url;
use rune::{El, Icon, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, CheckboxColors, Dialog, Kit, MenuItem};

use crate::Window;
use crate::state::{
    Action, Candidate, DiskAction, EnvironmentId, ImportStep, LibraryAction, Offer,
};
use crate::theme::{Theme, space};
use crate::views::commands::{self, Command};
use crate::views::file_question::{Answer, FileQuestion, SPECIFICATION};
use crate::views::widgets::{
    self, MenuAt, OpenMenu, WIDER, Way, blank, dialog, logo, lucide, says, ways,
};
use crate::views::{hint, muted, openapi, scrolling_rows, send};

fn library(
    action: impl Fn() -> LibraryAction + 'static,
) -> impl Fn(&mut Window, &mut Tx) + 'static {
    send(move || Action::Library(action()))
}

/// The folder and the name without its extension of an open Environment's file.
fn file_of(window: &Window, id: EnvironmentId) -> Option<(Option<PathBuf>, String)> {
    let path = &window.workspace.environment(id)?.path;
    let folder = path.parent().map(Path::to_path_buf);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    Some((folder, stem.into_owned()))
}

/// Whether an Environment is still there to write to the file that is asked for.
fn still_open(id: EnvironmentId) -> impl Fn(&Window) -> bool {
    move |window| {
        let environment = window.workspace.environment(id);
        environment.is_some_and(|environment| environment.document().is_some())
    }
}

/// Asks for a new file for a copy of an Environment, in the folder of the original.
pub(super) fn choose_copy(window: &mut Window, id: EnvironmentId, keep_mine: bool, tx: &mut Tx) {
    let Some((folder, stem)) = file_of(window, id) else {
        return;
    };
    let name = format!("{stem}-{}.json", if keep_mine { "mine" } else { "copy" });
    let question = FileQuestion::new_file("Save a Copy", name)
        .directory(folder)
        .only_if(still_open(id));
    question.ask(tx, move |window, path, tx| {
        let action = if keep_mine {
            Action::Disk(id, DiskAction::SaveCopy(path))
        } else {
            Action::Library(LibraryAction::Duplicate(id, path))
        };
        window.dispatch(action, tx);
    });
}

pub(super) fn choose_export(window: &mut Window, id: EnvironmentId, format: Format, tx: &mut Tx) {
    let Some((folder, stem)) = file_of(window, id) else {
        return;
    };
    let (extension, way_round) = match format {
        Format::Json | Format::PrettyJson => (
            "openapi.json",
            "If the mockaw command is installed, you can run `mockaw export --input \
             environment.json --output openapi.json` with your file names.",
        ),
        Format::Yaml => (
            "openapi.yaml",
            "If the mockaw command is installed, you can run `mockaw export --input \
             environment.json --output openapi.yaml --format yaml` with your file names.",
        ),
    };
    let name = format!("{stem}.{extension}");
    FileQuestion::new_file("Export as OpenAPI", name)
        .directory(folder)
        .way_round(way_round)
        .only_if(still_open(id))
        .ask(tx, move |window, path, tx| {
            let export = LibraryAction::Export(id, path, format);
            window.dispatch(Action::Library(export), tx);
        });
}

pub(super) fn choose_specification(_: &mut Window, tx: &mut Tx) {
    FileQuestion::file("Import an OpenAPI Specification")
        .types("OpenAPI", SPECIFICATION)
        .way_round("You can drop the file on this window, or import it from a URL.")
        .ask(tx, |window, specification, tx| {
            import(window, specification.display().to_string(), tx);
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
    FileQuestion::new_file("Save the New Environment", name)
        .directory(window.workspace.storage_folder())
        .way_round(
            "If the mockaw command is installed, you can run `mockaw import --input openapi.yaml \
             --output environment.json` with your file names.",
        )
        .ask_to_the_end(tx, |window, answer, tx| {
            let step = match answer {
                Answer::Chosen(into) => ImportStep::Answered(into.into_iter().next()),
                Answer::Nothing => ImportStep::Answered(None),
                Answer::Busy => ImportStep::Busy,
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
    FileQuestion::folder("Mockoon's Data Folder")
        .only_if(|window| window.workspace.offer.is_some())
        .ask(tx, |window, folder, tx| {
            let find = LibraryAction::FindMockoon(Some(folder));
            window.dispatch(Action::Library(find), tx);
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
