//! The tooltips that explain fields, and the reasons of switched-off controls.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use common::{Folder, shown, wait};
use mockaw_desktop::state::{Action, LibraryAction, Server};
use mockaw_desktop::{Launch, Places, Window};
use rune::{ElementInfo, Env, Key, Mods, Runtime, Shortcut};
use serde_json::{Value, json};
use std::net::TcpListener;
use ui::{click, frames, loaded, overview, press, server, settle, step, tab, tap, view};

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

fn running(window: &Window) -> bool {
    let mut environments = window.workspace.environments.iter();
    environments.any(|e| matches!(e.server, Server::Running { .. }))
}

/// The smallest window, with one Environment open.
fn open(folder: &Folder) -> Runtime<Window> {
    open_as(folder, &environment())
}

fn open_as(folder: &Folder, environment: &Value) -> Runtime<Window> {
    let file = folder.environment("shop.json", environment);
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
    ui::show_route(&mut rt);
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
    // Longer than it takes to open: the tooltip and the focus have to stay.
    frames(rt, 90);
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
    frames(rt, 90);
}

#[test]
fn the_fields_of_the_environment_say_what_they_do() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Settings");
    // server/src/listener.rs `bind`: `::` for both families, or else 0.0.0.0.
    explains(&mut rt, "hostname", "input", "all available interfaces");
    // server/src/handler.rs `answer` and `forward` wait it; websocket/session.rs does not.
    explains(
        &mut rt,
        "environment-latency",
        "input",
        "HTTP and CRUD Routes",
    );
    explains(&mut rt, "prefix", "input", "answers at /api/v1/users");
    // server/src/answerer.rs `decide`: only with `cors` on.
    explains(&mut rt, "", "cors", "When on, an OPTIONS request");
}

#[test]
fn the_pointer_shows_a_tooltip_too() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Settings");
    hover(&mut rt, "environment-latency", "input");
    assert!(tooltip(&rt).0.contains("proxied ones"));
    rt.pointer_move(0.0, 0.0);
    frames(&mut rt, 90);
    assert!(rt.help_tooltip().is_none());
}

#[test]
fn a_route_explains_latency_mode_and_callbacks() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let words = "The first Response whose Rules match";
    explains(&mut rt, "", "response-mode-trigger", words);
    tab(&mut rt, "response-tabs", "Callbacks");
    let words = "between the Response and this Callback";
    explains(&mut rt, "delay-0", "input", words);
    tab(&mut rt, "response-tabs", "Settings");
    explains(&mut rt, "latency", "input", "Delays this Response");
    // handler.rs `render_body` and file.rs `respond`; headers and Data Buckets are still rendered.
    assert!(shown(&rt).contains("Templates in the body and file are sent as written."));
}

#[test]
fn a_crud_route_and_logs_explain_themselves() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    overview(&mut rt);
    tap(&mut rt, &format!("route-list-item-{THINGS}"));
    // server/src/crud.rs `find`: objects by this property, anything else by position. `create`
    // does not always add an id, so nothing is said of new items.
    let words = "picks the object with the path's id";
    explains(&mut rt, "crud-key", "input", words);
    explains(&mut rt, "", "bucket-trigger", "serves and changes");
    view(&mut rt, "Logs");
    // state/logs.rs `record_new` leaves out known Routes and state/recorded.rs `target` and
    // `recorded` refuse some requests; `set_recording` starts only a stopped Mock Server.
    ui::tap(&mut rt, "logs-actions");
    let item = rt.elements().into_iter().find(|e| {
        let help = e.help.as_deref().unwrap_or_default();
        e.role == "menuitem" && help.contains("become Routes where possible")
    });
    assert!(item.is_some(), "{}", shown(&rt));
    press(&mut rt, Key::Escape, Mods::NONE);
    view(&mut rt, "Proxy");
    // server/src/proxy.rs `target_path`: the prefix may be taken off.
    let words = "less a removed path prefix";
    explains(&mut rt, "proxy-host", "input", words);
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
        ("", "all", keys("⇧ ⌘ A", "Ctrl Shift A")),
        ("", "run", keys("⇧ ⌘ S", "Ctrl Shift S")),
        ("", "start-stop", keys("⇧ ⌘ S", "Ctrl Shift S")),
    ];
    for (within, key, keys) in cases {
        if key == "start-stop" {
            overview(&mut rt);
        } else {
            ui::show_route(&mut rt);
        }
        focus(&mut rt, within, key);
        let (said, rect) = tooltip(&rt);
        assert!(said.ends_with(keys), "{key}: {said}");
        inside_the_window(rect);
    }
}

#[test]
fn the_menus_show_the_keys() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    for (button, keys) in [
        ("Add", "mod+n"),
        ("Actions for Shop", "mod+d"),
        ("Actions for this Route", "mod+shift+d"),
        ("File", "mod+comma"),
    ] {
        // The system's menu has the settings on macOS, which headless tests do not have.
        if button == "File" && cfg!(target_os = "macos") {
            continue;
        }
        let role = if button == "File" {
            "menuitem"
        } else {
            "button"
        };
        click(&mut rt, role, button);
        frames(&mut rt, 90);
        let keys = keys.parse::<Shortcut>().expect("a shortcut");
        assert!(shown(&rt).contains(&keys.menu_display()), "{button}");
        press(&mut rt, Key::Escape, Mods::NONE);
    }
}

#[test]
fn switched_off_buttons_say_why() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    // The default one of two Responses, which is always shown last.
    let menu = ui::response_menu(&rt);
    tap(&mut rt, &menu);
    for why in [
        "It is the default already.",
        "The default Response keeps its place in this mode.",
    ] {
        assert!(shown(&rt).contains(why), "{why}");
    }
    press(&mut rt, Key::Escape, Mods::NONE);
    view(&mut rt, "Data");
    // The only one cannot move.
    ui::tap(&mut rt, "thing-actions");
    for why in ["It is already first.", "It is already last."] {
        let mut elements = rt.elements().into_iter();
        let item = elements.find(|e| e.role == "menuitem" && e.help.as_deref() == Some(why));
        assert!(item.is_some_and(|item| item.disabled), "{why}");
    }
}

const UNCHECKED: &str = "The TLS certificate of the target is not checked";

fn check_certificates(rt: &mut Runtime<Window>) {
    click(rt, "button", "Settings");
    settle(rt);
    tap(rt, "proxy-verify");
    step(rt);
}

fn proxying() -> Value {
    let mut environment = environment();
    environment["proxyMode"] = true.into();
    environment
}

#[test]
fn the_proxy_view_says_that_the_certificate_is_not_checked() {
    let folder = Folder::new();
    let mut rt = open_as(&folder, &proxying());
    view(&mut rt, "Proxy");
    assert!(shown(&rt).contains(UNCHECKED));
    check_certificates(&mut rt);
    assert!(!shown(&rt).contains(UNCHECKED));
}

#[test]
fn a_proxy_that_is_off_has_no_certificate_to_warn_of() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Proxy");
    assert!(!shown(&rt).contains(UNCHECKED));
}

#[test]
fn a_running_mock_server_checks_as_it_was_started() {
    let folder = Folder::new();
    let mut rt = open_as(&folder, &proxying());
    view(&mut rt, "Proxy");
    server(&mut rt, "Start");
    wait(&mut rt, "the Mock Server", running);
    check_certificates(&mut rt);
    press(&mut rt, Key::Escape, Mods::NONE);
    frames(&mut rt, 90);
    assert!(shown(&rt).contains(UNCHECKED));
    assert!(shown(&rt).contains("Restart the Mock Server to turn the check on."));
}

#[test]
fn a_fallback_route_needs_proxy_mode_to_forward() {
    let folder = Folder::new();
    let mut environment = environment();
    environment["routes"][0]["responseMode"] = "FALLBACK".into();
    let mut rt = open_as(&folder, &environment);
    // server/src/rules.rs `select` passes the Route over; answerer.rs `decide` names
    // the proxy only if there is one.
    let words = "the proxy if Proxy Mode is on";
    explains(&mut rt, "", "response-mode-trigger", words);
}

#[test]
fn a_web_socket_latency_is_that_of_a_reply() {
    let cases = [
        (Value::Null, "Delays the reply"),
        // server/src/websocket/session.rs `message`: a streaming Route reads nothing.
        (json!("UNICAST"), "Not used while this Route streams."),
    ];
    for (streaming, words) in cases {
        let folder = Folder::new();
        let mut environment = environment();
        environment["routes"][0]["type"] = "ws".into();
        environment["routes"][0]["streamingMode"] = streaming;
        let mut rt = open_as(&folder, &environment);
        tab(&mut rt, "response-tabs", "Settings");
        explains(&mut rt, "latency", "input", words);
    }
}

#[test]
fn a_reimport_being_read_is_not_said_to_have_nothing_new() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    // Takes the connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!(
        "http://{}/pets.yaml",
        silent.local_addr().expect("an address")
    );
    rt.update(move |window, tx| {
        let id = window.workspace.environments[0].id;
        let action = Action::Library(LibraryAction::Reimport(id, url));
        window.dispatch(action, tx);
    });
    settle(&mut rt);
    focus(&mut rt, "openapi-reimport", "reimport-add");
    assert!(tooltip(&rt).0.contains("still being read"));
}

#[test]
fn a_rule_says_which_operators_its_target_does_not_take() {
    let folder = Folder::new();
    let mut environment = environment();
    environment["routes"][0]["responses"][0]["rules"] =
        json!([{ "target": "method", "modifier": "", "value": "GET", "operator": "equals" }]);
    let mut rt = open_as(&folder, &environment);
    tab(&mut rt, "response-tabs", "Rules");
    tap(&mut rt, "rule-operator-0-trigger");
    frames(&mut rt, 90);
    assert!(shown(&rt).contains("not for this target"));
}

#[test]
fn a_data_bucket_shows_how_a_template_reads_it() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Data");
    // server/src/template/helpers/state.rs `data_at`; a Helper takes `(dataRaw 'id')`, not braces.
    let text = shown(&rt);
    for words in ["{{data 'abcd'}}", "Inside another Helper: (dataRaw 'abcd')"] {
        assert!(text.contains(words), "{words}: {text}");
    }
}
