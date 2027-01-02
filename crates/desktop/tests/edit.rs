//! Editing Routes and Responses in the window, with real files and Mock Servers.

mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::fs;

use std::time::{Duration, Instant};

use common::{Folder, get, named, port, shop, shown, wait, window};
use mockaw_core::ResponseMode;
use mockaw_desktop::Window;
use mockaw_desktop::state::{Action, Edit, RouteField, RuleChange, Server, Settings, WatchMode};
use rune::{Key, KeyEvent, Mods, QuitReason, QuitResponse, Runtime};
use serde_json::{Value, json};
use ui::{
    choose, click, confirm, delete_from_menu, from_menu, loaded, overview, press, response_menu,
    retype, saved, search, server, settle, step, tab, tap, type_text, view,
};

const HELLO: &str = "11111111-1111-4111-8111-111111111111";

/// Reads one text of the open Environment.
type ReadText<'a> = &'a dyn Fn(&Runtime<Window>) -> Option<String>;

/// A window on one Environment File with the Route `GET /hello`.
fn shop_window(folder: &Folder) -> (Runtime<Window>, std::path::PathBuf) {
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    (rt, file)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// The method and path of each Route, in the order of the `routes` array.
fn routes(file: &Value) -> Vec<String> {
    let routes = file["routes"].as_array().expect("routes");
    routes
        .iter()
        .map(|r| format!("{} {}", r["method"], r["endpoint"]).replace('"', ""))
        .collect()
}

#[test]
fn edits_are_saved_by_themselves_and_nothing_is_written_before_one() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let before = fs::read_to_string(&file).expect("the file");
    let modified = fs::metadata(&file).expect("it").modified().expect("a time");
    tap(&mut rt, "path");
    assert_eq!(fs::read_to_string(&file).expect("the file"), before);
    assert_eq!(
        fs::metadata(&file).expect("it").modified().expect("a time"),
        modified
    );

    retype(&mut rt, "path", "/greet//all");
    assert!(named(&rt.state, "Shop").save.dirty());
    let written = saved(&mut rt, &file, |f| {
        f["routes"][0]["endpoint"] == "greet/all"
    });
    assert_eq!(written["routes"][0]["uuid"], HELLO);
    wait(&mut rt, "the indicator", |w| !named(w, "Shop").save.dirty());

    choose(&mut rt, "method", "POST");
    retype(&mut rt, "documentation", "Greets");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["method"] == "post" && f["routes"][0]["documentation"] == "Greets"
    });
}

#[test]
fn closing_the_app_writes_what_is_not_yet_written() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    retype(&mut rt, "path", "bye");
    // Sooner than the autosave.
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Defer);
    saved(&mut rt, &file, |f| f["routes"][0]["endpoint"] == "bye");
}

#[test]
fn a_failed_save_is_shown_keeps_the_edits_and_can_be_tried_again() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    // Or the watcher may see that the file is gone before the folder is there.
    let unwatched = Settings {
        watch: WatchMode::Off,
        mockoon_offered: true,
        ..Settings::default()
    };
    rt.update(move |window, tx| window.dispatch(Action::Prefer(Box::new(unwatched)), tx));
    step(&mut rt);
    let original = fs::read(&file).expect("the file");
    // A folder in the file's place cannot be written over.
    fs::remove_file(&file).expect("removed");
    fs::create_dir(&file).expect("a folder");

    retype(&mut rt, "path", "kept");
    wait(&mut rt, "the failure", |w| {
        named(w, "Shop").save.problem.is_some()
    });
    assert!(shown(&rt).contains("Your changes are not saved"));
    assert!(named(&rt.state, "Shop").save.dirty());

    // Quitting asks first, and can be called off.
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Defer);
    wait(&mut rt, "the question", |w| w.workspace.quitting);
    step(&mut rt);
    assert!(shown(&rt).contains("Quit without saving?"));
    click(&mut rt, "button", "Cancel");
    assert!(!shown(&rt).contains("Quit without saving?"));

    // So does closing the Environment.
    click(&mut rt, "button", "Actions for Shop");
    click(&mut rt, "menuitem", "Close");
    assert!(shown(&rt).contains("Close without saving?"));
    click(&mut rt, "button", "Keep open");
    assert_eq!(rt.state.workspace.environments.len(), 1);

    fs::remove_dir(&file).expect("removed");
    fs::write(&file, original).expect("the old file");
    click(&mut rt, "button", "Try saving again");
    saved(&mut rt, &file, |f| f["routes"][0]["endpoint"] == "kept");
    // The file is there before the window has heard of it.
    wait(&mut rt, "the indicator", |w| !named(w, "Shop").save.dirty());
    step(&mut rt);
    assert!(!shown(&rt).contains("Your changes are not saved"));
}

#[test]
fn a_file_changed_by_another_program_is_not_written_over() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let theirs = fs::read_to_string(&file)
        .expect("the file")
        .replace("\"hello\"", "\"theirs\"");

    retype(&mut rt, "path", "mine");
    fs::write(&file, &theirs).expect("their change");
    wait(&mut rt, "the notice", |w| named(w, "Shop").disk.is_some());
    assert!(shown(&rt).contains("Another program changed the file"));
    retype(&mut rt, "path", "mine-too");
    assert_eq!(fs::read_to_string(&file).expect("the file"), theirs);

    click(&mut rt, "button", "Keep mine, overwrite the file");
    assert_eq!(fs::read_to_string(&file).expect("the file"), theirs);
    click(&mut rt, "button", "Confirm: Keep mine, overwrite the file");
    saved(&mut rt, &file, |f| f["routes"][0]["endpoint"] == "mine-too");
}

#[test]
fn a_running_environment_serves_edits_and_shows_when_it_needs_a_restart() {
    let folder = Folder::new();
    let (mut rt, _) = shop_window(&folder);
    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let first = port(&rt.state, "Shop");

    retype(&mut rt, "body", "fresh");
    wait(&mut rt, "the update", |_| {
        get(first, "/hello").is_ok_and(|answer| answer.ends_with("fresh"))
    });
    // A disabled Route stops being served, without a restart.
    from_menu(&mut rt, "route-more", "Disable");
    wait(&mut rt, "the Route to go", |_| {
        get(first, "/hello").is_ok_and(|answer| answer.starts_with("HTTP/1.1 404"))
    });
    tap(&mut rt, "enable");
    assert!(!shown(&rt).contains("Needs restart"));

    view(&mut rt, "Settings");
    retype(&mut rt, "hostname", "localhost");
    assert!(shown(&rt).contains("Needs restart"));
    let listening = format!("http://127.0.0.1:{first}");
    overview(&mut rt);
    assert!(shown(&rt).contains(&listening), "the address it still has");
    view(&mut rt, "Settings");
    assert!(get(first, "/hello").is_ok(), "it listens where it did");

    server(&mut rt, "Restart");
    wait(&mut rt, "the restart", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    assert!(!shown(&rt).contains("Needs restart"));
    retype(&mut rt, "port", "45123");
    assert!(shown(&rt).contains("Needs restart"));
}

#[test]
fn routes_are_added_duplicated_and_deleted_on_the_second_press() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);

    click(&mut rt, "button", "Add a Route or Folder");
    click(&mut rt, "menuitem", "CRUD Route");
    retype(&mut rt, "path", "things");
    click(&mut rt, "button", "Add a Route or Folder");
    click(&mut rt, "menuitem", "WebSocket Route");
    retype(&mut rt, "path", "live");
    click(&mut rt, "treeitem", "GET /hello");
    from_menu(&mut rt, "route-more", "Duplicate");
    let written = saved(&mut rt, &file, |f| routes(f).len() == 4);
    assert_eq!(
        routes(&written),
        ["get hello", " things", "get live", "get hello"]
    );

    tap(&mut rt, "path");
    from_menu(&mut rt, "route-more", "Delete");
    assert_eq!(rt.state.workspace.undo.as_ref().map(|u| u.number), None);
    click(&mut rt, "menuitem", "Confirm delete");
    saved(&mut rt, &file, |f| routes(f).len() == 3);
    assert!(shown(&rt).contains("Route /hello deleted"));
    click(&mut rt, "button", "Undo");
    let written = saved(&mut rt, &file, |f| routes(f).len() == 4);
    assert_eq!(written["rootChildren"].as_array().expect("a list").len(), 4);
}

#[test]
fn folders_group_routes_which_move_by_menu_and_keyboard() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    click(&mut rt, "button", "Add a Route or Folder");
    click(&mut rt, "menuitem", "Folder");
    press(&mut rt, Key::Enter, Mods::default());
    click(&mut rt, "button", "Actions for New folder");
    rt.enable_key_warnings();
    rt.click_by_role("menuitem", "Rename");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.key_warnings(), Some(&[][..]), "the field comes");
    retype(&mut rt, "folder-name", "People");
    rt.key(KeyEvent::from(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.key_warnings(), Some(&[][..]), "the field goes");
    saved(&mut rt, &file, |f| f["folders"][0]["name"] == "People");

    // At the root there is nothing to move out of.
    click(&mut rt, "button", "Actions for GET /hello");
    assert!(!shown(&rt).contains("Move out of its Folder"));
    press(&mut rt, Key::Escape, Mods::default());

    // Up past the Route, then the Route goes into the Folder above it.
    click(&mut rt, "button", "Actions for People");
    click(&mut rt, "menuitem", "Move up");
    click(&mut rt, "button", "Actions for GET /hello");
    click(&mut rt, "menuitem", "Move into the Folder above");
    let written = saved(&mut rt, &file, |f| {
        f["folders"][0]["children"][0]["uuid"] == HELLO
    });
    assert_eq!(written["rootChildren"].as_array().expect("a list").len(), 1);

    // A Folder that holds something cannot be deleted.
    click(&mut rt, "button", "Actions for People");
    assert!(shown(&rt).contains("Only an empty Folder can be deleted"));
    click(&mut rt, "menuitem", "Add HTTP Route");
    retype(&mut rt, "path", "second");
    let written = saved(&mut rt, &file, |f| {
        f["folders"][0]["children"]
            .as_array()
            .is_some_and(|c| c.len() == 2)
    });
    let second = written["folders"][0]["children"][1]["uuid"].clone();

    // Alt and an arrow move the focused row.
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    focus(&mut rt, "GET /second");
    press(&mut rt, Key::Up, alt);
    saved(&mut rt, &file, |f| {
        f["folders"][0]["children"][0]["uuid"] == second
    });
    focus(&mut rt, "GET /second");
    press(&mut rt, Key::Left, alt);
    saved(&mut rt, &file, |f| f["rootChildren"][1]["uuid"] == second);
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
/// Moves the focus with Tab to the row named `name`.
fn focus(rt: &mut Runtime<Window>, name: &str) {
    for _ in 0..200 {
        let mut focused = rt.elements().into_iter().filter(|e| e.focused);
        // Not the tab of the same Route.
        if focused.any(|e| e.role == "treeitem" && e.accessible_name.as_deref() == Some(name)) {
            return;
        }
        press(rt, Key::Tab, Mods::default());
    }
    panic!("Tab does not reach {name}");
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// Three Routes `/hello`, `/b`, `/c` and a Folder `F` at the end.
fn four_rows(folder: &Folder) -> (Runtime<Window>, std::path::PathBuf) {
    let mut environment = shop("Shop", 0);
    let route = |uuid: &str, path: &str| json!({ "uuid": uuid, "method": "get", "endpoint": path, "responses": [{}] });
    let routes = environment["routes"].as_array_mut().expect("routes");
    routes.push(route("22222222-2222-4222-8222-222222222222", "b"));
    routes.push(route("33333333-3333-4333-8333-333333333333", "c"));
    environment["folders"] = json!([{
        "uuid": "44444444-4444-4444-8444-444444444444", "name": "F", "children": [],
    }]);
    environment["rootChildren"] = json!([
        { "type": "route", "uuid": HELLO },
        { "type": "route", "uuid": "22222222-2222-4222-8222-222222222222" },
        { "type": "route", "uuid": "33333333-3333-4333-8333-333333333333" },
        { "type": "folder", "uuid": "44444444-4444-4444-8444-444444444444" },
    ]);
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    (rt, file)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// Drags the row named `from` to the point `at` (0 top, 1 bottom) of the row named `to`.
fn drag(rt: &mut Runtime<Window>, from: &str, to: &str, at: f32) {
    let row = |rt: &Runtime<Window>, name: &str| {
        let found = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "treeitem" && e.accessible_name.as_deref() == Some(name));
        found.expect("the row").rect
    };
    let [x, y, _, height] = row(rt, from);
    let [_, to_y, _, to_height] = row(rt, to);
    let (x, start) = (x + 30.0, y + height / 2.0);
    let end = to_y + to_height * at;
    rt.pointer_down(x, start);
    step(rt);
    for part in 1..=8u8 {
        rt.pointer_move(x, start + (end - start) * f32::from(part) / 8.0);
        step(rt);
    }
    rt.pointer_up(x, end);
    settle(rt);
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn order(file: &Value) -> Vec<String> {
    let children = file["rootChildren"].as_array().expect("a list");
    children
        .iter()
        .map(|child| {
            let uuid = child["uuid"].as_str().expect("a UUID");
            uuid[..1].to_owned()
        })
        .collect()
}

#[test]
fn rows_are_reordered_and_put_into_folders_by_dragging() {
    let folder = Folder::new();
    let (mut rt, file) = four_rows(&folder);

    drag(&mut rt, "GET /hello", "GET /c", 0.7);
    saved(&mut rt, &file, |f| order(f) == ["2", "3", "1", "4"]);
    drag(&mut rt, "GET /c", "GET /b", 0.3);
    saved(&mut rt, &file, |f| order(f) == ["3", "2", "1", "4"]);
    drag(&mut rt, "GET /b", "F", 0.5);
    let written = saved(&mut rt, &file, |f| order(f) == ["3", "1", "4"]);
    assert_eq!(
        written["folders"][0]["children"][0]["uuid"],
        "22222222-2222-4222-8222-222222222222"
    );
}

#[test]
fn a_response_is_edited_in_every_field() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);

    search(&mut rt, "status", "418", "418 I'm A Teapot");
    retype(&mut rt, "response-label", "Teapot");
    choose(&mut rt, "response-mode", "Sequential");
    tab(&mut rt, "response-tabs", "Settings");
    retype(&mut rt, "latency", "25");
    tab(&mut rt, "response-tabs", "Headers");
    tap(&mut rt, "add-header-Response");
    retype(&mut rt, "header-Response-0-Name", "Content-Type");
    retype(&mut rt, "header-Response-0-Value", "application/json");
    tab(&mut rt, "response-tabs", "Body");
    retype(&mut rt, "body", "{\"tea\":1}");
    let written = saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["body"] == "{\"tea\":1}"
    });
    let response = &written["routes"][0]["responses"][0];
    assert_eq!(response["statusCode"], 418);
    assert_eq!(response["latency"], 25);
    assert_eq!(response["label"], "Teapot");
    assert_eq!(
        response["headers"],
        json!([{ "key": "Content-Type", "value": "application/json" }])
    );
    assert_eq!(written["routes"][0]["responseMode"], "SEQUENTIAL");

    tab(&mut rt, "response-tabs", "Headers");
    confirm(&mut rt, "Delete header 1");
    tab(&mut rt, "response-tabs", "Body");
    choose(&mut rt, "body-type", "File");
    retype(&mut rt, "file-path", "data.json");
    tap(&mut rt, "send-as-body");
    let written = saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["sendFileAsBody"] == true
    });
    let response = &written["routes"][0]["responses"][0];
    assert_eq!(response["bodyType"], "FILE");
    assert_eq!(response["filePath"], "data.json");
    assert_eq!(response["headers"], json!([]));
}

#[test]
fn responses_are_added_duplicated_reordered_and_marked_default() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let statuses = |f: &Value| -> Vec<(u64, bool)> {
        let responses = f["routes"][0]["responses"].as_array().expect("responses");
        responses
            .iter()
            .map(|r| {
                (
                    r["statusCode"].as_u64().expect("a status"),
                    r["default"].as_bool().expect("a flag"),
                )
            })
            .collect()
    };

    tap(&mut rt, "add-response");
    search(&mut rt, "status", "404", "404 Not Found");
    let second = response_menu(&rt);
    from_menu(&mut rt, &second, "Set as default");
    saved(&mut rt, &file, |f| {
        statuses(f) == [(200, false), (404, true)]
    });
    from_menu(&mut rt, &second, "Duplicate");
    saved(&mut rt, &file, |f| {
        statuses(f) == [(200, false), (404, true), (404, false)]
    });

    // The default is shown last and not where it is in the file, so the copy goes past the 200.
    let copy = response_menu(&rt);
    assert_ne!(copy, second);
    from_menu(&mut rt, &copy, "Move up");
    saved(&mut rt, &file, |f| {
        statuses(f) == [(404, false), (200, false), (404, true)]
    });

    // The menu of a row that is not selected selects it.
    delete_from_menu(&mut rt, &second);
    saved(&mut rt, &file, |f| {
        statuses(f) == [(404, true), (200, false)]
    });
}

#[test]
fn a_crud_route_chooses_its_data_bucket() {
    let folder = Folder::new();
    let mut environment = shop("Shop", 0);
    environment["data"] = json!([{ "id": "abcd", "name": "Things", "value": "[]" }]);
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);

    click(&mut rt, "button", "Add a Route or Folder");
    click(&mut rt, "menuitem", "CRUD Route");
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("status-trigger"))
    );
    choose(&mut rt, "bucket", "Things");
    retype(&mut rt, "crud-key", "key");
    saved(&mut rt, &file, |f| {
        let response = &f["routes"][1]["responses"][0];
        response["databucketID"] == "abcd" && response["crudKey"] == "key"
    });
}

#[test]
fn a_new_environment_file_is_created_with_a_route() {
    let folder = Folder::new();
    let mut rt = window(&folder, &[]);
    let file = folder.0.join("my_shop-api.json");
    let path = file.clone();
    rt.update(move |window, tx| window.dispatch(Action::Create(path), tx));
    let written = saved(&mut rt, &file, |f| f["name"] == "My shop api");
    assert_eq!(written["port"], 3000);
    assert_eq!(routes(&written), ["get "]);
    step(&mut rt);
    assert!(rt.find_by_role("treeitem", "GET /").is_ok());
}

#[test]
fn all_repairs_can_be_read() {
    let folder = Folder::new();
    let file = folder.0.join("shop.json");
    let broken = r#"{"lastMigration":33,"name":1,"port":"x","latency":"x","hostname":1,
        "endpointPrefix":1,"proxyMode":"x","cors":"x"}"#;
    fs::write(&file, broken).expect("a file");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    let repairs = rt.state.workspace.environments[0].repairs.clone();
    assert!(repairs.len() > 4, "{repairs:?}");
    let last = repairs.last().expect("one").words.clone();

    // As it stands in the JSON of the accessibility tree.
    let last = json!(last).to_string();
    let last = last.trim_matches('"');
    assert!(!shown(&rt).contains(last));
    tap(&mut rt, "show-repairs");
    assert!(shown(&rt).contains(last));
}

#[test]
fn the_editor_has_no_unnamed_control_and_tab_leaves_the_body() {
    let folder = Folder::new();
    let (mut rt, file) = four_rows(&folder);
    tab(&mut rt, "response-tabs", "Settings");
    retype(&mut rt, "latency", "25");
    tab(&mut rt, "response-tabs", "Headers");
    tap(&mut rt, "add-header-Response");
    for dark in [true, false] {
        rt.set_system_dark(dark);
        step(&mut rt);
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| issue.role != "splitter")
            .collect();
        assert!(issues.is_empty(), "{issues:#?}");
        assert_eq!(rt.duplicate_keys(), [] as [rune::DuplicateKey; 0]);
    }
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["headers"] == json!([{ "key": "", "value": "" }])
    });

    tab(&mut rt, "response-tabs", "Body");
    tap(&mut rt, "body");
    let focused = |rt: &Runtime<Window>| {
        let focused = rt.elements().into_iter().find(|e| e.focused);
        focused.and_then(|e| e.accessible_name)
    };
    assert_eq!(focused(&rt).as_deref(), Some("Body"));
    press(&mut rt, Key::Tab, Mods::default());
    assert_ne!(focused(&rt).as_deref(), Some("Body"));
}

/// A frame at 60 a second is 16 ms; this is the slowest a key may be in a debug build.
const KEY_LIMIT: Duration = Duration::from_millis(400);

#[test]
fn typing_in_a_body_of_one_megabyte_stays_quick() {
    let folder = Folder::new();
    let line = "  {\"id\": 1, \"name\": \"Ada Lovelace\", \"active\": true, \"score\": 12.5},\n";
    let body = format!("[\n{}{{}}\n]", line.repeat(1_048_576 / line.len()));
    let mut environment = shop("Shop", 0);
    environment["routes"][0]["responses"][0]["body"] = json!(body);
    environment["headers"] = json!([{ "key": "Content-Type", "value": "application/json" }]);
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    tap(&mut rt, "body");

    let mut times: Vec<Duration> = (0..20)
        .map(|_| {
            let start = Instant::now();
            rt.key(KeyEvent::from(Key::Text("x".into())));
            rt.frame(1.0 / 60.0);
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    println!(
        "a key in 1 MB: median {:?}, worst {:?}",
        times[10], times[19]
    );
    assert!(times[10] < KEY_LIMIT, "{times:?}");
    let written = saved(&mut rt, &file, |f| {
        let body = f["routes"][0]["responses"][0]["body"].as_str();
        body.is_some_and(|b| b.contains("xxxxxxxxxxxxxxxxxxxx"))
    });
    let typed = written["routes"][0]["responses"][0]["body"].as_str();
    assert_eq!(typed.expect("a body").len(), body.len() + 20);
}

#[test]
fn only_the_rows_in_sight_of_2000_routes_are_built() {
    let folder = Folder::new();
    let routes: Vec<Value> = (0..2000)
        .map(|n| {
            let uuid = format!("00000000-0000-4000-8000-{n:012}");
            json!({ "uuid": uuid, "method": "get", "endpoint": format!("r{n}"), "responses": [{}] })
        })
        .collect();
    let mut environment = shop("Shop", 0);
    environment["routes"] = json!(routes);
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);

    let built = |rt: &Runtime<Window>| {
        let rows = rt.elements().into_iter().filter(|e| e.role == "treeitem");
        rows.count()
    };
    assert!(built(&rt) > 5 && built(&rt) < 80, "{} rows", built(&rt));

    // A filter finds one among them.
    retype(&mut rt, "filter", "/r1999");
    assert_eq!(built(&rt), 1);
    click(&mut rt, "treeitem", "GET /r1999");
    tap(&mut rt, "filter");
    retype(&mut rt, "filter", "");
    // The selected Route is scrolled into sight.
    settle(&mut rt);
    assert!(rt.find_by_role("treeitem", "GET /r1999").is_ok());
}

#[test]
fn format_json_lays_out_a_template_and_is_off_where_it_cannot() {
    let folder = Folder::new();
    let (mut rt, _) = shop_window(&folder);
    let template = r#"{"n":[{{#repeat 2}}{"i":{{@index}} }{{/repeat}}],"tags":[{{#each (array 'a  b' 'c')}}"{{this}}"{{#unless @last}},{{/unless}}{{/each}}]}"#;
    retype(&mut rt, "body", template);
    click(&mut rt, "button", "Format JSON");
    let laid_out = named(&rt.state, "Shop")
        .document()
        .and_then(|d| d.environment.routes.first())
        .and_then(|route| route.responses.first())
        .map(|response| response.body.clone())
        .expect("the body");
    assert_eq!(laid_out.lines().count(), 12, "{laid_out}");
    let button = |rt: &Runtime<Window>| {
        let mut elements = rt.elements().into_iter();
        elements.find(|e| e.role == "button" && e.accessible_name.as_deref() == Some("Format JSON"))
    };
    assert!(button(&rt).is_none(), "there is nothing left to lay out");

    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let answer = get(port(&rt.state, "Shop"), "/hello").expect("an answer");
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    let sent: Value = serde_json::from_str(body).expect("JSON");
    assert_eq!(
        sent,
        json!({ "n": [{ "i": 0 }, { "i": 1 }], "tags": ["a  b", "c"] }),
        "{body}"
    );

    retype(&mut rt, "body", "[\n<a>{{x}}</a>");
    let off = button(&rt).filter(|b| b.disabled).and_then(|b| b.help);
    assert!(off.is_some_and(|why| why.contains("is not JSON at line 2")));
    retype(&mut rt, "body", "<a>{{x}}</a>");
    assert!(button(&rt).is_none(), "it is not meant to be JSON");
}

#[test]
fn the_notice_says_the_same_thing_once() {
    let folder = Folder::new();
    let (mut rt, _) = shop_window(&folder);
    for said in ["Twice", "Twice", "Once"] {
        let failed = Action::Failed(said.to_owned());
        rt.update(move |window, tx| window.dispatch(failed, tx));
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(shown(&rt).matches("Twice").count(), 1);
    assert_eq!(shown(&rt).matches("Once").count(), 1);
}

/// The keys of undo, or with `shift` of redo.
fn history(rt: &mut Runtime<Window>, shift: bool) {
    let mods = Mods {
        cmd: true,
        shift,
        ..Mods::default()
    };
    press(rt, Key::Command('z'), mods);
}

#[test]
fn undo_takes_back_what_format_json_did_and_redo_does_it_again() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let body = |rt: &Runtime<Window>| {
        let response = named(&rt.state, "Shop")
            .document()
            .and_then(|d| d.environment.routes.first())
            .and_then(|route| route.responses.first());
        response.map(|response| response.body.clone())
    };
    let bucket = |rt: &Runtime<Window>| {
        let data = named(&rt.state, "Shop").document();
        data.and_then(|d| d.environment.data.first())
            .map(|bucket| bucket.value.clone())
    };
    let check = |rt: &mut Runtime<Window>, key: &str, format: &str, text: ReadText<'_>| {
        retype(rt, key, "[1]");
        tap(rt, format);
        assert_eq!(text(rt).as_deref(), Some("[\n  1\n]"));
        // Back to the editor, and typing on.
        tap(rt, key);
        press(rt, Key::End, Mods::default());
        type_text(rt, " ");
        let typed = text(rt);
        assert_ne!(typed.as_deref(), Some("[\n  1\n]"));
        history(rt, false);
        assert_eq!(text(rt).as_deref(), Some("[\n  1\n]"), "the typing after");
        history(rt, false);
        assert_eq!(text(rt).as_deref(), Some("[1]"), "the formatting");
        history(rt, false);
        assert_ne!(text(rt).as_deref(), Some("[1]"), "the typing before");
        history(rt, true);
        assert_eq!(text(rt).as_deref(), Some("[1]"));
        history(rt, true);
        assert_eq!(text(rt).as_deref(), Some("[\n  1\n]"));
        history(rt, true);
        assert_eq!(text(rt), typed);
    };
    check(&mut rt, "body", "format", &body);
    // The file holds what the editor shows.
    let last = body(&rt).expect("the body");
    saved(&mut rt, &file, |f| {
        f["routes"][0]["responses"][0]["body"] == last.as_str()
    });

    view(&mut rt, "Data");
    click(&mut rt, "button", "Add a Data Bucket");
    check(&mut rt, "bucket-value", "format-bucket", &bucket);
}

#[test]
fn a_long_text_is_checked_only_when_format_json_is_pressed() {
    /// As long as is checked ahead of a press.
    const CHECKED: usize = 64 * 1024;
    // A list of `length` bytes that `end` ends, on lines of 64.
    let list = |length: usize, end: &str| {
        let row = format!("{:63}\n", "1,");
        let rows = row.repeat(length / 64 - 1);
        let room = length - 1 - rows.len() - end.len();
        format!("[{rows}{:room$}{end}", "")
    };
    let folder = Folder::new();
    let mut shop = shop("Shop", 0);
    let texts = [
        ("short", list(CHECKED, "")),
        ("wrong", list(CHECKED + 1, "")),
        ("right", list(CHECKED + 1, "2]")),
    ];
    shop["data"] = texts
        .iter()
        .map(|(name, value)| {
            json!({ "uuid": name, "id": name, "name": name, "documentation": "", "value": value })
        })
        .collect();
    let file = folder.environment("shop.json", &shop);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::show_route(&mut rt);
    view(&mut rt, "Data");
    let button = |rt: &Runtime<Window>| {
        let elements = rt.elements();
        let format = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("format-bucket"));
        format.map(|button| (button.disabled, button.help.clone()))
    };
    let value = |rt: &Runtime<Window>| rt.state.form.bucket.value.text.clone();

    let (off, why) = button(&rt).expect("the button");
    assert!(off && why.is_some_and(|why| why.contains("at line")));

    click(&mut rt, "listitem", "wrong");
    assert_eq!(button(&rt), Some((false, None)));
    tap(&mut rt, "format-bucket");
    assert_eq!(value(&rt), texts[1].1);
    let messages = &rt.state.workspace.messages;
    assert!(
        matches!(&messages[..], [said] if said.starts_with("Cannot format this: ")),
        "{messages:?}"
    );

    click(&mut rt, "listitem", "right");
    tap(&mut rt, "format-bucket");
    assert!(value(&rt).starts_with("[\n  1,\n  1,\n"));
    tap(&mut rt, "bucket-value");
    history(&mut rt, false);
    assert_eq!(value(&rt), texts[2].1);
}

#[test]
fn a_restart_that_cannot_start_again_says_why_and_no_longer_shows_it_running() {
    let folder = Folder::new();
    let (mut rt, _) = shop_window(&folder);
    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let first = port(&rt.state, "Shop");
    // The port is taken when the Mock Server comes to listen on it.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let busy = taken.local_addr().expect("an address").port();
    view(&mut rt, "Settings");
    retype(&mut rt, "port", &busy.to_string());

    server(&mut rt, "Restart");
    wait(&mut rt, "the failure", |w| {
        matches!(named(w, "Shop").server, Server::Failed(_))
    });
    overview(&mut rt);
    let reason = format!("Port {busy} is already in use.");
    let elements = rt.elements();
    let said = |words: &str| {
        let says = |text: &Option<String>| text.as_deref() == Some(words);
        let found = elements.iter().filter(|e| !e.exiting);
        found
            .filter(|e| says(&e.text) || says(&e.accessible_name) || says(&e.help))
            .count()
    };
    // The row of the Environment and the notice.
    assert!(said(&reason) >= 2, "{reason}");
    assert!(said("Did not start") >= 1);
    assert_eq!(
        said("Running") + said("Restarting") + said("Needs restart"),
        0
    );
    assert!(said("Start") >= 1);
    assert!(get(first, "/hello").is_err(), "the old one is gone");
}

const TWIN: &str = "22222222-2222-4222-8222-222222222222";
const FOLDER: &str = "33333333-3333-4333-8333-333333333333";

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// The Routes the list says an earlier one takes the requests of. It has to show what is known.
fn twins(rt: &Runtime<Window>) -> Vec<&'static str> {
    let document = rt.state.workspace.document().expect("a document");
    let said = |uuid: &&str| {
        let key = format!("route-list-item-{uuid}");
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_ref() == Some(&key));
        let row = row.expect("a row");
        let said = row.description.unwrap_or_default().contains("Duplicate");
        assert_eq!(said, document.duplicates.contains_key(*uuid), "{uuid}");
        said
    };
    [HELLO, TWIN].into_iter().filter(said).collect()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// The Routes `/hello` and `/other` and an empty Folder.
fn two_routes(folder: &Folder) -> (Runtime<Window>, std::path::PathBuf) {
    let mut shop = shop("Shop", 0);
    let mut twin = shop["routes"][0].clone();
    twin["uuid"] = json!(TWIN);
    twin["endpoint"] = json!("other");
    shop["routes"].as_array_mut().expect("routes").push(twin);
    shop["folders"] = json!([{ "uuid": FOLDER, "name": "Folder", "children": [] }]);
    shop["rootChildren"] = json!([
        { "type": "route", "uuid": HELLO },
        { "type": "route", "uuid": TWIN },
        { "type": "folder", "uuid": FOLDER },
    ]);
    let file = folder.environment("shop.json", &shop);
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    (rt, file)
}

/// Which Routes are duplicates is not worked out again when only the list changes. The rows are kept
/// while they show the same, which the window of a test checks at every frame.
#[test]
fn duplicates_are_known_after_each_change() {
    let folder = Folder::new();
    let (mut rt, file) = two_routes(&folder);
    let send = |rt: &mut Runtime<Window>, action: Action| {
        rt.update(move |window, tx| window.dispatch(action, tx));
        step(rt);
    };
    let step_up = |uuid: &str| {
        let uuid = uuid.to_owned();
        Action::Edit(Edit::Step { uuid, down: false })
    };
    send(&mut rt, Action::SelectRoute(TWIN.to_owned()));
    assert_eq!(twins(&rt), [] as [&str; 0]);

    let path = |path: &str| Action::Edit(Edit::Route(RouteField::Path(path.to_owned())));
    send(&mut rt, path("hello"));
    wait(&mut rt, "the pause", |w| !named(w, "Shop").save.dirty());
    step(&mut rt);
    assert_eq!(twins(&rt), [TWIN], "renamed");
    send(&mut rt, Action::Edit(Edit::ToggleRoute(HELLO.to_owned())));
    assert_eq!(twins(&rt), [TWIN], "switched off");
    send(&mut rt, Action::Filter("hel".to_owned()));
    assert_eq!(twins(&rt), [TWIN], "filtered");
    send(&mut rt, Action::Filter(String::new()));
    send(&mut rt, Action::ToggleFolder(FOLDER.to_owned()));
    assert_eq!(twins(&rt), [TWIN], "a Folder closed");

    send(&mut rt, step_up(TWIN));
    assert_eq!(twins(&rt), [HELLO], "moved");
    let mode = |mode| Action::Edit(Edit::Route(RouteField::ResponseMode(mode)));
    send(&mut rt, mode(Some(ResponseMode::Fallback)));
    assert_eq!(twins(&rt), [] as [&str; 0], "falls back");
    send(&mut rt, mode(None));
    assert_eq!(twins(&rt), [HELLO], "no longer falls back");

    send(&mut rt, Action::Edit(Edit::Delete(TWIN.to_owned())));
    let document = rt.state.workspace.document().expect("a document");
    assert!(document.duplicates.is_empty(), "deleted");
    send(&mut rt, Action::Undo);
    assert_eq!(twins(&rt), [HELLO], "undone");

    wait(&mut rt, "the save", |w| !named(w, "Shop").save.dirty());
    let text = fs::read_to_string(&file).expect("the file");
    let mut theirs: Value = serde_json::from_str(&text).expect("JSON");
    for route in theirs["routes"].as_array_mut().expect("routes") {
        if route["uuid"] == HELLO {
            route["endpoint"] = json!("theirs");
        }
    }
    fs::write(&file, theirs.to_string()).expect("their change");
    wait(&mut rt, "the reload", |w| {
        let document = w.workspace.document();
        document.is_some_and(|d| d.environment.routes.iter().any(|r| r.endpoint == "theirs"))
    });
    assert_eq!(twins(&rt), [] as [&str; 0], "read again");
}

/// The row of a Response is kept while another is selected, and says when it is sent all the same.
#[test]
fn a_kept_response_says_when_it_is_sent_after_its_rules_change() {
    let folder = Folder::new();
    let (mut rt, _) = shop_window(&folder);
    let send = |rt: &mut Runtime<Window>, action: Action| {
        rt.update(move |window, tx| window.dispatch(action, tx));
        step(rt);
    };
    send(&mut rt, Action::Edit(Edit::AddResponse));
    let document = rt.state.workspace.document().expect("a document");
    let responses = &document.environment.routes[0].responses;
    let (first, second) = (responses[0].uuid.clone(), responses[1].uuid.clone());
    let row = |rt: &Runtime<Window>| -> String {
        let within = format!("/response-{second}/");
        let all = rt.elements().into_iter();
        let texts = all
            .filter(|e| e.path.contains(&within))
            .filter_map(|e| e.text);
        texts.collect::<Vec<_>>().join(" ")
    };
    let mut before = String::new();
    for change in [
        RuleChange::Add,
        RuleChange::Modifier(0, "kind".to_owned()),
        RuleChange::Value(0, "tea".to_owned()),
        RuleChange::Remove(0),
    ] {
        send(&mut rt, Action::SelectResponse(second.clone()));
        send(&mut rt, Action::Edit(Edit::Rules(change.clone())));
        send(&mut rt, Action::SelectResponse(first.clone()));
        let kept = row(&rt);
        assert_ne!(kept, before, "{change:?}");
        before = kept;
    }
}
