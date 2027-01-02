//! Driving the headless window as a user would, shared by the tests that edit.

use std::fs;
use std::path::{Path, PathBuf};

use crate::common::{Folder, wait, window};
use mockaw_desktop::Window;
use mockaw_desktop::state::{Action, Content, View};
use rune::{Key, KeyEvent, Mods, Runtime};
use serde_json::Value;

/// A window on one Environment File, with its first Route shown.
pub fn open(folder: &Folder, environment: &Value) -> (Runtime<Window>, PathBuf) {
    let file = folder.environment("shop.json", environment);
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    show_route(&mut rt);
    step(&mut rt);
    (rt, file)
}

/// The UUID of the Route with the number `n`.
pub fn route(n: u32) -> String {
    format!("11111111-1111-4111-8111-{n:012}")
}

/// Lets `count` frames of a sixtieth of a second go by, for a test that needs a count of its own.
pub fn frames(rt: &mut Runtime<Window>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

/// Shows what an input did. This is shorter than any movement in `docs/motion.md`, so a test still
/// sees what moves.
pub fn step(rt: &mut Runtime<Window>) {
    frames(rt, 3);
}

/// Lets everything that moves arrive and a tooltip open: a second. A test of how long something
/// takes counts its own frames.
pub fn settle(rt: &mut Runtime<Window>) {
    frames(rt, 60);
}

/// Clicks and shows what that did. A test of what is there or gone at once does not use this: it
/// clicks with the runtime and looks after one frame.
pub fn click(rt: &mut Runtime<Window>, role: &str, name: &str) {
    rt.click_by_role(role, name);
    step(rt);
}

/// Shows the Route that was shown last, or the first one, as the window starts with the list of all.
pub fn show_route(rt: &mut Runtime<Window>) {
    rt.update(|window, tx| {
        let route = window.workspace.document().and_then(|document| {
            let first = || Some(document.environment.routes.first()?.uuid.clone());
            document.route.clone().or_else(first)
        });
        if let Some(route) = route {
            window.dispatch(Action::SelectRoute(route), tx);
            tx.instant();
        }
    });
    step(rt);
}

/// Shows the list of all Routes, which has the buttons of the Mock Server above it.
pub fn overview(rt: &mut Runtime<Window>) {
    rt.update(|window, tx| {
        window.dispatch(Action::Show(View::Routes), tx);
        tx.instant();
    });
    step(rt);
}

/// Presses `button` of the Mock Server and goes back to what was shown.
pub fn server(rt: &mut Runtime<Window>, button: &str) {
    let workspace = &rt.state.workspace;
    let route = workspace.document().and_then(|d| d.route.clone());
    let back = match (workspace.view, route) {
        (View::Routes, Some(route)) => Action::SelectRoute(route),
        (view, _) => Action::Show(view),
    };
    overview(rt);
    click(rt, "button", button);
    rt.update(|window, tx| {
        window.dispatch(back, tx);
        tx.instant();
    });
    step(rt);
}

/// Shows a view of the Environment: of the Routes the one that was shown last.
pub fn view(rt: &mut Runtime<Window>, name: &str) {
    let page = match name {
        "Routes" => return show_route(rt),
        "Data" => View::Data,
        "Callbacks" => View::Callbacks,
        "Headers" => View::Headers,
        "Proxy" => View::Proxy,
        "Settings" => View::Settings,
        name => return tab(rt, "views", name),
    };
    rt.update(move |window, tx| window.dispatch(Action::Show(page), tx));
    step(rt);
}

/// Picks a tab of `within`: a view, or a part of the selected Response.
pub fn tab(rt: &mut Runtime<Window>, within: &str, name: &str) {
    rt.click_by_role_in(within, "tab", name);
    step(rt);
}

pub fn tap(rt: &mut Runtime<Window>, key: &str) {
    let target = key.to_owned();
    rt.update(move |_, tx| tx.scroll_into_view(target));
    step(rt);
    rt.click(key);
    step(rt);
}

pub fn press(rt: &mut Runtime<Window>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    step(rt);
}

pub fn type_text(rt: &mut Runtime<Window>, text: &str) {
    for c in text.chars() {
        press(rt, Key::Text(c.to_string()), Mods::default());
    }
}

/// Replaces what is in the field keyed `key` by typing `text`.
pub fn retype(rt: &mut Runtime<Window>, key: &str, text: &str) {
    tap(rt, key);
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    press(rt, Key::Command('a'), cmd);
    press(rt, Key::Backspace, Mods::default());
    type_text(rt, text);
}

/// Opens the list keyed `key` and picks the choice named `choice`.
pub fn choose(rt: &mut Runtime<Window>, key: &str, choice: &str) {
    tap(rt, &format!("{key}-trigger"));
    click(rt, "option", choice);
}

/// Opens the searchable list keyed `key`, types `query` and picks the choice named `choice`.
pub fn search(rt: &mut Runtime<Window>, key: &str, query: &str, choice: &str) {
    tap(rt, &format!("{key}-trigger"));
    type_text(rt, query);
    click(rt, "option", choice);
}

/// Opens the menu of the button keyed `key` and picks the choice named `choice`.
pub fn from_menu(rt: &mut Runtime<Window>, key: &str, choice: &str) {
    tap(rt, key);
    click(rt, "menuitem", choice);
}

/// Deletes with the menu of the button keyed `key`, which asks once more.
pub fn delete_from_menu(rt: &mut Runtime<Window>, key: &str) {
    from_menu(rt, key, "Delete");
    click(rt, "menuitem", "Confirm delete");
}

/// The key of the button that opens the menu of the selected Response.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub fn response_menu(rt: &Runtime<Window>) -> String {
    let document = rt.state.workspace.document().expect("a document");
    format!(
        "actions-{}",
        document.response.as_ref().expect("a Response")
    )
}

/// Presses the button named `name` twice, as deleting asks.
pub fn confirm(rt: &mut Runtime<Window>, name: &str) {
    click(rt, "button", name);
    click(rt, "button", &format!("Confirm: {name}"));
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
pub fn on_disk(file: &Path) -> Value {
    let text = fs::read_to_string(file).expect("the file");
    serde_json::from_str(&text).expect("JSON")
}

/// Waits for the autosave to bring `file` to what `done` wants.
pub fn saved(rt: &mut Runtime<Window>, file: &Path, done: impl Fn(&Value) -> bool) -> Value {
    let read = || {
        let text = fs::read_to_string(file).ok()?;
        serde_json::from_str::<Value>(&text).ok()
    };
    wait(rt, "the save", |_| read().is_some_and(|file| done(&file)));
    on_disk(file)
}

/// Waits for what comes once typing has paused: the save and the marks of duplicates.
pub fn paused(rt: &mut Runtime<Window>) {
    wait(rt, "the pause", |window| {
        window.workspace.unsaved().next().is_none()
    });
    step(rt);
}

pub fn loaded(window: &Window) -> bool {
    let entries = &window.workspace.environments;
    !entries.is_empty()
        && entries
            .iter()
            .all(|e| !matches!(e.content, Content::Loading))
}
