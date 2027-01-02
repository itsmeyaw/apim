//! The tabs of open Routes: how they open and close, where they are and what is remembered.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::fs;

use common::{Folder, wait, window};
use mockaw_core::Place;
use mockaw_desktop::Window;
use mockaw_desktop::state::{Action, Columns, Edit, View};
use rune::{ElementInfo, Key, Mods, PointerButton, Runtime};
use serde_json::{Value, json};
use ui::{loaded, overview, press, step};

fn route(n: u32) -> String {
    format!("11111111-1111-4111-8111-{n:012}")
}

fn shop(routes: u32) -> Value {
    let made = |n: u32| {
        json!({
            "uuid": route(n), "type": "http", "method": "get", "endpoint": format!("path-{n}"),
            "responses": [{ "uuid": format!("33333333-1111-4111-8111-{n:012}"), "default": true }],
        })
    };
    let children = (1..=routes).map(|n| json!({ "type": "route", "uuid": route(n) }));
    json!({
        "name": "Shop", "hostname": "127.0.0.1", "port": 0,
        "rootChildren": children.collect::<Vec<_>>(),
        "routes": (1..=routes).map(made).collect::<Vec<_>>(),
    })
}

/// The [`shop`] after another program took some of its Routes out of the file.
fn without(routes: u32, gone: &[u32]) -> Value {
    let mut shop = shop(routes);
    let gone: Vec<Value> = gone.iter().map(|&n| json!(route(n))).collect();
    for list in ["rootChildren", "routes"] {
        if let Some(all) = shop[list].as_array_mut() {
            all.retain(|one| !gone.contains(&one["uuid"]));
        }
    }
    shop
}

fn open(folder: &Folder, routes: u32) -> Runtime<Window> {
    let shop = folder.environment("shop.json", &shop(routes));
    let mut rt = window(folder, &[&shop]);
    wait(&mut rt, "the file", loaded);
    step(&mut rt);
    rt
}

fn send(rt: &mut Runtime<Window>, action: Action) {
    rt.update(|window, tx| window.dispatch(action, tx));
    step(rt);
}

fn show(rt: &mut Runtime<Window>, routes: impl IntoIterator<Item = u32>) {
    for n in routes {
        send(rt, Action::SelectRoute(route(n)));
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// The open Routes, and the one that is shown.
fn tabs(rt: &Runtime<Window>) -> (Vec<String>, Option<String>) {
    let document = rt.state.workspace.document().expect("loaded");
    (document.open.clone(), document.route.clone())
}

fn are(open: &[u32], shown: Option<u32>) -> (Vec<String>, Option<String>) {
    (open.iter().copied().map(route).collect(), shown.map(route))
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
/// The tab named `name`.
fn tab(rt: &Runtime<Window>, name: &str) -> ElementInfo {
    let mut all = rt.elements().into_iter();
    let tab = all.find(|e| e.role == "tab" && e.label.as_deref() == Some(name));
    tab.unwrap_or_else(|| panic!("no tab {name}"))
}

fn command(rt: &mut Runtime<Window>, key: Key, alt: bool) {
    let mods = Mods {
        cmd: true,
        alt,
        ..Mods::NONE
    };
    press(rt, key, mods);
}

#[test]
fn a_route_has_one_tab_and_closing_it_shows_the_one_beside_it() {
    let folder = Folder::new();
    let mut rt = open(&folder, 5);
    assert_eq!(tabs(&rt), are(&[], None));
    show(&mut rt, [1, 2, 3, 4, 2]);
    assert_eq!(tabs(&rt), are(&[1, 2, 3, 4], Some(2)));

    // One that is not shown.
    send(&mut rt, Action::CloseRoute(route(1)));
    assert_eq!(tabs(&rt), are(&[2, 3, 4], Some(2)));
    // The one on the right is next, then the one on the left, then the overview.
    command(&mut rt, Key::Command('w'), false);
    assert_eq!(tabs(&rt), are(&[3, 4], Some(3)));
    show(&mut rt, [4]);
    command(&mut rt, Key::Command('w'), false);
    assert_eq!(tabs(&rt), are(&[3], Some(3)));
    command(&mut rt, Key::Command('w'), false);
    assert_eq!(tabs(&rt), are(&[], None));
    assert_eq!(rt.state.workspace.view, View::Routes);
}

#[test]
fn a_deleted_route_has_no_tab_and_has_one_again_once_that_is_undone() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [1, 2]);
    send(&mut rt, Action::Edit(Edit::Delete(route(2))));
    assert_eq!(tabs(&rt), are(&[1], Some(1)));
    send(&mut rt, Action::Undo);
    let (open, shown) = tabs(&rt);
    assert!(open.contains(&route(2)), "{open:?}");
    assert_eq!(shown, Some(route(2)));
}

#[test]
fn a_tab_keeps_its_parts_while_the_line_before_it_comes_and_goes() {
    let folder = Folder::new();
    let mut rt = open(&folder, 4);
    show(&mut rt, 1..=4);
    rt.enable_key_warnings();
    // What a tab holds, by its path, which is what its hover, focus and motion belong to.
    let parts = |rt: &Runtime<Window>, n: u32| {
        let within = format!("/tab-{}/", route(n));
        let all = rt.elements().into_iter().filter(|e| !e.exiting);
        let parts = all.filter_map(|e| Some(e.path.split_once(&within)?.1.to_owned()));
        let (line, rest): (Vec<_>, Vec<_>) = parts.partition(|part| part == "tab-line");
        (line.len(), rest)
    };
    let (_, whole) = parts(&rt, 3);
    assert!(
        whole.iter().any(|part| part.ends_with("close")),
        "{whole:?}"
    );
    let mut lines = Vec::new();
    for shown in [3, 2, 1, 4] {
        rt.update(move |window, tx| window.dispatch(Action::SelectRoute(route(shown)), tx));
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
            assert_eq!(rt.key_warnings(), Some(&[][..]), "{shown} is shown");
        }
        let (line, rest) = parts(&rt, 3);
        assert_eq!(rest, whole, "{shown} is shown");
        lines.push(line);
    }
    assert_eq!(lines, [0, 0, 1, 1]);
}

#[test]
fn the_overview_keeps_the_tabs_and_a_press_on_one_goes_back() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [1, 2]);
    rt.click_by_role("tab", "Routes");
    step(&mut rt);
    assert_eq!(tabs(&rt), are(&[1, 2], None));
    assert!(tab(&rt, "Routes").item_selected);
    rt.click_by_role("tab", "Logs");
    step(&mut rt);
    rt.click_by_role("tab", "GET /path-1");
    step(&mut rt);
    assert_eq!(tabs(&rt), are(&[1, 2], Some(1)));
    assert_eq!(rt.state.workspace.view, View::Routes);
    assert!(tab(&rt, "GET /path-1").item_selected);
    assert!(!tab(&rt, "Routes").item_selected);
}

#[test]
fn the_keyboard_goes_from_tab_to_tab() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [1, 2]);
    send(&mut rt, Action::Show(View::Proxy));
    overview(&mut rt);

    command(&mut rt, Key::Right, true);
    assert_eq!(rt.state.workspace.view, View::Logs);
    command(&mut rt, Key::Right, true);
    assert_eq!(
        rt.state.workspace.view,
        View::Proxy,
        "the last page of Setup"
    );
    command(&mut rt, Key::Right, true);
    command(&mut rt, Key::Right, true);
    assert_eq!(tabs(&rt).1, Some(route(2)));
    command(&mut rt, Key::Right, true);
    assert_eq!(tabs(&rt).1, Some(route(2)), "there is none after the last");
    command(&mut rt, Key::Left, true);
    assert_eq!(tabs(&rt).1, Some(route(1)));

    rt.click_by_role("tab", "Setup");
    step(&mut rt);
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(rt.state.workspace.view, View::Routes);
    assert_eq!(tabs(&rt).1, Some(route(1)));
    press(&mut rt, Key::Left, Mods::NONE);
    assert_eq!(rt.state.workspace.view, View::Proxy);
}

#[test]
fn a_middle_click_closes_a_tab() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [1, 2]);
    let [x, y, width, height] = tab(&rt, "GET /path-1").rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    rt.button_down(x, y, PointerButton::Middle);
    rt.button_up(x, y, PointerButton::Middle);
    step(&mut rt);
    assert_eq!(tabs(&rt), are(&[2], Some(2)));
}

#[test]
fn the_tabs_begin_above_the_route_and_follow_the_divider() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [1]);
    for list in [248.0, 320.0] {
        let environments = 264.0;
        send(&mut rt, Action::Resize(Columns { environments, list }));
        let line = rt
            .elements()
            .into_iter()
            .find(|e| e.path.contains("list-columns") && e.key.as_deref() == Some("split-divider"));
        let [x, _, width, _] = line.expect("the divider").rect;
        let begins = tab(&rt, "GET /path-1").rect[0];
        assert!((begins - (x + width / 2.0)).abs() <= 1.0, "{begins} at {x}");
        let before = begins;
        send(&mut rt, Action::Show(View::Logs));
        assert_eq!(tab(&rt, "GET /path-1").rect[0], before);
        show(&mut rt, [1]);
    }
}

#[test]
fn tabs_that_do_not_fit_are_listed_and_can_be_closed_at_once() {
    let folder = Folder::new();
    let mut rt = open(&folder, 12);
    show(&mut rt, [1, 2]);
    assert!(!common::shown(&rt).contains("Close all"));
    show(&mut rt, 3..=12);
    // The one that is shown is in sight.
    let tab_ = tab(&rt, "GET /path-12").rect;
    let mut all = rt.elements().into_iter();
    let strip = all.find(|e| e.key.as_deref() == Some("open-routes"));
    let strip = strip.expect("the strip").rect;
    assert!(tab_[2] >= 111.9);
    assert!(tab_[0] + tab_[2] <= strip[0] + strip[2] + 1.0);

    rt.click("open-routes-more");
    step(&mut rt);
    rt.click_by_role("menuitem", "GET /path-3");
    step(&mut rt);
    assert_eq!(tabs(&rt).1, Some(route(3)));
    rt.click("open-routes-more");
    step(&mut rt);
    rt.click_by_role("menuitem", "Close all");
    step(&mut rt);
    assert_eq!(tabs(&rt), are(&[], None));
}

#[test]
fn open_tabs_are_remembered() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [3, 1]);
    let list = folder.0.join("environments.json");
    let read = || serde_json::from_str::<Value>(&fs::read_to_string(&list).ok()?).ok();
    let holds = |open: &[u32]| {
        let open = json!(open.iter().copied().map(route).collect::<Vec<_>>());
        read().is_some_and(|v| {
            let all = v["openRoutes"].as_object();
            all.is_some_and(|all| all.values().any(|routes| routes == &open))
        })
    };
    wait(&mut rt, "the list", |_| holds(&[3, 1]));
    drop(rt);

    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the file", loaded);
    assert_eq!(tabs(&rt), are(&[3, 1], Some(1)));
    drop(rt);

    // A list of an older version has the Route that was shown and no tabs.
    let mut older = read().expect("the list");
    older
        .as_object_mut()
        .expect("an object")
        .remove("openRoutes");
    fs::write(&list, older.to_string()).expect("written");
    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the file", loaded);
    assert_eq!(tabs(&rt), are(&[1], Some(1)));
}

/// Waits until the list that the app keeps says what `holds` looks for.
fn remembered(rt: &mut Runtime<Window>, folder: &Folder, holds: impl Fn(&Value) -> bool) {
    let list = folder.0.join("environments.json");
    wait(rt, "the list", |_| {
        fs::read_to_string(&list)
            .is_ok_and(|text| serde_json::from_str(&text).is_ok_and(|value| holds(&value)))
    });
}

#[test]
fn a_route_deleted_while_the_app_was_closed_gives_way_to_the_tab_beside_it() {
    for (gone, left, shown) in [
        (&[2][..], &[1, 3][..], Some(3)),
        (&[2, 3], &[1], Some(1)),
        (&[1], &[2, 3], Some(2)),
        (&[1, 2, 3], &[], None),
    ] {
        let folder = Folder::new();
        let mut rt = open(&folder, 4);
        show(&mut rt, [1, 2, 3, 2]);
        let two = json!(route(2));
        remembered(&mut rt, &folder, |list| {
            let shown = list["selectedRoutes"].as_object();
            shown.is_some_and(|all| all.values().any(|one| *one == two))
        });
        drop(rt);

        folder.environment("shop.json", &without(4, gone));
        let mut rt = window(&folder, &[]);
        wait(&mut rt, "the file", loaded);
        assert_eq!(tabs(&rt), are(left, shown), "without {gone:?}");
    }
}

#[test]
fn tabs_stay_when_another_program_changes_the_file() {
    let folder = Folder::new();
    let mut rt = open(&folder, 4);
    show(&mut rt, [3, 1, 2, 1]);
    let routes = |window: &Window| {
        let document = window.workspace.document();
        document.map_or(0, |d| d.environment.routes.len())
    };

    folder.environment("shop.json", &shop(5));
    wait(&mut rt, "a Route more", |w| routes(w) == 5);
    assert_eq!(tabs(&rt), are(&[3, 1, 2], Some(1)));

    // The one that is shown and one that is not.
    folder.environment("shop.json", &without(5, &[1, 3]));
    wait(&mut rt, "two Routes less", |w| routes(w) == 3);
    step(&mut rt);
    assert_eq!(tabs(&rt), are(&[2], Some(2)));
    assert!(tab(&rt, "GET /path-2").item_selected);

    // From the overview it stays the overview.
    overview(&mut rt);
    folder.environment("shop.json", &shop(4));
    wait(&mut rt, "the Routes again", |w| routes(w) == 4);
    assert_eq!(tabs(&rt), are(&[2], None));
}

#[test]
fn a_tab_follows_its_route_when_that_is_renamed_or_moved() {
    let folder = Folder::new();
    let mut rt = open(&folder, 3);
    show(&mut rt, [3, 1]);
    ui::retype(&mut rt, "path", "renamed");
    assert!(tab(&rt, "GET /renamed").item_selected);
    assert_eq!(tabs(&rt), are(&[3, 1], Some(1)));

    // The tabs are in the order in which they were opened, wherever their Routes are.
    let (uuid, down) = (route(1), true);
    send(&mut rt, Action::Edit(Edit::Step { uuid, down }));
    assert_eq!(tabs(&rt), are(&[3, 1], Some(1)));
    send(&mut rt, Action::Edit(Edit::AddFolder(None)));
    let document = rt.state.workspace.document().expect("loaded");
    let folder_uuid = document.environment.folders[0].uuid.clone();
    let into = Edit::Move(route(3), Place::End(Some(folder_uuid)));
    send(&mut rt, Action::Edit(into));
    assert_eq!(tabs(&rt), are(&[3, 1], Some(1)));
    assert!(!tab(&rt, "GET /path-3").item_selected);

    // The same done by another program.
    wait(&mut rt, "the save", |w| {
        let entry = w.workspace.selected_environment();
        entry.is_some_and(|e| !e.save.dirty())
    });
    let mut theirs = shop(3);
    theirs["routes"][2]["endpoint"] = json!("theirs");
    folder.environment("shop.json", &theirs);
    wait(&mut rt, "their file", |w| {
        let document = w.workspace.document();
        document.is_some_and(|d| d.environment.routes[2].endpoint == "theirs")
    });
    step(&mut rt);
    assert_eq!(tabs(&rt), are(&[3, 1], Some(1)));
    assert!(!tab(&rt, "GET /theirs").item_selected);
    assert!(tab(&rt, "GET /path-1").item_selected);
}

#[test]
fn two_environments_with_the_same_routes_have_tabs_of_their_own() {
    let folder = Folder::new();
    let mut bank = shop(3);
    bank["name"] = json!("Bank");
    bank["routes"][0]["endpoint"] = json!("account");
    let files = [("shop.json", &shop(3)), ("bank.json", &bank)];
    let files = files.map(|(name, file)| folder.environment(name, file));
    let mut rt = window(&folder, &[&files[0], &files[1]]);
    wait(&mut rt, "the files", loaded);
    step(&mut rt);
    let select = |rt: &mut Runtime<Window>, name: &str| {
        let id = common::named(&rt.state, name).id;
        send(rt, Action::Select(id));
    };
    let path = |rt: &Runtime<Window>| {
        let document = rt.state.workspace.document().expect("loaded");
        document.selected_route().map(|r| r.endpoint.clone())
    };

    select(&mut rt, "Shop");
    show(&mut rt, [2, 1]);
    select(&mut rt, "Bank");
    assert_eq!(tabs(&rt), are(&[], None));
    show(&mut rt, [1, 3, 1]);
    assert!(tab(&rt, "GET /account").item_selected);

    // The same Route is shown in both, and each has its own path in the field.
    ui::retype(&mut rt, "path", "balance");
    select(&mut rt, "Shop");
    assert_eq!(tabs(&rt), are(&[2, 1], Some(1)));
    assert_eq!(path(&rt).as_deref(), Some("path-1"));
    assert!(tab(&rt, "GET /path-1").item_selected);
    ui::retype(&mut rt, "path", "basket");
    send(&mut rt, Action::CloseRoute(route(2)));
    select(&mut rt, "Bank");
    assert_eq!(tabs(&rt), are(&[1, 3], Some(1)));
    assert_eq!(path(&rt).as_deref(), Some("balance"));
    send(&mut rt, Action::Edit(Edit::Delete(route(1))));
    assert_eq!(tabs(&rt), are(&[3], Some(3)));
    select(&mut rt, "Shop");
    assert_eq!(tabs(&rt), are(&[1], Some(1)));

    wait(&mut rt, "the saves", |w| {
        w.workspace.unsaved().next().is_none()
    });
    remembered(&mut rt, &folder, |list| {
        let all = list["openRoutes"].as_object();
        all.is_some_and(|all| {
            all.values()
                .all(|open| open.as_array().map(Vec::len) == Some(1))
        })
    });
    drop(rt);
    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the files", loaded);
    assert_eq!(tabs(&rt), are(&[1], Some(1)));
    select(&mut rt, "Bank");
    assert_eq!(tabs(&rt), are(&[3], Some(3)));
}
