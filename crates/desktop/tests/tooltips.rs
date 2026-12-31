//! The tooltips that explain fields, and the reasons of switched-off controls.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use common::{Folder, shown, wait};
use mockaw_desktop::{Launch, Places, Window};
use rune::{ElementInfo, Env, Key, Mods, Runtime, Shortcut};
use serde_json::{Value, json};
use ui::{click, loaded, press, step, tab, tap, view};

const SMALLEST: (f32, f32) = (900.0, 560.0);
const HELLO: &str = "11111111-1111-4111-8111-111111111111";
const THINGS: &str = "55555555-5555-4555-8555-555555555555";
const NOTIFY: &str = "22222222-2222-4222-8222-222222222222";

fn environment() -> Value {
    json!({
        "name": "Shop",
        "hostname": "127.0.0.1",
        "port": 0,
        "proxyHost": "https://api.example.com",
        "data": [{ "id": "abcd", "name": "Things", "value": "[]" }],
        "callbacks": [{
            "uuid": NOTIFY, "id": "cb01", "name": "Notify", "uri": "http://a.test",
        }],
        "routes": [
            {
                "uuid": HELLO, "type": "http", "method": "get", "endpoint": "hello",
                "responses": [
                    { "default": true, "callbacks": [{ "uuid": NOTIFY, "latency": 0 }] },
                    { "statusCode": 404 },
                ],
            },
            {
                "uuid": THINGS, "type": "crud", "method": "", "endpoint": "things",
                "responses": [{ "default": true, "databucketID": "abcd", "crudKey": "id" }],
            },
        ],
        "rootChildren": [
            { "type": "route", "uuid": HELLO },
            { "type": "route", "uuid": THINGS },
        ],
    })
}

fn settle(rt: &mut Runtime<Window>) {
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
}

/// The smallest window, with one Environment open.
fn open(folder: &Folder) -> Runtime<Window> {
    let file = folder.environment("shop.json", &environment());
    let places = Places {
        data: Some(folder.0.clone()),
        mockoon: Vec::new(),
        update: None,
    };
    let launch = Launch {
        files: vec![file],
        start: false,
    };
    let app = mockaw_desktop::app(places, move || launch);
    let mut rt = app.headless_runtime(SMALLEST, Env::new(true, 1.0));
    wait(&mut rt, "the file", loaded);
    settle(&mut rt);
    rt
}

/// The element keyed `key`, under one keyed `within` unless that is empty.
#[expect(clippy::panic, reason = "a test helper fails the test")]
fn element(rt: &Runtime<Window>, within: &str, key: &str) -> ElementInfo {
    let elements = rt.elements();
    let found = elements
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key) && e.path.contains(within));
    found.unwrap_or_else(|| panic!("no element {within} {key}"))
}

/// Focuses the element as the keyboard does.
fn focus(rt: &mut Runtime<Window>, within: &str, key: &str) {
    press(rt, Key::Tab, Mods::NONE);
    let (scope, target) = (within.to_owned(), key.to_owned());
    rt.update(move |_, tx| {
        if scope.is_empty() {
            tx.focus_when_shown_and_reveal(target, true);
        } else {
            tx.focus_when_shown_in_and_reveal(scope, target, true);
        }
    });
    settle(rt);
    assert!(
        element(rt, within, key).focused,
        "{within} {key} is focused"
    );
}

/// The words of the tooltip that shows, with its keys a space apart.
#[expect(clippy::panic, reason = "a test helper fails the test")]
fn tooltip(rt: &Runtime<Window>) -> (String, [f32; 4]) {
    let Some((words, rect)) = rt.help_tooltip() else {
        panic!("no tooltip shows");
    };
    (words.replace('\u{1f}', " "), rect)
}

#[track_caller]
fn inside_the_window(rect: [f32; 4]) {
    let [x, y, width, height] = rect;
    let (most_x, most_y) = SMALLEST;
    assert!(
        x >= 0.0 && y >= 0.0 && x + width <= most_x && y + height <= most_y,
        "the tooltip leaves the window: {rect:?}"
    );
}

/// The keyboard shows the tooltip with `words`, and a screen reader hears them once.
#[track_caller]
fn explains(rt: &mut Runtime<Window>, within: &str, key: &str, words: &str) {
    focus(rt, within, key);
    let (said, rect) = tooltip(rt);
    assert!(said.contains(words), "{key}: {said}");
    inside_the_window(rect);
    press(rt, Key::Escape, Mods::NONE);
    assert!(rt.help_tooltip().is_none(), "Escape hides it");
    let heard = shown(rt).matches(words).count();
    assert_eq!(heard, 1, "{key} is described once");
}

fn hover(rt: &mut Runtime<Window>, within: &str, key: &str) {
    let [x, y, width, height] = element(rt, within, key).rect;
    rt.pointer_move(x + width / 2.0, y + height / 2.0);
    settle(rt);
}

#[test]
fn the_fields_of_the_environment_say_what_they_do() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Settings");
    explains(
        &mut rt,
        "hostname",
        "input",
        "which other computers can reach",
    );
    explains(&mut rt, "environment-latency", "input", "proxied ones too");
    explains(&mut rt, "prefix", "input", "answers at /api/v1/users");
    explains(&mut rt, "", "cors", "no Route takes");
}

#[test]
fn the_pointer_shows_a_tooltip_too() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Settings");
    hover(&mut rt, "environment-latency", "input");
    assert!(tooltip(&rt).0.contains("proxied ones too"));
    rt.pointer_move(0.0, 0.0);
    settle(&mut rt);
    assert!(rt.help_tooltip().is_none());
}

#[test]
fn a_route_explains_latency_mode_and_callbacks() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    explains(
        &mut rt,
        "latency",
        "input",
        "The wait before this Response is sent",
    );
    explains(
        &mut rt,
        "",
        "response-mode-trigger",
        "The first Response whose Rules match",
    );
    tab(&mut rt, "response-tabs", "Callbacks");
    explains(
        &mut rt,
        "delay-0",
        "input",
        "between the Response and this Callback",
    );
    tab(&mut rt, "response-tabs", "Settings");
    explains(&mut rt, "", "disable-templating", "are sent as written");
}

#[test]
fn a_crud_route_and_logs_explain_themselves() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    tap(&mut rt, &format!("route-list-item-{THINGS}"));
    explains(&mut rt, "crud-key", "input", "identifies one item");
    explains(&mut rt, "", "bucket-trigger", "serves and changes");
    view(&mut rt, "Logs");
    explains(
        &mut rt,
        "",
        "record",
        "that no Route answers becomes a Route",
    );
    view(&mut rt, "Proxy");
    explains(
        &mut rt,
        "proxy-host",
        "input",
        "keeps its own path and query",
    );
}

#[test]
fn the_tooltips_of_buttons_with_shortcuts_show_the_keys() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let keys = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let cases = [
        ("", "new", keys("⌘ N", "Ctrl N")),
        ("", "open", keys("⌘ O", "Ctrl O")),
        ("", "start", keys("⇧ ⌘ S", "Ctrl Shift S")),
        ("route-actions", "duplicate", keys("⇧ ⌘ D", "Ctrl Shift D")),
    ];
    for (within, key, keys) in cases {
        focus(&mut rt, within, key);
        let (said, rect) = tooltip(&rt);
        assert!(said.ends_with(keys), "{key}: {said}");
        inside_the_window(rect);
    }
    // Once by its name, not again as its description.
    assert_eq!(shown(&rt).matches("\"Duplicate Route\"").count(), 1);
}

#[test]
fn the_menu_of_the_window_shows_the_keys() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    click(&mut rt, "button", "Import, export and settings");
    settle(&mut rt);
    let keys = "mod+comma".parse::<Shortcut>().expect("a shortcut");
    assert!(shown(&rt).contains(&keys.menu_display()));
}

#[test]
fn switched_off_buttons_say_why() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    // The first of two Responses, and the default one.
    explains(&mut rt, "responses", "response-up", "It is already first.");
    explains(
        &mut rt,
        "responses",
        "set-default",
        "It is the default already",
    );
    view(&mut rt, "Data");
    focus(&mut rt, "bucket", "up");
    assert!(tooltip(&rt).0.contains("already first"));
    focus(&mut rt, "bucket", "down");
    assert!(tooltip(&rt).0.contains("already last"));
}

#[test]
fn the_proxy_view_says_that_the_certificate_is_not_checked() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Proxy");
    let warning = "The TLS certificate of the target is not checked";
    assert!(shown(&rt).contains(warning));
    click(&mut rt, "button", "Import, export and settings");
    click(&mut rt, "menuitem", "Settings…");
    settle(&mut rt);
    tap(&mut rt, "proxy-verify");
    step(&mut rt);
    assert!(!shown(&rt).contains(warning));
}

#[test]
fn a_data_bucket_shows_how_a_template_reads_it() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Data");
    assert!(shown(&rt).contains("{{data 'abcd'}}"));
}
