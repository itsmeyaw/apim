//! The command palette: every command that can be carried out, and every Environment, Route, Data
//! Bucket and Callback to go to.

use std::cmp::Reverse;

use rune::{AutoComplete, El, Key, KeyEvent, Shortcut, TextEdit, Tx, col, text};
use rune_kit::{Dialog, PopupItem, PopupList, TextInput};

use super::commands::{self, COMMANDS, Command};
use super::fuzzy;
use super::routes::method_label;
use crate::Window;
use crate::state::{Action, EnvironmentId, View};
use crate::theme::{Theme, space};
use crate::views::muted;

/// More than this are not listed; typing narrows the list.
const SHOWN: usize = 100;

#[derive(Default)]
pub(crate) struct Palette {
    query: TextEdit,
    active: usize,
}

#[derive(Clone)]
enum Target {
    Command(Command),
    Environment(EnvironmentId),
    Route(EnvironmentId, String),
    Bucket(String),
    Callback(String),
}

struct Hit {
    label: String,
    /// The shortcut, as the menus show it.
    keys: Option<String>,
    target: Target,
}

fn plain(label: String, target: Target) -> Hit {
    Hit {
        label,
        keys: None,
        target,
    }
}

/// The commands, then the things to go to.
fn everything(window: &Window) -> Vec<Hit> {
    let workspace = &window.workspace;
    let mut all: Vec<Hit> = COMMANDS
        .iter()
        .filter(|e| e.command != Command::Palette)
        .filter(|e| commands::available(workspace, e.command))
        .map(|entry| Hit {
            label: entry.title.to_owned(),
            keys: entry
                .keys
                .and_then(|keys| keys.parse::<Shortcut>().ok())
                .map(|keys| keys.menu_display()),
            target: Target::Command(entry.command),
        })
        .collect();
    for environment in &workspace.environments {
        let name = environment.name();
        all.push(plain(
            format!("Environment: {name}"),
            Target::Environment(environment.id),
        ));
    }
    for environment in &workspace.environments {
        let Some(document) = environment.document() else {
            continue;
        };
        let name = environment.name();
        all.extend(document.environment.routes.iter().map(|route| {
            let label = format!(
                "Route: {} /{} ({name})",
                method_label(route),
                route.endpoint
            );
            plain(label, Target::Route(environment.id, route.uuid.clone()))
        }));
    }
    if let Some(document) = workspace.document() {
        let environment = &document.environment;
        all.extend(environment.data.iter().map(|bucket| {
            let label = format!("Data Bucket: {}", bucket.name);
            plain(label, Target::Bucket(bucket.uuid.clone()))
        }));
        all.extend(environment.callbacks.iter().map(|callback| {
            let label = format!("Callback: {}", callback.name);
            plain(label, Target::Callback(callback.uuid.clone()))
        }));
    }
    all
}

/// What fits the typed text, the best first.
fn hits(window: &Window, palette: &Palette) -> Vec<Hit> {
    let query: Vec<char> = palette.query.text.trim().chars().collect();
    let all = everything(window);
    if query.is_empty() {
        return all;
    }
    let mut scored: Vec<(u32, Hit)> = all
        .into_iter()
        .map(|hit| (fuzzy::score(&query, &hit.label), hit))
        .filter(|&(score, _)| score > 0)
        .collect();
    scored.sort_by_key(|&(score, _)| Reverse(score));
    scored.into_iter().map(|(_, hit)| hit).collect()
}

/// Closes the palette and does what its `index`th row says.
fn choose(window: &mut Window, index: usize, tx: &mut Tx) {
    let Some(palette) = window.palette.take() else {
        return;
    };
    let Some(hit) = hits(window, &palette).into_iter().nth(index) else {
        window.palette = Some(palette);
        return;
    };
    let actions = match hit.target {
        Target::Command(command) => return commands::run(window, command, tx),
        Target::Environment(id) => vec![Action::Select(id)],
        Target::Route(id, uuid) => vec![
            Action::Select(id),
            Action::Show(View::Routes),
            Action::SelectRoute(uuid),
        ],
        Target::Bucket(uuid) => vec![Action::Show(View::Data), Action::SelectBucket(uuid)],
        Target::Callback(uuid) => {
            vec![Action::Show(View::Callbacks), Action::SelectCallback(uuid)]
        }
    };
    for action in actions {
        window.dispatch(action, tx);
    }
}

/// The arrows move through the list and Return takes the marked row.
fn keys(window: &mut Window, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(palette) = &window.palette else {
        return false;
    };
    let count = hits(window, palette).len().min(SHOWN);
    let active = palette.active.min(count.saturating_sub(1));
    let next = match event.key {
        Key::Down => (active + 1).checked_rem(count),
        Key::Up => (active + count.saturating_sub(1)).checked_rem(count),
        Key::Enter => {
            choose(window, active, tx);
            return true;
        }
        _ => return false,
    };
    if let (Some(palette), Some(next)) = (&mut window.palette, next) {
        palette.active = next;
    }
    true
}

fn row(index: usize, hit: &Hit, theme: &Theme) -> PopupItem {
    let item = PopupItem::new(index.to_string(), hit.label.clone());
    let k = &theme.kit;
    match &hit.keys {
        // Not part of the name; the menus tell screen readers the shortcuts.
        Some(keys) => item.trailing(
            text(keys.clone())
                .font(k.ty.small)
                .color(k.c.text_muted)
                .a11y_hidden(),
        ),
        None => item,
    }
}

/// The rows that fit, with one of them marked.
fn list(hits: &[Hit], active: usize, theme: &Theme) -> El {
    PopupList::new("palette-list", "palette-input")
        .label("Commands")
        .max_height(360.0)
        .empty_message("Nothing found")
        .items(
            hits.iter()
                .take(SHOWN)
                .enumerate()
                .map(|(index, hit)| row(index, hit, theme)),
        )
        .active((!hits.is_empty()).then_some(active))
        .on_active(|window: &mut Window, index| {
            if let Some(palette) = &mut window.palette {
                palette.active = index;
            }
        })
        .on_choose(|window: &mut Window, id: &str, tx: &mut Tx| {
            if let Ok(index) = id.parse() {
                choose(window, index, tx);
            }
        })
        .build_list(&theme.kit)
}

pub(super) fn view(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some(palette) = &window.palette else {
        return;
    };
    let k = &theme.kit;
    let hits = hits(window, palette);
    let active = palette.active.min(hits.len().min(SHOWN).saturating_sub(1));
    let input = TextInput::new(&palette.query)
        .label("Search commands")
        .placeholder("A command, Environment, Route, Data Bucket or Callback")
        .on_edit_opt(|window: &mut Window| window.palette.as_mut().map(|p| &mut p.query))
        .on_change(|window: &mut Window, _: &mut Tx| {
            if let Some(palette) = &mut window.palette {
                palette.active = 0;
            }
        })
        .on_key(keys)
        // The keyboard stays here while the arrows mark a row, so screen readers are told which.
        .auto_complete(AutoComplete::List)
        .active_descendant((!hits.is_empty()).then(|| format!("palette-list-option-{active}")))
        .width(None)
        .autofocus()
        .build(k)
        .key("palette-input");
    let list = list(&hits, active, theme);
    let more = (hits.len() > SHOWN).then(|| {
        let words = format!("{} more. Type to narrow the list.", hits.len() - SHOWN);
        muted(words, theme).font(k.ty.small)
    });
    let body = col()
        .key("palette-body")
        .w_full()
        .gap(space::NEAR)
        .child(input)
        .child(list)
        .children(more);
    Dialog::new("palette", "Command Palette")
        .width(600.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.palette = None)
        .child(body)
        .build(&theme.dialog(), layer);
}
