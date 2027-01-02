//! Where the keyboard goes when something is added.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::fs;

use common::{Folder, get, named, port, wait};
use mockaw_core::Environment;
use mockaw_desktop::state::{Action, Document, LogsAction, Server, ServerAction, View};
use mockaw_desktop::{Launch, Places, Window};
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use ui::{click, loaded, press, step, tab};

const CMD: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};
const CMD_SHIFT: Mods = Mods { shift: true, ..CMD };
const USUAL: (f32, f32) = (1100.0, 720.0);
/// The list of Routes is not beside the one that is shown.
const NARROW: (f32, f32) = (900.0, 560.0);
const INNER: &str = "ffffffff-0000-4000-8000-000000000001";

/// Routes enough to scroll, a Folder, and one each of what has a name.
fn environment() -> Value {
    let uuid = |n: usize| format!("aaaaaaaa-0000-4000-8000-{n:012}");
    let routes: Vec<Value> = (0..60)
        .map(|n| {
            json!({
                "uuid": uuid(n), "type": "http", "method": "get", "endpoint": format!("r{n}"),
                "responses": [{ "label": "Fine", "default": true }],
            })
        })
        .collect();
    let mut children = vec![json!({ "type": "folder", "uuid": INNER })];
    children.extend((1..60).map(|n| json!({ "type": "route", "uuid": uuid(n) })));
    json!({
        "name": "Shop", "hostname": "127.0.0.1", "port": 0, "routes": routes,
        "folders": [{
            "uuid": INNER, "name": "Inner",
            "children": [{ "type": "route", "uuid": uuid(0) }],
        }],
        "rootChildren": children,
        "data": [{ "uuid": uuid(100), "id": "one1", "name": "One", "value": "[]" }],
        "callbacks": [{ "uuid": uuid(200), "id": "two2", "name": "Two", "uri": "/" }],
    })
}

fn opened(folder: &Folder, size: (f32, f32)) -> Runtime<Window> {
    let places = Places {
        data: Some(folder.0.clone()),
        mockoon: Vec::new(),
        update: None,
    };
    let launch = Launch {
        files: vec![folder.environment("shop.json", &environment())],
        start: false,
    };
    let app = mockaw_desktop::app(places, move || launch);
    let mut rt = app.headless_runtime(size, Env::new(true, 1.0));
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<Window>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn document(rt: &Runtime<Window>) -> &Document {
    rt.state.workspace.document().expect("a document")
}

/// The keys as they come from the system, with no frame between them.
fn at_once(rt: &mut Runtime<Window>, text: &str) {
    for c in text.chars() {
        rt.key(KeyEvent::from(Key::Text(c.to_string())));
    }
}

fn focused(rt: &Runtime<Window>) -> Option<ElementInfo> {
    let mut elements = rt.elements().into_iter();
    elements.find(|e| !e.exiting && e.focused)
}

/// The path of what has the keyboard.
fn at(rt: &Runtime<Window>) -> String {
    focused(rt).map_or_else(|| "nothing".to_owned(), |e| format!("{}/", e.path))
}

fn palette(rt: &mut Runtime<Window>, words: &str) {
    press(rt, Key::Command('p'), CMD);
    at_once(rt, words);
    rt.key(KeyEvent::from(Key::Enter));
}

/// Presses the button keyed `key` with the keyboard.
fn button(rt: &mut Runtime<Window>, key: &str) {
    let key = key.to_owned();
    rt.update(move |_, tx| tx.focus(key, true));
    step(rt);
    rt.key(KeyEvent::from(Key::Enter));
}

/// Opens the menu of the button keyed `key` and takes the choice that begins with `words`.
fn choice(rt: &mut Runtime<Window>, key: &str, words: &str) {
    button(rt, key);
    step(rt);
    at_once(rt, words);
    step(rt);
    rt.key(KeyEvent::from(Key::Enter));
}

fn shortcut(rt: &mut Runtime<Window>, key: char) {
    rt.key(KeyEvent {
        key: Key::Command(key),
        mods: CMD_SHIFT,
    });
}

fn show(rt: &mut Runtime<Window>, view: View) {
    rt.update(move |window, tx| window.dispatch(Action::Show(view), tx));
    settle(rt);
}

fn path(d: &Document) -> Option<&str> {
    Some(d.selected_route()?.endpoint.as_str())
}

fn folder_name(d: &Document) -> Option<&str> {
    let folder = d.environment.folders.iter().find(|f| f.uuid != INNER)?;
    Some(&folder.name)
}

fn response(d: &Document) -> Option<&str> {
    Some(&d.selected_response()?.label)
}

fn bucket(d: &Document) -> Option<&str> {
    Some(&d.selected_bucket()?.name)
}

fn callback(d: &Document) -> Option<&str> {
    Some(&d.selected_callback()?.name)
}

type Add = fn(&mut Runtime<Window>);
type Read = fn(&Document) -> Option<&str>;

/// How something is added, the key of the field that the keyboard goes to, and what that changes.
const WAYS: [(&str, Add, &str, Read); 23] = [
    ("HTTP, shortcut", |rt| shortcut(rt, 'r'), "path", path),
    (
        "HTTP, menu",
        |rt| choice(rt, "add-route", "H"),
        "path",
        path,
    ),
    (
        "CRUD, menu",
        |rt| choice(rt, "add-route", "C"),
        "path",
        path,
    ),
    ("CRUD, palette", |rt| palette(rt, "add crud"), "path", path),
    (
        "WebSocket, palette",
        |rt| palette(rt, "add web"),
        "path",
        path,
    ),
    (
        "Route in a Folder",
        |rt| in_folder(rt, "Add HTTP"),
        "path",
        path,
    ),
    (
        "Route again, shortcut",
        |rt| shortcut(rt, 'd'),
        "path",
        path,
    ),
    (
        "Route again, menu",
        |rt| choice(rt, "route-more", "Dup"),
        "path",
        path,
    ),
    (
        "Folder, palette",
        |rt| palette(rt, "add folder"),
        "folder-name",
        folder_name,
    ),
    (
        "Folder, menu",
        |rt| choice(rt, "add-route", "F"),
        "folder-name",
        folder_name,
    ),
    (
        "Folder in a Folder",
        |rt| in_folder(rt, "Add F"),
        "folder-name",
        folder_name,
    ),
    (
        "Response, button",
        |rt| button(rt, "add-response"),
        "response-label",
        response,
    ),
    (
        "Response, palette",
        |rt| palette(rt, "add response"),
        "response-label",
        response,
    ),
    (
        "Response again",
        |rt| {
            let key = ui::response_menu(rt);
            choice(rt, &key, "Dup");
        },
        "response-label",
        response,
    ),
    (
        "Data Bucket, button",
        |rt| {
            show(rt, View::Settings);
            button(rt, "add-buckets");
        },
        "bucket-name",
        bucket,
    ),
    (
        "Data Bucket, palette",
        |rt| palette(rt, "add data"),
        "bucket-name",
        bucket,
    ),
    (
        "Data Bucket again",
        |rt| {
            show(rt, View::Data);
            choice(rt, "thing-actions", "Dup");
        },
        "bucket-name",
        bucket,
    ),
    (
        "Callback, palette",
        |rt| palette(rt, "add callback"),
        "callback-name",
        callback,
    ),
    (
        "Callback again",
        |rt| {
            show(rt, View::Callbacks);
            choice(rt, "thing-actions", "Dup");
        },
        "callback-name",
        callback,
    ),
    (
        "header of a Response",
        |rt| {
            tab(rt, "response-tabs", "Headers");
            button(rt, "add-header-Response");
        },
        "header-Response-0-Name",
        |d| Some(&d.selected_response()?.headers.first()?.key),
    ),
    (
        "header of the Environment",
        |rt| {
            show(rt, View::Headers);
            button(rt, "add-header-Environment");
        },
        "header-Environment-0-Name",
        |d| Some(&d.environment.headers.first()?.key),
    ),
    (
        "header of a Callback",
        |rt| {
            show(rt, View::Callbacks);
            tab(rt, "callback-tabs", "Headers");
            button(rt, "add-header-Callback");
        },
        "header-Callback-0-Name",
        |d| Some(&d.selected_callback()?.headers.first()?.key),
    ),
    (
        "Rule",
        |rt| {
            tab(rt, "response-tabs", "Rules");
            button(rt, "add-rule");
        },
        "rule-modifier-0",
        |d| Some(&d.selected_response()?.rules.first()?.modifier),
    ),
];

fn in_folder(rt: &mut Runtime<Window>, words: &str) {
    choice(rt, &format!("actions-{INNER}"), words);
}

#[test]
fn what_is_added_can_be_typed_into_at_once() {
    let mut wrong = Vec::new();
    for (name, add, key, read) in WAYS {
        let folder = Folder::new();
        let mut rt = opened(&folder, USUAL);
        add(&mut rt);
        at_once(&mut rt, "abc");
        settle(&mut rt);
        let typed = read(document(&rt));
        if typed != Some("abc") || !at(&rt).contains(&format!("/{key}/")) {
            wrong.push(format!("{name}: {typed:?} at {}", at(&rt)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn headers_of_the_proxy_and_the_choice_of_a_callback_have_the_keyboard() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    let on = |window: &mut Window, tx: &mut rune::Tx| {
        use mockaw_desktop::state::{Edit, Setting};
        window.dispatch(Action::Edit(Edit::Setting(Setting::ProxyMode(true))), tx);
    };
    rt.update(on);
    show(&mut rt, View::Proxy);
    for list in ["ProxyRequest", "ProxyResponse"] {
        for index in 0..2 {
            button(&mut rt, &format!("add-header-{list}"));
            at_once(&mut rt, "abc");
            settle(&mut rt);
            let key = format!("/header-{list}-{index}-Name/");
            assert!(at(&rt).contains(&key), "{}", at(&rt));
        }
    }
    let environment = &document(&rt).environment;
    assert_eq!(environment.proxy_req_headers[1].key, "abc");
    assert_eq!(environment.proxy_res_headers[1].key, "abc");

    ui::show_route(&mut rt);
    tab(&mut rt, "response-tabs", "Callbacks");
    button(&mut rt, "add-send");
    settle(&mut rt);
    assert!(at(&rt).contains("/send-0-trigger/"), "{}", at(&rt));
}

/// Fails unless what has the keyboard is in sight in the list, with its edge.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_in_sight(rt: &Runtime<Window>) {
    let rect = |key: &str| {
        let mut elements = rt.elements().into_iter();
        elements
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .expect("it")
            .rect
    };
    let [_, y, _, height] = rect("folder-name");
    let [_, top, _, room] = rect("route-list-scroll");
    let edge = 2.0;
    assert!(
        y - edge >= top && y + height + edge <= top + room,
        "{y} in {top} {room}"
    );
}

#[test]
fn wherever_one_is_the_first_letters_go_to_what_is_added() {
    type Before = fn(&mut Runtime<Window>);
    let before: [(&str, Before); 6] = [
        ("a Route", |_| {}),
        ("the overview", |rt| show(rt, View::Routes)),
        ("Logs", |rt| show(rt, View::Logs)),
        ("Setup", |rt| show(rt, View::Settings)),
        ("a filter", |rt| {
            rt.update(|window, tx| window.dispatch(Action::Filter("r1".to_owned()), tx));
            settle(rt);
        }),
        ("an empty list", |rt| {
            rt.update(|window, tx| window.dispatch(Action::Filter("none".to_owned()), tx));
            settle(rt);
        }),
    ];
    for size in [USUAL, NARROW] {
        for (place, before) in before {
            let folder = Folder::new();
            let mut rt = opened(&folder, size);
            before(&mut rt);
            shortcut(&mut rt, 'r');
            at_once(&mut rt, "abc");
            settle(&mut rt);
            assert_eq!(path(document(&rt)), Some("abc"), "{place} {size:?}");

            let mut rt = opened(&folder, size);
            before(&mut rt);
            palette(&mut rt, "add folder");
            settle(&mut rt);
            // It is the last of more than fit.
            assert_in_sight(&rt);

            let mut rt = opened(&folder, size);
            before(&mut rt);
            palette(&mut rt, "add folder");
            at_once(&mut rt, "abc");
            settle(&mut rt);
            assert_eq!(folder_name(document(&rt)), Some("abc"), "{place} {size:?}");
            assert!(at(&rt).contains("/folder-name/"), "{place} {}", at(&rt));
            assert_in_sight(&rt);
        }
    }
}

#[test]
fn what_is_added_to_a_closed_folder_is_typed_into() {
    for (words, read) in [("Add HTTP", path as Read), ("Add F", folder_name)] {
        let folder = Folder::new();
        let mut rt = opened(&folder, USUAL);
        let close = Action::ToggleFolder(INNER.to_owned());
        rt.update(move |window, tx| window.dispatch(close, tx));
        settle(&mut rt);
        in_folder(&mut rt, words);
        at_once(&mut rt, "abc");
        settle(&mut rt);
        assert_eq!(read(document(&rt)), Some("abc"));
        assert!(!document(&rt).collapsed.contains(INNER));
    }
}

#[test]
fn a_default_name_is_selected_as_a_whole_and_an_empty_field_has_the_caret() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    palette(&mut rt, "add folder");
    settle(&mut rt);
    at_once(&mut rt, "x");
    step(&mut rt);
    assert_eq!(folder_name(document(&rt)), Some("x"));
    press(&mut rt, Key::Enter, Mods::NONE);

    // Without a letter nothing is lost.
    palette(&mut rt, "add data");
    settle(&mut rt);
    press(&mut rt, Key::Escape, Mods::NONE);
    assert!(bucket(document(&rt)).is_some_and(|name| !name.is_empty()));
}

#[test]
fn adding_with_the_pointer_or_the_menu_bar_keeps_the_keyboard_there() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    let to = |rt: &mut Runtime<Window>, key: &str| {
        settle(rt);
        assert!(at(rt).contains(&format!("/{key}/")), "{key}: {}", at(rt));
    };
    click(&mut rt, "button", "Add a Route or Folder");
    click(&mut rt, "menuitem", "Folder");
    to(&mut rt, "folder-name");
    click(&mut rt, "menuitem", "Routes");
    click(&mut rt, "menuitem", "Add HTTP Route");
    to(&mut rt, "path");
    click(&mut rt, "menuitem", "Routes");
    click(&mut rt, "menuitem", "Add Folder");
    to(&mut rt, "folder-name");
    click(&mut rt, "button", "Add Response");
    to(&mut rt, "response-label");
    ui::from_menu(&mut rt, "route-more", "Duplicate");
    to(&mut rt, "path");
}

#[test]
fn escape_keeps_what_was_added_and_leaves_the_keyboard_at_it() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    let key = |rt: &Runtime<Window>| focused(rt).and_then(|e| e.key).unwrap_or_default();
    let escape = |rt: &mut Runtime<Window>| {
        settle(rt);
        press(rt, Key::Escape, Mods::NONE);
        settle(rt);
    };
    for end in [Key::Escape, Key::Enter] {
        palette(&mut rt, "add folder");
        settle(&mut rt);
        press(&mut rt, end, Mods::NONE);
        settle(&mut rt);
        let new = document(&rt).environment.folders.last().expect("it");
        assert_eq!(new.name, "New folder");
        assert!(at(&rt).contains(&new.uuid), "{}", at(&rt));
        assert!(!at(&rt).contains("folder-name"));
    }

    shortcut(&mut rt, 'r');
    escape(&mut rt);
    assert_eq!(path(document(&rt)), Some(""));
    let route = document(&rt).route.clone().expect("it");
    assert_eq!(key(&rt), format!("tab-{route}"));

    palette(&mut rt, "add response");
    escape(&mut rt);
    let uuid = document(&rt).response.clone().expect("it");
    assert_eq!(key(&rt), format!("response-{uuid}"));

    palette(&mut rt, "add data");
    escape(&mut rt);
    let uuid = document(&rt).bucket.clone().expect("it");
    assert_eq!(key(&rt), format!("buckets-{uuid}"));

    palette(&mut rt, "add callback");
    escape(&mut rt);
    let uuid = document(&rt).callback.clone().expect("it");
    assert_eq!(key(&rt), format!("callbacks-{uuid}"));
}

#[test]
fn a_name_is_done_once_the_keyboard_is_elsewhere() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    palette(&mut rt, "add folder");
    at_once(&mut rt, "abc");
    settle(&mut rt);
    ui::tap(&mut rt, "documentation");
    settle(&mut rt);
    let shown = |e: &ElementInfo| !e.exiting && e.key.as_deref() == Some("folder-name");
    assert!(!rt.elements().iter().any(shown));
    assert_eq!(folder_name(document(&rt)), Some("abc"));
    assert!(at(&rt).contains("/documentation/"), "{}", at(&rt));
}

/// Gives the keyboard to the field keyed `key` and returns where it is.
fn stand_in(rt: &mut Runtime<Window>, key: &str) -> String {
    let key = key.to_owned();
    rt.update(move |_, tx| tx.focus(key, true));
    settle(rt);
    let before = at(rt);
    assert_ne!(before, "nothing");
    before
}

#[test]
fn what_comes_by_itself_takes_the_keyboard_from_nobody() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    let count = |w: &Window| {
        let document = w.workspace.document();
        document.map_or(0, |d| d.environment.routes.len())
    };

    let before = stand_in(&mut rt, "filter");
    let file = folder.0.join("shop.json");
    let text = fs::read_to_string(&file).expect("the file");
    let mut theirs: Value = serde_json::from_str(&text).expect("JSON");
    let routes = theirs["routes"].as_array_mut().expect("a list");
    let mut more = routes[0].clone();
    more["uuid"] = json!("bbbbbbbb-0000-4000-8000-000000000001");
    routes.push(more);
    fs::write(&file, theirs.to_string()).expect("written");
    wait(&mut rt, "the reload", |w| count(w) == 61);
    settle(&mut rt);
    assert_eq!(at(&rt), before, "a reload");

    let route = document(&rt).environment.routes[5].uuid.clone();
    rt.update(move |window, tx| {
        use mockaw_desktop::state::Edit;
        window.dispatch(Action::Edit(Edit::Delete(route)), tx);
    });
    let before = stand_in(&mut rt, "filter");
    rt.update(|window, tx| window.dispatch(Action::Undo, tx));
    settle(&mut rt);
    assert_eq!(count(&rt.state), 61);
    assert_eq!(at(&rt), before, "undo");

    let id = named(&rt.state, "Shop").id;
    rt.update(move |window, tx| window.dispatch(Action::Server(ServerAction::Start(id)), tx));
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    show(&mut rt, View::Logs);
    let port = port(&rt.state, "Shop");
    let logged = |w: &Window| named(w, "Shop").logs.rows.len();
    get(port, "/nobody").expect("an answer");
    wait(&mut rt, "the request", |w| logged(w) == 1);
    let before = stand_in(&mut rt, "log-filter");
    rt.update(|window, tx| window.dispatch(Action::Logs(LogsAction::Record(true)), tx));
    get(port, "/recorded").expect("an answer");
    wait(&mut rt, "the Route", |w| count(w) == 62);
    settle(&mut rt);
    assert_eq!(at(&rt), before, "recording");

    rt.update(|window, tx| {
        window.dispatch(Action::Logs(LogsAction::Record(false)), tx);
        window.dispatch(Action::Logs(LogsAction::CreateRoute), tx);
    });
    settle(&mut rt);
    assert_eq!(count(&rt.state), 63);
    assert_eq!(path(document(&rt)), Some("nobody"));
    assert!(!at(&rt).contains("/path/"), "{}", at(&rt));
}

#[test]
fn an_import_takes_the_keyboard_from_nobody() {
    let folder = Folder::new();
    let mut rt = opened(&folder, USUAL);
    let other = Environment::parse_or_repair(&json!({ "name": "Other" }).to_string());
    let path = folder.0.join("other.json");
    other.expect("one").environment.save(&path).expect("saved");
    stand_in(&mut rt, "filter");
    rt.update(move |window, tx| window.dispatch(Action::Open(vec![path]), tx));
    wait(&mut rt, "the file", |w| {
        w.workspace.environments.len() == 2 && loaded(w)
    });
    settle(&mut rt);
    for key in ["/path/", "/folder-name/", "-name/"] {
        assert!(!at(&rt).contains(key), "{}", at(&rt));
    }
}
