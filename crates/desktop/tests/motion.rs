//! What moves, from where, and what does not. `docs/motion.md` has the rules. Time goes by in
//! frames of a sixtieth of a second.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::collections::BTreeMap;
use std::net::TcpListener;

use common::{Folder, wait, window};
use mockaw_desktop::Window;
use mockaw_desktop::state::{Action, Columns, Server, View};
use rune::{ElementInfo, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use ui::loaded;

const FRAME: f64 = 1.0 / 60.0;
/// Frames after which nothing may still be moving: a third of a second.
const LONG: usize = 20;
const FOLDER: &str = "77777777-7777-4777-8777-777777777777";

fn route(n: u32) -> String {
    format!("11111111-1111-4111-8111-{n:012}")
}

/// Two lists of headers, two Responses for each Route, and a Folder between two Routes.
fn shop() -> Value {
    let headers = json!([{ "key": "X-A", "value": "1" }, { "key": "X-B", "value": "2" }]);
    let made = |n: u32| {
        json!({
            "uuid": route(n), "type": "http", "method": "get", "endpoint": format!("path-{n}"),
            "responses": [
                { "uuid": format!("33333333-1111-4111-8111-{n:012}"), "default": true,
                  "headers": headers, "body": "{}" },
                { "uuid": format!("44444444-1111-4111-8111-{n:012}"), "statusCode": 404 },
            ],
        })
    };
    let child = |n: u32| json!({ "type": "route", "uuid": route(n) });
    json!({
        "name": "Shop", "hostname": "127.0.0.1", "port": 0, "headers": headers,
        "proxyReqHeaders": headers,
        "folders": [{ "uuid": FOLDER, "name": "Orders", "children": [child(2), child(3)] }],
        "rootChildren": [child(1), { "type": "folder", "uuid": FOLDER }, child(4)],
        "routes": [made(1), made(2), made(3), made(4)],
        "data": [{ "id": "abcd", "name": "Things", "value": "[]" }],
        "callbacks": [{ "uuid": "22222222-2222-4222-8222-222222222222", "id": "cb01",
                        "name": "Notify", "uri": "http://a.test", "method": "post" }],
    })
}

fn rest(rt: &mut Runtime<Window>) {
    for _ in 0..60 {
        rt.frame(FRAME);
    }
}

fn open(folder: &Folder) -> Runtime<Window> {
    let shop = folder.environment("shop.json", &shop());
    let bank = folder.environment("bank.json", &common::shop("Bank", 0));
    let mut rt = window(folder, &[&shop, &bank]);
    wait(&mut rt, "the files", loaded);
    ui::show_route(&mut rt);
    rest(&mut rt);
    rt
}

type Film = Vec<Vec<ElementInfo>>;

/// The next `frames` of the window, after the one it is at.
fn film(rt: &mut Runtime<Window>, frames: usize) -> Film {
    let mut film = vec![rt.elements()];
    for _ in 0..frames {
        rt.frame(FRAME);
        film.push(rt.elements());
    }
    film
}

/// What was somewhere else, or less visible, in `film` than at its end, and by how much at most:
/// to the right, down, and in opacity. What leaves is compared with where it was at the start.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn moves(film: &Film) -> BTreeMap<String, [f32; 3]> {
    let end = film.last().expect("a frame");
    let mut found = BTreeMap::<String, [f32; 3]>::new();
    let mut started = BTreeMap::new();
    for e in film.iter().flatten().filter(|e| e.exiting) {
        started.entry(e.path.clone()).or_insert_with(|| e.clone());
    }
    let ends: BTreeMap<_, _> = end.iter().map(|e| (e.path.clone(), e.clone())).collect();
    for e in film.iter().flatten() {
        let (name, rest) = if e.exiting {
            (format!("{} leaves", e.path), started.get(&e.path))
        } else {
            (e.path.clone(), ends.get(&e.path))
        };
        let Some(rest) = rest else { continue };
        let by = [
            e.rect[0] - rest.rect[0],
            e.rect[1] - rest.rect[1],
            e.opacity - rest.opacity,
        ];
        if by[0].abs() > 0.1 || by[1].abs() > 0.1 || by[2].abs() > 0.01 {
            let most = found.entry(name).or_default();
            for (most, by) in most.iter_mut().zip(by) {
                if by.abs() > most.abs() {
                    *most = by;
                }
            }
        }
    }
    found
}

/// Checks that nothing moves but what is in one of `places`.
fn only(film: &Film, places: &[&str]) {
    let others: Vec<_> = moves(film)
        .into_iter()
        .filter(|(path, _)| !places.iter().any(|place| path.contains(place)))
        .map(|(path, by)| format!("{path} by {by:?}"))
        .collect();
    assert!(others.is_empty(), "also moves:\n{}", others.join("\n"));
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
fn moved(film: &Film, path: &str) -> [f32; 3] {
    let moves = moves(film);
    let found = moves.iter().find(|(p, _)| p.ends_with(path));
    *found
        .unwrap_or_else(|| panic!("{path} does not move, only {:#?}", moves.keys()))
        .1
}

/// Presses the tab of `within` whose name begins with `name`, and is at the first frame after it.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn tab(rt: &mut Runtime<Window>, within: &str, name: &str) {
    let tab = rt.elements().into_iter().find_map(|e| {
        let full = e.accessible_name.filter(|full| full.starts_with(name))?;
        (e.role == "tab" && e.path.contains(within)).then_some(full)
    });
    rt.click_by_role_in(within, "tab", &tab.expect("the tab"));
}

/// Clicks the menu entry `name` as a hand does, over a few frames.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn pick(rt: &mut Runtime<Window>, name: &str) {
    rest(rt);
    let entry = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "menuitem" && e.accessible_name.as_deref() == Some(name));
    let [x, y, ..] = entry.expect("the entry").rect;
    let (x, y) = (x + 10.0, y + 10.0);
    rt.pointer_move(x, y);
    rt.frame(FRAME);
    rt.pointer_down(x, y);
    rt.frame(FRAME);
    rt.pointer_up(x, y);
    rt.frame(FRAME);
}

fn show(rt: &mut Runtime<Window>, action: Action) {
    rt.update(move |window, tx| window.dispatch(action, tx));
    rt.frame(FRAME);
}

fn key(rt: &mut Runtime<Window>, key: Key, cmd: bool) {
    let mods = Mods { cmd, ..Mods::NONE };
    rt.key(KeyEvent { key, mods });
    rt.frame(FRAME);
}

/// Where everything is.
fn places(rt: &Runtime<Window>) -> BTreeMap<String, String> {
    let place = |e: ElementInfo| (e.path, format!("{:.1?}", e.rect));
    rt.elements().into_iter().map(place).collect()
}

#[test]
fn a_tab_comes_from_its_own_side() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let cases = [
        ("response-tabs", "Rules", "tab-content/Rules", 1.0),
        ("response-tabs", "Headers", "tab-content/Headers", -1.0),
        ("views", "Logs", "view/Logs", -1.0),
        ("views", "Setup", "view/Setup", 1.0),
        ("views", "Routes", "view/Routes", -1.0),
        ("views", "GET /path-1", "view/Route", 1.0),
        ("views", "Setup", "view/Setup", -1.0),
        ("callback-tabs", "Headers", "callback-content/headers", 1.0),
    ];
    for (within, name, comes, way) in cases {
        if within == "callback-tabs" {
            show(&mut rt, Action::Show(View::Callbacks));
            rest(&mut rt);
        }
        tab(&mut rt, within, name);
        let film = film(&mut rt, LONG);
        only(&film, &[comes]);
        let [x, y, fade] = moved(&film, comes);
        assert!((4.0..=12.0).contains(&(x * way)), "{name} comes from {x}");
        assert!(y.abs() < 0.1 && fade < -0.5, "{name}: {y}, {fade}");
        let leaving = film.iter().flatten().filter(|e| e.exiting).count();
        assert_eq!(leaving, 0, "what {name} replaces is gone at once");
        for (path, [x, ..]) in moves(&film) {
            assert!(x.abs() <= 12.0, "{path} moves within what moves: {x}");
        }
    }
}

#[test]
fn a_choice_made_in_the_middle_of_a_move_goes_on_from_there() {
    let folder = Folder::new();
    let settings = || {
        let mut rt = open(&folder);
        rt.click("app-settings");
        rest(&mut rt);
        rt
    };
    let mut rt = settings();
    let at_first = places(&rt);
    rt.click_by_role_in("theme", "radio", "Light");
    let mut film = film(&mut rt, 3);
    let before = film.len();
    rt.click_by_role_in("theme", "radio", "System");
    film.extend(self::film(&mut rt, LONG));
    let x = |frame: &Vec<ElementInfo>| {
        let mut elements = frame.iter();
        let indicator = elements.find(|e| e.path.ends_with("theme/indicator"));
        indicator.expect("the indicator").rect[0]
    };
    let all: Vec<f32> = film.iter().map(x).collect();
    let (there, back) = all.split_at(before);
    let turned = there.last().expect("a frame") - back.first().expect("a frame");
    let way = there.last().expect("a frame") - there.first().expect("a frame");
    assert!(
        turned.abs() < way.abs(),
        "jumps by {turned} after {way}: {all:?}"
    );
    only(&film, &["theme/indicator"]);
    rest(&mut rt);
    assert_eq!(at_first, places(&rt));
}

#[test]
fn another_route_response_or_environment_is_there_at_once() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let row = format!("route-list-item-{}", route(4));
    rt.click(&row);
    only(&film(&mut rt, LONG), &["open-routes/"]);
    rt.click_by_role("option", "Response 404 Not Found");
    only(&film(&mut rt, LONG), &[]);
    let item = rt.elements().into_iter().find(|e| {
        e.accessible_name
            .as_deref()
            .is_some_and(|n| n.starts_with("Bank"))
    });
    let item = item.expect("the other Environment");
    rt.click_by_role(item.role, &item.accessible_name.expect("a name"));
    only(&film(&mut rt, LONG), &[]);
}

#[test]
fn the_tabs_of_routes_fade_in_and_close_up() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let place = |n: u32| format!("/place-{}", route(n));
    for n in [2, 3, 4] {
        rt.click(&format!("route-list-item-{}", route(n)));
        let film = film(&mut rt, LONG);
        only(&film, &["open-routes/"]);
        let [x, y, fade] = moved(&film, &place(n));
        assert!(x.abs() < 0.1 && y.abs() < 0.1 && fade < -0.5, "{x} {fade}");
    }

    // The others slide to the left, where the closed one was.
    let close = |rt: &Runtime<Window>, n: u32| {
        let close = format!("tab-{}/", route(n));
        let mut all = rt.elements().into_iter();
        let button = all.find(|e| e.path.contains(&close) && e.role == "button");
        button.expect("the button").rect
    };
    let [x, y, width, height] = close(&rt, 2);
    let at = (x + width / 2.0, y + height / 2.0);
    rt.pointer_move(at.0, at.1);
    rest(&mut rt);
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    let film = film(&mut rt, LONG);
    only(&film, &["open-routes/"]);
    assert!(moved(&film, &place(3))[0] > 50.0);

    // With the keyboard they are there at once.
    key(&mut rt, Key::Command('w'), true);
    only(&self::film(&mut rt, LONG), &[]);
    let open = &rt.state.workspace.document().expect("loaded").open;
    assert_eq!(open, &[route(1), route(3)]);
}

#[test]
fn what_the_keyboard_does_is_done_at_once() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    tab(&mut rt, "response-tabs", "Headers");
    rest(&mut rt);
    let shortcuts = [
        (Key::Right, false),
        (Key::Left, false),
        (Key::Command('p'), true),
        (Key::Escape, false),
        (Key::Command(','), true),
        (Key::Escape, false),
    ];
    // On macOS the settings' shortcut is in the system's menu, which a test does not have.
    let here = if cfg!(target_os = "macos") { 4 } else { 6 };
    for (pressed, cmd) in shortcuts.into_iter().take(here) {
        let before = places(&rt);
        key(&mut rt, pressed.clone(), cmd);
        only(&film(&mut rt, LONG), &["scroll-bar", "actions-"]);
        assert!(before != places(&rt), "{pressed:?} does nothing");
    }
}

#[test]
fn a_notice_comes_from_the_edge_it_is_at() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    show(&mut rt, Action::Failed("Something went wrong".to_owned()));
    let film = film(&mut rt, LONG);
    only(&film, &["/messages"]);
    let [x, y, fade] = moved(&film, "/messages");
    assert!(x.abs() < 0.1 && (-6.0..-2.0).contains(&y) && fade < -0.5);

    rt.click("route-more");
    rest(&mut rt);
    rt.click_by_role("menuitem", "Delete");
    only(&self::film(&mut rt, LONG), &[]);
    rt.click_by_role("menuitem", "Confirm delete");
    let film = self::film(&mut rt, LONG);
    only(&film, &["toast-region", "actions-", "route-menu"]);
    let [x, y, fade] = moved(&film, "toast-region/undo-1");
    assert!(x.abs() < 0.1 && (4.0..=12.0).contains(&y) && fade < -0.5);
}

#[test]
fn a_menu_opens_at_once_and_fades_out_and_a_dialog_fades_in_where_it_is() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    rt.click("add-route");
    let film = film(&mut rt, LONG);
    only(&film, &["scroll-bar"]);
    pick(&mut rt, "HTTP Route");
    let film = self::film(&mut rt, LONG);
    moved(&film, "route-menu-menu leaves");

    rt.click("app-settings");
    let film = self::film(&mut rt, LONG);
    let dialog = moved(&film, "preferences-dialog-layer");
    assert!(dialog[0].abs() < 0.1 && dialog[1].abs() < 0.1 && dialog[2] < -0.5);
}

#[test]
fn rows_step_aside_for_a_dragged_one_and_else_are_there_at_once() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    rt.click(&format!("actions-{}", route(1)));
    pick(&mut rt, "Duplicate");
    only(
        &film(&mut rt, LONG),
        &["route-menu", "late-", "open-routes/"],
    );
    for _ in 0..2 {
        rt.click(&format!("route-list-item-{FOLDER}"));
        only(&film(&mut rt, LONG), &["late-"]);
    }

    let row = |rt: &Runtime<Window>, n: u32| {
        let inner = format!("route-list-item-{}/inner", route(n));
        let row = rt.elements().into_iter().find(|e| e.path.ends_with(&inner));
        row.expect("the row").rect
    };
    let [x, y, _, height] = row(&rt, 3);
    let middle = (x + 80.0, y + height / 2.0);
    rt.pointer_move(middle.0, middle.1);
    rt.frame(FRAME);
    rt.pointer_down(middle.0, middle.1);
    rt.frame(FRAME);
    let mut film = Film::new();
    for by in [2.0, 8.0, 16.0, 24.0, 32.0] {
        rt.pointer_move(middle.0, middle.1 + by);
        rt.frame(FRAME);
        let dragged = row(&rt, 3)[1] - y;
        // A press that hardly moves is not a drag yet.
        assert!(
            by < 5.0 || (dragged - by).abs() < 1.0,
            "{dragged}, not {by}"
        );
        film.push(rt.elements());
    }
    film.extend(self::film(&mut rt, LONG));
    // All of the row glides aside, its text with it.
    let inner = format!("route-list-item-{0}/inner", route(4));
    for part in [inner.clone(), format!("{inner}/row-{}", route(4))] {
        let frames = film.iter().flatten().filter(|e| e.path.ends_with(&part));
        let tops: Vec<_> = frames.map(|e| e.rect[1]).collect();
        let steps: Vec<_> = tops.windows(2).map(|two| two[0] - two[1]).collect();
        let most = steps.iter().copied().fold(0.0, f32::max);
        assert!(
            tops[0] - tops[tops.len() - 1] > 20.0 && most < 10.0,
            "{tops:?}"
        );
    }
}

#[test]
fn dragging_a_divider_is_followed_at_once() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    show(
        &mut rt,
        Action::Resize(Columns {
            environments: 300.0,
            list: 220.0,
        }),
    );
    only(&film(&mut rt, LONG), &[]);
}

#[test]
fn the_buttons_of_what_is_hovered_fade_in_and_are_gone_at_once() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    // A tab that is not the one shown.
    rt.click(&format!("route-list-item-{}", route(2)));
    rest(&mut rt);
    let button = |rt: &Runtime<Window>, name: &str| {
        let mut all = rt.elements().into_iter();
        let button = all.find(|e| {
            e.role == "button"
                && e.accessible_name
                    .as_deref()
                    .is_some_and(|n| n.starts_with(name))
        });
        button.expect(name)
    };
    let names = [
        "Actions for GET /path-4",
        "Actions for the Response 404",
        "Actions for Bank",
        "Close GET /path-1",
    ];
    for less in [false, true] {
        rt.set_system_reduced_motion(less);
        for name in names {
            rt.pointer_move(1.0, 1.0);
            rest(&mut rt);
            let there = button(&rt, name);
            assert!(there.opacity < 0.01, "{name} shows");
            let [x, y, width, height] = there.rect;
            rt.pointer_move(x + width / 2.0, y + height / 2.0);
            let mut seen = Vec::new();
            for _ in 0..LONG {
                rt.frame(FRAME);
                let now = button(&rt, name);
                assert_eq!(now.rect, there.rect, "{name} moves");
                seen.push(now.opacity);
            }
            // A tenth of a second is six frames.
            let fades = seen[0] < 0.5 && seen[3] < 0.95 && seen[5] > 0.99;
            assert!(fades && seen.is_sorted(), "{name}, less {less}: {seen:?}");

            rt.pointer_move(1.0, 1.0);
            rt.frame(FRAME);
            let left = button(&rt, name).opacity;
            assert!(left < 0.01, "{name}, less {less}: still {left}");
        }
    }
}

#[test]
fn nothing_moves_for_who_wants_less_motion() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    rt.set_system_reduced_motion(true);
    rest(&mut rt);
    let still = |rt: &mut Runtime<Window>| {
        for (path, [x, y, _]) in moves(&film(rt, LONG)) {
            assert!(x.abs() < 0.1 && y.abs() < 0.1, "{path} moves by {x}, {y}");
        }
    };
    for name in ["Rules", "Body"] {
        tab(&mut rt, "response-tabs", name);
        still(&mut rt);
    }
    for name in ["Setup", "Routes", "GET /path-1"] {
        tab(&mut rt, "views", name);
        still(&mut rt);
    }
    rt.click(&format!("route-list-item-{FOLDER}"));
    still(&mut rt);
    rt.click("add-route");
    still(&mut rt);
    pick(&mut rt, "Folder");
    still(&mut rt);
    show(&mut rt, Action::Failed("Something went wrong".to_owned()));
    still(&mut rt);
    show(&mut rt, Action::Show(View::Settings));
    still(&mut rt);
}

#[test]
fn what_moves_is_at_its_end_once_less_motion_is_wanted() {
    type Moving = fn(&mut Runtime<Window>);
    let cases: [(&str, Moving); 5] = [
        ("a view", |rt| tab(rt, "views", "Logs")),
        ("a Response tab", |rt| tab(rt, "response-tabs", "Rules")),
        ("a switch", |rt| {
            tab(rt, "response-tabs", "Settings");
            rest(rt);
            rt.click_by_role("switch", "Disable templating");
        }),
        ("a notice", |rt| {
            show(rt, Action::Failed("Something went wrong".to_owned()));
        }),
        ("rows", |rt| {
            let row = format!("route-list-item-{}/inner", route(3));
            let row = rt.elements().into_iter().find(|e| e.path.ends_with(&row));
            let [x, y, _, height] = row.map_or([0.0; 4], |e| e.rect);
            let middle = (x + 80.0, y + height / 2.0);
            rt.pointer_move(middle.0, middle.1);
            rt.frame(FRAME);
            rt.pointer_down(middle.0, middle.1);
            rt.frame(FRAME);
            for by in [2.0, 8.0, 16.0, 24.0, 32.0] {
                rt.pointer_move(middle.0, middle.1 + by);
                rt.frame(FRAME);
            }
        }),
    ];
    for (name, start) in cases {
        for less in [false, true] {
            let folder = Folder::new();
            let mut rt = open(&folder);
            start(&mut rt);
            rt.frame(FRAME);
            if less {
                rt.set_system_reduced_motion(true);
                rt.frame(FRAME);
            }
            let film = film(&mut rt, LONG);
            let moving = moves(&film)
                .values()
                .any(|by| by[0].abs() > 0.1 || by[1].abs() > 0.1);
            assert_eq!(moving, !less, "{name}: {:#?}", moves(&film));
        }
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn server_button(rt: &Runtime<Window>) -> ElementInfo {
    let mut elements = rt.elements().into_iter();
    let button = elements.find(|e| e.path.ends_with("/start-stop") && !e.exiting);
    button.expect("the button")
}

#[test]
fn the_server_button_keeps_its_place_and_says_what_goes_on() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    ui::overview(&mut rt);
    let cases = [
        (Server::Stopped, Server::Starting, "Start", "Starting"),
        (
            Server::Running { port: 1 },
            Server::Stopping,
            "Stop",
            "Stopping",
        ),
    ];
    for (rest, working, name, doing) in cases {
        let mut set = |server| {
            rt.update(move |window, _| window.workspace.environments[0].server = server);
            rt.frame(FRAME);
            server_button(&rt)
        };
        let (before, during) = (set(rest), set(working));
        assert_eq!(during.rect, before.rect, "{name}");
        assert_eq!(before.accessible_name.as_deref(), Some(name));
        let said = format!("{doing} the Mock Server");
        assert_eq!(during.accessible_name, Some(said));
        assert!(during.busy && during.disabled && !before.busy, "{name}");
        let why = format!("The Mock Server is {}.", doing.to_lowercase());
        assert_eq!(during.help, Some(why));
    }
}

#[test]
fn the_server_button_keeps_the_focus() {
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let mut shop = shop();
    shop["port"] = taken.local_addr().expect("the address").port().into();
    let folder = Folder::new();
    let mut rt = window(&folder, &[&folder.environment("shop.json", &shop)]);
    wait(&mut rt, "the file", loaded);
    rest(&mut rt);
    for _ in 0..40 {
        if server_button(&rt).focused {
            break;
        }
        key(&mut rt, Key::Tab, false);
    }
    let mut enter = |name: &str, done: fn(&Server) -> bool| {
        assert!(server_button(&rt).focused, "before {name}");
        key(&mut rt, Key::Enter, false);
        assert!(server_button(&rt).focused, "until {name}");
        wait(&mut rt, name, |w| done(&w.workspace.environments[0].server));
        rest(&mut rt);
        let button = server_button(&rt);
        assert_eq!(button.accessible_name.as_deref(), Some(name));
        assert!(button.focused, "{name}");
    };
    enter("Start", |server| matches!(server, Server::Failed(_)));
    drop(taken);
    enter("Stop", |server| matches!(server, Server::Running { .. }));
    enter("Start", |server| *server == Server::Stopped);
}
