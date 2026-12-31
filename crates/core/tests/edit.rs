//! Editing an Environment, as the Mockoon app does. Checked through the file it writes.

#![expect(
    clippy::many_single_char_names,
    reason = "the Routes and Folders of the sample are named by one letter"
)]

use mockaw_core::{ChildType, Environment, Place, RouteType};
use serde_json::{Value, json};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// Writes and reads it again, so that an edit that leaves a broken file is caught.
fn saved(environment: &Environment) -> Value {
    let text = environment.to_json().expect("JSON");
    let opened = Environment::parse(&text).expect("an Environment File");
    assert_eq!(opened.repairs, Vec::<String>::new());
    assert_eq!(&opened.environment, environment, "references were repaired");
    serde_json::from_str(&text).expect("JSON")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// The list as it is shown: names of Folders and paths of Routes, children in brackets.
fn tree(environment: &Environment) -> String {
    fn level(environment: &Environment, children: &[mockaw_core::FolderChild]) -> String {
        let items: Vec<String> = children
            .iter()
            .map(|child| match child.kind {
                ChildType::Route => {
                    let route = environment.routes.iter().find(|r| r.uuid == child.uuid);
                    route.expect("the Route").endpoint.clone()
                }
                ChildType::Folder => {
                    let folder = environment.folders.iter().find(|f| f.uuid == child.uuid);
                    let folder = folder.expect("the Folder");
                    format!("{}[{}]", folder.name, level(environment, &folder.children))
                }
            })
            .collect();
        items.join(" ")
    }
    level(environment, &environment.root_children)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn route(environment: &mut Environment, folder: Option<&str>, path: &str) -> String {
    let uuid = environment.add_route(RouteType::Http, folder);
    path.clone_into(&mut environment.route_mut(&uuid).expect("it").endpoint);
    uuid
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(environment: &mut Environment, parent: Option<&str>, name: &str) -> String {
    let uuid = environment.add_folder(parent);
    let folder = environment.folders.iter_mut().find(|f| f.uuid == uuid);
    name.clone_into(&mut folder.expect("it").name);
    uuid
}

/// `a F[b G[c]] d`
fn sample() -> (Environment, [String; 6]) {
    let mut e = Environment::new("Shop".to_owned());
    let a = route(&mut e, None, "a");
    let f = folder(&mut e, None, "F");
    let b = route(&mut e, Some(&f), "b");
    let g = folder(&mut e, Some(&f), "G");
    let c = route(&mut e, Some(&g), "c");
    let d = route(&mut e, None, "d");
    (e, [a, f, b, g, c, d])
}

#[test]
fn new_routes_have_mockoons_defaults() {
    let mut e = Environment::new("Shop".to_owned());
    e.add_route(RouteType::Http, None);
    e.add_route(RouteType::Crud, None);
    e.add_route(RouteType::Ws, None);
    e.add_folder(None);
    let file = saved(&e);
    let routes = &file["routes"];
    assert_eq!(routes[0]["method"], "get");
    assert_eq!(routes[0]["endpoint"], "");
    assert_eq!(routes[0]["responses"][0]["statusCode"], 200);
    assert_eq!(routes[0]["responses"][0]["body"], "{}");
    assert_eq!(routes[0]["responses"][0]["default"], true);
    assert_eq!(routes[1]["type"], "crud");
    assert_eq!(routes[1]["method"], "");
    assert_eq!(routes[1]["responses"][0]["bodyType"], "DATABUCKET");
    assert_eq!(routes[1]["responses"][0]["default"], true);
    assert_eq!(routes[2]["type"], "ws");
    assert_eq!(routes[2]["streamingInterval"], 100);
    assert_eq!(routes[2]["responses"][0]["sendFileAsBody"], true);
    assert_eq!(file["folders"][0]["name"], "New folder");
    assert_eq!(file["rootChildren"].as_array().expect("a list").len(), 4);
}

#[test]
fn a_starter_environment_has_a_route_and_headers_as_mockoons_does() {
    let file = saved(&Environment::starter("My api".to_owned()));
    assert_eq!(file["name"], "My api");
    assert_eq!(file["routes"].as_array().expect("routes").len(), 1);
    assert_eq!(
        file["headers"][0],
        json!({ "key": "Content-Type", "value": "application/json" })
    );
    assert_eq!(file["headers"][1]["key"], "Access-Control-Allow-Origin");
    assert_eq!(file["rootChildren"][0]["uuid"], file["routes"][0]["uuid"]);
}

#[test]
fn a_duplicate_route_is_appended_to_the_same_folder_with_new_uuids() {
    let (mut e, [_, _, b, ..]) = sample();
    let copy = e.duplicate_route(&b).expect("a copy");
    assert_eq!(tree(&e), "a F[b G[c] b] d");
    let file = saved(&e);
    let uuids: Vec<&Value> = file["routes"]
        .as_array()
        .expect("routes")
        .iter()
        .flat_map(|r| [&r["uuid"], &r["responses"][0]["uuid"]])
        .collect();
    let distinct: std::collections::HashSet<String> =
        uuids.iter().map(ToString::to_string).collect();
    assert_eq!(distinct.len(), uuids.len());
    assert_ne!(copy, b);
}

#[test]
fn routes_and_folders_move_but_never_into_themselves() {
    let (mut e, [a, f, b, g, c, d]) = sample();
    assert!(e.move_child(&a, &Place::End(Some(g.clone()))));
    assert_eq!(tree(&e), "F[b G[c a]] d");
    assert!(e.move_child(&d, &Place::Before(b.clone())));
    assert_eq!(tree(&e), "F[d b G[c a]]");
    assert!(e.move_child(&c, &Place::End(None)));
    assert_eq!(tree(&e), "F[d b G[a]] c");
    saved(&e);

    assert!(e.move_child(&c, &Place::After(d.clone())));
    assert_eq!(tree(&e), "F[d c b G[a]]");
    assert!(e.move_child(&c, &Place::After(f.clone())));
    assert_eq!(tree(&e), "F[d b G[a]] c");
    // Where it already is: nothing changes.
    assert!(!e.move_child(&c, &Place::End(None)));
    assert!(!e.move_child(&c, &Place::After(f.clone())));
    assert!(!e.move_child(&d, &Place::Before(b)));
    assert_eq!(e.sibling_before(&c), Some(f.as_str()));
    assert_eq!(e.sibling_before(&d), None);

    assert!(!e.move_child(&f, &Place::End(Some(f.clone()))));
    assert!(!e.move_child(&f, &Place::End(Some(g.clone()))));
    assert!(!e.move_child(&f, &Place::Before(a)));
    assert!(!e.move_child(&g, &Place::Before(g.clone())));
    assert_eq!(tree(&e), "F[d b G[a]] c");
}

#[test]
fn a_step_moves_among_the_siblings_only() {
    let (mut e, [a, f, b, ..]) = sample();
    assert!(!e.step_child(&a, false));
    assert!(e.step_child(&a, true));
    assert_eq!(tree(&e), "F[b G[c]] a d");
    assert!(e.step_child(&b, true));
    assert_eq!(tree(&e), "F[G[c] b] a d");
    assert!(!e.step_child(&b, true));
    assert_eq!(e.folder_of(&b), Some(f.as_str()));
    saved(&e);
}

#[test]
fn a_deleted_route_comes_back_where_it_was() {
    let (mut e, [a, _, b, _, c, d]) = sample();
    for uuid in [&a, &b, &c, &d] {
        let before = tree(&e);
        let removed = e.remove(uuid).expect("removed");
        saved(&e);
        assert!(e.restore(removed));
        assert_eq!(tree(&e), before);
    }
}

#[test]
fn only_an_empty_folder_is_deleted() {
    let (mut e, [_, f, _, g, c, _]) = sample();
    assert!(e.remove(&f).is_none());
    assert!(e.remove(&g).is_none());
    e.remove(&c).expect("the Route");
    let removed = e.remove(&g).expect("the empty Folder");
    assert_eq!(tree(&e), "a F[b] d");
    saved(&e);
    assert!(e.restore(removed));
    assert_eq!(tree(&e), "a F[b G[]] d");
}

#[test]
fn what_lost_its_folder_comes_back_at_the_root() {
    let (mut e, [_, _, _, g, c, _]) = sample();
    let removed = e.remove(&c).expect("the Route");
    e.remove(&g).expect("the Folder");
    assert!(e.restore(removed));
    assert_eq!(tree(&e), "a F[b] d c");
    saved(&e);
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn statuses(e: &Environment, route: &str) -> Vec<(u16, bool, String)> {
    let route = e.routes.iter().find(|r| r.uuid == route).expect("it");
    route
        .responses
        .iter()
        .map(|r| (r.status_code, r.is_default, r.label.clone()))
        .collect()
}

fn item(status: u16, default: bool, label: &str) -> (u16, bool, String) {
    (status, default, label.to_owned())
}

#[test]
fn responses_are_added_duplicated_reordered_and_marked_default() {
    let mut e = Environment::new("Shop".to_owned());
    let r = route(&mut e, None, "a");
    let first = e.routes[0].responses[0].uuid.clone();
    let second = e.add_response(&r).expect("a Response");
    e.response_mut(&r, &second).expect("it").status_code = 404;
    e.response_mut(&r, &first).expect("it").label = "ok".to_owned();

    // A copy goes after the original and is never the default.
    let copy = e.duplicate_response(&r, &first).expect("a copy");
    assert_eq!(
        statuses(&e, &r),
        [
            item(200, true, "ok"),
            item(200, false, "ok (copy)"),
            item(404, false, "")
        ]
    );
    assert!(e.set_default_response(&r, &second));
    assert!(e.move_response(&r, &second, 0));
    assert_eq!(
        statuses(&e, &r),
        [
            item(404, true, ""),
            item(200, false, "ok"),
            item(200, false, "ok (copy)")
        ]
    );
    saved(&e);

    // Deleting the default makes the first of the rest the default; undo leaves it so.
    let removed = e.remove_response(&r, &second).expect("removed");
    assert_eq!(statuses(&e, &r)[0], item(200, true, "ok"));
    assert!(e.restore(removed));
    assert_eq!(
        statuses(&e, &r),
        [
            item(404, false, ""),
            item(200, true, "ok"),
            item(200, false, "ok (copy)")
        ]
    );
    saved(&e);

    e.remove_response(&r, &second).expect("removed");
    e.remove_response(&r, &copy).expect("removed");
    assert!(
        e.remove_response(&r, &first).is_none(),
        "the last one stays"
    );
}

#[test]
fn a_crud_routes_default_response_is_fixed() {
    let mut e = Environment::new("Shop".to_owned());
    let r = e.add_route(RouteType::Crud, None);
    let crud = e.routes[0].responses[0].uuid.clone();
    let other = e.add_response(&r).expect("a Response");

    assert!(e.remove_response(&r, &crud).is_none());
    assert!(!e.set_default_response(&r, &other));
    assert!(!e.move_response(&r, &crud, 1));
    assert!(!e.move_response(&r, &other, 0));
    assert!(e.routes[0].responses[0].is_default);
    saved(&e);
}
