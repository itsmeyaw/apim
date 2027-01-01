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

/// How well a row fits what was typed, from worse to better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The letters are there in this order, with others between them.
    Letters,
    /// Each word is there.
    Words,
    /// All of it is there in one piece, maybe where the row does not show it.
    Label,
    /// All of it is in the name in one piece.
    Name,
}

/// What a row shows as its name: of a Route, its method too.
fn shown(hit: &Hit) -> String {
    match &hit.method {
        Some((method, _)) => format!("{method} {}", hit.name),
        None => hit.name.clone(),
    }
}

/// How well `hit` fits `typed`, which is in small letters. Single letters count only where the row
/// can show which ones they are.
fn fit(hit: &Hit, typed: &str) -> Option<(Fit, u32)> {
    let letters: Vec<char> = typed.chars().collect();
    let (name, label) = (shown(hit), hit.label.to_lowercase());
    let fit = if name.to_lowercase().contains(typed) {
        Fit::Name
    } else if label.contains(typed) {
        Fit::Label
    } else if typed.split_whitespace().all(|word| label.contains(word)) {
        Fit::Words
    } else {
        Fit::Letters
    };
    let score = match fit {
        Fit::Name | Fit::Letters => fuzzy::score(&letters, &name),
        Fit::Label | Fit::Words => fuzzy::score(&letters, &hit.label),
    };
    (score > 0 || fit != Fit::Letters).then_some((fit, score))
}

/// What fits the typed text, the best first.
fn hits(window: &Window, palette: &Palette) -> Vec<Hit> {
    let typed = palette.query.text.trim().to_lowercase();
    let all = everything(window);
    if typed.is_empty() {
        return all;
    }
    let mut fitting: Vec<_> = all
        .into_iter()
        .filter_map(|hit| Some((fit(&hit, &typed)?, hit)))
        .collect();
    fitting.sort_by_key(|&(fit, _)| Reverse(fit));
    fitting.into_iter().map(|(_, hit)| hit).collect()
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

/// Where `text` has `typed` in one piece, or else each of its words.
fn found(text: &str, typed: &str) -> Vec<Range<usize>> {
    // Only what has one byte for each letter keeps its places in small letters.
    if !text.is_ascii() {
        return Vec::new();
    }
    let (text, typed) = (text.to_ascii_lowercase(), typed.to_lowercase());
    let place = |word: &str| text.find(word).map(|at| at..at + word.len());
    match place(&typed) {
        Some(whole) if !typed.is_empty() => vec![whole],
        _ => typed.split_whitespace().filter_map(place).collect(),
    }
}

/// What to mark in the method, the name and the end of a row.
fn marks(hit: &Hit, typed: &str) -> [Vec<Range<usize>>; 3] {
    let method = hit.method.as_ref().map_or("", |(method, _)| method);
    if fit(hit, &typed.to_lowercase()).is_none_or(|(fit, _)| fit != Fit::Letters) {
        return [method, &hit.name, &hit.kind].map(|text| found(text, typed));
    }
    let letters: Vec<char> = typed.chars().collect();
    let all = shown(hit);
    let places = fuzzy::letters(&letters, &all);
    let start = all.len() - hit.name.len();
    let (mut in_method, mut in_name) = (Vec::new(), Vec::new());
    for (number, (at, letter)) in all.char_indices().enumerate() {
        if !places.contains(&number) {
            continue;
        }
        let end = at + letter.len_utf8();
        if at < method.len() {
            in_method.push(at..end);
        } else if at >= start {
            in_name.push(at - start..end - start);
        }
    }
    [in_method, in_name, Vec::new()]
}

fn item(index: usize, hit: &Hit, typed: &str, theme: &Theme) -> PopupItem {
    let k = &theme.kit;
    let [in_method, in_name, in_kind] = marks(hit, typed).map(|places| {
        let spans = places.into_iter();
        let marked = spans.map(|at| Span::new(at.start, at.end).underline(k.c.border_focus));
        marked.collect::<Vec<_>>()
    });
    let name = text(hit.name.clone()).spans(in_name);
    let shown = match &hit.method {
        Some((method, color)) => {
            let [method, path] = route_words(method, theme.method(*color), name.shrink(), k);
            row().child(method.spans(in_method)).child(path)
        }
        None => name.font(k.ty.ui).color(k.c.text_base).truncate(),
    };
    // Neither is part of the name; the menus tell screen readers the shortcuts.
    let end = match &hit.keys {
        Some(keys) => text(keys.clone()).font(theme::keys()).color(k.c.text_faint),
        None => text(hit.kind.clone())
            .spans(in_kind)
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
    use std::ops::Range;

    use mockaw_core::Method;

    use super::{Fit, Hit, Target, fit, found, marks, plain};

    fn route(method: &str, path: &str) -> Hit {
        let label = format!("Route: {method} {path} (Shop)");
        let target = Target::Bucket(String::new());
        Hit {
            method: Some((method.to_owned(), Method::Get)),
            ..plain(label, (path, "Shop".to_owned()), target)
        }
    }

    fn cut<'a>(text: &'a str, places: &[Range<usize>]) -> Vec<&'a str> {
        places.iter().map(|at| &text[at.clone()]).collect()
    }

    #[test]
    fn what_was_typed_is_marked_where_it_stands() {
        for (text, typed, marked) in [
            ("Legacy Orders", "ord", &["Ord"][..]),
            ("Legacy Orders", "orders leg", &["Orders", "Leg"]),
            ("/orders", "odr", &[]),
            ("/orders", "", &[]),
            ("Bücher", "cher", &[]),
        ] {
            assert_eq!(cut(text, &found(text, typed)), marked, "{typed}");
        }
    }

    #[test]
    fn what_has_the_typed_text_in_one_piece_comes_first() {
        let fits = |path| fit(&route("GET", path), "ord");
        assert!(fits("/orders") > fits("/password/reset"));
        assert!(fits("/password/reset") > fits("/o/r/d"));
        assert!(fits("/o/r/d") > None);
        // The `o` is only in the word "Route", which no row shows.
        assert_eq!(fits("/refunds"), None);
    }

    #[test]
    fn letters_are_marked_in_the_method_and_the_path() {
        let hit = route("POST", "/refunds");
        assert!(matches!(fit(&hit, "ord"), Some((Fit::Letters, _))));
        let marked = |typed| {
            let [method, name, kind] = marks(&hit, typed);
            let name = cut(&hit.name, &name).join("+");
            [
                cut("POST", &method).join("+"),
                name,
                cut("Shop", &kind).join("+"),
            ]
        };
        assert_eq!(marked("ord"), ["O", "r+d", ""]);
        assert_eq!(marked("post ref shop"), ["POST", "ref", "Shop"]);
    }
}
