//! What the desktop app gained after the review: marks on Routes, menus on Environments, `OpenAPI`
//! from a URL and reimport.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use common::{Folder, port, shown, wait, window};
use mockaw_desktop::Window;
use mockaw_desktop::state::{Action, LibraryAction, OpenEnvironment, Server};
use rune::Runtime;
use serde_json::{Value, json};
use ui::{choose, click, loaded, on_disk, open, retype, saved, server, step, type_text};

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
    assert!(text.contains("Random"), "{text}");
    assert!(!text.contains("1 Responses"));
    assert_eq!(text.matches("Duplicate of an earlier Route").count(), 1);

    // The mark goes with the reason for it.
    rt.click_by_role_in("route-list", "treeitem", "GET /many");
    step(&mut rt);
    retype(&mut rt, "path", "one");
    ui::paused(&mut rt);
    assert_eq!(
        shown(&rt).matches("Duplicate of an earlier Route").count(),
        2
    );
    retype(&mut rt, "path", "other");
    ui::paused(&mut rt);
    assert_eq!(
        shown(&rt).matches("Duplicate of an earlier Route").count(),
        1
    );
}

#[test]
fn the_address_of_a_route_is_one_that_a_client_can_ask() {
    let folder = Folder::new();
    let mut live = route(2, "", "live", 1);
    live["type"] = json!("ws");
    let mut environment = shop(&[route(1, "get", "hello", 1), live]);
    environment["port"] = json!(4010);
    environment["hostname"] = json!("0.0.0.0");
    environment["endpointPrefix"] = json!("api");
    let (rt, _) = open(&folder, &environment);
    let shop = common::named(&rt.state, "Shop");
    let routes = &shop.document().expect("a document").environment.routes;
    let urls: Vec<_> = routes.iter().map(|route| shop.url_of(route)).collect();
    assert_eq!(
        urls,
        [
            "http://localhost:4010/api/hello",
            "ws://localhost:4010/api/live"
        ]
        .map(|url| Some(url.to_owned()))
    );
    assert!(
        rt.find_by_role("button", "Copy the URL of GET /hello")
            .is_ok()
    );
}

#[test]
fn an_environment_without_routes_lists_what_can_be_added() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &shop(&[]));
    assert!(shown(&rt).contains("No Routes yet"));
    assert!(rt.find_by_role("button", "Add a Route or Folder").is_err());
    click(&mut rt, "button", "WebSocket Route");
    saved(&mut rt, &file, |f| f["routes"][0]["type"] == "ws");
    assert!(!shown(&rt).contains("No Routes yet"));
}

#[test]
fn a_filter_keeps_the_folders_around_what_it_finds_and_says_how_much_is_left() {
    const OUTER: &str = "a1111111-1111-4111-8111-111111111111";
    const INNER: &str = "b1111111-1111-4111-8111-111111111111";
    const OTHER: &str = "c1111111-1111-4111-8111-111111111111";
    let folder = Folder::new();
    let routes = [
        route(1, "get", "alone", 1),
        route(2, "get", "books", 1),
        route(3, "get", "orders", 1),
    ];
    let child = |kind: &str, uuid: &Value| json!({ "type": kind, "uuid": uuid });
    let mut environment = shop(&routes);
    environment["folders"] = json!([
        { "uuid": OUTER, "name": "Outer", "children": [child("folder", &json!(INNER))] },
        { "uuid": INNER, "name": "Inner", "children": [child("route", &routes[1]["uuid"])] },
        { "uuid": OTHER, "name": "Other", "children": [child("route", &routes[2]["uuid"])] },
    ]);
    environment["rootChildren"] = json!([
        child("route", &routes[0]["uuid"]),
        child("folder", &json!(OUTER)),
        child("folder", &json!(OTHER)),
    ]);
    let (mut rt, _) = open(&folder, &environment);
    let rows = |rt: &Runtime<Window>| {
        let rows = rt.elements().into_iter().filter(|e| e.role == "treeitem");
        rows.filter_map(|e| e.accessible_name).collect::<Vec<_>>()
    };
    let all = rows(&rt);
    assert_eq!(all.len(), 6, "{all:?}");

    retype(&mut rt, "filter", "book");
    assert_eq!(rows(&rt), ["Outer", "Inner", "GET /books"]);
    assert!(shown(&rt).contains("1 of 3 Routes"));
    // They stay open.
    click(&mut rt, "treeitem", "Outer");
    assert_eq!(rows(&rt).len(), 3);

    click(&mut rt, "button", "Clear the filter");
    assert_eq!(rows(&rt), all);
    assert!(!shown(&rt).contains("of 3 Routes"));

    retype(&mut rt, "filter", "nothing");
    assert_eq!(rows(&rt).len(), 0);
    assert!(shown(&rt).contains("No Route matches."));
}

#[test]
fn a_get_route_of_a_running_server_opens_in_the_browser() {
    let folder = Folder::new();
    let environment = shop(&[route(1, "get", "hello", 1), route(2, "post", "orders", 1)]);
    let (mut rt, _) = open(&folder, &environment);
    let off = |rt: &Runtime<Window>| {
        let mut elements = rt.elements().into_iter();
        let button = elements.find(|e| e.key.as_deref() == Some("open-in-browser"));
        button.filter(|b| b.disabled).and_then(|b| b.help)
    };
    assert_eq!(
        off(&rt).as_deref(),
        Some("Open in browser. Start the Mock Server first.")
    );
    // Nobody can start it while it is on its way.
    for (on_its_way, why) in [
        (Server::Starting, "The Mock Server is starting."),
        (Server::Stopping, "The Mock Server is stopping."),
    ] {
        rt.update(|window, _| window.workspace.environments[0].server = on_its_way);
        step(&mut rt);
        assert_eq!(off(&rt), Some(format!("Open in browser. {why}")));
    }
    rt.update(|window, _| window.workspace.environments[0].server = Server::Stopped);

    server(&mut rt, "Start");
    wait(&mut rt, "the start", |w| w.workspace.route_url().is_some());
    click(&mut rt, "button", "Open in browser");
    let port = port(&rt.state, "Shop");
    let expected = format!("http://127.0.0.1:{port}/hello");
    assert_eq!(rt.take_url_requests(), [expected]);

    click(&mut rt, "treeitem", "POST /orders");
    let why = "Open in browser. A browser opens only what answers GET.";
    assert_eq!(off(&rt).as_deref(), Some(why));
}

fn names(rt: &Runtime<Window>) -> Vec<String> {
    let entries = rt.state.workspace.environments.iter();
    entries.map(OpenEnvironment::name).collect()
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

    choose_for(&mut rt, "Shop", "Copy the URL");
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
    assert_eq!(shown_files, [bank_file]);

    // Of the one whose menu it is, which is not the selected one.
    choose_for(&mut rt, "Bank", "Export as OpenAPI (YAML)…");
    let name = rt.file_dialog().and_then(|(_, o)| o.file_name.clone());
    assert_eq!(name.as_deref(), Some("bank.openapi.yaml"));
    rt.resolve_file_dialog(None::<PathBuf>)
        .expect("an open dialog");
    step(&mut rt);

    choose_for(&mut rt, "Shop", "Move down");
    assert_eq!(names(&rt), ["Bank", "Shop"]);
    // The order is there again at the next start.
    wait(&mut rt, "the list", |_| {
        let list = fs::read_to_string(data.0.join("environments.json")).ok();
        let order = list.and_then(|list| Some((list.find("bank.json")?, list.find("shop.json")?)));
        order.is_some_and(|(bank, shop)| bank < shop)
    });

    choose_for(&mut rt, "Bank", "Close");
    assert_eq!(names(&rt), ["Shop"]);
}

/// Answers one request on a port of its own with `body`, and returns the URL.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn serve(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("an address");
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a connection");
        let mut request = [0; 1024];
        drop(stream.read(&mut request));
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        drop(stream.write_all(format!("{head}{body}").as_bytes()));
    });
    format!("http://{address}/pets.yaml")
}

const PETS: &str = r#"
openapi: 3.0.0
info: { title: Pets, version: "1" }
paths:
  /hello:
    get:
      responses:
        "200": { description: fine }
        "404": { description: gone }
  /pets:
    get:
      responses:
        "200": { description: fine }
"#;

#[test]
fn a_specification_from_a_url_is_previewed_and_added_to_an_environment() {
    let folder = Folder::new();
    let (mut rt, file) = open(&folder, &shop(&[route(1, "get", "hello", 1)]));
    let reimport = |rt: &mut Runtime<Window>, url: &str| {
        click(rt, "button", "Actions for Shop");
        click(rt, "menuitem", "Reimport OpenAPI…");
        type_text(rt, url);
        click(rt, "button", "Preview");
        wait(rt, "the specification", |w| {
            w.workspace
                .reimport
                .as_ref()
                .is_none_or(|r| r.found.is_some())
        });
        step(rt);
    };

    // Looked at and given up: nothing changes.
    reimport(&mut rt, &serve(PETS));
    let text = shown(&rt);
    for words in ["/pets", "New Route", "Response 404 Not Found"] {
        assert!(text.contains(words), "{words} in {text}");
    }
    click(&mut rt, "button", "Cancel");
    assert_eq!(rt.state.workspace.document().map(|d| d.rows.len()), Some(1));

    reimport(&mut rt, &serve(PETS));
    click(&mut rt, "button", "Add");
    saved(&mut rt, &file, |f| {
        f["routes"].as_array().is_some_and(|r| r.len() == 2)
            && f["routes"][0]["responses"]
                .as_array()
                .is_some_and(|r| r.len() == 2)
    });
    assert!(shown(&rt).contains("Added 1 Route and 1 Response"));

    reimport(&mut rt, &serve(PETS));
    assert!(shown(&rt).contains("nothing new"));
}

#[test]
fn a_new_environment_is_made_from_a_url_only() {
    let folder = Folder::new();
    let (mut rt, _) = open(&folder, &shop(&[]));
    click(&mut rt, "button", "Import");
    click(&mut rt, "menuitem", "OpenAPI from a URL…");
    let go = |rt: &Runtime<Window>| {
        let found = rt.elements().into_iter();
        let go = found.filter(|e| e.accessible_name.as_deref() == Some("Import…"));
        go.map(|e| e.disabled).next()
    };
    type_text(&mut rt, "pets.yaml");
    assert_eq!(go(&rt), Some(true));

    let into = folder.0.join("pets.json");
    let action = Action::Library(LibraryAction::Import {
        specification: serve(PETS),
        into: into.clone(),
    });
    rt.update(move |window, tx| window.dispatch(action, tx));
    wait(&mut rt, "the import", |w| {
        w.workspace.environments.len() == 2 && loaded(w)
    });
    assert_eq!(on_disk(&into)["routes"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_reimport_says_what_it_left_out_until_that_is_dismissed() {
    const LEFT_OUT: &str = "status code(s) that are not a number left out: GET /pets 2XX";
    const LOSSY: &str = "openapi: 3.0.0\npaths:\n  /pets:\n    get:\n      responses:\n        \
        '200': { description: fine }\n        2XX: { description: fine }\n";
    let folder = Folder::new();
    let (mut rt, _) = open(&folder, &shop(&[route(1, "get", "hello", 1)]));
    let id = rt.state.workspace.selected.expect("selected");
    let reimport = |rt: &mut Runtime<Window>| {
        let action = Action::Library(LibraryAction::Reimport(id, serve(LOSSY)));
        rt.update(move |window, tx| window.dispatch(action, tx));
        wait(rt, "the specification", |w| {
            let reimport = w.workspace.reimport.as_ref();
            reimport.is_none_or(|reimport| reimport.found.is_some())
        });
        step(rt);
    };

    reimport(&mut rt);
    assert!(!shown(&rt).contains(LEFT_OUT), "nothing is added yet");
    click(&mut rt, "button", "Add");
    assert!(shown(&rt).contains(LEFT_OUT), "{}", shown(&rt));
    rt.click_by_role_in("left-out", "button", "Dismiss");
    step(&mut rt);
    assert!(!shown(&rt).contains(LEFT_OUT));

    // What cannot be added is said too when there is nothing that can.
    reimport(&mut rt);
    let text = shown(&rt);
    assert!(
        text.contains("nothing new") && text.contains(LEFT_OUT),
        "{text}"
    );

    // All of a longer list is in a dialog.
    rt.update(|window, _| {
        let lines = (1..=5).map(|n| format!("{n} of a kind"));
        window.workspace.environments[0].left_out = lines.collect();
    });
    step(&mut rt);
    let text = shown(&rt);
    assert!(text.contains("3 of a kind") && !text.contains("4 of a kind"));
    click(&mut rt, "button", "Show all that was left out");
    assert!(shown(&rt).contains("5 of a kind"));
}

const EXAMPLES: &str = r#"
openapi: 3.0.0
paths:
  /hello:
    get:
      responses:
        "200": { content: { application/json: { example: { theirs: true } } } }
        "404": { content: { text/plain: { example: "no {{such}} thing" } } }
"#;

#[test]
fn import_and_reimport_take_the_examples_and_keep_what_was_edited() {
    let folder = Folder::new();
    let mut hello = route(1, "get", "hello", 1);
    hello["responses"][0]["body"] = json!("mine");
    let (mut rt, file) = open(&folder, &shop(&[hello]));

    click(&mut rt, "button", "Actions for Shop");
    click(&mut rt, "menuitem", "Reimport OpenAPI…");
    type_text(&mut rt, &serve(EXAMPLES));
    click(&mut rt, "button", "Preview");
    wait(&mut rt, "the specification", |w| {
        w.workspace
            .reimport
            .as_ref()
            .is_some_and(|r| r.found.is_some())
    });
    step(&mut rt);
    click(&mut rt, "button", "Add");
    saved(&mut rt, &file, |f| {
        let responses = &f["routes"][0]["responses"];
        responses[0]["body"] == "mine"
            && responses[1]["body"] == "no {{such}} thing"
            && responses[1]["disableTemplating"] == true
    });

    let into = folder.0.join("examples.json");
    let action = Action::Library(LibraryAction::Import {
        specification: serve(EXAMPLES),
        into: into.clone(),
    });
    rt.update(move |window, tx| window.dispatch(action, tx));
    wait(&mut rt, "the import", |w| {
        w.workspace.environments.len() == 2 && loaded(w)
    });
    let imported = on_disk(&into);
    assert_eq!(
        imported["routes"][0]["responses"][0]["body"],
        "{\n  \"theirs\": true\n}"
    );
}

#[test]
fn an_invalid_json_body_is_pointed_out_and_a_body_file_can_be_shown() {
    let folder = Folder::new();
    let mut hello = route(1, "get", "hello", 1);
    hello["responses"][0]["body"] = json!("{\"a\": 1,}");
    let (mut rt, _) = open(&folder, &shop(&[hello]));
    let note = "Not valid JSON. It is sent as written, with Content-Type text/html.";
    assert!(shown(&rt).contains(note), "{}", shown(&rt));
    for fine in ["{\"a\": 1}", "{\"a\": {{body}},}", "plain text", ""] {
        retype(&mut rt, "body", fine);
        assert!(!shown(&rt).contains("Not valid JSON"), "{fine}");
    }

    choose(&mut rt, "body-type", "File");
    let button = |rt: &Runtime<Window>| rt.find_by_role("button", "Show in file manager").is_ok();
    assert!(!button(&rt));
    retype(&mut rt, "file-path", "bodies/hello.json");
    click(&mut rt, "button", "Show in file manager");
    let paths: Vec<PathBuf> = rt
        .take_path_requests()
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert_eq!(paths, [folder.0.join("bodies/hello.json")]);
    // What a Template makes is only known while a request is answered.
    retype(&mut rt, "file-path", "bodies/{{urlParam 'id'}}.json");
    assert!(!button(&rt));
}

#[test]
fn a_route_whose_requests_another_path_takes_is_marked() {
    let folder = Folder::new();
    let environment = shop(&[
        route(1, "get", "users/:id", 1),
        route(2, "get", "users/me", 1),
        // Only some of its requests go to the first one.
        route(3, "get", "users/:id?", 1),
    ]);
    let (mut rt, _) = open(&folder, &environment);
    let marks = |rt: &Runtime<Window>| shown(rt).matches("Duplicate of an earlier Route").count();
    assert_eq!(marks(&rt), 1);

    click(&mut rt, "treeitem", "GET /users/me");
    let why = "An earlier Route, GET /users/:id, matches this path, so requests go to that one.";
    assert!(shown(&rt).contains(why), "{}", shown(&rt));
    retype(&mut rt, "path", "me");
    ui::paused(&mut rt);
    assert!(!shown(&rt).contains("An earlier Route"));
    assert_eq!(marks(&rt), 0);
}

/// A `FALLBACK` Route may answer first, so that not all requests go to the one after it.
#[test]
fn a_route_that_earlier_ones_take_together_names_none_of_them() {
    let folder = Folder::new();
    let mut maybe = route(1, "get", "users/:id", 1);
    maybe["responseMode"] = json!("FALLBACK");
    maybe["responses"][0]["rules"] = json!([{ "target": "query", "modifier": "a", "value": "1" }]);
    let environment = shop(&[
        maybe,
        route(2, "get", "users/:name", 1),
        route(3, "get", "users/me", 1),
    ]);
    let (mut rt, _) = open(&folder, &environment);
    let text = shown(&rt);
    assert_eq!(text.matches("Duplicate of an earlier Route").count(), 1);

    click(&mut rt, "treeitem", "GET /users/me");
    let text = shown(&rt);
    let all = "Earlier Routes take all requests to this path, so none gets to this one.";
    assert!(text.contains(all), "{text}");
    assert!(!text.contains("go to that one"), "{text}");
}

#[test]
fn a_path_that_cannot_be_served_is_said_for_every_type_and_with_the_prefix() {
    let of = |kind: &str, method: &str, path: &str| {
        let mut route = route(1, method, path, 1);
        route["type"] = json!(kind);
        route
    };
    for (route, prefix) in [
        (of("http", "get", "users/("), ""),
        (of("crud", "", "users/("), ""),
        (of("ws", "", "users/("), ""),
        (of("http", "get", "users"), "api("),
    ] {
        let folder = Folder::new();
        let mut environment = shop(std::slice::from_ref(&route));
        environment["endpointPrefix"] = json!(prefix);
        let (rt, _) = open(&folder, &environment);

        let text = shown(&rt);
        let said = "Invalid route path: Unexpected ( at index ";
        assert!(text.contains(said), "{prefix} {route}: {text}");
    }
}
