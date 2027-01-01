//! The menus of a Response, a Rule and a Callback in the editor: copy, move and delete.

use mockaw_core::{ResponseMode, Route, RouteResponse, RouteType};
use rune::{El, Icon, Tx};
use rune_kit::{Kit, MenuItem};

use super::when;
use crate::Window;
use crate::state::{Action, Document, Edit, RuleChange, SendChange};
use crate::views::widgets::{
    MenuAt, OpenMenu, at_end, delete_choice, in_row, lucide, menu, more_in_row,
};

/// What a menu is about.
#[derive(Clone, Debug)]
pub(crate) enum About {
    /// The selected Response.
    Response,
    /// The Rule of the selected Response at this index.
    Rule(usize),
    /// The same for the Callbacks it sends.
    Callback(usize),
}

/// Whether the menu of the button `key` is open.
pub(super) fn is_open(window: &Window, key: &str) -> bool {
    let menu = window.part_menu.as_ref();
    menu.is_some_and(|(_, at)| matches!(at, MenuAt::Button(button) if button == key))
}

/// The button that opens the menu of a Rule or a Callback.
pub(super) fn item_button(window: &Window, about: About, name: String, key: &str, k: &Kit) -> El {
    let shown = is_open(window, key);
    let at = MenuAt::Button(key.to_owned());
    let open = move |window: &mut Window, _: &mut Tx| {
        window.part_menu = Some((about.clone(), at.clone()));
    };
    in_row(more_in_row(name, shown, open, k), key)
}

/// A choice that carries out `edit`, or says why it is `off`.
fn choice(label: &str, icon: &'static Icon, off: Option<&str>, edit: Edit) -> MenuItem {
    let item = MenuItem::new(label).icon(icon);
    match off {
        Some(why) => item.help(why).aria_disabled(true),
        None => item.on_select_tx(move |window: &mut Window, tx: &mut Tx| {
            window.part_menu = None;
            window.dispatch(Action::Edit(edit.clone()), tx);
        }),
    }
}

/// The deletion at the end of a menu: the first choice arms it, the second carries it out.
fn delete(window: &Window, key: String, off: Option<&str>, edit: Edit) -> MenuItem {
    if off.is_some() {
        return choice("Delete", &lucide::TRASH_2, off, edit);
    }
    delete_choice(window, key, |words| {
        choice(words, &lucide::TRASH_2, None, edit)
    })
}

fn moves([up, down]: [Result<Edit, &str>; 2]) -> Vec<MenuItem> {
    let item = |label, icon, edit: Result<Edit, &str>| match edit {
        Ok(edit) => choice(label, icon, None, edit),
        // It does nothing, so it does not matter what it would do.
        Err(why) => choice(label, icon, Some(why), Edit::AddResponse),
    };
    vec![
        item("Move up", &lucide::CHEVRON_UP, up),
        item("Move down", &lucide::CHEVRON_DOWN, down),
    ]
}

/// Where the Response at `index` goes one line up and one down in the list as it is shown, or why
/// it cannot.
fn steps(route: &Route, index: usize) -> [Result<usize, &'static str>; 2] {
    let default = route.responses.iter().position(|r| r.is_default);
    let default = default.unwrap_or(0);
    let bare = (route.responses.get(default)).is_some_and(|r| r.rules.is_empty());
    let apart = match route.response_mode {
        _ if route.kind == RouteType::Crud => true,
        Some(ResponseMode::DisableRules) => true,
        None => bare,
        Some(_) => false,
    };
    if apart && index == default {
        let why = if route.kind == RouteType::Crud {
            "The CRUD operations cannot be moved."
        } else {
            "The default Response keeps its place in this mode."
        };
        return [Err(why); 2];
    }
    let others: Vec<usize> = when::lines(route)
        .into_iter()
        .filter_map(|(index, _)| index)
        .filter(|&other| !(apart && other == default))
        .collect();
    let place = others.iter().position(|&other| other == index).unwrap_or(0);
    let step = |down: bool| {
        let to = if down {
            others.get(place + 1)
        } else {
            place.checked_sub(1).and_then(|to| others.get(to))
        };
        let why = at_end(down, place, others.len()).unwrap_or_default();
        to.copied().ok_or(why)
    };
    [step(false), step(true)]
}

/// Why the Response cannot be made the Default Response, and what that one is for.
fn default_note(route: &Route, response: &RouteResponse) -> (bool, &'static str) {
    if route.kind == RouteType::Crud {
        return (
            true,
            "A CRUD Route's default is always its CRUD operations.",
        );
    }
    if response.is_default {
        return (true, "It is the default already.");
    }
    let what = match route.response_mode {
        None => "It is sent when no Rules match.",
        Some(ResponseMode::DisableRules) => "With Rules off, it is always sent.",
        Some(_) => "This Response mode ignores which one is default.",
    };
    (false, what)
}

fn of_response(window: &Window, document: &Document, route: &Route) -> Option<Vec<Vec<MenuItem>>> {
    let response = document.selected_response()?;
    let index = route
        .responses
        .iter()
        .position(|r| r.uuid == response.uuid)?;
    let (off, what) = default_note(route, response);
    let star = &lucide::STAR;
    let default = if off {
        choice("Set as default", star, Some(what), Edit::SetDefaultResponse)
    } else {
        choice("Set as default", star, None, Edit::SetDefaultResponse).description(what)
    };
    let copy = Edit::DuplicateResponse;
    let off = if document.is_crud_default(response) {
        Some("The CRUD operations cannot be deleted.")
    } else {
        (route.responses.len() < 2).then_some("A Route needs one Response.")
    };
    let key = format!("delete-response-{}", response.uuid);
    Some(vec![
        vec![choice("Duplicate", &lucide::COPY_PLUS, None, copy), default],
        moves(steps(route, index).map(|to| to.map(Edit::MoveResponse))),
        vec![delete(window, key, off, Edit::DeleteResponse)],
    ])
}

/// The menu of the one at `index` of `count`.
fn of_item(
    window: &Window,
    (index, count): (usize, usize),
    key: &str,
    (step, remove): (impl Fn(bool) -> Edit, Edit),
) -> Option<Vec<Vec<MenuItem>>> {
    let to = |down| at_end(down, index, count).map_or_else(|| Ok(step(down)), Err);
    (index < count).then(|| {
        vec![
            moves([to(false), to(true)]),
            vec![delete(window, format!("{key}-{index}"), None, remove)],
        ]
    })
}

/// The menu that is open.
pub(super) fn view(
    window: &Window,
    document: &Document,
    route: &Route,
    k: &Kit,
    layer: &mut Vec<El>,
) {
    let (Some((about, at)), Some(response)) = (&window.part_menu, document.selected_response())
    else {
        return;
    };
    let (label, groups) = match *about {
        About::Response => ("Response actions", of_response(window, document, route)),
        About::Rule(index) => {
            let step = move |down| Edit::Rules(RuleChange::Step(index, down));
            let edits = (step, Edit::Rules(RuleChange::Remove(index)));
            let place = (index, response.rules.len());
            ("Rule actions", of_item(window, place, "delete-rule", edits))
        }
        About::Callback(index) => {
            let step = move |down| Edit::Sends(SendChange::Step(index, down));
            let edits = (step, Edit::Sends(SendChange::Remove(index)));
            let place = (index, response.callbacks.len());
            (
                "Callback actions",
                of_item(window, place, "delete-send", edits),
            )
        }
    };
    let open = OpenMenu {
        key: "part-menu",
        label,
        at,
        close: |window| window.part_menu = None,
    };
    if let Some(groups) = groups {
        menu(open, groups, k, layer);
    }
}

#[cfg(test)]
mod tests {
    use mockaw_core::Environment;
    use serde_json::json;

    use super::*;

    /// Three Responses without Rules, the one at `default` the default.
    fn route(kind: &str, mode: Option<&str>, default: usize) -> Route {
        let responses: Vec<_> = (0..3)
            .map(|index| json!({ "default": index == default }))
            .collect();
        let route = json!({ "type": kind, "responseMode": mode, "responses": responses });
        let file = json!({ "lastMigration": 33, "routes": [route] }).to_string();
        let mut opened = Environment::parse(&file).expect("an Environment");
        opened.environment.routes.remove(0)
    }

    #[test]
    fn a_response_moves_among_the_lines_that_are_shown() {
        let first = Err("It is already first.");
        let last = Err("It is already last.");
        // Shown as 0, 2, 1: what moves goes past the default, which stays last.
        let route_ = route("http", None, 1);
        assert_eq!(steps(&route_, 0), [first, Ok(2)]);
        assert_eq!(steps(&route_, 2), [Ok(0), last]);
        assert!(steps(&route_, 1).iter().all(Result::is_err));
        for mode in ["RANDOM", "SEQUENTIAL", "FALLBACK"] {
            let route = route("http", Some(mode), 1);
            assert_eq!(steps(&route, 1), [Ok(0), Ok(2)], "{mode}");
        }
        let crud = route("crud", Some("SEQUENTIAL"), 0);
        assert!(steps(&crud, 0).iter().all(Result::is_err));
        assert_eq!(steps(&crud, 1), [first, Ok(2)]);
    }
}
