//! The menu bar, the shortcuts and the command palette.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::path::PathBuf;

use common::{Folder, shop, wait, window};
use mockaw_desktop::state::{Server, View};
use mockaw_desktop::{Launch, Places, Window};
use rune::{ElementInfo, Env, Key, Mods, Runtime};
use serde_json::{Value, json};
use ui::{click, loaded, press, saved, step, tap, type_text};

const CMD: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};
const CMD_SHIFT: Mods = Mods { shift: true, ..CMD };

/// A window with the Environments `Shop` and `Bank`, the first selected.
fn two(folder: &Folder) -> (Runtime<Window>, PathBuf, PathBuf) {
    let shop = folder.environment("shop.json", &shop("Shop", 0));
    let bank = folder.environment("bank.json", &common::shop("Bank", 0));
    let mut rt = window(folder, &[&shop, &bank]);
    wait(&mut rt, "the files", loaded);
    ui::show_route(&mut rt);
    step(&mut rt);
    (rt, shop, bank)
}

fn shortcut(rt: &mut Runtime<Window>, key: char, mods: Mods) {
    press(rt, Key::Command(key), mods);
}

/// Runs the first command that the palette finds for `words`.
fn from_palette(rt: &mut Runtime<Window>, words: &str) {
    shortcut(rt, 'p', CMD);
    type_text(rt, words);
    press(rt, Key::Enter, Mods::NONE);
}

fn selected(rt: &Runtime<Window>) -> String {
    let environment = rt.state.workspace.selected_environment();
    environment.map_or_else(String::new, mockaw_desktop::state::OpenEnvironment::name)
}

fn routes(file: &Value) -> usize {
    file["routes"].as_array().map_or(0, Vec::len)
}

fn focused(rt: &Runtime<Window>) -> Option<String> {
    let focused = rt.elements().into_iter().find(|e| e.focused);
    focused.and_then(|e| e.accessible_name)
}

#[test]
fn a_menu_bar_is_in_the_window_only_where_the_system_has_none() {
    let folder = Folder::new();
    let (mut rt, ..) = two(&folder);
    click(&mut rt, "menuitem", "View");
    click(&mut rt, "menuitem", "Data Buckets");
    assert_eq!(rt.state.workspace.view, View::Data);

    rt.set_has_native_menubar(true);
    step(&mut rt);
    assert!(rt.find_by_role("menuitem", "View").is_err());
}

#[test]
fn the_shortcuts_of_mockoon_work() {
    let folder = Folder::new();
    let (mut rt, file, _) = two(&folder);

    shortcut(&mut rt, 'r', CMD_SHIFT);
    saved(&mut rt, &file, |f| routes(f) == 2);
    shortcut(&mut rt, 'd', CMD_SHIFT);
    saved(&mut rt, &file, |f| routes(f) == 3);
    let delete = Mods {
        alt: true,
        ..CMD_SHIFT
    };
    shortcut(&mut rt, 'u', delete);
    saved(&mut rt, &file, |f| routes(f) == 2);

    press(&mut rt, Key::Down, CMD);
    assert_eq!(selected(&rt), "Bank");
    press(&mut rt, Key::Down, CMD);
    assert_eq!(selected(&rt), "Bank");
    press(&mut rt, Key::Up, CMD);
    assert_eq!(selected(&rt), "Shop");

    shortcut(&mut rt, 's', CMD_SHIFT);
    wait(&mut rt, "the start", |w| {
        matches!(common::named(w, "Shop").server, Server::Running { .. })
    });
    shortcut(&mut rt, 'a', CMD_SHIFT);
    wait(&mut rt, "the other start", |w| {
        matches!(common::named(w, "Bank").server, Server::Running { .. })
    });
    shortcut(&mut rt, 'a', CMD_SHIFT);
    wait(&mut rt, "the stop", |w| {
        w.workspace
            .environments
            .iter()
            .all(|e| e.server == Server::Stopped)
    });

    shortcut(&mut rt, 'f', CMD_SHIFT);
    step(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("Filter the Routes"));
    type_text(&mut rt, "x");
    press(&mut rt, Key::Escape, Mods::NONE);
    assert_eq!(
        rt.state.workspace.document().map(|d| d.filter.as_str()),
        Some("")
    );

    // The system's menu has this one on macOS, which headless tests do not have.
    if cfg!(target_os = "macos") {
        return;
    }
    shortcut(&mut rt, ',', CMD);
    assert!(rt.find_by_role("dialog", "Settings").is_ok());
    // Nothing happens behind a dialog.
    press(&mut rt, Key::Down, CMD);
    assert_eq!(selected(&rt), "Shop");
    press(&mut rt, Key::Escape, Mods::NONE);
    assert!(rt.find_by_role("dialog", "Settings").is_err());
}

/// A window so narrow that the list of Routes is not beside the one that is shown.
fn narrow(folder: &Folder, environment: &Value) -> Runtime<Window> {
    let places = Places {
        data: Some(folder.0.clone()),
        mockoon: Vec::new(),
        update: None,
    };
    let launch = Launch {
        files: vec![folder.environment("shop.json", environment)],
        start: false,
    };
    let app = mockaw_desktop::app(places, move || launch);
    let mut rt = app.headless_runtime((900.0, 560.0), Env::new(true, 1.0));
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    rt
}

fn shown_route(rt: &Runtime<Window>) -> Option<&String> {
    rt.state.workspace.document()?.route.as_ref()
}

#[test]
fn what_needs_the_list_of_routes_shows_it_where_it_is_hidden() {
    let folder = Folder::new();
    let mut rt = narrow(&folder, &shop("Shop", 0));
    assert!(shown_route(&rt).is_some());
    shortcut(&mut rt, 'f', CMD_SHIFT);
    step(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("Filter the Routes"));
    assert_eq!(shown_route(&rt), None);

    ui::show_route(&mut rt);
    assert!(shown_route(&rt).is_some());
    from_palette(&mut rt, "add folder");
    assert_eq!(shown_route(&rt), None);
    assert!(common::shown(&rt).contains("New folder"));
}

#[test]
fn a_list_beside_the_route_is_filtered_there() {
    let folder = Folder::new();
    let (mut rt, ..) = two(&folder);
    shortcut(&mut rt, 'f', CMD_SHIFT);
    step(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("Filter the Routes"));
    assert!(shown_route(&rt).is_some());
}

#[test]
fn a_filter_that_is_not_there_is_not_offered() {
    let folder = Folder::new();
    let mut rt = narrow(
        &folder,
        &json!({ "name": "Empty", "port": 0, "routes": [] }),
    );
    let offered = |rt: &mut Runtime<Window>| {
        click(rt, "menuitem", "View");
        let named = |e: &ElementInfo| e.label.as_deref() == Some("Filter the List");
        let item = rt.elements().into_iter().find(named);
        let enabled = !item.expect("the item").disabled;
        press(rt, Key::Escape, Mods::NONE);
        enabled
    };
    assert!(!offered(&mut rt), "there is no Route");
    ui::view(&mut rt, "Logs");
    assert!(!offered(&mut rt), "there is no request");
}

/// Whether the menu Run offers the item, and whether the palette does.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn offered(rt: &mut Runtime<Window>, title: &str) -> [bool; 2] {
    click(rt, "menuitem", "Run");
    let named = |e: &ElementInfo| e.label.as_deref() == Some(title);
    let item = rt.elements().into_iter().find(named);
    let in_menu = !item.expect("the item").disabled;
    press(rt, Key::Escape, Mods::NONE);
    shortcut(rt, 'p', CMD);
    type_text(rt, title);
    step(rt);
    let in_palette = rt.find_by_role("option", title).is_ok();
    press(rt, Key::Escape, Mods::NONE);
    [in_menu, in_palette]
}

#[test]
fn a_server_command_is_offered_only_while_it_does_something() {
    const ONE: &str = "Start, Stop or Restart";
    const ALL: &str = "Start, Stop or Restart All";
    let folder = Folder::new();
    let (mut rt, ..) = two(&folder);
    let restarting = Server::Restarting {
        port: 3000,
        slow: false,
    };
    // `Shop` is the selected one. The commands are for it, and for both.
    for (shop, bank, one, all) in [
        (Server::Stopped, Server::Stopped, true, true),
        (Server::Running { port: 3000 }, Server::Starting, true, true),
        (Server::Starting, Server::Stopped, false, true),
        (restarting, Server::Stopping, false, false),
        (Server::Stopping, Server::Starting, false, false),
    ] {
        let at = format!("{shop:?}, {bank:?}");
        rt.update(|window, _| {
            let servers = [shop, bank];
            let entries = window.workspace.environments.iter_mut();
            for (entry, server) in entries.zip(servers) {
                entry.server = server;
            }
        });
        step(&mut rt);
        assert_eq!(offered(&mut rt, ONE), [one; 2], "{at}");
        assert_eq!(offered(&mut rt, ALL), [all; 2], "{at}");
    }
}

#[test]
fn what_changes_the_route_of_a_tab_shows_it() {
    let folder = Folder::new();
    let (mut rt, file, _) = two(&folder);
    let route = shown_route(&rt).cloned();
    ui::view(&mut rt, "Logs");
    from_palette(&mut rt, "add response");
    assert_eq!(rt.state.workspace.view, View::Routes);
    assert_eq!(shown_route(&rt), route.as_ref());
    ui::view(&mut rt, "Logs");
    shortcut(&mut rt, 'd', CMD_SHIFT);
    saved(&mut rt, &file, |f| routes(f) == 2);
    assert_eq!(rt.state.workspace.view, View::Routes);
    assert_ne!(shown_route(&rt), route.as_ref());
}

#[test]
fn a_field_keeps_the_keys_it_uses() {
    let folder = Folder::new();
    let (mut rt, ..) = two(&folder);
    tap(&mut rt, "path");
    press(&mut rt, Key::Down, CMD);
    assert_eq!(selected(&rt), "Shop");
    assert_eq!(focused(&rt).as_deref(), Some("Path"));
}

#[test]
fn the_palette_goes_to_what_is_typed() {
    let folder = Folder::new();
    let (mut rt, ..) = two(&folder);
    tap(&mut rt, "path");
    shortcut(&mut rt, 'p', CMD);
    assert_eq!(focused(&rt).as_deref(), Some("Search commands"));
    press(&mut rt, Key::Escape, Mods::NONE);
    step(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("Path"));

    shortcut(&mut rt, 'p', CMD);
    type_text(&mut rt, "env bank");
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(selected(&rt), "Bank");

    shortcut(&mut rt, 'p', CMD);
    type_text(&mut rt, "data buckets");
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(rt.state.workspace.view, View::Data);

    // The arrows mark another row than the first.
    shortcut(&mut rt, 'p', CMD);
    type_text(&mut rt, "environment: ");
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Up, Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(selected(&rt), "Shop");
}

#[test]
fn the_palette_lists_what_has_the_typed_text_in_one_piece_first() {
    let folder = Folder::new();
    let mut environment = shop("Shop", 0);
    let paths = [
        "o/r/d",
        "customers/:id/cards",
        "password/reset",
        "refunds",
        "orders",
    ];
    let routes = paths.iter().enumerate().map(|(n, path)| {
        let uuid = format!("00000000-0000-4000-8000-{n:012}");
        json!({ "uuid": uuid, "method": "get", "endpoint": path, "responses": [{}] })
    });
    environment["routes"] = routes.collect();
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    step(&mut rt);
    shortcut(&mut rt, 'p', CMD);
    type_text(&mut rt, "ord");
    step(&mut rt);
    let rows = rt.elements().into_iter().filter(|e| e.role == "option");
    let routes: Vec<String> = rows
        .filter_map(|e| e.accessible_name)
        .filter_map(|name| Some(name.strip_prefix("Route: GET /")?.to_owned()))
        .collect();
    assert_eq!(
        routes,
        [
            "orders (Shop)",
            "password/reset (Shop)",
            "o/r/d (Shop)",
            "customers/:id/cards (Shop)"
        ]
    );
}

#[test]
fn the_palette_finds_one_of_2000_routes() {
    let folder = Folder::new();
    let many: Vec<Value> = (0..2000)
        .map(|n| {
            let uuid = format!("00000000-0000-4000-8000-{n:012}");
            json!({ "uuid": uuid, "method": "get", "endpoint": format!("r{n}"), "responses": [{}] })
        })
        .collect();
    let mut environment = shop("Shop", 0);
    environment["routes"] = json!(many);
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    step(&mut rt);
    shortcut(&mut rt, 'p', CMD);
    type_text(&mut rt, "/r1999");
    press(&mut rt, Key::Enter, Mods::NONE);
    let document = rt.state.workspace.document();
    let route = document.and_then(|d| d.selected_route());
    assert_eq!(route.map(|r| r.endpoint.as_str()), Some("r1999"));
}

#[test]
fn a_route_is_copied_into_another_environment() {
    let folder = Folder::new();
    let (mut rt, _, bank) = two(&folder);
    shortcut(&mut rt, 'p', CMD);
    type_text(&mut rt, "duplicate route to");
    press(&mut rt, Key::Enter, Mods::NONE);
    step(&mut rt);
    click(&mut rt, "button", "Bank");
    assert_eq!(selected(&rt), "Bank");
    assert_eq!(rt.state.workspace.view, View::Routes);
    let written = saved(&mut rt, &bank, |f| routes(f) == 2);
    assert_eq!(written["routes"][1]["endpoint"], "hello");
    assert_ne!(written["routes"][1]["uuid"], written["routes"][0]["uuid"]);
}
