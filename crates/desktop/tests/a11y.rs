//! Names, the keyboard and what is said aloud.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use common::{Folder, wait, window};
use mockaw_desktop::Window;
use mockaw_desktop::state::{Action, LibraryAction};
use rune::{A11yAuditRule, Key, Mods, QuitReason, Runtime};
use serde_json::{Value, json};
use ui::{click, loaded, press, server, step, tap, view};

/// One of everything, so that each view has its controls.
fn everything() -> Value {
    let header = json!([{ "key": "X-A", "value": "1" }]);
    let rule = json!({
        "target": "body", "modifier": "a", "value": "1", "invert": false, "operator": "equals",
    });
    json!({
        "name": "Shop",
        "hostname": "127.0.0.1",
        "port": 0,
        "headers": header,
        "proxyReqHeaders": header,
        "proxyResHeaders": header,
        "tlsOptions": { "enabled": true },
        "data": [{ "id": "abcd", "name": "Things", "value": "[]" }],
        "callbacks": [{
            "uuid": "22222222-2222-4222-8222-222222222222", "id": "cb01", "name": "Notify",
            "uri": "http://a.test", "method": "post", "headers": header,
        }],
        "routes": [{
            "uuid": "11111111-1111-4111-8111-111111111111",
            "type": "http", "method": "get", "endpoint": "hello",
            "responses": [{
                "default": true, "headers": header, "rules": [rule],
                "callbacks": [{ "uuid": "22222222-2222-4222-8222-222222222222", "latency": 0 }],
            }, { "statusCode": 404 }],
        }],
    })
}

fn open(folder: &Folder) -> Runtime<Window> {
    let file = folder.environment("shop.json", &everything());
    let bank = folder.environment("bank.json", &common::shop("Bank", 0));
    let mut rt = window(folder, &[&file, &bank]);
    wait(&mut rt, "the files", loaded);
    ui::show_route(&mut rt);
    step(&mut rt);
    rt
}

const CMD: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};

/// Fails on a control without a name, or anything else Rune finds wrong, in both themes.
fn audit(rt: &mut Runtime<Window>, what: &str) {
    for dark in [true, false] {
        rt.set_system_dark(dark);
        step(rt);
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            // Dividers to drag are thin, and also take the arrow keys.
            .filter(|issue| issue.role != "splitter")
            // Rune's button that closes a notice has a fixed size of 20 points.
            .filter(|issue| {
                issue.rule != A11yAuditRule::SmallTarget || issue.key.as_deref() != Some("close")
            })
            .collect();
        assert!(issues.is_empty(), "{what}: {issues:#?}");
        assert_eq!(rt.duplicate_keys(), [] as [rune::DuplicateKey; 0], "{what}");
    }
}

/// Roles where one of a group is in the Tab order and the arrows move among them.
const ROVING: [&str; 5] = ["tab", "option", "treeitem", "menuitem", "radio"];

/// Presses Tab until the keyboard is back where it was after the first press. Fails if it never
/// is, if it stays somewhere, or if a control is passed over.
#[expect(clippy::panic, reason = "a test helper fails the test")]
fn walk(rt: &mut Runtime<Window>, what: &str) {
    let focused = |rt: &Runtime<Window>| rt.elements().into_iter().find(|e| e.focused);
    let mut seen: Vec<(String, &str)> = Vec::new();
    for _ in 0..300 {
        press(rt, Key::Tab, Mods::NONE);
        let Some(at) = focused(rt) else {
            panic!("{what}: Tab lost the keyboard after {seen:#?}");
        };
        assert!(
            at.focus_visible,
            "{what}: nothing shows the focus on {}",
            at.path
        );
        if seen.first().is_some_and(|(first, _)| *first == at.path) {
            break;
        }
        assert!(
            seen.iter().all(|(path, _)| *path != at.path),
            "{what}: Tab goes round before the start at {}",
            at.path
        );
        seen.push((at.path, at.role));
    }
    let missed: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| e.focusable && !e.inert && !e.disabled)
        .filter(|e| seen.iter().all(|(path, _)| *path != e.path))
        .filter(|e| !(ROVING.contains(&e.role) && seen.iter().any(|(_, role)| *role == e.role)))
        .map(|e| format!("{} {:?} {}", e.role, e.accessible_name, e.path))
        .collect();
    assert!(missed.is_empty(), "{what}: Tab does not reach {missed:#?}");
}

#[test]
fn every_view_has_names_and_is_walked_by_tab() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    for part in ["Body", "Headers", "Rules", "Callbacks", "Settings"] {
        rt.click_by_role_in("response-tabs", "tab", part);
        step(&mut rt);
        audit(&mut rt, part);
        walk(&mut rt, part);
    }
    for name in ["Data", "Headers", "Callbacks", "Logs", "Proxy", "Settings"] {
        view(&mut rt, name);
        audit(&mut rt, name);
        walk(&mut rt, name);
    }
}

#[test]
fn the_dialogs_have_names_and_keep_the_keyboard() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let close = |rt: &mut Runtime<Window>| press(rt, Key::Escape, Mods::NONE);

    click(&mut rt, "button", "Settings");
    audit(&mut rt, "settings");
    walk(&mut rt, "settings");
    close(&mut rt);

    for (button, item) in [
        ("Import", "OpenAPI from a URL…"),
        ("Actions for Shop", "Reimport OpenAPI…"),
    ] {
        click(&mut rt, "button", button);
        click(&mut rt, "menuitem", item);
        audit(&mut rt, item);
        walk(&mut rt, item);
        close(&mut rt);
    }

    press(&mut rt, Key::Command('p'), CMD);
    audit(&mut rt, "palette");
    walk(&mut rt, "palette");
    close(&mut rt);

    tap(&mut rt, "path");
    press(&mut rt, Key::Command('p'), CMD);
    ui::type_text(&mut rt, "duplicate route to");
    press(&mut rt, Key::Enter, Mods::NONE);
    step(&mut rt);
    audit(&mut rt, "duplicate to");
    walk(&mut rt, "duplicate to");
    close(&mut rt);

    click(&mut rt, "menuitem", "File");
    audit(&mut rt, "menu");
    close(&mut rt);
}

/// What has the keyboard, by its name.
fn focused(rt: &Runtime<Window>) -> Option<String> {
    let at = rt.elements().into_iter().find(|e| e.focused);
    at.and_then(|e| e.accessible_name)
}

/// Presses Tab until the control keyed `key` has the keyboard.
fn tab_to(rt: &mut Runtime<Window>, key: &str) {
    let reached = (0..100).any(|_| {
        press(rt, Key::Tab, Mods::NONE);
        let mut elements = rt.elements().into_iter();
        elements.any(|e| e.focused && e.key.as_deref() == Some(key))
    });
    assert!(reached, "Tab does not reach {key}");
}

#[test]
fn a_route_is_deleted_with_the_keyboard_alone() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    tab_to(&mut rt, "route-more");
    press(&mut rt, Key::Enter, Mods::NONE);
    press(&mut rt, Key::End, Mods::NONE);
    assert_eq!(focused(&rt).as_deref(), Some("Delete"));
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(focused(&rt).as_deref(), Some("Confirm delete"));
    audit(&mut rt, "delete question");
    press(&mut rt, Key::Enter, Mods::NONE);
    let document = rt.state.workspace.document().expect("the document");
    assert_eq!(document.environment.routes.len(), 0);
    audit(&mut rt, "after the delete question");
}

/// The buttons that open a menu.
const MENUS: [&str; 4] = [
    "Add",
    "Import",
    "Actions for Shop",
    "Actions for GET /hello",
];

#[test]
fn the_questions_menus_and_notices_have_names() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &everything());
    // Written by hand, so that opening it has more repairs than the notice shows.
    let text = std::fs::read_to_string(&file).expect("the file");
    let mut broken: Value = serde_json::from_str(&text).expect("JSON");
    let lost = broken.as_object_mut().expect("an object");
    for field in [
        "latency",
        "cors",
        "proxyMode",
        "proxyHost",
        "proxyRemovePrefix",
        "hostname",
        "endpointPrefix",
    ] {
        lost.remove(field);
    }
    std::fs::write(&file, broken.to_string()).expect("written");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    step(&mut rt);
    let escape = |rt: &mut Runtime<Window>| press(rt, Key::Escape, Mods::NONE);

    click(&mut rt, "button", "Show all repairs");
    audit(&mut rt, "all repairs");
    walk(&mut rt, "all repairs");
    escape(&mut rt);

    for button in MENUS {
        click(&mut rt, "button", button);
        audit(&mut rt, button);
        escape(&mut rt);
    }

    let menu = ui::response_menu(&rt);
    ui::tap(&mut rt, &menu);
    audit(&mut rt, "Response menu");
    escape(&mut rt);

    // A folder in the file's place cannot be written over.
    std::fs::remove_file(&file).expect("removed");
    std::fs::create_dir(&file).expect("a folder");
    server(&mut rt, "Start");
    press(&mut rt, Key::Command('r'), Mods { shift: true, ..CMD });
    wait(&mut rt, "the failure", |w| {
        common::named(w, "Shop").save.problem.is_some()
    });
    step(&mut rt);
    audit(&mut rt, "not saved");
    rt.request_quit(QuitReason::User);
    wait(&mut rt, "the question", |w| w.workspace.quitting);
    step(&mut rt);
    audit(&mut rt, "quit without saving");
    walk(&mut rt, "quit without saving");
    escape(&mut rt);
    click(&mut rt, "button", "Actions for Shop");
    click(&mut rt, "menuitem", "Close");
    audit(&mut rt, "close without saving");
    walk(&mut rt, "close without saving");
}

#[test]
fn the_first_screen_has_names_and_is_walked_by_tab() {
    let folder = Folder::new();
    let mut rt = window(&folder, &[]);
    click(&mut rt, "button", "Copy from Mockoon…");
    wait(&mut rt, "the search", |w| {
        w.workspace.offer.as_ref().is_some_and(|o| !o.searching)
    });
    step(&mut rt);
    audit(&mut rt, "offer");
    walk(&mut rt, "offer");
    press(&mut rt, Key::Escape, Mods::NONE);
    step(&mut rt);
    audit(&mut rt, "welcome");
    walk(&mut rt, "welcome");
}

#[test]
fn focus_returns_after_a_dialog_and_a_start_is_said_aloud() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| {
        w.workspace
            .selected_environment()
            .is_some_and(|e| matches!(e.server, mockaw_desktop::state::Server::Running { .. }))
    });
    let said: Vec<String> = rt.take_announcements().into_iter().map(|a| a.0).collect();
    assert!(said.iter().any(|words| words.contains("Shop")), "{said:?}");

    tap(&mut rt, "path");
    // Settings has its shortcut in the system's menu on macOS, which headless tests do not have.
    let dialog = if cfg!(target_os = "macos") { 'p' } else { ',' };
    press(&mut rt, Key::Command(dialog), CMD);
    assert_ne!(focused(&rt).as_deref(), Some("Path"));
    press(&mut rt, Key::Escape, Mods::NONE);
    step(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("Path"));
}

#[test]
fn the_systems_wish_for_less_motion_is_followed() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    rt.set_system_reduced_motion(true);
    step(&mut rt);
    assert!(rt.reduced_motion());
}

#[test]
fn the_open_button_and_the_reimport_preview_have_names() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| w.workspace.route_url().is_some());
    step(&mut rt);
    audit(&mut rt, "running Route");
    walk(&mut rt, "running Route");

    let specification = folder.0.join("pets.yaml");
    let pets = "openapi: 3.0.0\npaths:\n  /pets:\n    get:\n      responses: {}\n";
    std::fs::write(&specification, pets).expect("written");
    let id = rt.state.workspace.selected.expect("an Environment");
    let reimport = LibraryAction::Reimport(id, specification.display().to_string());
    rt.update(move |window, tx| window.dispatch(Action::Library(reimport), tx));
    wait(&mut rt, "the specification", |w| {
        w.workspace
            .reimport
            .as_ref()
            .is_some_and(|r| r.found.is_some())
    });
    step(&mut rt);
    audit(&mut rt, "reimport preview");
    walk(&mut rt, "reimport preview");
}
