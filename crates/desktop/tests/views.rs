//! The editors of everything in an Environment besides what the Route list does, in the window.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::{Folder, shown, wait, window};
use mockaw_desktop::Window;
use rune::{ElementInfo, Key, Mods, Runtime};
use serde_json::{Value, json};
use ui::{
    choose, click, confirm, loaded, press, retype, saved, search, step, tab, tap, type_text, view,
};

const FIRST: &str = "22222222-2222-4222-8222-222222222222";
const SECOND: &str = "33333333-3333-4333-8333-333333333333";

/// An Environment with one of everything: the three kinds of Route, Rules, Callbacks, Data
/// Buckets, a Folder and headers in every list.
fn everything() -> Value {
    let header = |key: &str| json!([{ "key": key, "value": "1" }]);
    let rule = json!({
        "target": "body", "modifier": "a", "value": "1", "invert": false, "operator": "equals",
    });
    let hello = "11111111-1111-4111-8111-111111111111";
    let live = "44444444-4444-4444-8444-444444444444";
    let things = "55555555-5555-4555-8555-555555555555";
    json!({
        "name": "Shop",
        "hostname": "127.0.0.1",
        "port": 0,
        "endpointPrefix": "api",
        "proxyHost": "http://target.test",
        "headers": header("X-Environment"),
        "proxyReqHeaders": header("X-Request"),
        "proxyResHeaders": header("X-Response"),
        "data": [
            { "id": "abcd", "name": "Things", "documentation": "Old", "value": "[]" },
            { "id": "efgh", "name": "Other", "value": "{}" },
        ],
        "callbacks": [
            {
                "uuid": FIRST, "id": "cb01", "name": "Notify", "uri": "http://a.test",
                "method": "post", "headers": header("X-Callback"), "body": "old",
            },
            { "uuid": SECOND, "id": "cb02", "name": "Audit", "method": "get" },
        ],
        "routes": [
            {
                "uuid": hello, "type": "http", "method": "get", "endpoint": "hello",
                "responses": [
                    {
                        "body": "old", "default": true, "headers": header("X-Own"),
                        "rules": [rule.clone(), rule],
                        "callbacks": [{ "uuid": FIRST, "latency": 0 }],
                    },
                    { "statusCode": 404 },
                ],
            },
            {
                "uuid": live, "type": "ws", "method": "", "endpoint": "live",
                "responseMode": "RANDOM", "streamingMode": "UNICAST", "streamingInterval": 100,
                "responses": [{ "default": true }],
            },
            {
                "uuid": things, "type": "crud", "method": "", "endpoint": "things",
                "responses": [{ "default": true, "databucketID": "abcd", "crudKey": "id" }],
            },
        ],
        "folders": [{
            "uuid": "66666666-6666-4666-8666-666666666666", "name": "Old",
            "children": [{ "type": "route", "uuid": things }],
        }],
        "rootChildren": [
            { "type": "route", "uuid": hello },
            { "type": "route", "uuid": live },
            { "type": "folder", "uuid": "66666666-6666-4666-8666-666666666666" },
        ],
    })
}

fn open(folder: &Folder, environment: &Value) -> (Runtime<Window>, PathBuf) {
    let file = folder.environment("shop.json", environment);
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    step(&mut rt);
    (rt, file)
}

fn header(rt: &mut Runtime<Window>, list: &str) {
    retype(rt, &format!("header-{list}-0-Name"), "X-New");
    retype(rt, &format!("header-{list}-0-Value"), "2");
}

fn edit_settings(rt: &mut Runtime<Window>) {
    view(rt, "Settings");
    retype(rt, "name", "Store");
    retype(rt, "hostname", "localhost");
    retype(rt, "port", "3999");
    retype(rt, "prefix", "v2");
    retype(rt, "environment-latency", "5");
    tap(rt, "cors");
    tap(rt, "tls");
    retype(rt, "cert-path", "cert.pem");
    retype(rt, "key-path", "key.pem");
    retype(rt, "ca-path", "ca.pem");
    retype(rt, "passphrase", "secret");
    choose(rt, "tls-type", "PFX file");
    retype(rt, "pfx-path", "identity.pfx");
}

fn edit_headers(rt: &mut Runtime<Window>) {
    view(rt, "Headers");
    header(rt, "Environment");
}

fn edit_proxy(rt: &mut Runtime<Window>) {
    view(rt, "Proxy");
    tap(rt, "proxy-mode");
    retype(rt, "proxy-host", "http://other.test");
    tap(rt, "proxy-remove-prefix");
    header(rt, "ProxyRequest");
    header(rt, "ProxyResponse");
}

fn edit_data(rt: &mut Runtime<Window>) {
    view(rt, "Data");
    retype(rt, "bucket-name", "Items");
    retype(rt, "bucket-documentation", "New");
    retype(rt, "bucket-value", "[1]");
}

fn edit_callbacks(rt: &mut Runtime<Window>) {
    view(rt, "Callbacks");
    retype(rt, "callback-name", "Tell");
    retype(rt, "callback-documentation", "New");
    retype(rt, "callback-uri", "http://b.test");
    choose(rt, "callback-method", "PUT");
    retype(rt, "callback-body", "new");
    choose(rt, "callback-body-type", "File");
    retype(rt, "callback-file", "call.json");
    tap(rt, "callback-send-as-body");
    choose(rt, "callback-body-type", "Data Bucket");
    choose(rt, "callback-bucket", "Other");
    tab(rt, "callback-tabs", "Headers");
    header(rt, "Callback");
}

fn edit_http_route(rt: &mut Runtime<Window>) {
    view(rt, "Routes");
    click(rt, "treeitem", "GET /hello");
    choose(rt, "method", "PUT");
    retype(rt, "path", "greet");
    retype(rt, "documentation", "Greets");
    choose(rt, "response-mode", "Sequential");
    search(rt, "status", "201", "201 Created");
    retype(rt, "response-label", "Made");

    retype(rt, "body", "new");
    choose(rt, "body-type", "File");
    retype(rt, "file-path", "data.json");
    tap(rt, "send-as-body");
    choose(rt, "body-type", "Data Bucket");
    choose(rt, "bucket", "Other");

    tab(rt, "response-tabs", "Headers");
    header(rt, "Response");

    tab(rt, "response-tabs", "Rules");
    choose(rt, "rule-target-0", "Header");
    retype(rt, "rule-modifier-0", "Accept");
    choose(rt, "rule-operator-0", "does not match regex");
    retype(rt, "rule-value-0", "json");
    choose(rt, "rules-operator", "All Rules match");

    tab(rt, "response-tabs", "Callbacks");
    choose(rt, "send-0", "Audit");
    retype(rt, "delay-0", "30");

    tab(rt, "response-tabs", "Settings");
    retype(rt, "latency", "25");
    tap(rt, "disable-templating");
    tap(rt, "fallback-404");

    click(rt, "option", "Response 404 Not Found");
    let menu = ui::response_menu(rt);
    ui::from_menu(rt, &menu, "Set as default");
    tab(rt, "response-tabs", "Body");
}

fn edit_ws_route(rt: &mut Runtime<Window>) {
    view(rt, "Routes");
    click(rt, "treeitem", "WS /live");
    choose(rt, "streaming-mode", "Stream to all clients");
    retype(rt, "interval", "500");
}

fn edit_crud_route(rt: &mut Runtime<Window>) {
    view(rt, "Routes");
    click(rt, "treeitem", "CRUD /things");
    choose(rt, "bucket", "Other");
    retype(rt, "crud-key", "key");
}

fn rename_folder(rt: &mut Runtime<Window>) {
    view(rt, "Routes");
    click(rt, "button", "Actions for Old");
    click(rt, "menuitem", "Rename");
    retype(rt, "folder-name", "New");
    press(rt, Key::Enter, Mods::default());
}

/// The properties of the file format that have no editor, and why.
const WITHOUT_EDITOR: [(&str, &str); 14] = [
    ("uuid", "identity, made by the app"),
    ("lastMigration", "version of the file format"),
    ("routes[].uuid", "identity, made by the app"),
    ("routes[].type", "chosen when the Route is added"),
    ("routes[].responses[].uuid", "identity, made by the app"),
    ("data[].uuid", "identity, made by the app"),
    ("data[].id", "made by the app, as in Mockoon"),
    ("callbacks[].uuid", "identity, made by the app"),
    ("callbacks[].id", "made by the app, as in Mockoon"),
    ("folders[].uuid", "identity, made by the app"),
    (
        "folders[].children[].type",
        "the order of the Route list: dragging and row menus",
    ),
    (
        "folders[].children[].uuid",
        "the order of the Route list: dragging and row menus",
    ),
    (
        "rootChildren[].type",
        "the order of the Route list: dragging and row menus",
    ),
    (
        "rootChildren[].uuid",
        "the order of the Route list: dragging and row menus",
    ),
];

/// Which values differ, by property path, and which lists held something to compare.
#[derive(Default)]
struct Walk {
    changed: BTreeMap<String, bool>,
    lists: BTreeMap<String, bool>,
}

impl Walk {
    fn compare(&mut self, path: &str, before: &Value, after: Option<&Value>) {
        match before {
            Value::Object(object) => {
                for (name, value) in object {
                    let path = if path.is_empty() {
                        name.clone()
                    } else {
                        format!("{path}.{name}")
                    };
                    self.compare(&path, value, after.and_then(|a| a.get(name)));
                }
            }
            Value::Array(items) => {
                *self.lists.entry(path.to_owned()).or_default() |= !items.is_empty();
                for (index, item) in items.iter().enumerate() {
                    let after = after.and_then(|a| a.get(index));
                    self.compare(&format!("{path}[]"), item, after);
                }
            }
            value => {
                *self.changed.entry(path.to_owned()).or_default() |= after != Some(value);
            }
        }
    }
}

/// The file is compared property by property, so a new property of the model fails here until it
/// gets an editor or a reason not to have one.
#[test]
fn every_property_of_the_file_format_has_an_editor() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    let before = ui::on_disk(&file);

    edit_headers(&mut rt);
    edit_proxy(&mut rt);
    edit_callbacks(&mut rt);
    edit_http_route(&mut rt);
    edit_ws_route(&mut rt);
    edit_crud_route(&mut rt);
    edit_data(&mut rt);
    edit_settings(&mut rt);
    rename_folder(&mut rt);
    let after = saved(&mut rt, &file, |f| f["folders"][0]["name"] == "New");

    let mut walk = Walk::default();
    walk.compare("", &before, Some(&after));
    let empty: Vec<_> = walk.lists.iter().filter(|(_, held)| !**held).collect();
    assert!(empty.is_empty(), "lists without an item to edit: {empty:?}");
    let excluded = |path: &str| WITHOUT_EDITOR.iter().any(|&(known, _)| known == path);
    let missed: Vec<_> = walk
        .changed
        .iter()
        .filter(|(path, changed)| !**changed && !excluded(path))
        .map(|(path, _)| path)
        .collect();
    assert!(missed.is_empty(), "not edited: {missed:#?}");
    for (path, reason) in WITHOUT_EDITOR {
        assert!(walk.changed.contains_key(path), "{path} ({reason}) is gone");
    }
}

#[test]
fn the_settings_view_edits_the_server_and_tls() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    view(&mut rt, "Settings");
    assert!(!shown(&rt).contains("certificate.pem"));
    tap(&mut rt, "tls");
    assert!(shown(&rt).contains("certificate.pem"), "where to find it");
    tap(&mut rt, "copy-certificate");
    let copied = rt.take_copy_request();
    let copied = copied.as_deref().unwrap_or_default();
    assert!(copied.ends_with("certificate.pem"), "{copied}");
    retype(&mut rt, "cert-path", "cert.pem");
    retype(&mut rt, "key-path", "key.pem");
    assert!(!shown(&rt).contains("certificate.pem"));
    tap(&mut rt, "tls");

    edit_settings(&mut rt);
    let written = saved(&mut rt, &file, |f| {
        f["tlsOptions"]["pfxPath"] == "identity.pfx"
    });
    assert_eq!(written["name"], "Store");
    assert_eq!(written["hostname"], "localhost");
    assert_eq!(written["port"], 3999);
    assert_eq!(written["endpointPrefix"], "v2");
    assert_eq!(written["latency"], 5);
    assert_eq!(written["cors"], false);
    assert_eq!(written["tlsOptions"]["type"], "PFX");
    assert_eq!(written["tlsOptions"]["caPath"], "ca.pem");
    assert_eq!(written["tlsOptions"]["passphrase"], "secret");
}

#[test]
fn the_headers_view_adds_edits_and_deletes_environment_headers() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    edit_headers(&mut rt);
    tap(&mut rt, "add-header-Environment");
    retype(&mut rt, "header-Environment-1-Name", "X-Second");
    saved(&mut rt, &file, |f| {
        f["headers"]
            == json!([{ "key": "X-New", "value": "2" }, { "key": "X-Second", "value": "" }])
    });
    confirm(&mut rt, "Delete header 1");
    saved(&mut rt, &file, |f| {
        f["headers"] == json!([{ "key": "X-Second", "value": "" }])
    });
}

#[test]
fn the_proxy_view_edits_the_target_and_its_headers() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    edit_proxy(&mut rt);
    let written = saved(&mut rt, &file, |f| f["proxyResHeaders"][0]["value"] == "2");
    assert_eq!(written["proxyMode"], true);
    assert_eq!(written["proxyHost"], "http://other.test");
    assert_eq!(written["proxyRemovePrefix"], true);
    assert_eq!(written["proxyReqHeaders"][0]["key"], "X-New");
    assert!(!shown(&rt).contains("Nothing is proxied"));
    retype(&mut rt, "proxy-host", "");
    assert!(shown(&rt).contains("Nothing is proxied"));
}

/// Picks `item` of the menu of the Data Bucket or the Callback that is shown.
fn act(rt: &mut Runtime<Window>, item: &str) {
    tap(rt, "thing-actions");
    click(rt, "menuitem", item);
}

#[test]
fn a_secondary_press_on_a_row_of_setup_shows_it_and_opens_its_menu() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    view(&mut rt, "Settings");
    let mut rows = rt.elements().into_iter();
    let key = format!("callbacks-{FIRST}");
    let row = rows.find(|e| e.key.as_deref() == Some(&key));
    let [x, y, ..] = row.expect("the Callback").rect;
    rt.secondary_down(x + 20.0, y + 10.0);
    rt.secondary_up(x + 20.0, y + 10.0);
    step(&mut rt);
    assert_eq!(
        rt.state.workspace.view,
        mockaw_desktop::state::View::Callbacks
    );
    click(&mut rt, "menuitem", "Duplicate");
    saved(&mut rt, &file, |f| {
        f["callbacks"][1]["name"] == "Notify (copy)"
    });
}

#[test]
fn the_data_view_adds_formats_copies_moves_and_deletes_buckets() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    view(&mut rt, "Data");
    click(&mut rt, "button", "Add a Data Bucket");
    retype(&mut rt, "bucket-name", "Fresh");
    retype(&mut rt, "bucket-value", "{\"b\":1,\"a\":2}");
    tap(&mut rt, "format-bucket");
    saved(&mut rt, &file, |f| {
        f["data"][2]["value"] == "{\n  \"b\": 1,\n  \"a\": 2\n}"
    });
    retype(&mut rt, "bucket-value", "{");
    let elements = rt.elements();
    let format = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("format-bucket"));
    assert!(format.is_some_and(|button| button.disabled));
    let why = format.and_then(|button| button.help.as_deref());
    assert_eq!(why, Some("EOF while parsing an object at line 1 column 1"));

    act(&mut rt, "Duplicate");
    act(&mut rt, "Move up");
    let written = saved(&mut rt, &file, |f| f["data"][2]["name"] == "Fresh (copy)");
    assert_eq!(written["data"][3]["name"], "Fresh");
    assert_ne!(written["data"][2]["id"], written["data"][3]["id"]);

    // The CRUD Route uses the first one.
    click(&mut rt, "listitem", "Things");
    act(&mut rt, "Delete");
    click(&mut rt, "menuitem", "Confirm delete");
    let written = saved(&mut rt, &file, |f| {
        f["routes"][2]["responses"][0]["databucketID"] == ""
    });
    assert_eq!(written["data"].as_array().map(Vec::len), Some(3));
    assert!(shown(&rt).contains("Data Bucket Things deleted"));
    assert!(shown(&rt).contains("1 Response no longer uses it."));
    click(&mut rt, "button", "Undo");
    saved(&mut rt, &file, |f| {
        f["routes"][2]["responses"][0]["databucketID"] == "abcd" && f["data"][0]["id"] == "abcd"
    });
}

#[test]
fn the_callbacks_view_adds_edits_and_deletes_callbacks() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    edit_callbacks(&mut rt);
    let written = saved(&mut rt, &file, |f| {
        f["callbacks"][0]["headers"][0]["value"] == "2"
    });
    let callback = &written["callbacks"][0];
    assert_eq!(callback["method"], "put");
    assert_eq!(callback["bodyType"], "DATABUCKET");
    assert_eq!(callback["databucketID"], "efgh");
    assert_eq!(callback["filePath"], "call.json");
    assert_eq!(callback["sendFileAsBody"], false);

    tab(&mut rt, "callback-tabs", "Body");
    choose(&mut rt, "callback-method", "GET");
    assert!(shown(&rt).contains("Only POST, PUT and PATCH"));

    click(&mut rt, "button", "Add a Callback");
    saved(&mut rt, &file, |f| f["callbacks"][2]["method"] == "post");

    // The first Response of the first Route sends the first one.
    click(&mut rt, "listitem", "Tell");
    act(&mut rt, "Delete");
    click(&mut rt, "menuitem", "Confirm delete");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["callbacks"] == json!([])
    });
    assert!(shown(&rt).contains("Callback Tell deleted"));
    assert!(shown(&rt).contains("1 Response no longer uses it."));
    click(&mut rt, "button", "Undo");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["callbacks"][0]["uuid"] == FIRST
    });
}

#[test]
fn rules_and_sent_callbacks_are_added_ordered_and_deleted() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &everything());
    tab(&mut rt, "response-tabs", "Rules");
    tap(&mut rt, "add-rule");
    choose(&mut rt, "rule-target-2", "Query string");
    retype(&mut rt, "rule-value-2", "3");
    ui::from_menu(&mut rt, "rule-more-2", "Move up");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["rules"][1]["target"] == "query"
    });
    ui::delete_from_menu(&mut rt, "rule-more-1");
    saved(&mut rt, &file, |f| {
        let rules = &f["routes"][0]["responses"][0]["rules"];
        rules.as_array().map(Vec::len) == Some(2) && rules[1]["target"] == "body"
    });

    tab(&mut rt, "response-tabs", "Callbacks");
    tap(&mut rt, "add-send");
    choose(&mut rt, "send-1", "Audit");
    ui::from_menu(&mut rt, "send-more-1", "Move up");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["callbacks"][0]["uuid"] == SECOND
    });
    ui::delete_from_menu(&mut rt, "send-more-0");
    saved(&mut rt, &file, |f| {
        let sent = &f["routes"][0]["responses"][0]["callbacks"];
        sent.as_array().map(Vec::len) == Some(1) && sent[0]["uuid"] == FIRST
    });
}

#[test]
fn a_path_that_cannot_be_served_is_pointed_out() {
    let folder = Folder::new();
    let (mut rt, _) = open(&folder, &everything());
    assert!(!shown(&rt).contains("Invalid route path"));
    retype(&mut rt, "path", "a(");
    assert!(shown(&rt).contains("Invalid route path"));
    retype(&mut rt, "path", "live?a=1");
    assert!(shown(&rt).contains("cannot contain query parameters"));

    click(&mut rt, "treeitem", "GET /live?a=1");
    ui::from_menu(&mut rt, "route-more", "Duplicate");
    assert!(shown(&rt).contains("cannot contain query parameters"));
    retype(&mut rt, "path", "twice");
    assert!(!shown(&rt).contains("An earlier Route"));
    ui::from_menu(&mut rt, "route-more", "Duplicate");
    assert!(shown(&rt).contains("An earlier Route has the same method and path"));
}

/// A window with a Route of fifty Responses, and its file.
fn fifty(folder: &Folder) -> (Runtime<Window>, PathBuf) {
    let mut environment = everything();
    let responses: Vec<Value> = (0..50)
        .map(|n| json!({ "label": format!("case {n}"), "statusCode": 200 + n % 5 }))
        .collect();
    environment["routes"][0]["responses"] = responses.into();
    open(folder, &environment)
}

/// The row of the Response that is called `name`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn response_row(rt: &Runtime<Window>, name: &str) -> ElementInfo {
    let mut elements = rt.elements().into_iter();
    let row = elements.find(|e| e.accessible_name.as_deref() == Some(name));
    row.expect("the row")
}

/// Fails unless `row` is in sight in the list of Responses, which leaves room for the body.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn in_sight(rt: &Runtime<Window>, row: &ElementInfo) {
    let mut elements = rt.elements().into_iter();
    let list = elements.find(|e| e.key.as_deref() == Some("responses-scroll-area"));
    let [_, top, _, height] = list.expect("the list").rect;
    assert!(height <= 204.0, "{height}");
    assert!(row.rect[1] >= top && row.rect[1] + row.rect[3] <= top + height);
}

#[test]
fn one_of_fifty_responses_is_edited_in_its_row() {
    let folder = Folder::new();
    let (mut rt, file) = fifty(&folder);
    let row = response_row(&rt, "Response 202 case 47");
    tap(&mut rt, row.key.as_deref().expect("a key"));
    // What is added is shown, wherever the list was.
    tap(&mut rt, "add-response");
    in_sight(&rt, &response_row(&rt, "Response 200 OK"));
    // Another page starts the list at the top again.
    view(&mut rt, "Data");
    view(&mut rt, "Routes");
    in_sight(&rt, &response_row(&rt, "Response 200 OK"));
    tap(&mut rt, row.key.as_deref().expect("a key"));
    retype(&mut rt, "response-label", "found");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][47]["label"] == "found"
    });

    // A code without a name can be typed.
    search(&mut rt, "status", "299", "299 (custom)");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][47]["statusCode"] == 299
    });
}

#[test]
fn the_keyboard_goes_through_the_responses_and_typing_finds_one() {
    let folder = Folder::new();
    let (mut rt, _) = fifty(&folder);
    let focused = |rt: &Runtime<Window>| {
        let mut elements = rt.elements().into_iter();
        let row = elements.find(|e| e.focused).expect("the focus");
        in_sight(rt, &row);
        row.accessible_name.expect("a name")
    };
    let first = response_row(&rt, "Response 201 case 1");
    tap(&mut rt, first.key.as_deref().expect("a key"));
    for (key, name) in [
        (Key::End, "Response 200 case 0"),
        (Key::Down, "Response 200 case 0"),
        (Key::Home, "Response 201 case 1"),
        (Key::Up, "Response 201 case 1"),
        (Key::Down, "Response 202 case 2"),
    ] {
        press(&mut rt, key, Mods::default());
        assert_eq!(focused(&rt), name);
    }
    type_text(&mut rt, "204");
    assert_eq!(focused(&rt), "Response 204 case 4");
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    type_text(&mut rt, "case 47");
    assert_eq!(focused(&rt), "Response 202 case 47");
    press(&mut rt, Key::Enter, Mods::default());
    let row = response_row(&rt, "Response 202 case 47");
    let response = rt
        .state
        .workspace
        .document()
        .and_then(|d| d.response.clone());
    assert_eq!(row.key, response.map(|uuid| format!("response-{uuid}")));
}

#[test]
fn no_view_has_an_unnamed_control_or_a_key_used_twice() {
    let folder = Folder::new();
    let mut environment = everything();
    environment["tlsOptions"] = json!({ "enabled": true });
    let (mut rt, _) = open(&folder, &environment);
    let audit = |rt: &mut Runtime<Window>, what: &str| {
        for dark in [true, false] {
            rt.set_system_dark(dark);
            step(rt);
            let issues: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|issue| issue.role != "splitter")
                .collect();
            assert!(issues.is_empty(), "{what}: {issues:#?}");
            assert_eq!(rt.duplicate_keys(), [] as [rune::DuplicateKey; 0], "{what}");
        }
    };
    for part in ["Body", "Headers", "Rules", "Callbacks", "Settings"] {
        tab(&mut rt, "response-tabs", part);
        audit(&mut rt, part);
    }
    for name in ["Data", "Callbacks", "Headers", "Proxy", "Settings"] {
        view(&mut rt, name);
        audit(&mut rt, name);
    }
}

#[test]
fn an_http_route_can_stream_and_a_passphrase_is_masked() {
    let folder = Folder::new();
    let mut environment = everything();
    environment["tlsOptions"] = json!({ "enabled": true, "passphrase": "hunter2" });
    let (mut rt, file) = open(&folder, &environment);
    assert!(rt.find("streaming-mode-trigger").is_none());
    tab(&mut rt, "response-tabs", "Settings");
    choose(&mut rt, "streaming-mode", "Stream to each client");
    retype(&mut rt, "interval", "250");
    assert!(shown(&rt).contains("Mockoon ignores this"));
    saved(&mut rt, &file, |f| {
        let route = &f["routes"][0];
        route["streamingMode"] == "UNICAST" && route["streamingInterval"] == 250
    });

    view(&mut rt, "Settings");
    assert!(!shown(&rt).contains("hunter2"));
    // A masked field's words are kept from the accessibility tree, shown or not.
    tap(&mut rt, "passphrase-shown");
    assert!(rt.find_by_role("button", "Hide the passphrase").is_ok());
    tap(&mut rt, "passphrase-shown");
    retype(&mut rt, "passphrase", "swordfish");
    assert!(!shown(&rt).contains("swordfish"));
    saved(&mut rt, &file, |f| {
        f["tlsOptions"]["passphrase"] == "swordfish"
    });
}
