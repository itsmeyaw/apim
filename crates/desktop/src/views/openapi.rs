//! Reading an `OpenAPI` specification from a URL, and reimporting one into an open Environment.

use mockaw_server::is_url;
use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog};

use crate::Window;
use crate::state::{Action, Addition, EnvironmentId, LibraryAction, OpenEnvironment, Reimporting};
use crate::theme::{Theme, space};
use crate::views::file_question::{FileQuestion, SPECIFICATION};
use crate::views::status::CODES;
use crate::views::widgets::{WIDE, dialog, input, labelled, route_words};
use crate::views::{library, read, scrolling_within};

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
pub(super) fn file_name(url: &str) -> String {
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
    library::import(window, from, tx);
}

fn choose_file(window: &mut Window, tx: &mut Tx) {
    let Some(asked_for) = window.specification.as_ref().map(|s| s.reimport) else {
        return;
    };
    FileQuestion::file("Reimport an OpenAPI Specification")
        .types("OpenAPI", SPECIFICATION)
        .way_round("You can type the path or a URL.")
        .only_if(move |window| {
            let source = window.specification.as_ref();
            source.is_some_and(|source| source.reimport == asked_for)
        })
        .ask(tx, |window, path, _| {
            if let Some(source) = &mut window.specification {
                source.edit = TextEdit::new(path.display().to_string());
            }
        });
}

fn source_footer(source: &Source, go: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let file = source.reimport.map(|_| {
        Button::new("Choose file…")
            .variant(ButtonVariant::Neutral)
            .on_press(choose_file)
            .build(k)
            .key("specification-file")
    });
    let off = answer(source).is_none();
    let go = Button::new(go)
        .variant(ButtonVariant::Submit)
        .aria_disabled(off)
        .on_press(submit)
        .build(k)
        .key("specification-go");
    let why = if source.reimport.is_some() {
        "Type a URL or choose a file first."
    } else {
        "Type a full http or https URL first."
    };
    let go = if off { go.help(why) } else { go };
    row()
        .w_full()
        .gap(space::NEAR)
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
        .child(go)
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
            format!(
                "Adds what is new to {name}. The Routes and Responses it has stay as they are."
            ),
            "Preview",
        ),
        None => (
            "Import OpenAPI from a URL",
            "URL of the specification",
            "Makes a new Environment File from the specification.".to_owned(),
            "Import…",
        ),
    };
    let field = input(
        &source.edit,
        |window: &mut Window| window.specification.as_mut().map(|s| &mut s.edit),
        |_, _, _| {},
    )
    .label(label)
    .placeholder("https://example.com/openapi.yaml")
    .text_style(k.ty.mono.lh(k.ty.ui_compact.line_height))
    .width(None)
    .on_submit(submit)
    .build(k)
    .key("specification");
    let footer = source_footer(source, go, theme);
    let source = Dialog::new("openapi-source", title)
        .description(words)
        .width(WIDE)
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.specification = None)
        .child(labelled(label, field, k))
        .footer(footer);
    dialog(source, theme, layer);
}

fn dismiss(window: &mut Window, tx: &mut Tx) {
    let action = Action::Library(LibraryAction::DismissReimport);
    window.dispatch(action, tx);
}

fn preview_footer(found: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let add = Button::new("Add")
        .variant(ButtonVariant::Submit)
        .aria_disabled(!found)
        .on_press(|window: &mut Window, tx: &mut Tx| {
            let action = Action::Library(LibraryAction::ApplyReimport);
            window.dispatch(action, tx);
        })
        .build(k)
        .key("reimport-add");
    let add = if found {
        add
    } else {
        add.help("The specification is still being read.")
    };
    row()
        .w_full()
        .gap(space::NEAR)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Neutral)
                .on_press(dismiss)
                .build(k)
                .autofocus()
                .key("reimport-cancel"),
        )
        .child(add)
}

/// A Route or a Response that will be added.
fn added(index: usize, new: &Addition, theme: &Theme) -> El {
    let k = &theme.kit;
    let what = new.response.map_or_else(
        || "New Route".to_owned(),
        |code| {
            let name = CODES.iter().find(|(known, _)| *known == code);
            let name = name.map_or("", |(_, name)| name);
            format!("Response {code} {name}").trim_end().to_owned()
        },
    );
    let (method, path) = &new.route;
    let path = text(path.clone())
        .help_when_truncated(path.clone())
        .grow(1.0)
        .min_w(0.0);
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .children(route_words(method, theme.method(new.method), path, k))
        .child(text(what).font(k.ty.ui).color(k.c.text_muted))
        .key(format!("new-{index}"))
}

fn preview(window: &Window, reimporting: &Reimporting, theme: &Theme, layer: &mut Vec<El>) {
    let k = &theme.kit;
    let name = window.workspace.environment(reimporting.id);
    let name = name.map_or_default(OpenEnvironment::name);
    let found = reimporting.found.as_ref();
    let words = match found {
        None => "Reading the specification…".to_owned(),
        Some(_) => format!("This will be added to {name}. What it has stays as it is."),
    };
    let lines = found.into_iter().flat_map(|found| &found.new);
    let lines = lines
        .enumerate()
        .map(|(index, new)| added(index, new, theme));
    let list = col()
        .key("reimport-list")
        .max_h(320.0)
        .gap(space::NEAR)
        .children(lines);
    let list = scrolling_within(read(list, "What will be added", k), k);
    let footer = preview_footer(found.is_some(), theme);
    let preview = Dialog::new("openapi-reimport", "Reimport OpenAPI")
        .description(words)
        .width(WIDE)
        .body_padded(found.is_some())
        .open(true)
        .on_close_tx(dismiss)
        .footer(footer);
    let preview = match found {
        Some(_) => preview.child(list),
        None => preview,
    };
    dialog(preview, theme, layer);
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
