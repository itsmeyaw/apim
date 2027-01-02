//! The window, driven headless, with real Mock Servers and files.

mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use std::{fs, thread};

use common::{Folder, get, launch, named, port, shop, shown, wait, window};
use mockaw_desktop::state::{Action, Content, MAX_PROBLEMS, Server};
use mockaw_desktop::{Launch, Places, Window};
use rune::{Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use ui::{click, loaded, step};

fn running(name: &str) -> impl Fn(&Window) -> bool {
    move |window| matches!(named(window, name).server, Server::Running { .. })
}

fn stopped(name: &str) -> impl Fn(&Window) -> bool {
    move |window| named(window, name).server == Server::Stopped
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
    assert!(shown(&rt).contains(&format!("http://127.0.0.1:{first}")));
    assert!(shown(&rt).contains("1 of 1 running"));

    rt.click_by_role("button", "Restart");
    rt.frame(1.0 / 60.0);
    wait(&mut rt, "the restart", running("Shop"));
    let second = port(&rt.state, "Shop");
    assert!(get(second, "/hello").expect("an answer").ends_with("Shop"));

    click(&mut rt, "button", "Stop");
    wait(&mut rt, "the stop", stopped("Shop"));
    assert!(get(second, "/hello").is_err());
    assert!(shown(&rt).contains("0 of 1 running"));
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
    rt.click_by_role("button", "Bank");
    rt.frame(1.0 / 60.0);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "Bank", running("Bank"));

    for name in ["Shop", "Bank"] {
        let answer = get(port(&rt.state, name), "/hello").expect("an answer");
        assert!(answer.ends_with(name), "{answer}");
    }
    assert!(shown(&rt).contains("2 of 2 running"));

    rt.click_by_role("button", "Actions for Bank");
    rt.frame(1.0 / 60.0);
    click(&mut rt, "menuitem", "Close");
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

    rt.click_by_role("button", "Bank");
    rt.frame(1.0 / 60.0);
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

    assert!(noticed(&rt));
}

/// A running Environment `Shop` with Routes `f0` to `f20`, whose answers cannot be rendered, so
/// that each request to one reports a problem of its own.
fn failing() -> (Folder, Runtime<Window>, u16) {
    let folder = Folder::new();
    let mut environment = shop("Shop", 0);
    environment["routes"] = (0..=MAX_PROBLEMS)
        .map(|number| {
            json!({
                "uuid": format!("11111111-1111-4111-8111-{number:012}"),
                "type": "http",
                "method": "get",
                "endpoint": format!("f{number}"),
                "responses": [{ "body": "{{", "default": true }],
            })
        })
        .collect();
    let file = folder.environment("shop.json", &environment);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "the start", running("Shop"));
    let port = port(&rt.state, "Shop");
    (folder, rt, port)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn fail(port: u16, number: usize) {
    let answer = get(port, &format!("/f{number}")).expect("an answer");
    assert!(
        answer.contains("Error while serving the content"),
        "{answer}"
    );
}

/// Whether there is a notice about what the Mock Server reported.
fn noticed(rt: &Runtime<Window>) -> bool {
    let elements = rt.elements();
    elements
        .iter()
        .any(|e| e.key.as_deref() == Some("problems"))
}

/// The Routes of the problems listed now.
fn reported(window: &Window) -> Vec<&str> {
    let problems = &named(window, "Shop").problems;
    let routes = problems.iter().map(|problem| problem.split_once(':'));
    routes.flatten().map(|(route, _)| route).collect()
}

#[test]
fn a_dismissed_problem_that_happens_again_is_shown_again() {
    let (_folder, mut rt, port) = failing();
    fail(port, 0);
    wait(&mut rt, "the report", |w| reported(w) == ["/f0"]);
    assert!(noticed(&rt));

    rt.click_by_role("button", "Dismiss");
    rt.frame(1.0 / 60.0);
    assert!(!noticed(&rt));

    fail(port, 0);
    wait(&mut rt, "the report again", |w| reported(w) == ["/f0"]);
    assert!(noticed(&rt));
}

#[test]
fn the_limit_on_problems_counts_those_listed_now() {
    let (_folder, mut rt, port) = failing();
    for number in 0..=MAX_PROBLEMS {
        fail(port, number);
    }
    let last = format!("/f{MAX_PROBLEMS}");
    // The oldest made room for the newest.
    wait(&mut rt, "the reports", |w| {
        reported(w).len() == MAX_PROBLEMS && reported(w).last() == Some(&&*last)
    });
    assert!(!reported(&rt.state).contains(&"/f0"));
    rt.click_by_role("button", &format!("Show {}+ more", MAX_PROBLEMS - 1));
    rt.frame(1.0 / 60.0);
    let all = shown(&rt);
    assert!(all.contains("Only the newest"), "{all}");
    assert!(all.contains("/f1: Error"), "{all}");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    rt.frame(1.0 / 60.0);

    rt.click_by_role("button", "Dismiss");
    rt.frame(1.0 / 60.0);
    fail(port, 0);
    wait(&mut rt, "one again", |w| reported(w) == ["/f0"]);
}

#[test]
fn many_requests_that_fail_the_same_way_are_listed_once() {
    let (_folder, mut rt, port) = failing();
    for _ in 0..500 {
        fail(port, 0);
    }
    fail(port, 1);
    wait(&mut rt, "the reports", |w| reported(w).contains(&"/f1"));
    assert_eq!(reported(&rt.state), ["/f0", "/f1"]);
}

/// A `GET /f{number}` that the server has taken and cannot answer before its body of one byte is
/// sent.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn held(port: u16, number: usize) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a time limit");
    write!(
        stream,
        "GET /f{number} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
         Content-Length: 1\r\nExpect: 100-continue\r\n\r\n"
    )
    .expect("a request");
    // The server asks for the body once it has the request.
    let mut asked = [0; "HTTP/1.1 100 Continue\r\n\r\n".len()];
    stream.read_exact(&mut asked).expect("an answer");
    assert!(asked.starts_with(b"HTTP/1.1 100"), "{asked:?}");
    stream
}

#[test]
fn a_problem_from_before_a_restart_does_not_come_after_it() {
    let (_folder, mut rt, port) = failing();
    let mut old = held(port, 0);
    rt.click_by_role("button", "Restart");
    rt.frame(1.0 / 60.0);
    // The old Mock Server takes no more connections once it stops, and waits for the held one.
    let clicked = Instant::now();
    // A refusal ends this, and so does 100 ms without an answer: Windows is slow to refuse.
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
        assert!(clicked.elapsed() < Duration::from_secs(5), "no stop");
        thread::yield_now();
    }
    old.write_all(b"x").expect("the body");
    let mut answer = String::new();
    old.read_to_string(&mut answer).expect("an answer");
    assert!(
        answer.contains("Error while serving the content"),
        "{answer}"
    );

    wait(&mut rt, "the restart", running("Shop"));
    let port = common::port(&rt.state, "Shop");
    fail(port, 1);
    wait(&mut rt, "the new report", |w| reported(w).contains(&"/f1"));
    assert_eq!(reported(&rt.state), ["/f1"]);
}

#[test]
fn open_environments_are_remembered_and_unreadable_ones_stay_listed() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let broken = folder.0.join("broken.json");
    fs::write(&broken, "{ not JSON").expect("a file");
    // A watched file is read again on its own once it is whole, maybe before the button is pressed.
    let settings = folder.0.join("settings.json");
    fs::write(settings, r#"{"fileWatching":"off"}"#).expect("the settings");
    let mut rt = window(&folder, &[&file, &broken]);
    wait(&mut rt, "the files", loaded);
    drop(rt);

    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the list", |w| {
        w.workspace.environments.len() == 2 && loaded(w)
    });
    assert_eq!(named(&rt.state, "Shop").path, file);
    rt.click_by_role("button", "broken.json");
    rt.frame(1.0 / 60.0);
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

    rt.click_by_role("button", "Actions for Shop");
    rt.frame(1.0 / 60.0);
    click(&mut rt, "menuitem", "Close");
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
fn a_file_that_cannot_be_opened_is_read_again_once_it_is_whole() {
    let folder = Folder::new();
    let broken = folder.0.join("broken.json");
    fs::write(&broken, "{ not JSON").expect("a file");
    let mut rt = window(&folder, &[&broken]);
    wait(&mut rt, "the failure", |w| {
        let entries = &w.workspace.environments;
        entries
            .iter()
            .any(|e| matches!(e.content, Content::Failed(_)))
    });
    folder.environment("broken.json", &shop("Bank", 0));
    wait(&mut rt, "the file", |w| {
        let entries = &w.workspace.environments;
        entries.iter().all(|e| e.document().is_some())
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

    rt.click_by_role("button", "Dismiss");
    rt.frame(1.0 / 60.0);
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

    // The window is named after the Environment, and no Route is open yet.
    assert_eq!(rt.window_title(), Some("Mockaw - Shop"));
    assert_eq!(view_tabs(&rt), ["Routes", "Logs", "Setup"]);

    assert!(shown(&rt).contains("Lists users"));
    rt.click_by_role("treeitem", "GET /users");
    rt.frame(1.0 / 60.0);
    assert_eq!(view_tabs(&rt), ["Routes", "Logs", "Setup", "GET /users"]);
    assert!(shown(&rt).contains("everyone"));
    rt.click_by_role("option", "Response 404 None");
    rt.frame(1.0 / 60.0);
    assert!(shown(&rt).contains("nobody"));
    rt.click_by_role_in("response-tabs", "tab", "Headers");
    rt.frame(1.0 / 60.0);
    assert!(shown(&rt).contains("X-Why"));

    rt.click_by_role("treeitem", "People");
    rt.frame(1.0 / 60.0);
    assert!(rt.find_by_role("treeitem", "GET /users").is_err());
    rt.click_by_role("treeitem", "People");
    rt.frame(1.0 / 60.0);
    assert!(rt.find_by_role("treeitem", "GET /users").is_ok());

    rt.click_by_role("tab", "Logs");
    rt.frame(1.0 / 60.0);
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
        "Add",
        "Shop",
        "Start Shop",
        "Start",
        "Routes",
        "GET /hello",
        "Resize the sidebar",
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

#[test]
fn the_first_messages_are_told_and_all_of_them_are_in_a_dialog() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    // They are also told where no Environment is open.
    for files in [vec![], vec![&*file]] {
        let data = Folder::new();
        let mut rt = window(&data, &files);
        step(&mut rt);
        let fail = |rt: &mut Runtime<Window>, number: u32| {
            let failed = Action::Failed(format!("Failure {number}."));
            rt.update(move |window, tx| window.dispatch(failed, tx));
            rt.frame(1.0 / 60.0);
        };
        // The same words say nothing a second time.
        for number in [1, 1, 2, 3] {
            fail(&mut rt, number);
        }
        assert!(shown(&rt).contains("Failure 3."));
        assert!(rt.find_by_role("button", "Show all messages").is_err());

        fail(&mut rt, 4);
        fail(&mut rt, 5);
        let text = shown(&rt);
        assert!(
            text.contains("Failure 3.") && text.contains("and 2 more"),
            "{text}"
        );
        assert!(!text.contains("Failure 4."), "{text}");

        rt.click_by_role("button", "Show all messages");
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let text = shown(&rt);
        for number in 1..=5 {
            assert!(text.contains(&format!("Failure {number}.")), "{text}");
        }
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        rt.click_by_role("button", "Dismiss");
        rt.frame(1.0 / 60.0);
        assert!(!shown(&rt).contains("Failure"));
    }
}
