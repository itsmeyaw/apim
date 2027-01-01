//! The command palette: every command that can be carried out, and every Environment, Route, Data
//! Bucket and Callback to go to.

use std::cmp::Reverse;
use std::ops::Range;

use mockaw_core::Method;
use rune::{AutoComplete, El, Key, KeyEvent, Span, TextEdit, Tx, col, el, row, text};
use rune_kit::{Dialog, Kit, PopupItem, PopupList, TextInput};

use super::commands::{self, COMMANDS, Command};
use super::fuzzy;
use super::routes::method_label;
use crate::Window;
use crate::state::{Action, EnvironmentId};
use crate::theme::{self, Theme, size, space};
use crate::views::muted;
use crate::views::widgets::{dialog, lucide, route_words};

const WIDTH: f32 = 600.0;
/// The space above it.
const TOP: f32 = 64.0;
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
    /// What is searched, and read out.
    label: String,
    /// The method of a Route and its colour.
    method: Option<(String, Method)>,
    /// What the row shows, and at its end what that is and where.
    name: String,
    kind: String,
    /// The shortcut, as the menus show it.
    keys: Option<String>,
    target: Target,
}

fn plain(label: String, (name, kind): (&str, String), target: Target) -> Hit {
    Hit {
        label,
        method: None,
        name: name.to_owned(),
        kind,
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
            keys: commands::menu_keys(entry.command),
            ..plain(
                entry.title.to_owned(),
                (entry.title, "Command".to_owned()),
                Target::Command(entry.command),
            )
        })
        .collect();
    for environment in &workspace.environments {
        let name = environment.name();
        all.push(plain(
            format!("Environment: {name}"),
            (&name, "Environment".to_owned()),
            Target::Environment(environment.id),
        ));
    }
    for environment in &workspace.environments {
        let Some(document) = environment.document() else {
            continue;
        };
        let name = environment.name();
        all.extend(document.environment.routes.iter().map(|route| {
            let method = method_label(route);
            let path = format!("/{}", route.endpoint);
            let label = format!("Route: {method} {path} ({name})");
            let target = Target::Route(environment.id, route.uuid.clone());
            Hit {
                method: Some((method, route.method)),
                ..plain(label, (&path, name.clone()), target)
            }
        }));
    }
    if let Some(document) = workspace.document() {
        let environment = &document.environment;
        let kind = |kind: &str| format!("{kind} in {}", environment.name);
        all.extend(environment.data.iter().map(|bucket| {
            let label = format!("Data Bucket: {}", bucket.name);
            let about = (&*bucket.name, kind("Data Bucket"));
            plain(label, about, Target::Bucket(bucket.uuid.clone()))
        }));
        all.extend(environment.callbacks.iter().map(|callback| {
            let label = format!("Callback: {}", callback.name);
            let about = (&*callback.name, kind("Callback"));
            plain(label, about, Target::Callback(callback.uuid.clone()))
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
        Target::Route(id, uuid) => vec![Action::Select(id), Action::SelectRoute(uuid)],
        Target::Bucket(uuid) => vec![Action::SelectBucket(uuid)],
        Target::Callback(uuid) => vec![Action::SelectCallback(uuid)],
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

/// Where `name` has what was `typed`, in one piece.
fn found(name: &str, typed: &str) -> Option<Range<usize>> {
    // Only what has one byte for each letter keeps its places in small letters.
    if typed.is_empty() || !name.is_ascii() {
        return None;
    }
    let start = name
        .to_ascii_lowercase()
        .find(&typed.to_ascii_lowercase())?;
    Some(start..start + typed.len())
}

fn item(index: usize, hit: &Hit, typed: &str, theme: &Theme) -> PopupItem {
    let k = &theme.kit;
    let marks = found(&hit.name, typed);
    let marks = marks.map(|at| Span::new(at.start, at.end).underline(k.c.border_focus));
    let name = text(hit.name.clone()).spans(marks.into_iter().collect::<Vec<_>>());
    let shown = match &hit.method {
        Some((method, color)) => {
            row().children(route_words(method, theme.method(*color), name.shrink(), k))
        }
        None => name.font(k.ty.ui).color(k.c.text_base).truncate(),
    };
    // Neither is part of the name; the menus tell screen readers the shortcuts.
    let end = match &hit.keys {
        Some(keys) => text(keys.clone()).font(theme::keys()).color(k.c.text_faint),
        None => text(hit.kind.clone())
            .font(k.ty.caption())
            .color(k.c.text_muted),
    };
    PopupItem::new(index.to_string(), hit.label.clone())
        .label_with(shown.min_w(0.0))
        .trailing(end.nowrap().a11y_hidden())
}

/// The rows that fit, with one of them marked.
fn list(hits: &[Hit], active: usize, typed: &str, theme: &Theme) -> El {
    // What the arrows mark looks like what is selected in any other list.
    let mut kit = theme.kit.clone();
    kit.c.hover = kit.c.surface_raised_hover;
    PopupList::new("palette-list", "palette-input")
        .label("Commands")
        .max_height(360.0)
        .empty_message("Nothing found")
        .items(
            hits.iter()
                .take(SHOWN)
                .enumerate()
                .map(|(index, hit)| item(index, hit, typed, theme)),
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
        .build_list(&kit)
}

/// What is typed into, with the `active` row of the list, if there is one.
fn field(palette: &Palette, active: Option<usize>, k: &Kit) -> El {
    let close = text("esc")
        .font(theme::keys())
        .color(k.c.text_faint)
        .a11y_hidden();
    TextInput::new(&palette.query)
        .label("Search commands")
        .placeholder("A command, Environment, Route, Data Bucket or Callback")
        .plain()
        .text_style(theme::asked())
        .leading_icon(&lucide::SEARCH)
        .trailing(close)
        .height(size::HEADER)
        .on_edit_opt(|window: &mut Window| window.palette.as_mut().map(|p| &mut p.query))
        .on_change(|window: &mut Window, _: &mut Tx| {
            if let Some(palette) = &mut window.palette {
                palette.active = 0;
            }
        })
        .on_key(keys)
        // The keyboard stays here while the arrows mark a row, so screen readers are told which.
        .auto_complete(AutoComplete::List)
        .active_descendant(active.map(|active| format!("palette-list-option-{active}")))
        .width(None)
        .autofocus()
        .build(k)
        .key("palette-input")
}

pub(super) fn view(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some(palette) = &window.palette else {
        return;
    };
    let k = &theme.kit;
    let hits = hits(window, palette);
    let active = palette.active.min(hits.len().min(SHOWN).saturating_sub(1));
    let input = field(palette, (!hits.is_empty()).then_some(active), k);
    let list = list(&hits, active, palette.query.text.trim(), theme);
    let more = (hits.len() > SHOWN).then(|| {
        let words = format!("{} more. Type to narrow the list.", hits.len() - SHOWN);
        muted(words, theme)
            .font(k.ty.caption())
            .px(space::NEAR)
            .pt(space::NEAR)
    });
    let line = el().w_full().h(1.0).fill(k.c.border_muted);
    let found = col()
        .w_full()
        .padding(space::NEAR)
        .child(list)
        .children(more);
    let body = col()
        .key("palette-body")
        .w_full()
        .child(row().w_full().px(space::NEAR).child(input))
        .child(line)
        .child(found);
    let palette = Dialog::new("palette", "Command Palette")
        .width(WIDTH)
        .header(false)
        .open(true)
        .on_close(|window: &mut Window| window.palette = None)
        .child(body);
    dialog(palette, theme, layer);
    // Its field stays in place while the list under it gets shorter.
    if let Some(over) = layer.pop() {
        layer.push(over.justify_start().pt(TOP));
    }
}

#[cfg(test)]
mod tests {
    use super::found;

    #[test]
    fn what_was_typed_is_marked_where_it_stands_in_one_piece() {
        assert_eq!(found("Legacy Orders", "ord"), Some(7..10));
        assert_eq!(found("/orders", "odr"), None);
        assert_eq!(found("/orders", ""), None);
        assert_eq!(found("Bücher", "cher"), None);
    }
}
