//! Reading an `OpenAPI` specification from a URL, and reimporting one into an open Environment.

use mockaw_server::is_url;
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog};

use crate::Window;
use crate::state::{Action, EnvironmentId, LibraryAction, OpenEnvironment, Reimporting};
use crate::theme::Theme;
use crate::views::library;
use crate::views::widgets::{input, labelled};

/// The question where to read a specification from.
pub(crate) struct Source {
    /// The Environment to add to; `None` makes a new one.
    reimport: Option<EnvironmentId>,
    edit: TextEdit,
}

pub(crate) fn ask(window: &mut Window, reimport: Option<EnvironmentId>, tx: &mut Tx) {
    window.specification = Some(Source {
        reimport,
        edit: TextEdit::new(""),
    });
    tx.focus_when_shown("specification", true);
}

/// A name for the new Environment File from the end of a URL.
fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    let last = path.trim_end_matches('/').split_once('/');
    let last = last.and_then(|(_, path)| path.rsplit('/').next());
    let stem = last.map(|last| last.split('.').next().unwrap_or_default());
    let stem = stem.filter(|stem| !stem.is_empty()).unwrap_or("imported");
    format!("{stem}.json")
}

/// What the answer in the dialog asks for, if it can be used.
fn answer(source: &Source) -> Option<String> {
    let from = source.edit.text.trim();
    let usable = match source.reimport {
        Some(_) => !from.is_empty(),
        None => is_url(from),
    };
    usable.then(|| from.to_owned())
}

fn submit(window: &mut Window, tx: &mut Tx) {
    let Some(source) = &window.specification else {
        return;
    };
    let Some(from) = answer(source) else {
        return;
    };
    let reimport = source.reimport;
    window.specification = None;
    if let Some(id) = reimport {
        let action = LibraryAction::Reimport(id, from);
        window.dispatch(Action::Library(action), tx);
        return;
    }
    let folder = window.workspace.storage_folder();
    let name = file_name(&from);
    library::save_to(tx, "Save the New Environment", folder, name, move |into| {
        Action::Library(LibraryAction::Import {
            specification: from,
            into,
        })
    });
}

fn choose_file(_: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Reimport an OpenAPI Specification".into(),
        ..FileDialogOptions::default()
    }
    .filter("OpenAPI", &["json", "yaml", "yml"]);
    tx.open_file(options, |window: &mut Window, answer, tx| match answer {
        Ok(Some(path)) => {
            if let Some(source) = &mut window.specification {
                source.edit = TextEdit::new(path.display().to_string());
            }
        }
        Ok(None) => {}
        Err(error) => library::dialog_failed(window, &error, tx),
    });
}

fn source_footer(source: &Source, go: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let file = source.reimport.map(|_| {
        Button::new("Choose file…")
            .variant(ButtonVariant::Ghost)
            .on_press(choose_file)
            .build(k)
            .key("specification-file")
    });
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .children(file)
        .child(col().grow(1.0))
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Neutral)
                .on_press(|window: &mut Window| window.specification = None)
                .build(k)
                .key("specification-cancel"),
        )
        .child(
            Button::new(go)
                .variant(ButtonVariant::Contrast)
                .disabled(answer(source).is_none())
                .on_press(submit)
                .build(k)
                .key("specification-go"),
        )
}

fn source_dialog(window: &Window, source: &Source, theme: &Theme, layer: &mut Vec<El>) {
    let k = &theme.kit;
    let name = source.reimport.and_then(|id| {
        let environment = window.workspace.environment(id)?;
        Some(environment.name())
    });
    let (title, label, words, go) = match &name {
        Some(name) => (
            "Reimport OpenAPI",
            "File or URL",
            format!("New Routes and Responses are added to {name}. What is there stays."),
            "Preview",
        ),
        None => (
            "Import OpenAPI from a URL",
            "URL of the specification",
            "A new Environment File is made from the specification.".to_owned(),
            "Import…",
        ),
    };
    let field = input(
        &source.edit,
        |window: &mut Window| window.specification.as_mut().map(|s| &mut s.edit),
        |_, _, _| {},
    )
    .label(label)
    .width(None)
    .on_submit(submit)
    .build(k)
    .key("specification");
    let footer = source_footer(source, go, theme);
    Dialog::new("openapi-source", title)
        .description(words)
        .width(520.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.specification = None)
        .child(
            col()
                .w_full()
                .px(3.0)
                .py(3.0)
                .child(labelled(label, field, k)),
        )
        .footer(footer)
        .build(&theme.dialog(), layer);
}

fn dismiss(window: &mut Window, tx: &mut Tx) {
    let action = Action::Library(LibraryAction::DismissReimport);
    window.dispatch(action, tx);
}

fn preview_footer(found: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Neutral)
                .on_press(dismiss)
                .build(k)
                .autofocus()
                .key("reimport-cancel"),
        )
        .child(
            Button::new("Add")
                .variant(ButtonVariant::Contrast)
                .disabled(!found)
                .on_press(|window: &mut Window, tx: &mut Tx| {
                    let action = Action::Library(LibraryAction::ApplyReimport);
                    window.dispatch(action, tx);
                })
                .build(k)
                .key("reimport-add"),
        )
}

fn preview(window: &Window, reimporting: &Reimporting, theme: &Theme, layer: &mut Vec<El>) {
    let k = &theme.kit;
    let name = window.workspace.environment(reimporting.id);
    let name = name.map_or_default(OpenEnvironment::name);
    let found = reimporting.found.as_ref();
    let words = match found {
        None => "Reading the specification…".to_owned(),
        Some(_) => format!("This is added to {name}. What is there stays."),
    };
    let lines = found.into_iter().flat_map(|found| &found.lines);
    let lines = lines.enumerate().map(|(index, line)| {
        text(line.clone())
            .font(k.ty.mono)
            .color(k.c.text_base)
            .w_full()
            .key(format!("new-{index}"))
    });
    let list = col()
        .key("reimport-list")
        .w_full()
        .max_h(320.0)
        .gap(4.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(lines);
    let footer = preview_footer(found.is_some(), theme);
    Dialog::new("openapi-reimport", "Reimport OpenAPI")
        .description(words)
        .width(520.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close_tx(dismiss)
        .child(list)
        .footer(footer)
        .build(&theme.dialog(), layer);
}

pub(super) fn view(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    if let Some(source) = &window.specification {
        source_dialog(window, source, theme, layer);
    }
    if let Some(reimporting) = &window.workspace.reimport {
        preview(window, reimporting, theme, layer);
    }
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn a_new_file_is_named_after_the_end_of_the_url() {
        assert_eq!(file_name("https://a.test/v2/pets.yaml?x=1"), "pets.json");
        assert_eq!(file_name("https://a.test/api/openapi/"), "openapi.json");
        assert_eq!(file_name("https://a.test"), "imported.json");
        assert_eq!(file_name("http://a.test:8080/.hidden"), "imported.json");
    }
}
