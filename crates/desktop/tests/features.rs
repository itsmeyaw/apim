//! What the desktop app gained after the review: marks on Routes, menus on Environments, `OpenAPI`
//! from a URL and reimport.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::fs;
use std::path::PathBuf;

use common::{Folder, port, shown, wait, window};
use mockaw_desktop::Window;
use rune::Runtime;
use serde_json::{Value, json};
use ui::{click, loaded, retype, step};

fn open(folder: &Folder, environment: &Value) -> (Runtime<Window>, PathBuf) {
    let file = folder.environment("shop.json", environment);
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    step(&mut rt);
    (rt, file)
}

fn route(number: u8, method: &str, path: &str, responses: usize) -> Value {
    let responses: Vec<Value> = (0..responses)
        .map(|n| json!({ "default": n == 0 }))
        .collect();
    json!({
        "uuid": format!("{number}1111111-1111-4111-8111-111111111111"),
        "type": "http", "method": method, "endpoint": path, "responses": responses,
    })
}

fn shop(routes: &[Value]) -> Value {
    let order: Vec<Value> = routes
        .iter()
        .map(|r| json!({ "type": "route", "uuid": r["uuid"] }))
        .collect();
    json!({
        "name": "Shop", "hostname": "127.0.0.1", "port": 0,
        "routes": routes, "rootChildren": order,
    })
}

#[test]
fn route_rows_say_how_responses_are_picked_and_which_routes_are_never_reached() {
    let folder = Folder::new();
    let mut random = route(2, "get", "random", 2);
    random["responseMode"] = json!("RANDOM");
    let environment = shop(&[
        route(1, "get", "many", 3),
        random,
        route(3, "get", "one", 1),
        route(4, "get", "one", 1),
    ]);
    let (mut rt, _) = open(&folder, &environment);
    let text = shown(&rt);
    assert!(text.contains("3 Responses"), "{text}");
    assert!(text.contains("Random Responses"), "{text}");
    assert!(!text.contains("1 Responses"));
    assert_eq!(text.matches("Duplicate of an earlier Route").count(), 1);

    // The mark goes with the reason for it.
    rt.click_by_role_in("route-list", "treeitem", "GET /many");
    step(&mut rt);
    retype(&mut rt, "path", "one");
    assert_eq!(
        shown(&rt).matches("Duplicate of an earlier Route").count(),
        2
    );
    retype(&mut rt, "path", "other");
    assert_eq!(
        shown(&rt).matches("Duplicate of an earlier Route").count(),
        1
    );
}

#[test]
fn a_get_route_of_a_running_server_opens_in_the_browser() {
    let folder = Folder::new();
    let environment = shop(&[route(1, "get", "hello", 1), route(2, "post", "orders", 1)]);
    let (mut rt, _) = open(&folder, &environment);
    let button = |rt: &Runtime<Window>| rt.find_by_role("button", "Open in browser").is_ok();
    assert!(!button(&rt));

    click(&mut rt, "button", "Start");
    wait(&mut rt, "the start", |w| w.workspace.route_url().is_some());
    click(&mut rt, "button", "Open in browser");
    let port = port(&rt.state, "Shop");
    let expected = format!("http://127.0.0.1:{port}/hello");
    assert_eq!(rt.take_url_requests(), [expected]);

    click(&mut rt, "treeitem", "POST /orders");
    assert!(!button(&rt));
}

fn names(rt: &Runtime<Window>) -> Vec<String> {
    let entries = rt.state.workspace.environments.iter();
    entries.map(|e| e.name()).collect()
}

fn choose_for(rt: &mut Runtime<Window>, environment: &str, choice: &str) {
    click(rt, "button", &format!("Actions for {environment}"));
    click(rt, "menuitem", choice);
}

#[test]
fn an_environments_menu_copies_shows_moves_and_closes_it() {
    let folder = Folder::new();
    let mut secure = shop(&[]);
    secure["port"] = json!(4001);
    secure["tlsOptions"] = json!({ "enabled": true });
    secure["proxyMode"] = json!(true);
    secure["proxyHost"] = json!("http://a.test");
    let mut bank = shop(&[]);
    bank["name"] = json!("Bank");
    let shop_file = folder.environment("shop.json", &secure);
    let bank_file = folder.environment("bank.json", &bank);
    let data = Folder::new();
    let mut rt = window(&data, &[&shop_file, &bank_file]);
    wait(&mut rt, "the files", loaded);
    step(&mut rt);
    assert!(shown(&rt).contains("TLS · Proxy"), "{}", shown(&rt));

    choose_for(&mut rt, "Shop", "Copy address");
    assert_eq!(
        rt.take_copy_request().as_deref(),
        Some("https://127.0.0.1:4001/")
    );

    choose_for(&mut rt, "Bank", "Show in file manager");
    let shown_files: Vec<PathBuf> = rt
        .take_path_requests()
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert_eq!(shown_files, [bank_file.clone()]);

    choose_for(&mut rt, "Shop", "Move down");
    assert_eq!(names(&rt), ["Bank", "Shop"]);
    // The order is there again at the next start.
    wait(&mut rt, "the list", |_| {
        let list = fs::read_to_string(data.0.join("environments.json")).unwrap_or_default();
        let at = |file: &str| list.find(file);
        at("bank.json") < at("shop.json")
    });

    choose_for(&mut rt, "Bank", "Close");
    assert_eq!(names(&rt), ["Shop"]);
}
