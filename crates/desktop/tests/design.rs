//! What the design asks of the window: hierarchy, marks, spacing and what shows when.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::net::TcpListener;
use std::path::{Path, PathBuf};

use common::{Folder, get, named, port, shown, wait, window};
use mockaw_desktop::state::{Install, Release, Server, Step, View};
use mockaw_desktop::{Launch, Places, Window};
use rune::{ElementInfo, Env, Key, Mods, Runtime};
use serde_json::{Value, json};
use ui::{click, loaded, press, step, tab, tap, type_text, view};

const HELLO: &str = "11111111-1111-4111-8111-111111111111";
const THINGS: &str = "55555555-5555-4555-8555-555555555555";
const FOLDER: &str = "66666666-6666-4666-8666-666666666666";
const OTHER: &str = "44444444-4444-4444-8444-444444444444";

/// Two plain Routes and a CRUD Route, with something in every list.
fn environment(name: &str) -> Value {
    let header = json!([{ "key": "X-One", "value": "1" }]);
    json!({
        "name": name,
        "hostname": "127.0.0.1",
        "port": 0,
        "headers": header,
        "proxyReqHeaders": header,
        "proxyResHeaders": header,
        "data": [{ "id": "abcd", "name": "Things", "value": "[]" }],
        "callbacks": [{ "uuid": OTHER, "id": "cb01", "name": "Notify", "uri": "http://a.test" }],
        "routes": [
            {
                "uuid": HELLO, "type": "http", "method": "get", "endpoint": "hello",
                "responses": [{ "body": "hi", "default": true }],
            },
            {
                "uuid": OTHER, "type": "http", "method": "post", "endpoint": "hello",
                "responses": [{ "default": true }],
            },
            {
                "uuid": THINGS, "type": "crud", "method": "", "endpoint": "things",
                "responses": [{ "default": true, "databucketID": "abcd", "crudKey": "id" }],
            },
        ],
        "rootChildren": [
            { "type": "route", "uuid": HELLO },
            { "type": "route", "uuid": OTHER },
            { "type": "route", "uuid": THINGS },
        ],
    })
}

fn open_files(folder: &Folder, files: &[&Path]) -> Runtime<Window> {
    let mut rt = window(folder, files);
    wait(&mut rt, "the files", loaded);
    step(&mut rt);
    rt
}

fn open(folder: &Folder) -> Runtime<Window> {
    let shop = folder.environment("shop.json", &environment("Shop"));
    open_files(folder, &[&shop])
}

const SMALLEST: (f32, f32) = (900.0, 560.0);

/// A window of `size` that shows `files`.
fn sized(folder: &Folder, files: Vec<PathBuf>, size: (f32, f32)) -> Runtime<Window> {
    let places = Places {
        data: Some(folder.0.clone()),
        mockoon: Vec::new(),
        update: None,
    };
    let launch = Launch {
        files,
        start: false,
    };
    let app = mockaw_desktop::app(places, move || launch);
    let mut rt = app.headless_runtime(size, Env::new(true, 1.0));
    wait(&mut rt, "the files", loaded);
    settle(&mut rt);
    rt
}

fn open_settings(rt: &mut Runtime<Window>) {
    // Not by its shortcut, which is in the system's menu on macOS.
    click(rt, "button", "Import, export and settings");
    click(rt, "menuitem", "Settings…");
    settle(rt);
}

fn settle(rt: &mut Runtime<Window>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
fn found(rt: &Runtime<Window>, what: &str, is: impl Fn(&ElementInfo) -> bool) -> ElementInfo {
    let elements = rt.elements();
    let found = elements.into_iter().find(|e| !e.exiting && is(e));
    found.unwrap_or_else(|| panic!("no element {what}"))
}

fn keyed(rt: &Runtime<Window>, key: &str) -> ElementInfo {
    found(rt, key, |e| e.key.as_deref() == Some(key))
}

/// The element keyed `key` somewhere under `within`.
fn keyed_in(rt: &Runtime<Window>, within: &str, key: &str) -> ElementInfo {
    found(rt, key, |e| {
        e.key.as_deref() == Some(key) && e.path.contains(within)
    })
}

fn worded(rt: &Runtime<Window>, words: &str) -> ElementInfo {
    found(rt, words, |e| {
        e.text.as_deref().is_some_and(|t| t.starts_with(words))
    })
}

fn control(rt: &Runtime<Window>, role: &str, name: &str) -> ElementInfo {
    found(rt, name, |e| {
        e.role == role && e.accessible_name.as_deref() == Some(name)
    })
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn font(element: &ElementInfo) -> (f32, f32, f32) {
    let style = element.text_style.as_ref().expect("text");
    (style.size, style.weight, style.line_height)
}

/// The space between the bottom of `above` and the top of `below`.
fn gap(above: &ElementInfo, below: &ElementInfo) -> f32 {
    (below.rect[1] - above.rect[1] - above.rect[3]).round()
}

fn painted(element: &ElementInfo) -> bool {
    element.effective_fill.is_some_and(|fill| fill.a > 0.01)
}

#[test]
fn the_fields_of_a_response_tab_show_all_four_edges_and_are_no_wider_than_needed() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    click(&mut rt, "treeitem", "CRUD /things");
    let tab = keyed(&rt, "tab-content");
    let bucket = keyed(&rt, "bucket-trigger");
    let key = keyed(&rt, "crud-key");
    for field in [&bucket, &key] {
        assert!(field.rect[0] - tab.visible[0] >= 1.0, "left edge cut");
        assert!(field.rect[2] <= 360.0, "{}", field.rect[2]);
    }
    assert!(bucket.rect[1] - tab.visible[1] >= 1.0, "top edge cut");
}

#[test]
fn the_header_lists_of_the_environment_stop_at_720() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    view(&mut rt, "Headers");
    assert!(keyed(&rt, "headers-Environment").rect[2] <= 720.0);
    view(&mut rt, "Proxy");
    assert!(keyed(&rt, "headers-ProxyRequest").rect[2] <= 720.0);
    assert!(keyed(&rt, "headers-ProxyResponse").rect[2] <= 720.0);
}

#[test]
fn every_list_marks_its_selection_with_the_same_fill_and_no_line() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let selected = |rt: &Runtime<Window>, what: &str| {
        let row = found(rt, what, |e| {
            e.item_selected && painted(e) && e.path.contains(what)
        });
        assert_eq!(row.border_color, None, "{what}");
        row.effective_fill
    };
    let route = found(&rt, "the selected Route", |e| {
        e.path.contains("route-list") && painted(e) && e.rect[3] >= 28.0 && e.rect[2] > 100.0
    });
    let environment = selected(&rt, "environment-list");
    assert_eq!(environment, route.effective_fill);
    view(&mut rt, "Data");
    assert_eq!(selected(&rt, "buckets"), environment);
    view(&mut rt, "Callbacks");
    assert_eq!(selected(&rt, "callbacks"), environment);
}

#[test]
fn settings_titles_stand_out_and_groups_are_apart() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    open_settings(&mut rt);
    for title in ["Appearance", "Updates", "Files", "Mock Servers"] {
        assert_eq!(font(&worded(&rt, title)), (14.0, 600.0, 21.0), "{title}");
    }
    let hint = worded(&rt, "Templates can read only");
    assert_eq!(font(&hint), (11.0, 400.0, 16.0));
    assert_eq!(gap(&keyed(&rt, "prefix"), &hint), 4.0);
    // A label, its field, the next label, the next group.
    let label = worded(&rt, "When another program changes a file");
    let field = keyed(&rt, "watch-trigger");
    assert_eq!(gap(&label, &field), 4.0);
    assert_eq!(
        gap(&field, &worded(&rt, "Folder for new Environments")),
        12.0
    );
    assert_eq!(gap(&keyed(&rt, "theme"), &worded(&rt, "Updates")), 24.0);
    // The same space under a title, whatever is under it.
    let restart = worded(&rt, "Restart a running Mock Server");
    assert_eq!(gap(&worded(&rt, "Appearance"), &keyed(&rt, "theme")), 8.0);
    assert_eq!(gap(&worded(&rt, "Files"), &label), 8.0);
    assert_eq!(gap(&worded(&rt, "Mock Servers"), &restart), 8.0);
    // Two numbers share a line.
    assert_eq!(keyed(&rt, "limit").rect[1], keyed(&rt, "seed").rect[1]);
    // What explains a switch is in line with its name.
    let explained = worded(&rt, "Clients with the token can read");
    assert_eq!(explained.rect[0], worded(&rt, "Admin API").rect[0]);
    let folder_path = keyed(&rt, "storage-folder");
    assert!(folder_path.rect[3] < 20.0, "the path wraps");
    let heading = found(&rt, "the title of the dialog", |e| {
        e.text.as_deref() == Some("Settings") && e.path.contains("preferences-dialog")
    });
    assert_eq!(font(&heading).0, 18.0);
}

#[test]
fn the_route_and_its_response_are_two_groups() {
    let folder = Folder::new();
    let rt = open(&folder);
    let [address, about, responses, summary] =
        ["address", "about", "responses", "summary"].map(|key| keyed_in(&rt, "route/", key));
    assert_eq!(gap(&address, &about), 8.0);
    assert_eq!(gap(&about, &responses), 24.0);
    assert_eq!(gap(&responses, &summary), 8.0);
    let picked = found(&rt, "the picked Response", |e| {
        e.path.contains("responses") && e.text.as_deref().is_some_and(|t| t.starts_with("1. 200"))
    });
    assert_eq!(font(&picked).1, 500.0);
}

#[test]
fn the_name_leads_the_header_and_the_view_tabs_have_no_frame() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let name = keyed(&rt, "environment-name");
    assert_eq!(font(&name), (18.0, 600.0, 24.0));
    for (within, title) in [("environments-title", "Environments"), ("routes", "Routes")] {
        let title = found(&rt, title, |e| {
            e.text.as_deref() == Some(title) && e.path.contains(within) && e.role != "tab"
        });
        assert_eq!((font(&title).0, font(&title).1), (13.0, 600.0));
    }
    assert!(!painted(&keyed(&rt, "views")));
    let response = keyed(&rt, "response-tabs");
    assert!(painted(&response) && response.rect[2] > 0.0);
    view(&mut rt, "Data");
    let title = found(&rt, "Data Buckets", |e| {
        e.text.as_deref() == Some("Data Buckets")
    });
    assert_eq!((font(&title).0, font(&title).1), (13.0, 600.0));
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
fn started(rt: &mut Runtime<Window>) -> u16 {
    click(rt, "button", "Start");
    wait(rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let Server::Running { port } = named(&rt.state, "Shop").server else {
        panic!("not running");
    };
    port
}

#[test]
fn the_solid_button_in_logs_is_the_likely_next_step() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let listening = started(&mut rt);
    get(listening, "/nope").expect("an answer");
    get(listening, "/hello").expect("an answer");
    view(&mut rt, "Logs");
    wait(&mut rt, "the requests", |w| {
        w.workspace
            .selected_environment()
            .is_some_and(|e| e.logs.rows.len() == 2)
    });

    click(&mut rt, "option", "GET /hello 200");
    let [go, curl, create] = ["go-to-route", "copy-curl", "create-route"].map(|k| keyed(&rt, k));
    assert!(go.rect[0] < create.rect[0] && create.rect[0] < curl.rect[0]);
    assert!(
        painted(&go) && !painted(&create),
        "{:?}",
        create.effective_fill
    );
    let line = keyed(&rt, "request-line");
    assert_eq!((font(&line).0, font(&line).1), (14.0, 600.0));
    assert_eq!(gap(&line, &keyed(&rt, "summary")), 4.0);
    assert_eq!(gap(&keyed(&rt, "summary"), &keyed(&rt, "answered-by")), 4.0);

    click(&mut rt, "option", "GET /nope 404");
    let create = keyed(&rt, "create-route");
    assert!(painted(&create));
    assert_ne!(
        create.effective_fill,
        keyed(&rt, "copy-curl").effective_fill
    );
}

#[test]
fn a_port_in_use_offers_to_change_it() {
    let folder = Folder::new();
    let taken = TcpListener::bind("127.0.0.1:0");
    let port = taken
        .as_ref()
        .ok()
        .and_then(|t| t.local_addr().ok())
        .map_or(0, |a| a.port());
    let mut shop = environment("Shop");
    shop["port"] = port.into();
    let file = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&file]);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "the failure", |w| {
        matches!(named(w, "Shop").server, Server::Failed(_))
    });
    settle(&mut rt);
    let notice = keyed(&rt, "start-failed");
    let change = control(&rt, "button", "Change the port");
    assert!(change.rect[1] + change.rect[3] <= notice.rect[1] + notice.rect[3]);

    click(&mut rt, "button", "Change the port");
    settle(&mut rt);
    assert_eq!(rt.state.workspace.view, View::Settings);
    let focused = found(&rt, "the focus", |e| e.focused);
    assert!(focused.path.contains("/port"), "{}", focused.path);
}

#[test]
fn the_buttons_of_a_file_notice_are_inside_it() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = open_files(&folder, &[&file]);
    std::fs::remove_file(&file).expect("removed");
    wait(&mut rt, "the notice", |w| named(w, "Shop").disk.is_some());
    settle(&mut rt);
    let notice = keyed(&rt, "not-saved");
    let again = keyed(&rt, "keep-mine");
    let header = found(&rt, "the notice", |e| {
        e.path.contains("not-saved") && e.role == "note"
    });
    assert!(header.rect[3] >= notice.rect[3]);
    assert!(again.rect[1] + again.rect[3] <= header.rect[1] + header.rect[3]);
}

#[test]
fn the_button_for_all_repairs_is_inside_their_notice() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let text = std::fs::read_to_string(&file).expect("the file");
    let mut damaged: Value = serde_json::from_str(&text).expect("JSON");
    let fields = damaged.as_object_mut().expect("an object");
    for field in ["latency", "hostname", "cors", "proxyMode", "proxyHost"] {
        fields.remove(field);
    }
    std::fs::write(&file, damaged.to_string()).expect("written");
    let rt = open_files(&folder, &[&file]);
    assert!(keyed(&rt, "show-repairs").path.contains("/repairs/"));
}

#[test]
fn empty_logs_show_a_request_to_copy_or_the_start_button() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    view(&mut rt, "Logs");
    let empty = keyed(&rt, "no-requests");
    let start = keyed(&rt, "start-from-logs");
    assert!(start.rect[1] > empty.rect[1]);
    assert_eq!(font(&worded(&rt, "No requests yet")), (14.0, 600.0, 21.0));

    tap(&mut rt, "start-from-logs");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    step(&mut rt);
    let listening = port(&rt.state, "Shop");
    let command = format!("curl http://127.0.0.1:{listening}/hello");
    assert!(shown(&rt).contains(&command), "{}", shown(&rt));
    click(&mut rt, "button", "Copy the command");
    let copied = clipboard.text().expect("copied");
    assert_eq!(copied.as_ref(), command);
}

#[test]
fn a_request_to_copy_is_quoted_when_a_shell_would_read_into_it() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    shop["endpointPrefix"] = "a;$(b)".into();
    shop["routes"][0]["method"] = "delete".into();
    let file = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&file]);
    let listening = started(&mut rt);
    view(&mut rt, "Logs");
    let command = format!("curl -X DELETE 'http://127.0.0.1:{listening}/a;$(b)/hello'");
    assert!(shown(&rt).contains(&command), "{}", shown(&rt));
}

#[test]
fn the_buttons_of_the_first_screen_have_one_width() {
    let folder = Folder::new();
    let mut rt = window(&folder, &[]);
    step(&mut rt);
    let buttons = ["new-first", "open-first", "example-first", "mockoon-first"];
    for button in buttons {
        assert_eq!(keyed(&rt, button).rect[2], 200.0, "{button}");
    }
    let drop = worded(&rt, "You can also drop files");
    assert_eq!(gap(&keyed(&rt, "mockoon-first"), &drop), 16.0);
}

/// How visible the button named `name` is.
fn opacity(rt: &mut Runtime<Window>, name: &str) -> f32 {
    settle(rt);
    control(rt, "button", name).opacity
}

#[test]
fn a_rows_buttons_show_on_the_selected_row_on_hover_and_on_focus() {
    let folder = Folder::new();
    let shop = folder.environment("shop.json", &environment("Shop"));
    let bank = folder.environment("bank.json", &environment("Bank"));
    let mut rt = open_files(&folder, &[&shop, &bank]);
    click(&mut rt, "button", "Shop");

    for name in ["Actions for POST /hello", "Actions for Bank", "Close Bank"] {
        assert!(opacity(&mut rt, name) < 0.01, "{name} shows");
    }
    for name in ["Actions for GET /hello", "Actions for Shop", "Close Shop"] {
        assert!(opacity(&mut rt, name) > 0.99, "{name} is hidden");
    }
    for name in ["Actions for POST /hello", "Close Bank"] {
        let at = control(&rt, "button", name).rect;
        rt.pointer_move(at[0] + at[2] / 2.0, at[1] + at[3] / 2.0);
        assert!(opacity(&mut rt, name) > 0.99, "hover does not show {name}");
        rt.pointer_move(1000.0, 700.0);
        assert!(opacity(&mut rt, name) < 0.01, "{name} stays");
    }
    let row = format!("route-list-item-{OTHER}");
    rt.update(move |_, tx| tx.focus(row, true));
    assert!(opacity(&mut rt, "Actions for POST /hello") > 0.99);
    // Tab reaches Bank's row, and then its buttons.
    let bank = format!("{:?}", named(&rt.state, "Bank").id);
    let on_bank = |rt: &Runtime<Window>| {
        let mut elements = rt.elements().into_iter();
        elements.any(|e| e.focused && e.path.ends_with("/trigger") && e.path.contains(&bank))
    };
    for _ in 0..100 {
        if on_bank(&rt) {
            break;
        }
        press(&mut rt, Key::Tab, Mods::default());
    }
    assert!(on_bank(&rt), "Tab does not reach Bank");
    assert!(opacity(&mut rt, "Close Bank") > 0.99);
}

#[test]
fn searching_a_status_for_40_lists_400_first() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    tap(&mut rt, "status-trigger");
    type_text(&mut rt, "40");
    let mut options: Vec<ElementInfo> = rt
        .elements()
        .into_iter()
        .filter(|e| e.role == "option" && !e.exiting)
        .collect();
    options.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    let first = options.first().and_then(|e| e.accessible_name.clone());
    assert_eq!(first.as_deref(), Some("400 Bad Request"));
    // What only holds the letters in that order is still found, further down.
    assert!(options.len() > 10, "{}", options.len());
}

#[test]
fn repairs_are_worded_for_a_person() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let text = std::fs::read_to_string(&file).expect("the file");
    let mut damaged: Value = serde_json::from_str(&text).expect("JSON");
    damaged
        .as_object_mut()
        .expect("an object")
        .remove("latency");
    std::fs::write(&file, damaged.to_string()).expect("written");
    let rt = open_files(&folder, &[&file]);
    let shown = shown(&rt);
    assert!(
        shown.contains("\\\"latency\\\" was missing and is now 0"),
        "{shown}"
    );
    assert!(!shown.contains("is required"), "{shown}");
}

#[test]
fn the_update_dialog_says_once_that_it_is_downloading() {
    let folder = Folder::new();
    let mut rt = window(&folder, &[]);
    step(&mut rt);
    let update = &mut rt.state.workspace.update;
    update.install = Some(Install::Itself);
    update.open = true;
    let release = Release {
        version: "9.0.0".to_owned(),
        notes: None,
    };
    update.step = Step::Downloading(release, Some(42));
    rt.update(|_, _| {});
    settle(&mut rt);
    let said = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.text
                .as_deref()
                .is_some_and(|t| t.contains("Downloading Mockaw"))
        })
        .count();
    assert_eq!(said, 1);
}

#[test]
fn the_smallest_window_keeps_the_path_usable_and_the_status_on_one_line() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    shop["port"] = 65535.into();
    let file = folder.environment("shop.json", &shop);
    let rt = sized(&folder, vec![file], SMALLEST);
    let path = keyed(&rt, "path");
    assert!(path.rect[2] >= 180.0, "path: {}", path.rect[2]);
    let status = worded(&rt, "Stopped · :65535");
    assert!(status.rect[3] <= 17.0, "status: {:?}", status.rect);
    assert!(keyed(&rt, "response-label").rect[2] >= 140.0);
    assert!(keyed(&rt, "route").rect[2] >= 360.0);
    // Both lines of the address stay within the Route's column.
    let route = keyed(&rt, "route");
    for key in ["path", "enabled", "duplicate"] {
        let field = keyed(&rt, key);
        assert!(
            field.rect[0] + field.rect[2] <= route.rect[0] + route.rect[2],
            "{key} runs out"
        );
    }
}

const LONG: &str = "Reconciliation of the European warehouses, staging copy of the second quarter";

/// Names, paths and headers that are longer than any place for them.
fn long() -> Value {
    let mut shop = environment(LONG);
    shop["proxyMode"] = true.into();
    shop["tlsOptions"] = json!({ "enabled": true });
    shop["data"][0]["name"] = LONG.into();
    shop["callbacks"][0]["name"] = LONG.into();
    shop["callbacks"][0]["uri"] = format!("http://a.test/{}", "stock/".repeat(30)).into();
    let header = json!([{ "key": "X-Long-".repeat(12), "value": "value ".repeat(30) }]);
    for list in ["headers", "proxyReqHeaders", "proxyResHeaders"] {
        shop[list] = header.clone();
    }
    let route = &mut shop["routes"][0];
    route["endpoint"] = "warehouses/".repeat(20).into();
    route["documentation"] = LONG.into();
    let response = json!({ "label": LONG, "body": "hi", "headers": header });
    route["responses"] = vec![response; 12].into();
    let folder = json!({
        "uuid": FOLDER, "name": LONG, "children": [{ "type": "route", "uuid": OTHER }],
    });
    shop["folders"] = json!([folder]);
    shop["rootChildren"][1] = json!({ "type": "folder", "uuid": FOLDER });
    shop
}

/// The part of `element` that shows, as left, top, right and bottom.
fn shows(element: &ElementInfo) -> [f32; 4] {
    let [x, y, width, height] = element.rect;
    let [left, top, across, down] = element.visible;
    let width = element.text_size.map_or(width, |[text, _]| width.min(text));
    [
        x.max(left),
        y.max(top),
        (x + width).min(left + across),
        (y + height).min(top + down),
    ]
}

/// Fails when words run into others or out of the window. Looks only at what is `within`.
fn assert_apart(rt: &Runtime<Window>, within: &str, (width, height): (f32, f32), what: &str) {
    let texts: Vec<(String, [f32; 4])> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.01 && e.path.contains(within))
        // An editor lays out its own lines.
        .filter(|e| !e.path.contains("code-pane") && !e.path.contains("editor"))
        .filter_map(|e| Some((e.text.clone()?, shows(&e))))
        .filter(|(_, [left, top, right, bottom])| right > left && bottom > top)
        .collect();
    assert!(texts.len() > 5, "{what}: {texts:?}");
    for (index, (words, at)) in texts.iter().enumerate() {
        assert!(
            at[0] >= 0.0 && at[2] <= width + 0.5 && at[3] <= height + 0.5,
            "{what}: {words:?} is out of the window at {at:?}"
        );
        for (other, by) in &texts[index + 1..] {
            let across = at[2].min(by[2]) - at[0].max(by[0]);
            let down = at[3].min(by[3]) - at[1].max(by[1]);
            assert!(
                across <= 1.0 || down <= 1.5,
                "{what}: {words:?} at {at:?} runs into {other:?} at {by:?}"
            );
        }
    }
}

#[test]
fn long_words_do_not_run_into_each_other_at_either_size() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &long());
    let bank = folder.environment("bank.json", &environment("Bank"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone(), bank.clone()], size);
        rt.state.workspace.settings.admin_api = true;
        click(&mut rt, "button", LONG);
        // The view of the last window is remembered.
        view(&mut rt, "Routes");
        // What is cut is all there under the pointer.
        for words in ["/warehouses/", LONG] {
            assert!(worded(&rt, words).help.is_some(), "no tooltip for {words}");
        }
        assert!(keyed(&rt, "environment-name").help.is_some() || size.0 > 900.0);
        for part in ["Body", "Headers", "Rules", "Callbacks", "Settings"] {
            tab(&mut rt, "response-tabs", part);
            settle(&mut rt);
            assert_apart(&rt, "", size, &format!("{part} at {size:?}"));
        }
        for name in ["Data", "Headers", "Callbacks", "Logs", "Proxy", "Settings"] {
            view(&mut rt, name);
            settle(&mut rt);
            assert_apart(&rt, "", size, &format!("{name} at {size:?}"));
        }
        open_settings(&mut rt);
        let what = format!("the settings at {size:?}");
        assert_apart(&rt, "preferences-dialog-dialog", size, &what);
    }
}

/// Fails unless all of `elements` start at the same place.
fn assert_in_line(elements: &[(&str, ElementInfo)], what: &str) {
    let lefts: Vec<(&str, f32)> = elements.iter().map(|(n, e)| (*n, e.rect[0])).collect();
    let first = lefts.first().map(|(_, left)| *left);
    assert!(
        lefts.iter().all(|(_, left)| Some(*left) == first),
        "{what}: {lefts:?}"
    );
}

/// The texts under `within` that say exactly these `words`.
fn texts(
    rt: &Runtime<Window>,
    within: &str,
    words: &[&'static str],
) -> Vec<(&'static str, ElementInfo)> {
    let find = |words: &&'static str| {
        let element = found(rt, words, |e| {
            e.path.contains(within) && e.text.as_deref() == Some(*words)
        });
        (*words, element)
    };
    words.iter().map(find).collect()
}

/// The elements under `within` that have these `keys`.
fn keys(
    rt: &Runtime<Window>,
    within: &str,
    keys: &[&'static str],
) -> Vec<(&'static str, ElementInfo)> {
    let find = |key: &&'static str| (*key, keyed_in(rt, within, key));
    keys.iter().map(find).collect()
}

#[test]
fn what_stands_in_a_column_shares_one_left_edge() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        // The view of the last window is remembered.
        view(&mut rt, "Routes");
        let mut environments = texts(&rt, "/environments/", &["Environments", "Shop"]);
        environments.extend(keys(&rt, "/environments/", &["new"]));
        assert_in_line(&environments, "Environments");
        let mut routes = texts(&rt, "/routes/", &["Routes", "GET", "POST", "CRUD"]);
        routes.extend(keys(&rt, "/routes/", &["filter"]));
        assert_in_line(&routes, "Routes");
        let route = ["address", "about", "responses", "summary", "tab-content"];
        assert_in_line(&keys(&rt, "/route/", &route), "the Route");
        view(&mut rt, "Data");
        let list = ["Data Buckets", "Things"];
        assert_in_line(&texts(&rt, "/main/", &list), "Data Buckets");
        view(&mut rt, "Callbacks");
        let list = ["Callbacks", "Notify"];
        assert_in_line(&texts(&rt, "callbacks", &list), "Callbacks");
        view(&mut rt, "Settings");
        let words = ["Mock Server", "Name", "Host", "Port", "Path prefix", "TLS"];
        assert_in_line(&texts(&rt, "/main/", &words), "Environment settings");
    }
}

#[test]
fn the_settings_share_one_left_edge() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        open_settings(&mut rt);
        let words = [
            "Settings",
            "Appearance",
            "Updates",
            "Files",
            "When another program changes a file",
            "Folder for new Environments",
            "Mock Servers",
            "Transactions per Environment",
            "Environment variable prefix",
        ];
        let mut settings = texts(&rt, "preferences-dialog", &words);
        let fields = [
            "theme",
            "watch-trigger",
            "storage-folder",
            "storage-choose",
            "limit",
            "prefix",
            "proxy-verify",
            "admin-api",
        ];
        settings.extend(keys(&rt, "preferences-dialog", &fields));
        assert_in_line(&settings, "the settings");
    }
}
