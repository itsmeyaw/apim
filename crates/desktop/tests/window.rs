//! The window, driven headless, with real Mock Servers and files.

mod common;

use std::fs;
use std::net::TcpListener;

use common::{Folder, get, launch, named, port, shop, shown, wait, window};
use mockaw_desktop::state::{Content, Server};
use mockaw_desktop::{Launch, Places, Window};
use rune::{Key, KeyEvent, Runtime};
use serde_json::json;

fn loaded(window: &Window) -> bool {
    let entries = &window.workspace.environments;
    !entries.is_empty()
        && entries
            .iter()
            .all(|e| !matches!(e.content, Content::Loading))
}

fn running(name: &str) -> impl Fn(&Window) -> bool {
    move |window| matches!(named(window, name).server, Server::Running { .. })
}

fn stopped(name: &str) -> impl Fn(&Window) -> bool {
    move |window| named(window, name).server == Server::Stopped
}

fn click(rt: &mut Runtime<Window>, role: &str, name: &str) {
    rt.click_by_role(role, name);
    rt.frame(1.0 / 60.0);
}

#[test]
fn an_environment_starts_answers_restarts_and_stops_from_the_header() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let before = fs::read_to_string(&file).expect("the file");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);

    click(&mut rt, "button", "Start");
    wait(&mut rt, "the start", running("Shop"));
    let first = port(&rt.state, "Shop");
    let answer = get(first, "/hello").expect("an answer");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.ends_with("Shop"), "{answer}");
    assert!(shown(&rt).contains("Running"));
    assert!(shown(&rt).contains(&format!("http://127.0.0.1:{first}/")));
    assert!(shown(&rt).contains("1 Mock Server running"));

    click(&mut rt, "button", "Restart");
    wait(&mut rt, "the restart", running("Shop"));
    let second = port(&rt.state, "Shop");
    assert!(get(second, "/hello").expect("an answer").ends_with("Shop"));

    click(&mut rt, "button", "Stop");
    wait(&mut rt, "the stop", stopped("Shop"));
    assert!(get(second, "/hello").is_err());
    assert!(shown(&rt).contains("0 Mock Servers running"));
    assert_eq!(fs::read_to_string(&file).expect("the file"), before);
}

#[test]
fn a_file_named_at_a_start_with_start_serves_at_once() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let places = Places {
        data: Some(folder.0.clone()),
        mockoon: Vec::new(),
        update: None,
    };
    let mut rt = launch(
        places,
        Launch {
            files: vec![file],
            start: true,
        },
    );
    // Before that, the Environment does not have its name yet.
    wait(&mut rt, "the file", loaded);
    wait(&mut rt, "the start", running("Shop"));
    let answer = get(port(&rt.state, "Shop"), "/hello").expect("an answer");
    assert!(answer.ends_with("Shop"), "{answer}");
}

#[test]
fn several_environments_run_at_once() {
    let folder = Folder::new();
    let shop_file = folder.environment("shop.json", &shop("Shop", 0));
    let bank_file = folder.environment("bank.json", &shop("Bank", 0));
    let mut rt = window(&folder, &[&shop_file, &bank_file]);
    wait(&mut rt, "the files", loaded);

    click(&mut rt, "button", "Start");
    wait(&mut rt, "Shop", running("Shop"));
    click(&mut rt, "button", "Bank");
    click(&mut rt, "button", "Start");
    wait(&mut rt, "Bank", running("Bank"));

    for name in ["Shop", "Bank"] {
        let answer = get(port(&rt.state, name), "/hello").expect("an answer");
        assert!(answer.ends_with(name), "{answer}");
    }
    assert!(shown(&rt).contains("2 Mock Servers running"));

    click(&mut rt, "button", "Close Bank");
    wait(&mut rt, "the close", |w| {
        w.workspace.environments.len() == 1
    });
    assert!(get(port(&rt.state, "Shop"), "/hello").is_ok());
}

#[test]
fn a_server_that_cannot_start_shows_why_and_the_others_go_on() {
    let folder = Folder::new();
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let taken_port = taken.local_addr().expect("its address").port();
    let good = folder.environment("shop.json", &shop("Shop", 0));
    let bad = folder.environment("bank.json", &shop("Bank", taken_port));
    let mut rt = window(&folder, &[&good, &bad]);
    wait(&mut rt, "the files", loaded);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "Shop", running("Shop"));

    click(&mut rt, "button", "Bank");
    click(&mut rt, "button", "Start");
    wait(&mut rt, "the failure", |w| {
        matches!(named(w, "Bank").server, Server::Failed(_))
    });

    let reason = format!("Port {taken_port} is already in use");
    assert_eq!(
        named(&rt.state, "Bank").server,
        Server::Failed(reason.clone())
    );
    assert!(shown(&rt).contains(&reason));
    assert!(shown(&rt).contains("Did not start"));
    assert!(get(port(&rt.state, "Shop"), "/hello").is_ok());
    // It can be tried again once the port is free.
    drop(taken);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "Bank", running("Bank"));
    assert!(!shown(&rt).contains(&reason));
}

#[test]
fn a_route_that_cannot_be_served_is_reported_on_its_environment() {
    let folder = Folder::new();
    let mut environment = shop("Shop", 0);
    environment["routes"][0]["endpoint"] = json!("a/:id(\\d+)");
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);

    click(&mut rt, "button", "Start");
    wait(&mut rt, "the report", |w| {
        running("Shop")(w) && !named(w, "Shop").problems.is_empty()
    });

    assert!(shown(&rt).contains("The Mock Server reported problems"));
}

#[test]
fn open_environments_are_remembered_and_unreadable_ones_stay_listed() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let broken = folder.0.join("broken.json");
    fs::write(&broken, "{ not JSON").expect("a file");
    let mut rt = window(&folder, &[&file, &broken]);
    wait(&mut rt, "the files", loaded);
    drop(rt);

    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the list", |w| {
        w.workspace.environments.len() == 2 && loaded(w)
    });
    assert_eq!(named(&rt.state, "Shop").path, file);
    click(&mut rt, "button", "broken.json");
    assert!(shown(&rt).contains("This file cannot be opened"));
    assert!(shown(&rt).contains("Not valid JSON"));

    folder.environment("broken.json", &shop("Bank", 0));
    click(&mut rt, "button", "Try again");
    wait(&mut rt, "the second try", |w| {
        w.workspace
            .environments
            .iter()
            .all(|e| e.document().is_some())
    });

    click(&mut rt, "button", "Close Shop");
    wait(&mut rt, "the close", |w| {
        w.workspace.environments.len() == 1
    });
    drop(rt);
    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the list", |w| {
        w.workspace.environments.len() == 1 && loaded(w)
    });
}

#[test]
fn a_damaged_list_is_kept_aside_and_reported() {
    let folder = Folder::new();
    fs::write(folder.0.join("environments.json"), "half a li").expect("a list");
    let file = folder.environment("shop.json", &shop("Shop", 0));

    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    assert_eq!(rt.state.workspace.messages.len(), 1);
    assert!(shown(&rt).contains("It was kept as"));
    drop(rt);

    let kept = fs::read_dir(&folder.0)
        .expect("the folder")
        .filter_map(Result::ok)
        .find(|f| f.path().extension().is_some_and(|e| e == "bak"))
        .expect("the old list");
    assert_eq!(fs::read_to_string(kept.path()).expect("it"), "half a li");
}

#[test]
fn what_was_repaired_on_open_is_shown_until_dismissed() {
    let folder = Folder::new();
    let file = folder.0.join("shop.json");
    fs::write(
        &file,
        r#"{"lastMigration":33,"name":"Shop","port":"eighty"}"#,
    )
    .expect("a file");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);

    assert!(shown(&rt).contains("Invalid values were replaced on open"));
    assert!(shown(&rt).contains("port"));

    click(&mut rt, "button", "Close");
    assert!(!shown(&rt).contains("Invalid values were replaced on open"));
}

fn view_tabs(rt: &Runtime<Window>) -> Vec<String> {
    let tabs = rt.elements().into_iter();
    let tabs = tabs.filter(|e| e.role == "tab" && e.path.contains("views"));
    tabs.filter_map(|e| e.accessible_name).collect()
}

#[test]
fn routes_folders_responses_and_views_can_be_browsed() {
    let folder = Folder::new();
    let mut environment = shop("Shop", 0);
    environment["routes"] = json!([{
        "uuid": "11111111-1111-4111-8111-111111111111",
        "method": "get",
        "endpoint": "users",
        "documentation": "Lists users",
        "responses": [
            { "uuid": "22222222-2222-4222-8222-222222222222", "body": "everyone" },
            { "uuid": "33333333-3333-4333-8333-333333333333", "statusCode": 404,
              "label": "None", "body": "nobody",
              "headers": [{ "key": "X-Why", "value": "empty" }] },
        ],
    }]);
    environment["folders"] = json!([{
        "uuid": "44444444-4444-4444-8444-444444444444",
        "name": "People",
        "children": [{ "type": "route", "uuid": "11111111-1111-4111-8111-111111111111" }],
    }]);
    environment["rootChildren"] =
        json!([{ "type": "folder", "uuid": "44444444-4444-4444-8444-444444444444" }]);
    environment["headers"] = json!([
        { "key": "X-A", "value": "1" },
        { "key": "X-B", "value": "2" },
    ]);
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);

    // The window is named after the Environment, and the views count what they hold.
    assert_eq!(rt.window_title(), Some("Mockaw - Shop"));
    assert_eq!(
        view_tabs(&rt),
        [
            "Routes (1)",
            "Data",
            "Headers (2)",
            "Callbacks",
            "Logs",
            "Proxy",
            "Settings"
        ]
    );

    assert!(shown(&rt).contains("Lists users"));
    assert!(shown(&rt).contains("everyone"));
    rt.click("response-trigger");
    rt.frame(1.0 / 60.0);
    click(&mut rt, "option", "2. 404 None");
    assert!(shown(&rt).contains("nobody"));
    rt.click_by_role_in("response-tabs", "tab", "Headers (1)");
    rt.frame(1.0 / 60.0);
    assert!(shown(&rt).contains("X-Why"));

    click(&mut rt, "treeitem", "People");
    assert!(rt.find_by_role("treeitem", "GET /users").is_err());
    click(&mut rt, "treeitem", "People");
    assert!(rt.find_by_role("treeitem", "GET /users").is_ok());

    click(&mut rt, "tab", "Logs");
    assert!(shown(&rt).contains("No requests yet"));
    assert!(rt.find_by_role("treeitem", "GET /users").is_err());
}

#[test]
fn every_control_has_a_name_and_the_keyboard_reaches_it() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    for dark in [true, false] {
        let mut rt = window(&folder, &[&file]);
        rt.set_system_dark(dark);
        wait(&mut rt, "the file", loaded);
        // The dividers are thin on purpose: the keyboard moves them too.
        let issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|issue| issue.role != "splitter")
            .collect();
        assert!(issues.is_empty(), "{issues:#?}");
        assert_eq!(rt.duplicate_keys(), [] as [rune::DuplicateKey; 0]);
    }

    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    let mut reached = Vec::new();
    for _ in 0..40 {
        rt.key(KeyEvent::from(Key::Tab));
        rt.frame(1.0 / 60.0);
        let focused = rt.elements().into_iter().find(|e| e.focused);
        reached.extend(focused.and_then(|e| e.accessible_name));
    }
    for name in [
        "Open…",
        "Shop",
        "Close Shop",
        "Start",
        "Routes (1)",
        "GET /hello",
        "Resize the Environment column",
        "Resize the Route column",
    ] {
        assert!(reached.iter().any(|r| r == name), "{name}: {reached:?}");
    }

    for _ in 0..40 {
        rt.key(KeyEvent::from(Key::Tab));
        rt.frame(1.0 / 60.0);
        let focused = rt.elements().into_iter().find(|e| e.focused);
        if focused.and_then(|e| e.accessible_name).as_deref() == Some("Start") {
            break;
        }
    }
    rt.key(KeyEvent::from(Key::Enter));
    wait(&mut rt, "the start", running("Shop"));
}
