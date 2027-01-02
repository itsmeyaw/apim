//! What the design asks of the window: hierarchy, marks, spacing and what shows when.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use common::{Folder, get, named, port, shown, wait, window};
use mockaw_desktop::state::{
    Action, Candidate, Edit, Install, LibraryAction, Offer, Release, Server, Step, Told, View,
};
use mockaw_desktop::{Launch, Places, Window};
use rune::{Color, ElementInfo, Env, Key, Mods, Runtime};
use serde_json::{Value, json};
use ui::{click, loaded, overview, press, retype, step, tab, tap, type_text, view};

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
    ui::show_route(&mut rt);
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
    ui::show_route(&mut rt);
    settle(&mut rt);
    rt
}

fn open_settings(rt: &mut Runtime<Window>) {
    // Not by its shortcut, which is in the system's menu on macOS.
    click(rt, "button", "Settings");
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
    let tab = keyed_in(&rt, "tab-content", "Body");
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
    // The sidebar has a ground of its own, on which the selected row is as the panel.
    let environment = selected(&rt, "environment-list");
    assert!(environment.is_some() && environment != route.effective_fill);
    view(&mut rt, "Data");
    assert_eq!(selected(&rt, "buckets"), route.effective_fill);
    view(&mut rt, "Callbacks");
    assert_eq!(selected(&rt, "callbacks"), route.effective_fill);
}

#[test]
fn every_list_in_the_panel_marks_the_row_under_the_pointer_with_the_same_fill() {
    let folder = Folder::new();
    let mut shop = with_rules();
    shop["data"] = environment("Shop")["data"].clone();
    let file = folder.environment("shop.json", &shop);
    let mut rt = sized(&folder, vec![file], (1100.0, 720.0));
    // The fill of the row with these `words`, or of what in it has one, before and under the pointer.
    let mut fills = |view_of: &str, within: &str, words: &str| {
        view(&mut rt, view_of);
        settle(&mut rt);
        let row = found(&rt, words, |e| {
            e.path.contains(within) && e.text.as_deref() == Some(words)
        });
        let [x, y, w, h] = row.rect;
        let ground = |rt: &Runtime<Window>| {
            let elements = rt.elements().into_iter();
            let mut under = elements.filter(|e| {
                let [left, top, width, height] = e.rect;
                let around =
                    left <= x && top <= y && left + width >= x + w && top + height >= y + h;
                around && e.path.contains(within) && height < 80.0 && painted(e)
            });
            under.next_back().and_then(|e| e.effective_fill)
        };
        rt.pointer_move(1.0, 1.0);
        settle(&mut rt);
        let rest = ground(&rt);
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        settle(&mut rt);
        assert_ne!(rest, ground(&rt), "{words}");
        // The list fades to it, which leaves a rounding error.
        ground(&rt).map(|c| [c.r, c.g, c.b].map(|part| (part * 10_000.0).round()))
    };
    let route = fills("Routes", "route-list", "/things");
    assert!(route.is_some());
    assert_eq!(fills("Routes", "/responses", "404"), route);
    assert_eq!(fills("Settings", "setup-list", "Things"), route);
}

#[test]
fn the_numbers_of_lines_start_where_the_title_over_them_does() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    let mut rt = None;
    for lines in [12_u16, 120] {
        shop["data"][0]["value"] = "1\n".repeat(usize::from(lines) - 1).into();
        let file = folder.environment("shop.json", &shop);
        let rt = rt.insert(sized(&folder, vec![file], (1100.0, 720.0)));
        view(rt, "Data");
        settle(rt);
        let [editor, numbers, text] = ["editor-box", "gutter-numbers", "code-pane/input"]
            .map(|key| found(rt, key, |e| e.path.ends_with(key)).rect);
        assert_eq!(numbers[3], 20.0 * f32::from(lines), "a number is broken");
        let digits = lines.to_string();
        let wide =
            rune::text::measure(&digits, &[], rune::TextStyle::new(13.0, 400.0).mono(), None);
        let start = numbers[0] + numbers[2] - wide.0;
        assert!(start >= editor[0] + 8.0, "{lines} lines start at {start}");
        if lines < 100 {
            let title = worded(rt, "In a Template:").rect[0];
            assert!((start - title).abs() < 1.0, "{start} is not {title}");
        }
        assert!(text[0] - numbers[0] - numbers[2] >= 14.0);
        // The scroll bar lies over nothing.
        let end = editor[0] + editor[2];
        assert!(text[0] + text[2] <= end - 6.0, "{text:?} of {end}");
    }
}

#[test]
fn a_theme_can_be_read_under_the_pointer() {
    let folder = Folder::new();
    for chosen in ["Light", "Dark"] {
        let mut rt = open(&folder);
        open_settings(&mut rt);
        rt.click_by_role_in("theme", "radio", chosen);
        settle(&mut rt);
        let option = |rt: &Runtime<Window>, name: &str| {
            found(rt, name, |e| {
                e.path.contains("/theme/") && e.text.as_deref() == Some(name)
            })
        };
        let [x, y, w, h] = option(&rt, "System").rect;
        // What is drawn of its letters, the nearest to white.
        let lightest = |rt: &Runtime<Window>| {
            let inside = rt.instances.iter().filter(|i| {
                let [left, top, width, height] = i.rect;
                let middle = top + height / 2.0;
                // Windows draws letters that reach out of the line.
                left >= x - 2.0
                    && left + width <= x + w + 2.0
                    && (y..y + h).contains(&middle)
                    && i.fill[3] > 0.5
            });
            inside.map(|i| i.fill[0]).fold(f32::MIN, f32::max)
        };
        rt.pointer_move(1.0, 1.0);
        settle(&mut rt);
        let rest = lightest(&rt);
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        settle(&mut rt);
        let hovered = lightest(&rt);
        assert!(rest > f32::MIN, "no letters were found");
        if chosen == "Light" {
            assert!(hovered <= rest, "{hovered} is lighter than {rest}");
        } else {
            assert!(hovered >= rest, "{hovered} is darker than {rest}");
        }
    }
}

#[test]
fn settings_titles_stand_out_and_groups_are_apart() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    open_settings(&mut rt);
    for title in [
        "Appearance",
        "Updates",
        "Files",
        "Mock Servers",
        "Admin API",
    ] {
        assert_eq!(font(&worded(&rt, title)), (13.0, 600.0, 20.0), "{title}");
    }
    let hint = worded(&rt, "Templates can read only");
    assert_eq!(font(&hint), (12.0, 440.0, 16.0));
    assert_eq!(gap(&keyed(&rt, "prefix"), &hint), 4.0);
    // A label, its field, the next label, the next group.
    let label = worded(&rt, "When another program changes a file");
    let field = keyed(&rt, "watch-trigger");
    assert_eq!(gap(&label, &field), 4.0);
    assert_eq!(
        gap(&field, &worded(&rt, "Folder for new Environments")),
        16.0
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
    let switch = keyed(&rt, "admin-api").rect;
    assert_eq!(explained.rect[0], switch[0] + switch[2] + 8.0);
    let folder_path = keyed(&rt, "storage-folder");
    assert!(folder_path.rect[3] < 24.0, "the path wraps");
    let heading = found(&rt, "the title of the dialog", |e| {
        e.text.as_deref() == Some("Settings") && e.path.contains("preferences-dialog")
    });
    assert_eq!(font(&heading).0, 15.0);
}

/// An Environment with a WebSocket Route as well.
fn with_websocket() -> Value {
    let mut shop = environment("Shop");
    let chat = json!({
        "uuid": FOLDER, "type": "ws", "endpoint": "chat", "responses": [{ "default": true }],
    });
    if let Some(routes) = shop["routes"].as_array_mut() {
        routes.push(chat);
    }
    if let Some(children) = shop["rootChildren"].as_array_mut() {
        children.push(json!({ "type": "route", "uuid": FOLDER }));
    }
    shop
}

#[test]
fn the_route_its_responses_and_what_one_sends_are_three_groups() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_websocket());
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        for route in ["GET /hello", "CRUD /things", "WS /chat"] {
            overview(&mut rt);
            rt.click_by_role_in("route-list", "treeitem", route);
            settle(&mut rt);
            let what = format!("{route} at {size:?}");
            let [address, about, bar, list, parts, content] = [
                "address",
                "about",
                "responses-bar",
                "responses",
                "parts-bar",
                "tab-content",
            ]
            .map(|key| keyed_in(&rt, "route/", key));
            assert_eq!(gap(&address, &about), 0.0, "{what}");
            assert_eq!(gap(&about, &bar), 16.0, "{what}");
            assert_eq!(gap(&bar, &list), 4.0, "{what}");
            assert_eq!(gap(&list, &parts), 16.0, "{what}");
            assert!(gap(&parts, &content) <= 8.0, "{what}");
            // The body goes on to the lower edge.
            let pane = keyed(&rt, "route-scroll-area");
            let end = |e: &ElementInfo| e.rect[1] + e.rect[3];
            assert!((end(&content) - end(&pane)).abs() < 1.0, "{what}");
            // The type of the body is in the line of its tab.
            if !route.starts_with("CRUD") {
                let middle = |e: &ElementInfo| e.rect[1] + e.rect[3] / 2.0;
                let kind = keyed(&rt, "body-type-trigger");
                let tabs = keyed(&rt, "response-tabs");
                assert_eq!(middle(&kind), middle(&tabs), "{what}");
            }
        }
    }
}

/// An Environment whose first Route has Responses with and without Rules and names.
fn with_rules() -> Value {
    let mut shop = environment("Shop");
    let rule = json!({ "target": "header", "modifier": "X-A", "operator": "equals", "value": "1" });
    shop["routes"][0]["responses"] = json!([
        { "body": "hi", "default": true, "label": "Usual", "callbacks": [{ "uuid": OTHER, "latency": 0 }] },
        { "statusCode": 404, "label": "A name that is far too long for its column",
          "rules": [rule, rule], "headers": [{ "key": "X-One", "value": "1" }] },
        { "statusCode": 503, "label": "Down", "rules": vec![rule; 12], "rulesOperator": "AND" },
    ]);
    shop
}

#[test]
fn the_columns_of_the_responses_stay_where_they_are() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_rules());
    for size in [(1440.0, 900.0), (1100.0, 720.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        let mut rows = rt.elements();
        rows.retain(|e| e.role == "option" && e.path.contains("/responses/"));
        let mut lefts = Vec::new();
        for selected in &rows {
            rt.click(selected.key.as_deref().expect("a key"));
            for name in ["Body", "Headers", "Rules", "Callbacks", "Settings"] {
                tab(&mut rt, "response-tabs", name);
                for row in &rows {
                    let within = format!("{}/", row.path);
                    // The left edges of the status, the name and the sentence.
                    let mut words: Vec<f32> = rt
                        .elements()
                        .into_iter()
                        .filter(|e| e.path.starts_with(&within))
                        .filter(|e| e.text.as_ref().is_some_and(|t| !t.is_empty()))
                        .map(|e| e.rect[0])
                        .collect();
                    words.sort_by(f32::total_cmp);
                    words.dedup();
                    lefts.push(words);
                }
            }
        }
        assert_eq!(lefts.len(), 45);
        assert_eq!(lefts[0].len(), 3, "{lefts:?}");
        assert!(lefts.iter().all(|l| *l == lefts[0]), "{size:?}: {lefts:?}");
    }
}

#[test]
fn every_part_of_a_response_starts_as_far_under_the_tabs() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_rules());
    let mut rt = sized(&folder, vec![file], (1100.0, 720.0));
    let under = |rt: &Runtime<Window>, first: &ElementInfo| gap(&keyed(rt, "response-tabs"), first);
    let show = |rt: &mut Runtime<Window>, name: &str| {
        tab(rt, "response-tabs", name);
        settle(rt);
    };
    assert_eq!(under(&rt, &keyed(&rt, "gutter-numbers")), 12.0, "Body");
    show(&mut rt, "Callbacks");
    let send = keyed(&rt, "send-0-trigger");
    assert_eq!(under(&rt, &send), 12.0, "Callbacks");
    assert_eq!(gap(&send, &keyed(&rt, "add-send")), 12.0);
    show(&mut rt, "Settings");
    assert_eq!(under(&rt, &worded(&rt, "Latency")), 12.0, "Settings");
    let name = "Response 404 A name that is far too long for its column";
    click(&mut rt, "option", name);
    show(&mut rt, "Headers");
    let header = keyed(&rt, "header-Response-0-Name");
    assert_eq!(under(&rt, &header), 12.0, "Headers");
    show(&mut rt, "Rules");
    let [combine, first, second, add] =
        ["rules-operator-trigger", "rule-0", "rule-1", "add-rule"].map(|key| keyed(&rt, key));
    assert_eq!(under(&rt, &combine), 12.0, "Rules");
    assert_eq!(gap(&combine, &first), 12.0);
    assert_eq!(gap(&first, &second), 8.0);
    assert_eq!(gap(&second, &add), 12.0);
}

#[test]
fn a_response_says_when_it_is_sent_and_its_settings_only_their_name() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    let rule = json!({ "target": "header", "modifier": "X-A", "operator": "equals", "value": "1" });
    shop["routes"][0]["responses"] = json!([
        { "body": "hi", "default": true, "latency": 98_765 },
        { "statusCode": 404, "rules": [rule] },
        { "statusCode": 503, "rules": vec![rule; 12], "rulesOperator": "AND" },
    ]);
    let file = folder.environment("shop.json", &shop);
    let rt = sized(&folder, vec![file], SMALLEST);
    let mut rows: Vec<ElementInfo> = rt.elements();
    rows.retain(|e| e.role == "option" && e.path.contains("/responses/"));
    rows.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    let said = |row: &ElementInfo| (row.accessible_name.clone(), row.description.clone());
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(
        said(&rows[0]),
        (
            name("Response 404 Not Found"),
            name("When header X-A equals 1")
        )
    );
    assert_eq!(said(&rows[2]), (name("Response 200 OK"), name("Otherwise")));
    // Two lines are shown, and all of it in the tooltip.
    let all = format!("When {}", ["header X-A equals 1"; 12].join(" and "));
    assert_eq!(said(&rows[1]).1, Some(all.clone()));
    let sentence = worded(&rt, "When header X-A equals 1 and");
    assert_eq!(sentence.rect[3], 40.0);
    assert_eq!(sentence.help, Some(all));

    let settings = control(&rt, "tab", "Settings");
    assert_eq!(settings.description, None);
    // No port has this number.
    assert!(!shown(&rt).contains("98765"));
}

#[test]
fn the_slash_is_in_the_field_of_the_path_but_not_in_the_path() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_websocket());
    let mut rt = sized(&folder, vec![file], SMALLEST);
    for (route, path) in [
        ("GET /hello", "hello"),
        ("CRUD /things", "things"),
        ("WS /chat", "chat"),
    ] {
        overview(&mut rt);
        rt.click_by_role_in("route-list", "treeitem", route);
        settle(&mut rt);
        let [x, y, width, height] = keyed(&rt, "path").rect;
        let slash = keyed(&rt, "slash").rect;
        assert!(
            slash[0] > x && slash[0] + slash[2] < x + width / 2.0,
            "{route}"
        );
        assert!(
            slash[1] >= y && slash[1] + slash[3] <= y + height,
            "{route}"
        );
        assert!(control(&rt, "textbox", "Path").path.contains("/path"));

        let at = (slash[0] + slash[2] / 2.0, slash[1] + slash[3] / 2.0);
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        settle(&mut rt);
        let edit = &rt.state.form.route.path;
        assert_eq!((edit.text.as_str(), edit.focused), (path, true));
        assert_eq!(edit.range(), (0, 0));
        // A slash typed or pasted in front is still left out.
        press(&mut rt, Key::Text("/v1/".to_owned()), Mods::NONE);
        settle(&mut rt);
        assert_eq!(rt.state.form.route.path.text, format!("v1/{path}"));
    }
}

#[test]
fn the_name_leads_the_header_and_the_view_tabs_have_no_frame() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    overview(&mut rt);
    let name = keyed(&rt, "environment-name");
    assert_eq!(font(&name), (13.0, 530.0, 20.0));
    assert!(name.rect[1] < keyed(&rt, "filter").rect[1]);
    assert!(!painted(&keyed(&rt, "views")));
    view(&mut rt, "Routes");
    assert!(!painted(&keyed(&rt, "response-tabs")));
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
fn started(rt: &mut Runtime<Window>) -> u16 {
    overview(rt);
    click(rt, "button", "Start");
    wait(rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let Server::Running { port } = named(&rt.state, "Shop").server else {
        panic!("not running");
    };
    port
}

/// Where each element is, by its path. The icon of a button gives way to a spinner.
fn places(rt: &Runtime<Window>) -> BTreeMap<String, [f32; 4]> {
    let elements = rt.elements().into_iter();
    elements
        .filter(|e| !e.exiting && !e.path.contains("/at-rest") && !e.path.contains("/working"))
        .map(|e| (e.path, e.rect))
        .collect()
}

/// Everything that was there `before` is there still, where it was.
fn assert_unmoved(before: &BTreeMap<String, [f32; 4]>, rt: &Runtime<Window>, when: &str) {
    let now = places(rt);
    for (path, rect) in before {
        assert_eq!(now.get(path), Some(rect), "{path} {when}");
    }
}

#[test]
fn a_restart_moves_nothing_and_shows_that_it_works_after_a_while() {
    let folder = Folder::new();
    // A port of its own, so that the address reads the same before and after.
    let free = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr());
    let mut shop = environment("Shop");
    shop["port"] = free.expect("a port").port().into();
    let file = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&file]);
    let listening = started(&mut rt);
    settle(&mut rt);
    let before = places(&rt);
    assert!(before.keys().any(|path| path.ends_with("/restart")));

    rt.click("restart");
    for frame in 0..1000 {
        rt.frame(1.0 / 60.0);
        assert_unmoved(&before, &rt, &format!("in frame {frame}"));
        if frame > 30 && matches!(named(&rt.state, "Shop").server, Server::Running { .. }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(port(&rt.state, "Shop"), listening);

    // A restart that takes long, which a test cannot make the Mock Server do.
    settle(&mut rt);
    rt.update(move |window: &mut Window, tx| {
        tx.animated();
        window.workspace.environments[0].server = Server::Restarting {
            port: listening,
            slow: false,
        };
    });
    let spinner = |rt: &Runtime<Window>| {
        let [button, row] =
            ["/restart/", "environment-list"].map(|at| keyed_in(rt, at, "working").opacity);
        assert_eq!(button, row);
        row
    };
    for frame in 0..60 {
        rt.frame(1.0 / 60.0);
        assert_unmoved(&before, &rt, &format!("in frame {frame} of a long restart"));
        if frame == 6 {
            assert!(spinner(&rt) < 0.05, "{}", spinner(&rt));
        }
    }
    assert!(spinner(&rt) > 0.9, "{}", spinner(&rt));

    // Longer still, and the row of the Environment says so.
    let shop = &rt.state.workspace.environments[0];
    let (id, starts) = (shop.id, shop.starts);
    rt.update(move |window, tx| window.dispatch(Action::RestartSlow(id, starts), tx));
    settle(&mut rt);
    assert!(shown(&rt).contains("Restarting · "));
    assert_unmoved(&before, &rt, "once a restart is called one");
    for name in ["Restart", "Stop"] {
        let button = control(&rt, "button", name);
        assert!(button.disabled, "{name}");
        assert_eq!(
            button.help.as_deref(),
            Some("The Mock Server is restarting.")
        );
    }
}

#[test]
fn the_address_stays_where_it_is_whatever_the_server_does() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    overview(&mut rt);
    let states = [
        Server::Stopped,
        Server::Starting,
        Server::Running { port: 3000 },
        Server::Restarting {
            port: 3000,
            slow: false,
        },
        Server::Restarting {
            port: 3000,
            slow: true,
        },
        Server::Stopping,
        Server::Failed("Busy".to_owned()),
    ];
    let mut places = Vec::new();
    for state in states {
        rt.state.workspace.environments[0].server = state;
        rt.update(|_, _| {});
        settle(&mut rt);
        let address = keyed(&rt, "address").rect;
        places.push([address[0], address[1]]);
    }
    assert_eq!(places, vec![places[0]; places.len()]);
}

/// Fails if something to read or to press lies in `room`.
fn assert_clear_of(rt: &Runtime<Window>, room: [f32; 4]) {
    let shown = rt.elements().into_iter();
    let shown = shown.filter(|e| !e.exiting && (e.text.is_some() || e.focusable));
    for element in shown {
        let [x, y, width, height] = element.rect;
        let apart = x >= room[0] + room[2]
            || room[0] >= x + width
            || y >= room[1] + room[3]
            || room[1] >= y + height;
        assert!(apart, "{} {:?}", element.path, element.rect);
    }
}

#[test]
fn nothing_lies_under_the_macos_window_buttons_and_full_screen_has_no_room_for_them() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [SMALLEST, (1400.0, 900.0)] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        // macOS has the menu bar outside of the window.
        rt.set_has_native_menubar(true);
        settle(&mut rt);
        let title = |rt: &Runtime<Window>| keyed(rt, "add-environment").rect[1];
        let panel = keyed(&rt, "main").rect;
        // A headless window has the buttons of a macOS one.
        let (buttons, strip) = (keyed(&rt, "window-buttons"), keyed(&rt, "title-strip"));
        assert_eq!((buttons.rect[1], buttons.rect[3]), (strip.rect[1], 36.0));
        // They are above the sidebar, and the tabs above the panel.
        assert!(buttons.rect[0] + buttons.rect[2] <= strip.rect[0]);
        assert_eq!((strip.rect[0], strip.rect[2]), (panel[0], panel[2]));
        let windowed = title(&rt);
        let failed = mockaw_desktop::state::Action::Failed("Gone wrong".to_owned());
        rt.update(move |window, tx| window.dispatch(failed, tx));
        settle(&mut rt);
        assert!(shown(&rt).contains("Gone wrong"));
        assert!(title(&rt) >= 36.0);
        assert_clear_of(&rt, buttons.rect);
        open_settings(&mut rt);
        assert_clear_of(&rt, buttons.rect);
        press(&mut rt, Key::Escape, Mods::NONE);
        settle(&mut rt);

        // In full screen the buttons are gone, and the sidebar takes their room.
        rt.set_titlebar_inset(0.0);
        settle(&mut rt);
        assert!((windowed - title(&rt) - 36.0).abs() < 0.5);
        assert_eq!(keyed(&rt, "main").rect, panel);
    }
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
    let actions = ["go-to-route", "copy-curl", "request-actions"].map(|k| keyed(&rt, k));
    assert_on_one_line(&actions, "the actions");
    let [go, curl, _] = actions;
    assert!(go.rect[0] < curl.rect[0]);
    // To make another Route of it is not likely, so that is in the menu.
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("create-route"))
    );
    assert_eq!(font(&keyed(&rt, "request-path")), (14.0, 500.0, 20.0));
    let line = keyed(&rt, "request-line");
    let summary = keyed(&rt, "summary");
    assert_eq!(gap(&line, &summary), 4.0);
    let said = summary.text.unwrap_or_default();
    assert!(said.starts_with("200 OK in "), "{said}");
    assert!(said.ends_with(". Answered by OK."), "{said}");
    let more = summary.help.unwrap_or_default();
    assert!(more.ends_with(", Route /hello, Response 1"), "{more}");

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
    overview(&mut rt);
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
    for field in [
        "latency",
        "hostname",
        "cors",
        "proxyMode",
        "proxyHost",
        "proxyRemovePrefix",
        "endpointPrefix",
    ] {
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
    assert_eq!(font(&worded(&rt, "No requests yet")), (19.0, 530.0, 26.0));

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
    // `as_ref` is ambiguous on Windows, where `windows-env` brings in strings of its own.
    assert_eq!(*copied, command);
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
fn the_choices_of_the_first_screen_start_where_its_words_do() {
    let folder = Folder::new();
    let mut rt = window(&folder, &[]);
    step(&mut rt);
    let title = worded(&rt, "No Environment is open");
    let drop = worded(&rt, "You can also drop files");
    for choice in ["new-first", "open-first", "example-first", "mockoon-first"] {
        let row = keyed(&rt, choice);
        assert_eq!(row.rect[0] + 8.0, title.rect[0], "{choice}");
        assert_eq!(row.rect[2], 456.0, "{choice}");
        assert_eq!(row.role, "button", "{choice}");
    }
    assert_eq!(drop.rect[0], title.rect[0]);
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

    for name in ["Actions for POST /hello", "Actions for Bank"] {
        assert!(opacity(&mut rt, name) < 0.01, "{name} shows");
    }
    for name in ["Actions for GET /hello", "Actions for Shop", "Start Bank"] {
        assert!(opacity(&mut rt, name) > 0.99, "{name} is hidden");
    }
    for name in ["Actions for POST /hello", "Actions for Bank"] {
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
    assert!(opacity(&mut rt, "Actions for Bank") > 0.99);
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
        .filter(|e| e.role == "option" && !e.exiting && !e.path.contains("/responses/"))
        .collect();
    options.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    let first = options.first().and_then(|e| e.accessible_name.clone());
    assert_eq!(first.as_deref(), Some("400 Bad Request"));
    // What only holds the letters in that order is still found, further down.
    assert!(options.len() > 10, "{}", options.len());
}

/// A window of `size` whose Environment had `count` values replaced.
fn repaired(folder: &Folder, count: usize, size: (f32, f32)) -> Runtime<Window> {
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = sized(folder, vec![file], size);
    overview(&mut rt);
    rt.update(move |window, _| {
        let told = (0..count).map(|n| Told {
            words: format!("\"latency\" of Route GET /r{n} was missing and is now 0"),
            full: format!("The message {n} of core"),
        });
        window.workspace.environments[0].repairs = told.collect();
    });
    settle(&mut rt);
    rt
}

fn lines(rt: &Runtime<Window>, within: &str) -> Vec<ElementInfo> {
    let elements = rt.elements().into_iter();
    let lines = elements.filter(|e| e.path.contains(within) && e.text.is_some());
    lines.collect()
}

#[test]
fn the_first_repairs_are_in_one_column_and_all_of_them_in_a_dialog() {
    let folder = Folder::new();
    for size in [(1100.0, 720.0), SMALLEST] {
        for count in [2, 3, 5, 30] {
            let mut rt = repaired(&folder, count, size);
            let told = |rt: &Runtime<Window>, within: &str| {
                let mut all = lines(rt, within);
                all.retain(|e| e.text.as_deref().is_some_and(|t| t.starts_with('"')));
                all
            };
            let all = told(&rt, "/repairs/");
            assert_eq!(all.len(), count.min(3));
            for pair in all.windows(2) {
                assert_eq!(pair[0].rect[0], pair[1].rect[0]);
                assert_eq!(pair[0].rect[2], pair[1].rect[2]);
                assert_eq!(gap(&pair[0], &pair[1]), 4.0);
            }
            let notice = keyed(&rt, "repairs").rect;
            assert_eq!(all[0].rect[2], notice[2] - 16.0, "the whole width");
            assert_eq!(all[1].help.as_deref(), Some("The message 1 of core"));
            assert!(thumb(&rt, "/repairs/").is_none());

            let button = rt.find_by_role("button", "Show all repairs").is_ok();
            assert_eq!(button, count > 3);
            if count <= 3 {
                assert!(!shown(&rt).contains(" more\""));
                continue;
            }
            let more = worded(&rt, &format!("and {} more", count - 3)).rect;
            let button = keyed(&rt, "show-repairs").rect;
            assert_eq!(more[0], all[0].rect[0]);
            assert_eq!((button[0] - more[0] - more[2]).round(), 8.0);

            tap(&mut rt, "show-repairs");
            settle(&mut rt);
            let all = told(&rt, "/listed/");
            assert_eq!(all.len(), count);
            for line in &all {
                assert_eq!(line.rect[0], all[0].rect[0]);
            }
            assert!(shown(&rt).contains(&format!("The message {} of core", count - 1)));
            assert_eq!(thumb(&rt, "listing-dialog/").is_some(), count == 30);
        }
    }
}

#[test]
fn a_long_list_in_a_dialog_is_scrolled_with_the_keyboard() {
    let folder = Folder::new();
    let mut rt = repaired(&folder, 30, SMALLEST);
    tap(&mut rt, "show-repairs");
    settle(&mut rt);
    let first = |rt: &Runtime<Window>| lines(rt, "/listed/")[0].rect;
    let title = |rt: &Runtime<Window>| {
        let all = lines(rt, "listing-dialog/").into_iter();
        let mut titles = all.filter(|e| e.text.as_deref() == Some("Values replaced on open"));
        titles.next().expect("the title").rect
    };
    let (before, above) = (first(&rt), title(&rt));
    for _ in 0..3 {
        if keyed(&rt, "listed").focused {
            break;
        }
        press(&mut rt, Key::Tab, Mods::NONE);
    }
    assert!(keyed(&rt, "listed").focused);
    press(&mut rt, Key::PageDown, Mods::NONE);
    settle(&mut rt);
    assert!(first(&rt)[1] < before[1] - 100.0);
    assert_eq!(title(&rt), above);
    press(&mut rt, Key::End, Mods::NONE);
    settle(&mut rt);
    let (end, list) = (
        worded(&rt, "The message 29").rect,
        keyed(&rt, "listed").rect,
    );
    assert!(end[1] + end[3] <= list[1] + list[3]);
    // At its end, the wheel moves nothing under the dialog either.
    let under = worded(&rt, "/hello").rect;
    rt.wheel(list[0] + 40.0, list[1] + 40.0, -5000.0);
    settle(&mut rt);
    assert_eq!(worded(&rt, "/hello").rect, under);
    assert_eq!(title(&rt), above);
}

/// That `dialog` is clear of the edges of the smallest window and of the window buttons of macOS.
fn assert_inside(rt: &Runtime<Window>, dialog: &str) {
    let [x, y, width, height] = keyed(rt, &format!("{dialog}-dialog")).rect;
    let inside = y >= 36.0 && y + height <= SMALLEST.1 - 16.0;
    assert!(inside, "{dialog}: {y} and {height} high");
    assert!(x >= 16.0 && x + width <= SMALLEST.0 - 16.0, "{dialog}");
}

/// That the scroll bar of `list` is in the padding of its `dialog`, clear of what is listed.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_bar_is_beside(rt: &Runtime<Window>, dialog: &str, list: &str) {
    let bar = thumb(rt, &format!("{dialog}-dialog/"))
        .expect("a scroll bar")
        .rect;
    let [x, _, width, _] = keyed(rt, &format!("{dialog}-dialog")).rect;
    assert!(bar[0] + bar[2] <= x + width, "{dialog}: {bar:?}");
    for e in rt.elements() {
        if !e.path.contains(&format!("/{list}/")) || e.path.contains("/scroll-bar") {
            continue;
        }
        let read = e.text.is_some() || e.role == "textbox";
        let clear = if read { 4.0 } else { 0.0 };
        let end = e.rect[0] + e.rect[2];
        assert!(end + clear <= bar[0], "{dialog}: {} {end} {bar:?}", e.path);
    }
}

/// That the whole `dialog` is in the smallest window, and only its `list` scrolls.
fn assert_fits(rt: &Runtime<Window>, dialog: &str, list: &str, button: Option<&str>) {
    let [x, y, width, height] = keyed(rt, &format!("{dialog}-dialog")).rect;
    assert_inside(rt, dialog);
    let within = format!("{dialog}-dialog/");
    assert!(thumb(rt, &within).is_some(), "{dialog}");
    assert_bar_is_beside(rt, dialog, list);
    let list = keyed(rt, list).rect;
    assert!(list[1] > y && list[1] + list[3] <= y + height, "{dialog}");
    if let Some(button) = button {
        let button = keyed(rt, button).rect;
        assert!(list[1] + list[3] <= button[1], "{dialog}");
        assert!(button[1] + button[3] <= y + height, "{dialog}");
        assert!(button[0] + button[2] <= x + width, "{dialog}");
    }
}

#[test]
fn a_dialog_with_a_long_list_keeps_its_title_and_buttons_in_the_smallest_window() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let others = (0..30).map(|n| folder.environment(&format!("{n}.json"), &environment("Other")));
    let files = std::iter::once(file).chain(others).collect();
    let mut rt = sized(&folder, files, SMALLEST);

    rt.update(|window, _| {
        let id = window.workspace.selected;
        let mut all = window.workspace.environments.iter_mut();
        let shop = all.find(|e| Some(e.id) == id).expect("selected");
        let problems = (0..20).map(|n| format!("The Template of Route /r{n} has an error"));
        shop.problems = problems.collect();
    });
    settle(&mut rt);
    tap(&mut rt, "show-problems");
    settle(&mut rt);
    assert_fits(&rt, "listing", "listed", None);
    let told = lines(&rt, "/listed/");
    assert!(told.len() >= 20);
    for line in &told {
        assert_eq!(line.rect[0], told[0].rect[0]);
    }
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);

    ui::show_route(&mut rt);
    ui::from_menu(&mut rt, "route-more", "Duplicate to Environment…");
    settle(&mut rt);
    assert_fits(&rt, "duplicate-to", "targets", Some("dialog-keep"));
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
}

#[test]
fn what_is_copied_or_added_scrolls_between_the_title_and_the_buttons() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = sized(&folder, vec![file], SMALLEST);
    let candidate = |n: usize| Candidate {
        source: format!("/mockoon/{n}.json").into(),
        file_name: format!("{n}.json"),
        name: format!("Theirs {n}"),
        uuid: n.to_string(),
        problem: None,
        disabled_routes: Vec::new(),
        collapsed_folders: Vec::new(),
        chosen: true,
    };
    let offer = Offer {
        searching: false,
        candidates: (0..30).map(candidate).collect(),
    };
    rt.update(|window, _| window.workspace.offer = Some(offer));
    settle(&mut rt);
    assert_fits(&rt, "mockoon", "candidates", Some("offer-copy"));
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);

    let paths = (0..30).map(|n| {
        let answer = json!({ "get": { "responses": { "200": { "description": "" } } } });
        (format!("/new{n}"), answer)
    });
    let paths: serde_json::Map<String, Value> = paths.collect();
    let info = json!({ "title": "More", "version": "1" });
    let from = folder.0.join("openapi.json");
    let specification = json!({ "openapi": "3.0.0", "info": info, "paths": paths });
    std::fs::write(&from, specification.to_string()).expect("written");
    let id = rt.state.workspace.selected.expect("selected");
    let action = LibraryAction::Reimport(id, from.display().to_string());
    rt.update(move |window, tx| window.dispatch(Action::Library(action), tx));
    wait(&mut rt, "the specification", |w| {
        let reimport = w.workspace.reimport.as_ref();
        reimport.is_some_and(|r| r.found.is_some())
    });
    settle(&mut rt);
    assert_fits(
        &rt,
        "openapi-reimport",
        "reimport-list",
        Some("reimport-add"),
    );
}

#[test]
fn settings_scroll_between_their_title_and_done_in_the_smallest_window() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = sized(&folder, vec![file.clone()], SMALLEST);
    rt.set_has_native_menubar(true);
    open_settings(&mut rt);
    click(&mut rt, "switch", "Admin API");
    settle(&mut rt);
    let done = keyed(&rt, "preferences-done").rect;
    assert_fits(
        &rt,
        "preferences-dialog",
        "preferences",
        Some("preferences-done"),
    );
    let list = keyed(&rt, "preferences").rect;
    rt.wheel(list[0] + 40.0, list[1] + 40.0, -5000.0);
    settle(&mut rt);
    let token = control(&rt, "button", "Copy token").rect;
    assert!(token[1] + token[3] <= list[1] + list[3]);
    assert_eq!(keyed(&rt, "preferences-done").rect, done);

    // With room for all of it, nothing scrolls.
    let mut rt = sized(&folder, vec![file], (1100.0, 720.0));
    rt.set_has_native_menubar(true);
    open_settings(&mut rt);
    assert!(thumb(&rt, "preferences-dialog-dialog/").is_none());
    let [_, y, _, height] = keyed(&rt, "preferences-dialog-dialog").rect;
    assert!((y * 2.0 + height - 720.0).abs() <= 1.0, "in the middle");
}

#[test]
fn a_question_about_many_environments_stays_in_the_smallest_window() {
    let folder = Folder::new();
    let files = (0..30).map(|n| {
        let name = format!("{LONG} {n}");
        folder.environment(&format!("{n}.json"), &environment(&name))
    });
    let mut rt = sized(&folder, files.collect(), SMALLEST);
    rt.set_has_native_menubar(true);
    let notes = "- A new thing in this version\n".repeat(60);
    for install in [Install::Itself, Install::Deb, Install::Manual] {
        rt.state.workspace.update.install = Some(install);
        rt.state.workspace.update.open = true;
        rt.state.workspace.update.step = Step::Available(Release {
            version: "9.0.0".to_owned(),
            notes: Some(notes.clone()),
        });
        rt.update(|_, _| {});
        settle(&mut rt);
        assert_fits(&rt, "update", "update-notes", Some("update-close"));
    }
    for environment in &mut rt.state.workspace.environments {
        environment.server = Server::Running { port: 1 };
    }
    updating(&mut rt, Step::Ready);
    rt.state.workspace.update.open = true;
    rt.update(|_, _| {});
    settle(&mut rt);
    assert_inside(&rt, "update");
    assert!(
        worded(&rt, "These Mock Servers")
            .text
            .is_some_and(|t| t.ends_with(" and 25 more."))
    );
}

#[test]
fn a_long_path_over_a_long_list_stays_in_the_smallest_window() {
    let folder = Folder::new();
    let file = folder.environment("long.json", &long());
    let others = (0..30).map(|n| folder.environment(&format!("{n}.json"), &environment("Other")));
    let files = std::iter::once(file).chain(others).collect();
    let mut rt = sized(&folder, files, SMALLEST);
    rt.set_has_native_menubar(true);
    ui::from_menu(&mut rt, "route-more", "Duplicate to Environment…");
    settle(&mut rt);
    assert_fits(&rt, "duplicate-to", "targets", Some("dialog-keep"));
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

type Make = fn(Release) -> Step;

/// Shows `update` of Mockaw 9.0.0 with its dialog closed.
fn updating(rt: &mut Runtime<Window>, update: Make) {
    rt.state.workspace.update.install = Some(Install::Itself);
    rt.state.workspace.update.open = false;
    rt.state.workspace.update.step = update(Release {
        version: "9.0.0".to_owned(),
        notes: None,
    });
    rt.update(|_, _| {});
    settle(rt);
}

#[test]
fn a_waiting_update_has_a_button_in_place_of_the_version_and_moves_nothing_else() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = sized(&folder, vec![file], SMALLEST);
    let still = |rt: &Runtime<Window>| {
        ["foot", "running", "main", "app-settings"].map(|key| keyed(rt, key).rect)
    };
    let shows = |rt: &Runtime<Window>, key: &str| {
        let key = Some(key);
        rt.elements().iter().any(|e| e.key.as_deref() == key)
    };
    let before = still(&rt);
    let [left, top, wide, high] = keyed(&rt, "version").rect;
    assert!(!shows(&rt, "update-show"));

    let steps: [(Make, &str); 6] = [
        (Step::Available, "Update to 9.0.0"),
        (|r| Step::Downloading(r, None), "Downloading…"),
        (|r| Step::Downloading(r, Some(9)), "Downloading 9%"),
        (|r| Step::Downloading(r, Some(100)), "Downloading 100%"),
        (Step::Ready, "Restart to update"),
        (Step::Installing, "Installing…"),
    ];
    for (step, name) in steps {
        updating(&mut rt, step);
        assert_eq!(still(&rt), before, "{name}");
        let button = control(&rt, "button", name);
        let [x, y, width, height] = button.rect;
        assert!(button.help.is_some_and(|h| h.contains("Mockaw 9.0.0")));
        assert!(!shows(&rt, "version"), "{name}");
        // Its words end where the version did.
        assert_eq!(x + width - 8.0, left + wide, "{name}");
        assert_eq!(height, 24.0, "{name}");
        let middle = top + high / 2.0;
        assert!((y + height / 2.0 - middle).abs() <= 1.0, "{name}");
    }
}

#[test]
fn the_update_button_can_be_pressed_over_the_whole_height_of_its_line() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    for past in [0.5, 23.5] {
        updating(&mut rt, Step::Available);
        let [x, y, _, height] = keyed(&rt, "update-show").rect;
        assert_eq!(height, 24.0);
        rt.pointer_down(x + 10.0, y + past);
        rt.pointer_up(x + 10.0, y + past);
        settle(&mut rt);
        assert!(rt.state.workspace.update.open, "{past}");
    }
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
    let status = worded(&rt, "127.0.0.1:65535");
    assert!(status.rect[3] <= 17.0, "status: {:?}", status.rect);
    assert!(keyed(&rt, "response-label").rect[2] >= 140.0);
    assert!(keyed(&rt, "route").rect[2] >= 360.0);
    // Both lines of the address stay within the Route's column.
    let route = keyed(&rt, "route");
    for key in ["path", "route-more"] {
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
        overview(&mut rt);
        let path = found(&rt, "the path", |e| {
            let words = e.text.as_deref().unwrap_or_default();
            words.starts_with("/warehouses/") && e.path.contains("route-list")
        });
        assert!(path.help.is_some(), "no tooltip for the path");
        assert!(worded(&rt, LONG).help.is_some(), "no tooltip for the name");
        assert!(keyed(&rt, "environment-name").help.is_some() || size.0 > 900.0);
        view(&mut rt, "Routes");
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
        let environments = keys(&rt, "/environments/", &["running", "dot"]);
        assert_in_line(&environments, "Environments");
        let route = ["GET", "Responses", "200", "Body"];
        assert_in_line(&texts(&rt, "/route/", &route), "the Route");
        view(&mut rt, "Data");
        let list = ["Data Buckets", "Things"];
        assert_in_line(&texts(&rt, "setup-list", &list), "Data Buckets");
        view(&mut rt, "Callbacks");
        let list = ["Callbacks", "Notify"];
        assert_in_line(&texts(&rt, "setup-list", &list), "Callbacks");
        view(&mut rt, "Settings");
        let words = ["Name", "Host", "Path prefix"];
        assert_in_line(&texts(&rt, "/main/", &words), "Environment settings");
        overview(&mut rt);
        let mut routes = texts(&rt, "/main/", &["Shop", "GET", "POST", "CRUD"]);
        routes.extend(keys(&rt, "/routes/", &["filter"]));
        assert_in_line(&routes, "Routes");
    }
}

#[test]
fn the_settings_are_in_two_columns_with_one_left_edge_each() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        open_settings(&mut rt);
        let column = |words: &[&'static str], fields: &[&'static str]| {
            let mut all = texts(&rt, "preferences-dialog", words);
            all.extend(keys(&rt, "preferences-dialog", fields));
            assert_in_line(&all, "the settings");
            all[0].1.rect[0]
        };
        let app = column(
            &[
                "Settings",
                "Appearance",
                "Updates",
                "Files",
                "When another program changes a file",
                "Folder for new Environments",
            ],
            &["theme", "watch-trigger", "storage-folder"],
        );
        let servers = column(
            &[
                "Mock Servers",
                "Transactions kept",
                "Environment variable prefix",
            ],
            &["limit", "prefix", "proxy-verify", "admin-api"],
        );
        let field = keyed(&rt, "watch-trigger").rect;
        assert_eq!(servers - app - field[2], 32.0);
    }
}

#[test]
fn a_notice_is_inside_the_panel_with_its_words_in_line_with_the_title() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = open_files(&folder, &[&file]);
    std::fs::remove_file(&file).expect("removed");
    wait(&mut rt, "the notice", |w| named(w, "Shop").disk.is_some());
    overview(&mut rt);
    settle(&mut rt);
    let (panel, notice) = (keyed(&rt, "main").rect, keyed(&rt, "not-saved").rect);
    assert_eq!(notice[0] - panel[0], 8.0);
    assert_eq!(panel[0] + panel[2] - notice[0] - notice[2], 8.0);
    let words = worded(&rt, "The file was deleted or moved");
    let name = keyed(&rt, "environment-name");
    assert_eq!(words.rect[0], name.rect[0]);
    assert!(notice[1] >= name.rect[1] + name.rect[3]);
}

#[test]
fn a_notice_in_the_corner_is_as_far_from_both_edges_of_the_panel() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    rt.update(|window, tx| {
        window.dispatch(Action::Edit(Edit::Delete(HELLO.to_owned())), tx);
    });
    settle(&mut rt);
    let (panel, notice) = (keyed(&rt, "main").rect, keyed(&rt, "toast-region").rect);
    assert_eq!(panel[0] + panel[2] - notice[0] - notice[2], 12.0);
    assert_eq!(panel[1] + panel[3] - notice[1] - notice[3], 12.0);
}

#[test]
fn the_field_of_the_palette_stays_where_it_is_while_the_list_gets_shorter() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let cmd = Mods {
        cmd: true,
        ..Mods::NONE
    };
    press(&mut rt, Key::Command('p'), cmd);
    settle(&mut rt);
    let all = keyed(&rt, "palette-input").rect;
    type_text(&mut rt, "hello");
    settle(&mut rt);
    assert_eq!(keyed(&rt, "palette-input").rect, all);
}

/// The middle of `element`, from the top.
fn middle(element: &ElementInfo) -> f32 {
    element.rect[1] + element.rect[3] / 2.0
}

/// Fails unless all of `elements` are centred on one line and follow each other.
fn assert_on_one_line(elements: &[ElementInfo], what: &str) {
    for pair in elements.windows(2) {
        let [left, right] = pair else { continue };
        let (a, b) = (left.rect, right.rect);
        assert!(a[0] + a[2] <= b[0], "{what}: {a:?} runs into {b:?}");
        let off = (middle(left) - middle(right)).abs();
        assert!(off <= 0.5, "{what}: {a:?} and {b:?} are {off} apart");
    }
}

/// Whether `element` is an icon beside words, by its size.
fn is_icon(element: &ElementInfo) -> bool {
    element.text.is_none()
        && element.rect[2..]
            .iter()
            .all(|side| (13.9..=16.1).contains(side))
}

fn trigger(rt: &Runtime<Window>, name: &str) -> ElementInfo {
    found(rt, name, |e| {
        e.path.ends_with("/trigger") && e.accessible_name.as_deref() == Some(name)
    })
}

const TLS: &str = "TLS";
const PROXY: &str = "Proxy Mode";
const RECORDING: &str = "Recording requests as Routes";

/// The icons of what is `on` are right after the words `before` them, whole and in this order, and
/// each says what it is.
fn assert_marked(rt: &Runtime<Window>, row: &str, before: &ElementInfo, on: &[&str]) {
    let middle = |e: &ElementInfo| e.rect[1] + e.rect[3] / 2.0;
    let quiet = found(rt, "the address", |e| {
        e.path.contains(row) && matches!(e.key.as_deref(), Some("host" | "port"))
    });
    let mut end = before.rect[0] + before.rect[2] + 8.0;
    for name in [TLS, PROXY, RECORDING] {
        let is = |e: &ElementInfo| e.path.contains(row) && e.key.as_deref() == Some(name);
        let mark = rt.elements().into_iter().find(is);
        assert_eq!(mark.is_some(), on.contains(&name), "{name}");
        let Some(mark) = mark else { continue };
        assert!(is_icon(&mark), "{mark:?}");
        assert!((mark.rect[0] - end).abs() < 0.6, "{name} is not at {end}");
        assert!((middle(&mark) - middle(before)).abs() <= 1.0, "{name}");
        assert_eq!(mark.help.as_deref(), Some(name));
        // On or off is all there is to say, so the colour is that of quiet words.
        assert!(quiet.text_color.is_some());
        assert_eq!(mark.text_color, quiet.text_color, "{name}");
        end = mark.rect[0] + mark.rect[2] + 4.0;
    }
}

#[test]
fn an_environments_row_says_its_state_its_address_and_what_is_on() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    shop["hostname"] = "".into();
    shop["port"] = 3000.into();
    shop["proxyMode"] = true.into();
    shop["proxyHost"] = "http://a.test".into();
    shop["tlsOptions"] = json!({ "enabled": true });
    let shop = folder.environment("shop.json", &shop);
    let mut bank = environment("Bank");
    bank["routes"] = json!([]);
    bank["rootChildren"] = json!([]);
    let bank = folder.environment("bank.json", &bank);
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![shop.clone(), bank.clone()], size);
        click(&mut rt, "button", "Shop");
        let row = format!("{:?}", named(&rt.state, "Shop").id);
        let says = |rt: &Runtime<Window>, key: &str, words: &str| {
            let element = keyed_in(rt, &row, key);
            assert_eq!(element.text.as_deref(), Some(words));
            assert!(!element.text_cut, "{words} is cut at {size:?}");
            element
        };
        let name = says(&rt, "server-name", "Shop");
        assert_marked(&rt, &row, &name, &[TLS, PROXY]);
        let count = says(&rt, "count", "3");
        assert_eq!(count.help.as_deref(), Some("3 Routes"));
        let line = [
            says(&rt, "state", "Stopped"),
            says(&rt, "host", "localhost:3000"),
            count,
        ];
        assert_on_one_line(&line, "the row");
        assert_eq!(
            trigger(&rt, "Shop").description.as_deref(),
            Some("Stopped · localhost:3000 · 3 Routes · TLS · Proxy Mode")
        );

        view(&mut rt, "Logs");
        tap(&mut rt, "logs-actions");
        click(&mut rt, "menuitem", "Record requests as Routes");
        settle(&mut rt);
        let name = says(&rt, "server-name", "Shop");
        assert_marked(&rt, &row, &name, &[TLS, PROXY, RECORDING]);
        let said = trigger(&rt, "Shop").description.expect("a description");
        assert!(said.ends_with("· TLS · Proxy Mode · Recording requests as Routes"));
        // Bank has nothing on, and no Routes.
        let bank = trigger(&rt, "Bank").description;
        assert_eq!(bank.as_deref(), Some("Stopped · 127.0.0.1:0"));
    }
}

#[test]
fn a_long_name_and_a_long_host_are_cut_before_what_is_on() {
    let folder = Folder::new();
    let file = |number: u16| {
        let mut shop = environment("The shop of the second warehouse in the north");
        shop["hostname"] = "a-long-name.of-a-machine.in-the-warehouse.example.test".into();
        shop["port"] = (40000 + number).into();
        shop["proxyMode"] = true.into();
        shop["tlsOptions"] = json!({ "enabled": true });
        folder.environment(&format!("shop-{number}.json"), &shop)
    };
    // The last one is listed as stopped, in a single line.
    let mut rt = sized(&folder, (1..=9).map(file).collect(), SMALLEST);
    rt.update(|window, _| {
        window.workspace.columns.environments = 232.0;
        for environment in window.workspace.environments.iter_mut().take(8) {
            environment.server = Server::Running { port: 1 };
            environment.logs.recording = true;
        }
    });
    settle(&mut rt);
    let id = |at: usize| format!("{:?}", rt.state.workspace.environments[at].id);
    let (first, low) = (id(0), id(8));
    for key in ["server-name", "host"] {
        let words = keyed_in(&rt, &first, key);
        assert!(words.text_cut && words.help.is_some(), "{key}");
    }
    assert!(!keyed_in(&rt, &first, "count").text_cut);
    let port = keyed_in(&rt, &low, "port");
    assert!(!port.text_cut && port.text.as_deref() == Some("40009"));
    let name = keyed_in(&rt, &first, "server-name");
    for (row, before, on) in [
        (&first, name, &[TLS, PROXY, RECORDING][..]),
        (&low, port, &[TLS, PROXY]),
    ] {
        assert_marked(&rt, row, &before, on);
        let last = keyed_in(&rt, row, on[on.len() - 1]);
        // The button of the menu lies over the end of a single line, but that of Start never does.
        let button = if row == &low { "run" } else { "buttons" };
        assert!(last.rect[0] + last.rect[2] <= keyed_in(&rt, row, button).rect[0]);
    }
}

/// The button of the menu shows on a ground in the colour of its `row`, and ends before Start.
fn assert_covers(rt: &Runtime<Window>, row: &str) {
    let [late, trigger, run] = ["late", "trigger", "run"].map(|key| keyed_in(rt, row, key));
    assert!(late.opacity > 0.99);
    let fills = late.effective_fill.zip(trigger.effective_fill);
    let same = |(a, b): (Color, Color)| {
        let apart = [a.r - b.r, a.g - b.g, a.b - b.b];
        apart.iter().all(|apart| apart.abs() < 1e-4)
    };
    assert!(fills.is_some_and(same), "{fills:?}");
    assert!(late.rect[0] + late.rect[2] <= run.rect[0]);
}

#[test]
fn the_menu_of_a_stopped_row_lies_over_its_end_and_moves_nothing() {
    let folder = Folder::new();
    let mut files = many(&folder, 9);
    let mut warehouse = environment("Warehouse");
    warehouse["port"] = 3040.into();
    warehouse["proxyMode"] = true.into();
    warehouse["tlsOptions"] = json!({ "enabled": true });
    files.push(folder.environment("warehouse.json", &warehouse));
    warehouse["name"] = "The warehouse in the north".into();
    files.push(folder.environment("north.json", &warehouse));
    let mut rt = sized(&folder, files, (1100.0, 900.0));
    let id = |rt: &Runtime<Window>, name: &str| format!("{:?}", named(&rt.state, name).id);
    let (short, long) = (id(&rt, "Warehouse"), id(&rt, "The warehouse in the north"));
    let words = |rt: &Runtime<Window>, row: &str| {
        ["server-name", "port", TLS, PROXY, "run"].map(|key| {
            let element = keyed_in(rt, row, key);
            (element.rect, element.text_cut)
        })
    };
    let end = |e: &ElementInfo| e.rect[0] + e.rect[2];
    let menu = |rt: &Runtime<Window>, row: &str| keyed_in(rt, row, &format!("actions-{row}"));

    // All the room up to Start is for the words.
    assert!(!keyed_in(&rt, &short, "server-name").text_cut);
    let name = keyed_in(&rt, &long, "server-name");
    assert!(name.text_cut);
    let whole = "The warehouse in the north · TLS · Proxy Mode";
    assert_eq!(name.help.as_deref(), Some(whole));
    let (last, run) = (keyed_in(&rt, &long, PROXY), keyed_in(&rt, &long, "run"));
    assert!(
        (run.rect[0] - end(&last) - 8.0).abs() < 1.0,
        "{last:?} {run:?}"
    );

    for row in [&short, &long] {
        let before = words(&rt, row);
        assert!(keyed_in(&rt, row, "late").opacity < 0.01);
        let [x, y, _, height] = keyed_in(&rt, row, "trigger").rect;
        rt.pointer_move(x + 40.0, y + height / 2.0);
        settle(&mut rt);
        assert_covers(&rt, row);
        assert_eq!(words(&rt, row), before);
        rt.pointer_move(700.0, 500.0);
        settle(&mut rt);
        assert!(keyed_in(&rt, row, "late").opacity < 0.01);
    }
    // The keyboard brings it too, and it stays while its menu is open.
    let (scope, before) = (short.clone(), words(&rt, &short));
    rt.update(move |_, tx| tx.focus_when_shown_in_and_reveal(scope, "trigger", true));
    settle(&mut rt);
    assert_covers(&rt, &short);
    click(&mut rt, "button", "Actions for The warehouse in the north");
    settle(&mut rt);
    assert_covers(&rt, &long);
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    assert_eq!(words(&rt, &short), before);

    // The selected one always shows it, beside its words.
    click(&mut rt, "button", "Warehouse");
    rt.pointer_move(700.0, 500.0);
    settle(&mut rt);
    let (last, menu) = (keyed_in(&rt, &short, PROXY), menu(&rt, &short));
    assert!(menu.opacity > 0.99 && end(&last) <= menu.rect[0]);
}

#[test]
fn the_mark_of_recording_fades_in_its_place_and_moves_nothing() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    shop["tlsOptions"] = json!({ "enabled": true });
    let file = folder.environment("shop.json", &shop);
    let mut rt = sized(&folder, vec![file], SMALLEST);
    settle(&mut rt);
    let still = |rt: &Runtime<Window>| {
        ["server-name", TLS].map(|key| keyed_in(rt, "environment-list", key).rect)
    };
    let before = still(&rt);
    for on in [true, false] {
        rt.update(move |window, tx| {
            tx.animated();
            window.workspace.environments[0].logs.recording = on;
        });
        let mut seen = Vec::new();
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
            assert_eq!(still(&rt), before);
            let mark = rt.elements().into_iter().find(|e| {
                e.path.contains("environment-list") && e.key.as_deref() == Some(RECORDING)
            });
            seen.push(mark.map_or(0.0, |e| e.opacity));
        }
        let partly = seen.iter().any(|opacity| (0.05..0.95).contains(opacity));
        assert!(partly, "recording: {on}, {seen:?}");
        let last = seen.last().copied().unwrap_or_default();
        assert!(if on { last > 0.95 } else { last < 0.05 }, "{seen:?}");
    }
}

#[test]
fn the_button_of_a_row_starts_and_stops_and_keeps_the_focus() {
    let folder = Folder::new();
    let shop = folder.environment("shop.json", &environment("Shop"));
    let bank = folder.environment("bank.json", &environment("Bank"));
    let mut rt = open_files(&folder, &[&shop, &bank]);
    click(&mut rt, "button", "Shop");
    let row = format!("{:?}", named(&rt.state, "Bank").id);
    let focused = |rt: &Runtime<Window>| keyed_in(rt, &row, "run").focused;

    click(&mut rt, "button", "Start Bank");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Bank").server, Server::Running { .. })
    });
    // What was shown stays.
    assert_eq!(
        rt.state.workspace.selected,
        Some(named(&rt.state, "Shop").id)
    );
    assert_eq!(
        keyed(&rt, "running").text.as_deref(),
        Some("1 of 2 running")
    );
    let key = keyed_in(&rt, &row, "run").path;
    rt.update(move |_, tx| tx.focus(key, true));
    step(&mut rt);
    let environment = named(&rt.state, "Bank").id;
    rt.update(move |window, _| {
        let environments = &mut window.workspace.environments;
        for entry in environments.iter_mut().filter(|e| e.id == environment) {
            entry.needs_restart = true;
        }
    });
    settle(&mut rt);
    click(&mut rt, "button", "Restart Bank");
    wait(&mut rt, "the restart", |w| {
        let bank = named(w, "Bank");
        matches!(bank.server, Server::Running { .. }) && !bank.needs_restart
    });
    assert!(focused(&rt));
    press(&mut rt, Key::Enter, Mods::NONE);
    wait(&mut rt, "the stop", |w| {
        named(w, "Bank").server == Server::Stopped
    });
    assert!(focused(&rt));
    control(&rt, "button", "Start Bank");
}

#[test]
fn a_row_shows_that_a_slow_start_or_stop_works_and_does_not_move() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    settle(&mut rt);
    let places = |rt: &Runtime<Window>| {
        ["trigger", "server-name", "state", "run", "count"]
            .map(|key| keyed_in(rt, "environment-list", key).rect)
            .map(|[x, y, _, height]| [x, y, height])
    };
    let before = places(&rt);
    for (server, doing) in [
        (Server::Starting, "Starting Shop"),
        (Server::Stopping, "Stopping Shop"),
    ] {
        rt.update(|window: &mut Window, _| {
            window.workspace.environments[0].server = Server::Stopped;
        });
        settle(&mut rt);
        let still = keyed_in(&rt, "environment-list", "dot").effective_fill;
        rt.update(move |window: &mut Window, tx| {
            tx.animated();
            window.workspace.environments[0].server = server;
        });
        let spinner = |rt: &Runtime<Window>| keyed_in(rt, "/run/", "working").opacity;
        for frame in 0..60 {
            rt.frame(1.0 / 60.0);
            assert_eq!(places(&rt), before, "{doing} in frame {frame}");
            let dot = keyed_in(&rt, "environment-list", "dot").effective_fill;
            assert_ne!(dot, still, "the dot changes at once");
            if frame == 20 {
                assert!(spinner(&rt) < 0.05, "{doing}: {}", spinner(&rt));
            }
        }
        assert!(spinner(&rt) > 0.9, "{doing}: {}", spinner(&rt));
        let button = control(&rt, "button", doing);
        assert!(button.busy && button.disabled);
    }
}

#[test]
fn one_button_starts_restarts_or_stops_all() {
    let folder = Folder::new();
    let shop = folder.environment("shop.json", &environment("Shop"));
    let bank = folder.environment("bank.json", &environment("Bank"));
    let mut rt = open_files(&folder, &[&shop, &bank]);
    let all = |rt: &Runtime<Window>| keyed(rt, "all").accessible_name;
    let every = |is: fn(&Server) -> bool| {
        move |w: &Window| w.workspace.environments.iter().all(|e| is(&e.server))
    };
    assert_eq!(all(&rt).as_deref(), Some("Start all"));
    click(&mut rt, "button", "Start all");
    wait(
        &mut rt,
        "the start",
        every(|s| matches!(s, Server::Running { .. })),
    );
    assert_eq!(all(&rt).as_deref(), Some("Stop all"));
    rt.update(|window, _| window.workspace.environments[0].needs_restart = true);
    step(&mut rt);
    assert_eq!(all(&rt).as_deref(), Some("Restart all"));
    rt.update(|window, _| window.workspace.environments[0].needs_restart = false);
    step(&mut rt);
    click(&mut rt, "button", "Stop all");
    wait(&mut rt, "the stop", every(|s| *s == Server::Stopped));
    assert_eq!(all(&rt).as_deref(), Some("Start all"));
}

/// The names in the sidebar from top to bottom.
fn listed(rt: &Runtime<Window>) -> Vec<String> {
    let names = rt.elements().into_iter().filter(|e| {
        e.path.contains("environment-list") && e.key.as_deref() == Some("server-name") && !e.exiting
    });
    names.filter_map(|e| e.text).collect()
}

fn shops(numbers: &[u8]) -> Vec<String> {
    let name = |number| format!("Shop {number}");
    numbers.iter().map(name).collect()
}

/// Files of `count` Environments on the ports from 4001.
fn many(folder: &Folder, count: u16) -> Vec<PathBuf> {
    let file = |number: u16| {
        let mut file = environment(&format!("Shop {number}"));
        file["port"] = (4000 + number).into();
        folder.environment(&format!("shop-{number}.json"), &file)
    };
    (1..=count).map(file).collect()
}

/// A window with nine Environments, of which the third and the eighth run and the sixth failed.
fn nine(folder: &Folder) -> Runtime<Window> {
    let mut rt = sized(folder, many(folder, 9), (1100.0, 900.0));
    rt.update(|window, _| {
        for (at, server) in [
            (2, Server::Running { port: 4003 }),
            (5, Server::Failed("Busy".to_owned())),
            (7, Server::Running { port: 4008 }),
        ] {
            window.workspace.environments[at].server = server;
        }
    });
    settle(&mut rt);
    rt
}

#[test]
fn up_to_eight_environments_are_in_their_own_order_without_a_field_to_find_one() {
    let folder = Folder::new();
    let rt = sized(&folder, many(&folder, 8), (1100.0, 900.0));
    assert_eq!(listed(&rt), shops(&[1, 2, 3, 4, 5, 6, 7, 8]));
    for key in ["find", "stopped"] {
        let key = Some(key);
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != key));
    }
}

#[test]
fn of_many_environments_the_stopped_ones_are_last_in_one_line_each() {
    let folder = Folder::new();
    let mut rt = nine(&folder);
    assert_eq!(listed(&rt), shops(&[3, 6, 8, 1, 2, 4, 5, 7, 9]));
    let (last, first) = (trigger(&rt, "Shop 8"), trigger(&rt, "Shop 1"));
    let title = keyed(&rt, "stopped");
    assert!(gap(&last, &title) >= 0.0 && gap(&title, &first) >= 0.0);
    assert_eq!(first.rect[3], 28.0);
    let row = format!("{:?}", named(&rt.state, "Shop 1").id);
    assert_eq!(keyed_in(&rt, &row, "port").text.as_deref(), Some("4001"));

    // Each moves to the place of the next one in its group, past those between them in the file.
    for (name, choice, order) in [
        ("Shop 3", "Move down", [6, 3, 8, 1, 2, 4, 5, 7, 9]),
        ("Shop 5", "Move up", [6, 3, 8, 1, 2, 5, 4, 7, 9]),
    ] {
        click(&mut rt, "button", &format!("Actions for {name}"));
        click(&mut rt, "menuitem", choice);
        assert_eq!(listed(&rt), shops(&order), "{name}");
    }
    click(&mut rt, "button", "Actions for Shop 1");
    let up = control(&rt, "menuitem", "Move up");
    assert!(up.disabled, "the first of the stopped ones");
}

/// A window with nine Environments that can all run.
fn nine_stopped(folder: &Folder) -> Runtime<Window> {
    let file = |number| {
        let name = format!("Shop {number}");
        folder.environment(&format!("shop-{number}.json"), &environment(&name))
    };
    sized(folder, (1..=9).map(file).collect(), (1100.0, 900.0))
}

/// Waits until the fourth of them runs or is stopped, and none of the others has changed.
fn wait_for_fourth(rt: &mut Runtime<Window>, runs: bool) {
    wait(rt, "the fourth Mock Server", |w| {
        match named(w, "Shop 4").server {
            Server::Running { .. } => runs,
            Server::Stopped => !runs,
            _ => false,
        }
    });
    let mut all = rt.state.workspace.environments.iter();
    assert!(all.all(|e| e.name() == "Shop 4" || e.server == Server::Stopped));
}

const ALL_STOPPED: [u8; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
const FOURTH_RUNS: [u8; 9] = [4, 1, 2, 3, 5, 6, 7, 8, 9];

#[test]
fn a_second_press_at_the_same_place_is_for_the_same_server() {
    let folder = Folder::new();
    let mut rt = nine_stopped(&folder);
    let row = format!("{:?}", named(&rt.state, "Shop 4").id);
    for (runs, order, after) in [
        (true, ALL_STOPPED, FOURTH_RUNS),
        (false, FOURTH_RUNS, ALL_STOPPED),
    ] {
        let [x, y, width, height] = keyed_in(&rt, &row, "run").rect;
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        for now in [runs, !runs, runs] {
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            wait_for_fourth(&mut rt, now);
            assert_eq!(listed(&rt), shops(&order));
        }
        if runs {
            // Its group does not say it, so the row does.
            let state = keyed_in(&rt, &row, "port").text;
            assert_eq!(state.as_deref(), Some("Running"));
        }
        rt.pointer_move(700.0, 500.0);
        settle(&mut rt);
        assert_eq!(listed(&rt), shops(&after));
    }
}

#[test]
fn a_row_stays_in_its_group_while_the_keyboard_is_used_in_the_list() {
    let folder = Folder::new();
    let mut rt = nine_stopped(&folder);
    let row = format!("{:?}", named(&rt.state, "Shop 4").id);
    click(&mut rt, "button", "Start Shop 4");
    wait_for_fourth(&mut rt, true);
    rt.pointer_move(700.0, 500.0);
    settle(&mut rt);
    assert_eq!(listed(&rt), shops(&FOURTH_RUNS));
    // The focus is still where the click left it.
    for runs in [false, true, false] {
        press(&mut rt, Key::Enter, Mods::NONE);
        wait_for_fourth(&mut rt, runs);
        assert_eq!(listed(&rt), shops(&FOURTH_RUNS));
        assert!(keyed_in(&rt, &row, "run").focused);
    }
    tap(&mut rt, "find");
    settle(&mut rt);
    assert_eq!(listed(&rt), shops(&ALL_STOPPED));

    // Also when it is started from elsewhere.
    for _ in 0..3 {
        press(&mut rt, Key::Tab, Mods::NONE);
    }
    let focused = rt.elements().into_iter().find(|e| e.focused);
    assert!(focused.is_some_and(|e| e.path.contains("environment-list")));
    rt.update(|window, _| window.workspace.environments[3].server = Server::Starting);
    settle(&mut rt);
    assert_eq!(listed(&rt), shops(&ALL_STOPPED));
}

/// Puts the focus on `key` in `within` as the keyboard does. Its row then has a whole ring with round corners:
/// nothing is drawn on it later and the edge of the list does not cut it.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_ringed(rt: &mut Runtime<Window>, within: &str, key: &str, when: &str) {
    const WIDTH: f32 = 2.0;
    let (scope, target) = (within.to_owned(), key.to_owned());
    rt.update(move |_, tx| tx.focus_when_shown_in_and_reveal(scope, target, true));
    settle(rt);
    let row = keyed_in(rt, within, key);
    assert!(row.focused, "{key} {when}");
    let nodes = rt.spatial_nodes();
    // Where each thing is drawn, and where it is cut, from the first to the last.
    let drawn = rt.instances.iter().map(|i| {
        let node = (i.spatial_id() != 0).then(|| nodes.get(usize::from(i.spatial_id())));
        let node = node.flatten();
        let [dx, dy] = node.map_or([0.0, 0.0], |n| n.offset);
        let [x, y, w, h] = i.rect;
        let own = [
            i.clip[0] + dx,
            i.clip[1] + dy,
            i.clip[2] + dx,
            i.clip[3] + dy,
        ];
        let outer = node.map_or(own, |n| n.clip);
        let cut = [
            own[0].max(outer[0]),
            own[1].max(outer[1]),
            own[2].min(outer[2]),
            own[3].min(outer[3]),
        ];
        (i, [x + dx, y + dy, x + dx + w, y + dy + h], cut)
    });
    let drawn: Vec<_> = drawn.collect();
    let [x, y, w, h] = row.rect;
    let edge = [x, y, x + w, y + h];
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.5);
    let last = drawn.iter().rposition(|(i, at, _)| {
        near(*at, edge) && (i.params[0] - WIDTH).abs() < 0.1 && i.border[3] > 0.9
    });
    let last = last.expect(when);
    let (ring, _, cut) = drawn[last];
    assert!(near(ring.radii, [6.0; 4]), "{key} {when}: {:?}", ring.radii);
    let whole = cut[0] <= x && cut[1] <= y && cut[2] >= x + w && cut[3] >= y + h;
    assert!(whole, "{key} {when}: {edge:?} is cut at {cut:?}");
    for (i, at, _) in &drawn[last + 1..] {
        let inside = at[0] >= x + WIDTH
            && at[1] >= y + WIDTH
            && at[2] <= x + w - WIDTH
            && at[3] <= y + h - WIDTH;
        let apart = at[0] >= x + w || at[1] >= y + h || at[2] <= x || at[3] <= y;
        let seen = i.fill[3] > 0.01;
        assert!(inside || apart || !seen, "{key} {when}: {at:?} is on it");
    }
}

#[test]
fn the_ring_of_a_row_in_the_sidebar_is_whole_and_clear_of_the_faded_edge() {
    const FADE: f32 = 24.0;
    let folder = Folder::new();
    let mut rt = sized(&folder, many(&folder, 16), SMALLEST);
    rt.update(|window, _| {
        for environment in window.workspace.environments.iter_mut().take(7) {
            environment.server = Server::Running { port: 1 };
        }
    });
    settle(&mut rt);
    let environments = rt.state.workspace.environments.iter();
    let rows: Vec<String> = environments.map(|e| format!("{:?}", e.id)).collect();
    let (first, last) = (&rows[0], &rows[15]);
    for row in rows.iter().chain(rows.iter().rev()) {
        // The first one is selected.
        rt.pointer_move(700.0, 500.0);
        assert_ringed(&mut rt, row, "trigger", "in the sidebar");
        let [x, y, _, height] = keyed_in(&rt, row, "trigger").rect;
        let shown = keyed(&rt, "environment-list").rect;
        assert!(row == first || y >= shown[1] + FADE, "{row} at {y}");
        assert!(
            row == last || y + height <= shown[1] + shown[3] - FADE,
            "{row} at {y}"
        );
        rt.pointer_move(x + 20.0, y + 10.0);
        assert_ringed(&mut rt, row, "trigger", "in the sidebar, hovered");
    }
}

#[test]
fn the_scroll_bar_of_the_sidebar_and_the_divider_beside_it_can_both_be_dragged() {
    let folder = Folder::new();
    let mut rt = sized(&folder, many(&folder, 16), SMALLEST);
    let first = |rt: &Runtime<Window>| trigger(rt, "Shop 1").rect;
    let drag = |rt: &mut Runtime<Window>, from: [f32; 2], to: [f32; 2]| {
        rt.pointer_move(from[0], from[1]);
        rt.pointer_down(from[0], from[1]);
        step(rt);
        rt.pointer_move(to[0], to[1]);
        step(rt);
        rt.pointer_up(to[0], to[1]);
        settle(rt);
    };
    let before = first(&rt);
    let end = before[0] + before[2];
    let top = keyed(&rt, "environment-list").rect[1];
    drag(&mut rt, [end + 4.0, top + 20.0], [end + 4.0, top + 90.0]);
    let after = first(&rt);
    assert!(after[1] < before[1] - 20.0, "{before:?} {after:?}");
    assert_eq!(after[2], before[2]);
    let add = keyed(&rt, "import-environment").rect;
    let [x, y] = [add[0] + add[2] + 4.0, add[1] + 10.0];
    drag(&mut rt, [x, y], [x + 40.0, y]);
    assert!(first(&rt)[2] > before[2] + 20.0, "{:?}", first(&rt));
}

#[test]
fn many_environments_are_found_by_name_and_port() {
    let folder = Folder::new();
    let mut rt = nine(&folder);
    tap(&mut rt, "find");
    for (words, left) in [
        ("shop 4", &[4][..]),
        ("4008", &[8]),
        ("400", &[3, 6, 8, 1, 2, 4, 5, 7, 9]),
    ] {
        type_text(&mut rt, words);
        assert_eq!(listed(&rt), shops(left), "{words}");
        // Escape empties the field and stays in it.
        press(&mut rt, Key::Escape, Mods::NONE);
        assert_eq!(listed(&rt).len(), 9);
    }
    type_text(&mut rt, "bank");
    assert!(shown(&rt).contains("No Mock Server matches."));
}

#[test]
fn a_file_that_cannot_be_opened_says_why_in_one_line_and_can_be_tried_again() {
    let folder = Folder::new();
    let shop = folder.environment("shop.json", &environment("Shop"));
    let broken = folder.0.join("broken.json");
    std::fs::write(&broken, "{ \"name\" \"Bank\" }").expect("written");
    let mut rt = sized(&folder, vec![shop, broken], (1100.0, 720.0));
    let row = trigger(&rt, "broken.json");
    let failure = keyed(&rt, "failure");
    assert!(failure.rect[3] <= 17.0 && failure.text_cut, "{failure:?}");
    let whole = failure.help.expect("the whole reason");
    assert!(row.description.is_some_and(|said| said.contains(&whole)));

    folder.environment("broken.json", &environment("Bank"));
    click(&mut rt, "button", "Try again to open broken.json");
    wait(&mut rt, "the second try", |w| {
        let mut entries = w.workspace.environments.iter();
        entries.all(|e| e.document().is_some())
    });
    trigger(&rt, "Bank");
}

#[test]
fn a_row_says_why_its_server_did_not_start_in_the_words_of_the_notice() {
    let folder = Folder::new();
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = taken.local_addr().expect("an address").port();
    let mut shop = environment("Shop");
    shop["port"] = port.into();
    let file = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&file]);
    let quiet = |e: &ElementInfo| e.key.as_deref() != Some("failure");
    assert!(rt.elements().iter().all(quiet));
    overview(&mut rt);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "the failure", |w| {
        matches!(named(w, "Shop").server, Server::Failed(_))
    });
    settle(&mut rt);
    let reason = format!("Port {port} is already in use.");
    assert_eq!(keyed(&rt, "failure").text.as_deref(), Some(&*reason));
    let notice = found(&rt, "the reason in the notice", |e| {
        e.path.contains("start-failed") && e.text.as_deref() == Some(&*reason)
    });
    assert!(notice.rect[3] > 0.0);
    let state = keyed_in(&rt, "environment-list", "state");
    assert_eq!(state.text.as_deref(), Some("Did not start"));

    // A file that changed meanwhile is worse: edits are not saved. Both can be read.
    std::fs::remove_file(&file).expect("removed");
    wait(&mut rt, "the notice", |w| named(w, "Shop").disk.is_some());
    settle(&mut rt);
    let unsaved = "Not saved: the file was deleted or moved.";
    let failure = keyed(&rt, "failure");
    assert_eq!(failure.text.as_deref(), Some(unsaved));
    let said = trigger(&rt, "Shop").description.expect("a description");
    assert!(said.contains(unsaved) && said.contains(&reason), "{said}");
}

#[test]
fn a_long_reason_is_one_line_in_the_row_and_can_be_read_whole() {
    const REASON: &str = "Cannot read the certificate file\n/srv/warehouse/secrets/staging/europe/\
                          certificate-of-the-second-quarter.pem: No such file or directory";
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        let mut fail = |reason: &str| {
            rt.state.workspace.environments[0].server = Server::Failed(reason.to_owned());
            rt.update(|_, _| {});
            settle(&mut rt);
            let row = format!("{:?}", named(&rt.state, "Shop").id);
            let row = keyed(&rt, &row);
            (row, trigger(&rt, "Shop"), keyed(&rt, "failure"))
        };
        let (short, ..) = fail("Busy");
        let (row, trigger, failure) = fail(REASON);
        assert_eq!(row.rect[3], short.rect[3], "the row grows at {size:?}");
        assert!(failure.text_cut && failure.rect[3] <= 17.0, "{failure:?}");
        assert!(
            failure.rect[0] >= row.rect[0]
                && failure.rect[0] + failure.rect[2] <= row.rect[0] + row.rect[2],
            "{:?} is out of {:?}",
            failure.rect,
            row.rect
        );
        let whole = format!("{REASON}.");
        assert_eq!(failure.help.as_deref(), Some(&*whole));
        for said in [row.accessible_name, trigger.description] {
            assert!(
                said.as_deref().is_some_and(|s| s.contains(&whole)),
                "{said:?}"
            );
        }
    }
}

#[test]
fn a_routes_row_says_how_it_picks_a_response() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    let modes = [
        ("RANDOM", "Random"),
        ("SEQUENTIAL", "Sequential"),
        ("DISABLE_RULES", "Rules off"),
        ("FALLBACK", "Fallback"),
    ];
    let routes: Vec<Value> = modes
        .iter()
        .enumerate()
        .map(|(number, (mode, _))| {
            json!({
                "uuid": format!("77777777-7777-4777-8777-77777777777{number}"),
                "type": "http", "method": "get", "endpoint": mode.to_lowercase(),
                "responseMode": mode, "responses": [{ "default": true }],
            })
        })
        .collect();
    shop["rootChildren"] = routes
        .iter()
        .map(|route| json!({ "type": "route", "uuid": route["uuid"] }))
        .collect();
    shop["routes"] = routes.into();
    let file = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&file]);
    overview(&mut rt);
    settle(&mut rt);
    let mut column = Vec::new();
    for (mode, said) in modes {
        let in_list = |words: &str| {
            found(&rt, words, |e| {
                e.path.contains("route-list") && e.text.as_deref() == Some(words)
            })
        };
        let path = in_list(&format!("/{}", mode.to_lowercase()));
        let last = in_list(said);
        column.push(last.rect[0]);
        assert_on_one_line(&[path, last], mode);
        let name = format!("GET /{}", mode.to_lowercase());
        let row = control(&rt, "treeitem", &name);
        assert_eq!(row.description.as_deref(), Some(said));
    }
    assert!(column.iter().all(|x| (x - column[0]).abs() < 0.01));
}

/// The warning of the Route `uuid` is right after its path and inside its row, and no button and
/// no fade lies on it. Gives whether there are buttons now.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_warned(rt: &Runtime<Window>, uuid: &str, when: &str) -> bool {
    let item = format!("route-list-item-{uuid}");
    let row = keyed(rt, &item);
    let warning = keyed_in(rt, &item, "duplicate");
    let why = "Duplicate of an earlier Route";
    assert_eq!(warning.help.as_deref(), Some(why), "{when}");
    let said = row.description.expect("a description");
    assert!(said.contains(why), "{when}: {said}");
    let path = found(rt, "the path", |e| {
        e.path.contains(&item) && e.text.as_deref().is_some_and(|t| t.starts_with('/'))
    });
    let [left, _, width, _] = warning.rect;
    let after = left - path.rect[0] - path.rect[2];
    assert!((after - 4.0).abs() < 0.5, "{when}: {after} after the path");
    assert!(path.rect[2] > 20.0, "{when}: {:?}", path.rect);
    let late = keyed_in(rt, &item, &format!("late-{uuid}"));
    let parts = rt.elements().into_iter();
    let from = parts.filter(|e| e.path.starts_with(&late.path));
    let from = from.map(|e| e.rect[0]).fold(f32::INFINITY, f32::min);
    assert!(left + width <= from, "{when}: {left} is under {from}");
    late.opacity > 0.9
}

/// Checks the warning of the Route `uuid` at rest, under the pointer, with the focus and, in the
/// narrow list, while it is shown.
fn assert_always_warned(rt: &mut Runtime<Window>, uuid: &str, narrow: bool) {
    let item = format!("route-list-item-{uuid}");
    let what = |state: &str| format!("{uuid} {state}, narrow: {narrow}");
    rt.pointer_move(1.0, 1.0);
    settle(rt);
    assert!(!assert_warned(rt, uuid, &what("at rest")));
    let [x, y, _, height] = keyed(rt, &item).rect;
    rt.pointer_move(x + 20.0, y + height / 2.0);
    settle(rt);
    assert!(assert_warned(rt, uuid, &what("hovered")));
    rt.pointer_move(1.0, 1.0);
    settle(rt);
    rt.update(move |_, tx| tx.focus(item, true));
    settle(rt);
    assert!(assert_warned(rt, uuid, &what("focused")));
    if narrow {
        let select = Action::SelectRoute(uuid.to_owned());
        rt.update(move |window, tx| window.dispatch(select, tx));
        settle(rt);
        assert!(assert_warned(rt, uuid, &what("selected")));
    }
}

#[test]
fn the_ring_of_a_focused_row_is_whole_in_every_list() {
    let folder = Folder::new();
    let mut shop = with_rules();
    // It would be in Logs as well.
    shop["routes"][0]["responses"][0]["callbacks"] = json!([]);
    let shop = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&shop]);
    let listening = started(&mut rt);
    get(listening, "/hello").expect("an answer");
    get(listening, "/nope").expect("an answer");
    let item = |uuid: &str| format!("route-list-item-{uuid}");
    for uuid in [HELLO, OTHER] {
        rt.pointer_move(1.0, 1.0);
        assert_ringed(&mut rt, "main", &item(uuid), "in the overview");
        let [x, y, _, _] = keyed(&rt, &item(uuid)).rect;
        rt.pointer_move(x + 20.0, y + 10.0);
        assert_ringed(&mut rt, "main", &item(uuid), "in the overview, hovered");
    }
    view(&mut rt, "Routes");
    // One of them is the one that is shown.
    for uuid in [HELLO, OTHER] {
        assert_ringed(&mut rt, "main", &item(uuid), "beside a Route");
    }
    let rows = rt.elements().into_iter().filter(|e| e.role == "option");
    let rows: Vec<_> = rows.filter_map(|e| e.key).collect();
    assert_eq!(rows.len(), 3);
    // The one that is sent if no Rules match is last, and is the one that is shown.
    for row in rows {
        rt.pointer_move(1.0, 1.0);
        assert_ringed(&mut rt, "main", &row, "in the Responses");
        let [x, y, _, _] = keyed(&rt, &row).rect;
        rt.pointer_move(x + 20.0, y + 10.0);
        assert_ringed(&mut rt, "main", &row, "in the Responses, hovered");
    }
    assert_ringed(&mut rt, "environment-list", "trigger", "in the sidebar");
    view(&mut rt, "Data");
    // The second is the one that is shown.
    for name in ["Headers", "Things"] {
        let row = control(&rt, "listitem", name).key.expect("a key");
        assert_ringed(&mut rt, "main", &row, "in Setup");
    }
    view(&mut rt, "Logs");
    wait(&mut rt, "the requests", |w| {
        let shown = w.workspace.selected_environment();
        shown.is_some_and(|e| e.logs.rows.len() == 2)
    });
    settle(&mut rt);
    let rows = rt.elements().into_iter().filter(|e| e.role == "option");
    let rows: Vec<_> = rows.filter_map(|e| e.key).collect();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_ringed(&mut rt, "main", &row, "in Logs");
    }
}

#[test]
fn nothing_covers_the_warning_that_a_route_is_a_duplicate() {
    let folder = Folder::new();
    let long = "a/path/that/is/much/longer/than/any/list/of/routes/is/wide".repeat(4);
    let mut shop = environment("Shop");
    let route = |number: usize, path: &str| {
        json!({
            "uuid": ROWS[number], "type": "http", "method": "get", "endpoint": path,
            "documentation": "What it is for", "responses": [{ "default": true }],
        })
    };
    shop["routes"] = json!([
        route(0, "short"),
        route(1, "short"),
        route(2, &long),
        route(3, &long)
    ]);
    let order = ROWS[..4].iter();
    shop["rootChildren"] = order
        .map(|uuid| json!({ "type": "route", "uuid": uuid }))
        .collect();
    let file = folder.environment("shop.json", &shop);
    let off = json!({ file.to_string_lossy(): [ROWS[3]] });
    let list = json!({ "environments": [file], "disabledRoutes": off });
    std::fs::write(folder.0.join("environments.json"), list.to_string()).expect("written");

    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, Vec::new(), size);
        overview(&mut rt);
        settle(&mut rt);
        for uuid in [ROWS[1], ROWS[3]] {
            assert_always_warned(&mut rt, uuid, false);
            let about = found(&rt, "the documentation", |e| {
                e.path.contains(uuid) && e.text.as_deref() == Some("What it is for")
            });
            assert!(about.rect[2] > 50.0, "{:?}", about.rect);
        }
        // The smallest window has no room for the list beside a Route.
        if size != SMALLEST {
            ui::show_route(&mut rt);
            for uuid in [ROWS[1], ROWS[3]] {
                assert_always_warned(&mut rt, uuid, true);
            }
        }
    }
}

const ROWS: [&str; 5] = [
    "77777777-7777-4777-8777-777777777770",
    "77777777-7777-4777-8777-777777777771",
    "77777777-7777-4777-8777-777777777772",
    "77777777-7777-4777-8777-777777777773",
    "77777777-7777-4777-8777-777777777774",
];

/// An Environment with [`ROWS`], all disabled but the last.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn with_disabled_routes(folder: &Folder) {
    let route = |n: usize, path: &str| {
        json!({
            "uuid": ROWS[n], "type": "http", "method": "get", "endpoint": path,
            "responses": [{ "default": true }],
        })
    };
    let mut random = route(1, "random");
    random["responseMode"] = "RANDOM".into();
    random["documentation"] = "Words".into();
    let mut two = route(2, "two");
    two["responses"] = json!([{ "default": true }, {}]);
    let mut shop = environment("Shop");
    shop["routes"] = json!([
        route(0, "plain"),
        random,
        two,
        route(3, "plain"),
        route(4, "on")
    ]);
    let order = ROWS.map(|uuid| json!({ "type": "route", "uuid": uuid }));
    shop["rootChildren"] = order.to_vec().into();
    let file = folder.environment("shop.json", &shop);
    let off = json!({ file.to_string_lossy(): ROWS[..4] });
    let list = json!({ "environments": [file], "disabledRoutes": off });
    std::fs::write(folder.0.join("environments.json"), list.to_string()).expect("written");
}

#[test]
fn a_disabled_route_says_off_in_one_column_and_keeps_its_documentation() {
    let folder = Folder::new();
    with_disabled_routes(&folder);
    let mut rt = open_files(&folder, &[]);
    for narrow in [true, false] {
        if !narrow {
            overview(&mut rt);
        }
        settle(&mut rt);
        let list = rt.elements().into_iter();
        let list = list.filter(|e| e.path.contains("route-list"));
        let off: Vec<_> = list.filter(|e| e.text.as_deref() == Some("Off")).collect();
        assert_eq!(off.len(), 4);
        assert!(
            off.iter()
                .all(|i| (i.rect[0] - off[0].rect[0]).abs() < 0.01)
        );
    }

    let said = [
        "Off",
        "Off, Random",
        "Off, 2 Responses",
        "Duplicate of an earlier Route, Off",
    ];
    for (uuid, said) in ROWS.iter().zip(said) {
        let row = keyed(&rt, &format!("route-list-item-{uuid}"));
        assert_eq!(row.description.as_deref(), Some(said));
    }
    let on = keyed(&rt, &format!("route-list-item-{}", ROWS[4]));
    assert_eq!(on.description, None);
    assert!(shown(&rt).contains("Words"));
}

/// An Environment with [`ROWS`] and a Folder: "3 Responses" after long documentation, a duplicate,
/// that as well as disabled, "Random", and nothing in the last column.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn with_last_columns(folder: &Folder) {
    let long = "What it is for, in more words than there is room for. ".repeat(6);
    let route = |n: usize, path: &str, responses: usize| {
        json!({
            "uuid": ROWS[n], "type": "http", "method": "get", "endpoint": path,
            "documentation": long, "responses": vec![json!({}); responses],
        })
    };
    let mut random = route(3, "random", 1);
    random["responseMode"] = "RANDOM".into();
    let mut shop = environment("Shop");
    shop["routes"] = json!([
        route(0, "twin", 3),
        route(1, "twin", 3),
        route(2, "twin", 1),
        random,
        route(4, "one", 1)
    ]);
    shop["folders"] = json!([{ "uuid": FOLDER, "name": "Orders", "children": [] }]);
    let order = ROWS.map(|uuid| json!({ "type": "route", "uuid": uuid }));
    let inner = json!({ "type": "folder", "uuid": FOLDER });
    shop["rootChildren"] = order.into_iter().chain([inner]).collect();
    let file = folder.environment("shop.json", &shop);
    let off = json!({ file.to_string_lossy(): [ROWS[2]] });
    let list = json!({ "environments": [file], "disabledRoutes": off });
    std::fs::write(folder.0.join("environments.json"), list.to_string()).expect("written");
}

/// Where the words and the warning of the row `uuid` are, and where its buttons start, with the
/// fade before them. Fails if those lie on the warning or on what the row says `last`.
fn assert_last_is_free(
    rt: &Runtime<Window>,
    uuid: &str,
    last: Option<&str>,
    shows: bool,
    when: &str,
) -> (Vec<[f32; 4]>, f32) {
    let item = format!("route-list-item-{uuid}");
    let late = keyed_in(rt, &item, &format!("late-{uuid}"));
    assert_eq!(late.opacity > 0.9, shows, "{when}");
    let all: Vec<ElementInfo> = rt.elements().into_iter().collect();
    let buttons = all.iter().filter(|e| e.path.starts_with(&late.path));
    let [from, to] = buttons.fold([f32::INFINITY, 0.0], |[from, to], e| {
        [from.min(e.rect[0]), to.max(e.rect[0] + e.rect[2])]
    });
    let within = all
        .iter()
        .filter(|e| e.path.contains(&item) && !e.path.starts_with(&late.path));
    let words: Vec<&ElementInfo> = within
        .filter(|e| e.text.is_some() || e.key.as_deref() == Some("duplicate"))
        .collect();
    let kept = words.iter().filter(|e| {
        e.key.as_deref() == Some("duplicate") || last.is_some() && e.text.as_deref() == last
    });
    let mut seen = 0;
    for kept in kept {
        seen += 1;
        let [x, _, width, _] = kept.rect;
        assert!(
            x + width <= from + 0.01 || x >= to - 0.01,
            "{when}: {from} to {to} is on {:?} at {:?}",
            kept.text,
            kept.rect
        );
    }
    assert!(last.is_none() || seen > 0, "{when}: no {last:?}");
    (
        words.iter().map(|e| e.rect).collect(),
        late.rect[0] + late.rect[2],
    )
}

#[test]
fn the_buttons_of_a_row_leave_its_last_column_and_move_nothing() {
    let folder = Folder::new();
    with_last_columns(&folder);
    let in_overview = [
        (ROWS[0], Some("3 Responses")),
        (ROWS[1], Some("3 Responses")),
        (ROWS[2], Some("Off")),
        (ROWS[3], Some("Random")),
        (ROWS[4], None),
        (FOLDER, None),
    ];
    let beside = [
        (ROWS[0], None),
        (ROWS[1], None),
        (ROWS[2], Some("Off")),
        (ROWS[4], None),
        (FOLDER, None),
    ];
    for (size, narrow) in [
        ((1400.0, 900.0), false),
        (SMALLEST, false),
        ((1400.0, 900.0), true),
    ] {
        let mut rt = sized(&folder, Vec::new(), size);
        overview(&mut rt);
        if narrow {
            ui::show_route(&mut rt);
        }
        let mut ends = Vec::new();
        let rows: &[_] = if narrow { &beside } else { &in_overview };
        for &(uuid, last) in rows {
            let when = |state: &str| format!("{uuid} {state} at {size:?}, narrow: {narrow}");
            let item = format!("route-list-item-{uuid}");
            rt.pointer_move(1.0, 1.0);
            settle(&mut rt);
            let selected = narrow && uuid == ROWS[0];
            let (rest, end) = assert_last_is_free(&rt, uuid, last, selected, &when("at rest"));
            ends.push(end);
            let [x, y, _, height] = keyed(&rt, &item).rect;
            rt.pointer_move(x + 20.0, y + height / 2.0);
            settle(&mut rt);
            let (hovered, _) = assert_last_is_free(&rt, uuid, last, true, &when("hovered"));
            assert_eq!(hovered, rest, "{}", when("hovered"));
            rt.pointer_move(1.0, 1.0);
            rt.update(move |_, tx| tx.focus(item, true));
            settle(&mut rt);
            let (focused, _) = assert_last_is_free(&rt, uuid, last, true, &when("focused"));
            assert_eq!(focused, rest, "{}", when("focused"));
            if narrow && uuid != FOLDER {
                let select = Action::SelectRoute(uuid.to_owned());
                rt.update(move |window, tx| window.dispatch(select, tx));
                settle(&mut rt);
                let (shown, _) = assert_last_is_free(&rt, uuid, last, true, &when("selected"));
                assert_eq!(shown, rest, "{}", when("selected"));
            }
        }
        // Beside a Route they make room for "Off".
        let same = narrow || ends.iter().all(|end| (end - ends[0]).abs() < 0.01);
        assert!(same, "{ends:?} at {size:?}, narrow: {narrow}");
    }
}

#[test]
fn the_mark_beside_a_status_has_room_and_moves_nothing() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_rules());
    let mut rt = open_files(&folder, &[&file]);
    settle(&mut rt);
    let rows = rt.elements().into_iter().filter(|e| e.role == "option");
    let rows: Vec<_> = rows.filter_map(|e| e.key).collect();
    assert!(rows.len() > 1);
    // The statuses and the sentences, which are in every row, whether it is selected or not.
    let places = |rt: &Runtime<Window>| -> Vec<[f32; 2]> {
        let all = rt.elements().into_iter().filter(|e| {
            let words = e.text.as_deref().unwrap_or_default();
            let status = words.len() == 3 && words.parse::<u16>().is_ok();
            e.path.contains("/responses/") && (status || words.starts_with("When"))
        });
        all.map(|e| [e.rect[0], e.rect[1]]).collect()
    };
    let mut before = None;
    for row in &rows {
        tap(&mut rt, row);
        settle(&mut rt);
        let status = keyed_in(&rt, row, "value").rect;
        let mark = keyed_in(&rt, row, "chevron").rect;
        let gap = mark[0] - status[0] - status[2];
        assert!((gap - 4.0).abs() < 0.5, "{gap} before the mark in {row}");
        let column = keyed_in(&rt, row, "status-trigger").rect;
        assert!(mark[0] + mark[2] <= column[0] + column[2] + 0.5, "{mark:?}");
        let now = places(&rt);
        assert_eq!(*before.get_or_insert_with(|| now.clone()), now);
    }
}

#[test]
fn the_buttons_at_the_end_of_header_rows_are_as_quiet_as_the_others() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    shop["headers"] = json!([{ "key": "X-A", "value": "1" }]);
    let file = folder.environment("shop.json", &shop);
    let mut rt = open_files(&folder, &[&file]);
    for dark in [false, true] {
        rt.set_system_dark(dark);
        view(&mut rt, "Routes");
        settle(&mut rt);
        let quiet = keyed_in(&rt, "route-more", "icon").text_color;
        assert_eq!(keyed_in(&rt, "open-in-browser", "icon").text_color, quiet);
        view(&mut rt, "Headers");
        rt.pointer_move(1.0, 1.0);
        settle(&mut rt);
        let delete = control(&rt, "button", "Delete header 1");
        let key = delete.key.expect("a key");
        assert_eq!(keyed_in(&rt, &key, "icon").text_color, quiet);
        let [x, y, width, height] = delete.rect;
        rt.pointer_move(x + width / 2.0, y + height / 2.0);
        settle(&mut rt);
        let strong = keyed_in(&rt, &key, "icon").text_color;
        assert_ne!(strong, quiet, "hovered");
        rt.pointer_move(1.0, 1.0);
        let focus = key.clone();
        rt.update(move |_, tx| tx.focus(focus, true));
        settle(&mut rt);
        assert_eq!(keyed_in(&rt, &key, "icon").text_color, strong, "focused");
        view(&mut rt, "Routes");
    }
}

#[test]
fn the_title_of_a_request_is_on_the_line_of_the_filter_and_of_a_routes_title() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1100.0, 720.0), SMALLEST] {
        let mut rt = logs(&folder, &file, size);
        let rows = rt.elements().into_iter().filter(|e| e.role == "option");
        let row = rows.into_iter().find_map(|e| e.key).expect("a request");
        tap(&mut rt, &row);
        settle(&mut rt);
        let line = ["log-filter", "logs-actions", "request-path"].map(|key| keyed(&rt, key));
        assert_on_one_line(&line, "the top of Logs");
        ui::show_route(&mut rt);
        settle(&mut rt);
        let off = (middle(&line[2]) - middle(&keyed(&rt, "path"))).abs();
        assert!(off <= 0.5, "the titles are {off} apart");
    }
}

#[test]
fn only_what_can_be_copied_from_mockoon_has_a_button() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let mut copy = |found: &[(bool, bool)]| {
        let candidates = found.iter().map(|&(chosen, sound)| Candidate {
            source: "demo.json".into(),
            file_name: "demo.json".to_owned(),
            name: "Demo".to_owned(),
            uuid: "demo".to_owned(),
            problem: (!sound).then(|| "it is gone".to_owned()),
            disabled_routes: Vec::new(),
            collapsed_folders: Vec::new(),
            chosen,
        });
        let offer = Offer {
            searching: false,
            candidates: candidates.collect(),
        };
        rt.update(|window, _| window.workspace.offer = Some(offer));
        settle(&mut rt);
        let mut all = rt.elements().into_iter().filter(|e| !e.exiting);
        let button = all.find(|e| e.key.as_deref() == Some("offer-copy"));
        button.map(|e| (e.accessible_name.unwrap_or_default(), e.help))
    };
    let named = |words: &str, why: Option<&str>| Some((words.to_owned(), why.map(str::to_owned)));
    let none = Some("No Environment is chosen.");
    assert_eq!(copy(&[]), None);
    assert_eq!(copy(&[(false, false)]), None);
    assert_eq!(copy(&[(false, true)]), named("Copy", none));
    assert_eq!(copy(&[(true, true)]), named("Copy 1 Environment", None));
    let two = copy(&[(true, true), (true, true)]);
    assert_eq!(two, named("Copy 2 Environments", None));
}

/// Whether `element` holds one icon and no words.
fn only_an_icon(elements: &[ElementInfo], element: &ElementInfo) -> bool {
    let within = format!("{}/", element.path);
    let mut inside = elements.iter().filter(|e| e.path.starts_with(&within));
    element.role == "button"
        && element.text.is_none()
        && inside.all(|e| e.text.as_deref().is_none_or(str::is_empty))
}

#[test]
fn a_button_that_is_only_an_icon_has_a_name_and_a_tooltip() {
    let folder = Folder::new();
    let mut rt = open(&folder);
    let mut seen = 0;
    for name in [
        "Routes",
        "Data",
        "Headers",
        "Callbacks",
        "Logs",
        "Proxy",
        "Settings",
    ] {
        view(&mut rt, name);
        settle(&mut rt);
        let elements = rt.elements();
        let buttons = elements.iter().filter(|e| only_an_icon(&elements, e));
        // The kit's own arrows at the ends of tabs that scroll.
        for button in buttons.filter(|e| !e.path.contains("/overflow-")) {
            seen += 1;
            let named = button
                .accessible_name
                .as_deref()
                .is_some_and(|n| !n.is_empty());
            assert!(named && button.help.is_some(), "{name}: {}", button.path);
        }
    }
    assert!(seen > 20, "{seen}");
}

#[test]
fn the_icons_of_buttons_and_tabs_are_centred_on_their_words() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        overview(&mut rt);
        settle(&mut rt);
        for button in ["add-environment", "import-environment", "add-route"] {
            let elements = rt.elements();
            let inside = |e: &&ElementInfo| e.path.contains(&format!("/{button}/"));
            let icon = elements.iter().filter(inside).find(|e| is_icon(e));
            let words = elements.iter().filter(inside).find(|e| e.text.is_some());
            let line: Vec<ElementInfo> = icon.into_iter().chain(words).cloned().collect();
            assert_eq!(line.len(), 2, "{button}");
            assert_on_one_line(&line, button);
        }
        let titles = keyed(&rt, "environments-title").rect;
        let [add, import] =
            ["add-environment", "import-environment"].map(|key| keyed(&rt, key).rect);
        assert_eq!(add[2], import[2]);
        assert!(import[0] + import[2] <= titles[0] + titles[2], "{import:?}");

        let elements = rt.elements();
        let tabs = elements.iter().filter(|e| e.path.contains("/views/"));
        let words: Vec<&ElementInfo> = tabs.filter(|e| e.text.is_some()).collect();
        // Routes, Logs and Setup, then the method and the path of the open Route.
        assert_eq!(words.len(), 5);
        assert!(
            words.iter().all(|e| !e.text_cut),
            "a tab is cut at {size:?}"
        );
        let words: Vec<ElementInfo> = words.into_iter().cloned().collect();
        assert_on_one_line(&words, "the tabs");
    }
}

/// A window of `size` that shows the Logs of a running Mock Server with two requests.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn logs(folder: &Folder, file: &Path, size: (f32, f32)) -> Runtime<Window> {
    let mut rt = sized(folder, vec![file.to_path_buf()], size);
    let listening = started(&mut rt);
    get(listening, "/nope").expect("an answer");
    get(listening, "/hello").expect("an answer");
    view(&mut rt, "Logs");
    wait(&mut rt, "the requests", |w| {
        let shown = w.workspace.selected_environment();
        shown.is_some_and(|e| e.logs.rows.len() == 2)
    });
    settle(&mut rt);
    rt
}

#[test]
fn the_filter_and_the_actions_of_the_logs_fit_at_either_size() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = logs(&folder, &file, size);
        click(&mut rt, "button", "Record, export or clear the requests");
        click(&mut rt, "menuitem", "Record requests as Routes");
        retype(&mut rt, "log-filter", "nope");
        click(&mut rt, "option", "GET /nope 404");
        settle(&mut rt);
        let column = keyed(&rt, "log-column").rect;
        let main = keyed(&rt, "main").rect;
        // Each line with what is on it, from the left, and where it has to end.
        let lines = [
            (vec!["log-filter", "logs-actions"], column),
            (vec!["recording", "recording-end"], column),
            (vec!["log-count", "log-count-end"], column),
            (vec!["create-route", "copy-curl", "request-actions"], main),
        ];
        let elements = rt.elements();
        for (parts, pane) in lines {
            let what = format!("{parts:?} at {size:?}");
            let line: Vec<ElementInfo> = parts.iter().map(|part| keyed(&rt, part)).collect();
            if !parts[1].ends_with("-end") {
                assert_on_one_line(&line, &what);
            }
            for part in &line {
                let [x, y, width, height] = part.rect;
                assert!(x >= pane[0], "{what}: {:?}", part.rect);
                assert!(x + width <= pane[0] + pane[2], "{what}: {:?}", part.rect);
                let within = |e: &&ElementInfo| {
                    e.path.starts_with(&part.path) && e.text.is_some() && !e.exiting
                };
                for words in elements.iter().filter(within) {
                    assert!(!words.text_cut, "{what}: {:?} is cut", words.text);
                    let bottom = words.rect[1] + words.rect[3];
                    assert!(words.rect[1] >= y && bottom <= y + height, "{what}");
                }
            }
        }
        // With room for a path.
        let filter = keyed(&rt, "log-filter").rect;
        assert!(filter[2] >= 150.0, "at {size:?}: {filter:?}");
    }
}

/// Fails unless the open menu hangs under the button keyed `button`, in line with one of its edges.
fn assert_menu_under(rt: &mut Runtime<Window>, button: &str) {
    settle(rt);
    let [x, y, width, height] = keyed(rt, button).rect;
    let menu = found(rt, "of a menu", |e| e.role == "menu").rect;
    let below = menu[1] - (y + height);
    assert!((0.0..=8.0).contains(&below), "{button}: {menu:?}");
    let left = (menu[0] - x).abs() < 1.0;
    let right = (menu[0] + menu[2] - x - width).abs() < 1.0;
    assert!(
        left || right,
        "{button} {:?}: {menu:?}",
        [x, y, width, height]
    );
    press(rt, Key::Escape, Mods::default());
    settle(rt);
    assert!(rt.elements().iter().all(|e| e.role != "menu" || e.exiting));
}

#[test]
fn a_menu_hangs_under_the_button_that_opens_it() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = sized(&folder, vec![file.clone()], size);
        overview(&mut rt);
        let environment = format!("actions-{:?}", named(&rt.state, "Shop").id);
        let route = format!("actions-{HELLO}");
        for button in [
            "add-environment",
            "import-environment",
            &environment,
            "add-route",
            &route,
        ] {
            tap(&mut rt, button);
            assert_menu_under(&mut rt, button);
            let focused = button.to_owned();
            // Without a pointer it has no place of its own.
            rt.update(move |_, tx| tx.focus(focused, true));
            press(&mut rt, Key::Enter, Mods::default());
            assert_menu_under(&mut rt, button);
            assert!(keyed(&rt, button).focused, "{button} lost the focus");
        }
        let mut rt = logs(&folder, &file, size);
        for button in ["logs-actions", "request-actions"] {
            tap(&mut rt, button);
            assert_menu_under(&mut rt, button);
        }
    }
}

#[test]
fn the_line_between_the_requests_and_the_detail_reaches_the_bottom_of_the_panel() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    let mut rt = logs(&folder, &file, (1400.0, 900.0));
    tap(&mut rt, "fold-request-headers");
    settle(&mut rt);
    let line = keyed_in(&rt, "list-columns", "split-divider").rect;
    let panel = keyed(&rt, "main").rect;
    let below = panel[1] + panel[3] - line[1] - line[3];
    assert!(below.abs() < 0.5, "{line:?}");
}

#[test]
fn the_mark_of_a_part_of_a_request_is_that_of_a_folder() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = logs(&folder, &file, size);
        tab(&mut rt, "exchange-tabs", "Response");
        settle(&mut rt);
        let edge = keyed(&rt, "request-line").rect[0];
        let mut titles = Vec::new();
        for part in ["response-headers", "response-body"] {
            let within = format!("/fold-{part}/");
            let elements = rt.elements();
            let inside: Vec<_> = elements
                .into_iter()
                .filter(|e| e.path.contains(&within))
                .collect();
            assert_eq!(inside.len(), 3, "{part}");
            assert_on_one_line(&inside, part);
            let [mark, title, count] = [&inside[0], &inside[1], &inside[2]];
            assert_eq!(mark.rect[2..], [12.0, 12.0]);
            assert!((mark.rect[0] - edge).abs() < 0.5, "{part}: {mark:?}");
            assert!(title.text.is_some());
            titles.push((part, title.clone()));
            // What lights up is about as wide as the words.
            let lit = keyed(&rt, &format!("fold-{part}")).rect;
            let words = title.rect[2] + count.rect[2];
            assert!(lit[2] <= words + 32.0, "{part}: {lit:?}");
        }
        assert_in_line(&titles, "the parts");
        assert!((titles[0].1.rect[0] - edge - 16.0).abs() < 0.5);
    }
}

#[test]
fn documentation_looks_the_same_wherever_it_is_written() {
    let folder = Folder::new();
    for words in ["", "What it is for"] {
        let mut shop = with_rules();
        shop["routes"][0]["documentation"] = words.into();
        shop["data"] = json!([{ "id": "abcd", "name": "Things", "documentation": words }]);
        shop["callbacks"] = json!([
            { "uuid": OTHER, "id": "cb01", "name": "Notify", "documentation": words }
        ]);
        let file = folder.environment("shop.json", &shop);
        let mut rt = sized(&folder, vec![file], (1100.0, 720.0));
        let looks = |rt: &mut Runtime<Window>, key: &str| {
            let mut look = Vec::new();
            for state in ["at rest", "hovered", "focused"] {
                let [x, y, w, h] = keyed(rt, key).rect;
                match state {
                    "hovered" => rt.pointer_move(x + w / 2.0, y + h / 2.0),
                    "focused" => rt.click(key),
                    _ => rt.pointer_move(1.0, 1.0),
                }
                settle(rt);
                let field = keyed(rt, key);
                let inner = rt
                    .elements()
                    .into_iter()
                    .filter(|e| e.path.starts_with(&field.path));
                let inner: Vec<_> = inner
                    .map(|e| {
                        (
                            e.rect,
                            e.effective_fill,
                            e.border_color,
                            e.text,
                            e.text_color,
                        )
                    })
                    .collect();
                look.push((state, inner));
            }
            look
        };
        let route = looks(&mut rt, "documentation");
        for (place, key) in [
            ("Data", "bucket-documentation"),
            ("Callbacks", "callback-documentation"),
        ] {
            view(&mut rt, place);
            settle(&mut rt);
            let other = looks(&mut rt, key);
            for (mine, its) in route.iter().zip(&other) {
                assert_eq!(mine, its, "{place}, {words:?}");
            }
        }
    }
}

#[test]
fn what_resizes_the_sidebar_is_as_high_as_the_window() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_rules());
    let rt = sized(&folder, vec![file], (1100.0, 720.0));
    let bottom = |e: &ElementInfo| e.rect[1] + e.rect[3];
    let elements = rt.elements();
    let handle = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("split-divider") && !e.path.contains("list-columns"));
    assert_eq!(bottom(handle.expect("a handle")), 720.0);
    assert_eq!(bottom(&keyed(&rt, "main")), 712.0);
}

#[test]
fn what_is_between_columns_keeps_its_colour_while_it_is_dragged() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &with_rules());
    let mut rt = sized(&folder, vec![file], (1100.0, 720.0));
    view(&mut rt, "Settings");
    settle(&mut rt);
    for list in [false, true] {
        let parts = |rt: &Runtime<Window>, key: &str| {
            let all = rt.elements().into_iter();
            let mut of = all.filter(|e| {
                e.key.as_deref() == Some(key) && e.path.contains("list-columns") == list
            });
            of.next()
        };
        let line = parts(&rt, "split-divider").expect("a divider");
        let [x, y, w, h] = line.rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_move(x + 20.0, y);
        rt.frame(0.016);
        let moved = parts(&rt, "split-divider").expect("a divider");
        assert!(moved.rect[0] > line.rect[0], "it is dragged");
        let active = parts(&rt, "split-divider-active").expect("the dragged one");
        assert_eq!(active.fill, line.fill);
        rt.pointer_up(x + 20.0, y);
        settle(&mut rt);
    }
}

#[test]
fn the_requests_have_rows_of_two_lines_in_two_columns() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &environment("Shop"));
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = logs(&folder, &file, size);
        assert_on_one_line(
            &["log-filter", "logs-actions"].map(|part| keyed(&rt, part)),
            "the filter and the menu",
        );
        let rows: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.role == "option")
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(gap(&rows[0], &rows[1]), 4.0);
        for row in &rows {
            assert_eq!(row.rect[3], 44.0);
            let within = format!("{}/", row.path);
            let mut words = rt.elements();
            words.retain(|e| e.path.starts_with(&within) && e.text.is_some());
            let [method, path, status, time, became] = &words[..] else {
                panic!("{words:?}");
            };
            assert_eq!(method.rect[0], time.rect[0]);
            assert_eq!(path.rect[0], became.rect[0]);
            assert_on_one_line(&[method.clone(), path.clone(), status.clone()], "above");
            assert_on_one_line(&[time.clone(), became.clone()], "below");
            assert!(!status.text_cut && !became.text_cut, "at {size:?}");
        }
        // What is so is said under the filter, with a way to end it.
        tap(&mut rt, "logs-actions");
        click(&mut rt, "menuitem", "Record requests as Routes");
        settle(&mut rt);
        let list = keyed(&rt, "log-column").rect;
        let end = keyed(&rt, "recording-end").rect;
        assert!(end[0] + end[2] <= list[0] + list[2] - 7.0, "{end:?}");
        assert!(!worded(&rt, "Recording requests as Routes").text_cut);
    }
}

/// The thumb of the scroll bar in `within`, when that bar shows.
fn thumb(rt: &Runtime<Window>, within: &str) -> Option<ElementInfo> {
    rt.elements().into_iter().find(|e| {
        e.path.contains(within)
            && e.path.ends_with("scroll-bar/thumb-slot/thumb")
            && e.opacity > 0.99
            && e.rect[3] > 0.0
    })
}

#[test]
fn what_does_not_fit_has_a_scroll_bar_that_stays() {
    let folder = Folder::new();
    let mut many = environment("Shop");
    many["routes"] = (0..200)
        .map(|n| {
            let uuid = format!("00000000-0000-4000-8000-{n:012}");
            json!({ "uuid": uuid, "method": "get", "endpoint": format!("r{n}"), "responses": [{}] })
        })
        .collect();
    many["rootChildren"] = json!([]);
    let many = folder.environment("many.json", &many);
    let mut rt = sized(&folder, vec![many], SMALLEST);
    overview(&mut rt);
    // As on a Mac with a trackpad, where the system's own bars hide at rest.
    rt.set_system_scroll_bars(rune::ScrollBars::WhenScrolling);
    settle(&mut rt);

    let routes = "route-list-scroll";
    let top = thumb(&rt, routes).expect("a bar beside the Routes");
    let [x, y, ..] = keyed(&rt, routes).rect;
    rt.wheel(x + 20.0, y + 20.0, -2000.0);
    settle(&mut rt);
    let lower = thumb(&rt, routes).expect("a bar after scrolling");
    assert!(lower.rect[1] > top.rect[1] + 20.0, "{top:?} {lower:?}");

    // Only with the token is there more than fits.
    open_settings(&mut rt);
    tap(&mut rt, "admin-api");
    settle(&mut rt);
    assert!(thumb(&rt, "preferences-dialog").is_some());

    // What fits has none.
    let few = folder.environment("few.json", &environment("Shop"));
    let rt = sized(&folder, vec![few], (1400.0, 1000.0));
    assert!(thumb(&rt, "").is_none());
}

#[test]
fn what_is_under_the_tabs_of_a_callback_and_a_request_is_as_far_as_in_a_route() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    let header = json!([{ "key": "X-One", "value": "1" }]);
    shop["callbacks"] = json!([
        { "uuid": OTHER, "name": "Posted", "method": "post", "uri": "http://a.test/hook",
          "body": "hi", "headers": header },
        { "uuid": HELLO, "name": "Fetched", "method": "get", "uri": "http://a.test/hook" },
    ]);
    let file = folder.environment("shop.json", &shop);
    let mut rt = logs(&folder, &file, (1100.0, 720.0));
    let under = |rt: &Runtime<Window>, tabs: &str, first: &str| {
        let space = gap(&keyed(rt, tabs), &keyed(rt, first));
        assert_eq!(space, 12.0, "{first} under {tabs}");
    };
    for (name, first) in [
        ("Request", "fold-request-headers"),
        ("Response", "fold-response-headers"),
    ] {
        tab(&mut rt, "exchange-tabs", name);
        settle(&mut rt);
        under(&rt, "exchange-tabs", first);
    }
    view(&mut rt, "Callbacks");
    click(&mut rt, "listitem", "Posted");
    settle(&mut rt);
    under(&rt, "callback-tabs", "gutter-numbers");
    tab(&mut rt, "callback-tabs", "Headers");
    settle(&mut rt);
    under(&rt, "callback-tabs", "header-Callback-0-Name");
    tab(&mut rt, "callback-tabs", "Body");
    click(&mut rt, "listitem", "Fetched");
    settle(&mut rt);
    under(&rt, "callback-tabs", "no-body");
}

#[test]
fn the_parts_of_a_request_have_the_same_room_and_its_summary_stays_in_the_padding() {
    let folder = Folder::new();
    let mut shop = environment("Shop");
    let name = "A Response with a name that is a good deal longer than one line of the pane";
    shop["routes"][0]["responses"][0]["label"] = name.into();
    let file = folder.environment("shop.json", &shop);
    for size in [(1400.0, 900.0), SMALLEST] {
        let mut rt = logs(&folder, &file, size);
        tab(&mut rt, "exchange-tabs", "Response");
        settle(&mut rt);
        let first = |part: &str| {
            let heading = keyed(&rt, &format!("fold-{part}"));
            let within = format!("/{part}/");
            let below = heading.rect[1] + heading.rect[3];
            let words = rt.elements().into_iter().filter(|e| {
                let text = e.text.as_deref().unwrap_or_default();
                e.path.contains(&within) && !text.is_empty() && e.rect[1] >= below
            });
            let top = words.map(|e| e.rect[1]).fold(f32::INFINITY, f32::min);
            (top - below).round()
        };
        assert_eq!(first("response-headers"), 4.0, "at {size:?}");
        assert_eq!(first("response-body"), 4.0, "at {size:?}");
        let pane = keyed(&rt, "head").rect;
        let summary = keyed(&rt, "summary").rect;
        assert!(summary[0] + summary[2] <= pane[0] + pane[2], "{summary:?}");
    }
}
