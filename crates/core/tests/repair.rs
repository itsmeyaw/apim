//! Repairing damaged files, as Mockoon's schema does.

use mockaw_core::{ChildType, Environment, Method, Opened, RouteType};
use serde_json::{Value, json};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn open(file: &Value) -> Opened {
    Environment::parse(&file.to_string()).expect("opens")
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36 && text.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}

#[test]
fn missing_properties_get_mockoons_defaults() {
    let opened =
        open(&json!({"lastMigration": 33, "routes": [{}], "data": [{}, {}], "callbacks": [{}]}));
    let environment = opened.environment;

    assert!(is_uuid(&environment.uuid));
    assert_eq!(environment.name, "New environment");
    assert_eq!(environment.port, 3000);
    assert_eq!(environment.hostname, "");
    assert!(environment.cors);
    assert!(!environment.tls_options.enabled);

    let route = &environment.routes[0];
    assert_eq!(route.kind, RouteType::Http);
    assert_eq!(route.method, Method::Get);
    assert_eq!(route.response_mode, None);
    assert_eq!(route.responses.len(), 0);

    let [first, second] = &environment.data[..] else {
        panic!("two Data Buckets");
    };
    assert_eq!(first.name, "New data");
    assert_eq!(first.value, "[\n]");
    assert_eq!(first.id.len(), 4);
    assert_ne!(first.uuid, second.uuid);

    let callback = &environment.callbacks[0];
    assert_eq!(callback.name, "Callback");
    assert_eq!(callback.method, Method::Post);
    assert!(callback.send_file_as_body);

    // The Route is not listed anywhere, so it is put at the end of the root.
    assert_eq!(environment.root_children.len(), 1);
    assert_eq!(environment.root_children[0].uuid, route.uuid);
    assert!(opened.repairs.contains(&"\"port\" is required".to_owned()));
}

#[test]
fn wrong_values_are_replaced_and_reported() {
    let opened = open(&json!({
        "lastMigration": 33,
        "name": 7,
        "port": 70000,
        "latency": "25",
        "cors": "yes",
        "headers": [null, {"key": "a"}],
        "routes": [{
            "uuid": "not a uuid",
            "method": "teleport",
            "responses": [{"statusCode": 99, "crudKey": "", "callbacks": [5, {"latency": -1}]}]
        }]
    }));
    let environment = &opened.environment;

    assert_eq!(environment.name, "New environment");
    assert_eq!(environment.port, 3000);
    // Mockoon reads numbers written as strings.
    assert_eq!(environment.latency, 25);
    assert!(environment.cors);
    assert_eq!(environment.headers.len(), 2);
    assert_eq!(environment.headers[0].key, "");
    let route = &environment.routes[0];
    assert!(is_uuid(&route.uuid));
    assert_eq!(route.method, Method::Get);
    let response = &route.responses[0];
    assert_eq!(response.status_code, 200);
    assert_eq!(response.crud_key, "id");
    assert_eq!(response.callbacks.len(), 1);
    assert_eq!(response.callbacks[0].latency, 0);

    for problem in [
        "\"name\" must be a string",
        "\"port\" must be less than or equal to 65535",
        "\"cors\" must be a boolean",
        "\"routes[0].uuid\" must be a valid GUID",
        "\"routes[0].responses[0].statusCode\" must be greater than or equal to 100",
        "\"routes[0].responses[0].crudKey\" is not allowed to be empty",
        "\"routes[0].responses[0].callbacks[0]\" must be of type object",
    ] {
        assert!(
            opened.repairs.iter().any(|repair| repair == problem),
            "{problem} not in {:#?}",
            opened.repairs
        );
    }
}

#[test]
fn each_repair_is_also_worded_for_a_person() {
    let opened = open(&json!({
        "lastMigration": 33,
        "port": "x",
        "headers": [null],
        "rootChildren": [{ "type": "file", "uuid": "11111111-1111-4111-8111-111111111111" }],
        "routes": [{ "uuid": "x", "responses": [{ "callbacks": [5] }] }],
    }));
    for line in [
        "\"latency\" was missing and is now 0",
        "\"hostname\" was missing and is now empty",
        "\"cors\" was missing and is now true",
        "\"data\" was missing and is now an empty list",
        "\"port\" must be a number, so it is now 3000",
        "\"routes[0].uuid\" must be a valid GUID, so it is now a new id",
        "\"headers[0]\" must be of type object, so it was replaced by the defaults",
        "\"routes[0].responses[0].callbacks[0]\" could not be used and was removed",
        "\"rootChildren[0]\" could not be used and was removed",
    ] {
        assert!(
            opened.explained.iter().any(
                |repair| repair.words == line && repair.missing == line.contains("was missing")
            ),
            "{line} not in {:#?}",
            opened.explained
        );
    }
    let mut all = opened.explained.iter();
    assert!(!all.any(|repair| repair.words.contains("is required")));
}

#[test]
fn what_would_have_been_allowed_is_worded_for_a_person_with_empty_and_not_set() {
    let opened = open(&json!({
        "lastMigration": 33,
        "tlsOptions": { "type": "x" },
        "routes": [{ "method": "x", "responseMode": "x", "responses": [] }],
    }));
    for (line, problem) in [
        (
            "\"tlsOptions.type\" must be \"CERT\" or \"PFX\", so it is now \"CERT\"",
            "\"tlsOptions.type\" must be one of [CERT, PFX]",
        ),
        (
            "\"routes[0].responseMode\" must be \"RANDOM\", \"SEQUENTIAL\", \
             \"DISABLE_RULES\", \"FALLBACK\" or not set, so it is now not set",
            "\"routes[0].responseMode\" must be one of [null, RANDOM, SEQUENTIAL, DISABLE_RULES, \
             FALLBACK]",
        ),
        (
            "\"routes[0].method\" must be \"all\", \"get\", \"post\", \"put\", \"patch\", \
             \"delete\", \"head\", \"options\", \"propfind\", \"proppatch\", \"move\", \"copy\", \
             \"mkcol\", \"lock\", \"unlock\" or empty, so it is now \"get\"",
            "\"routes[0].method\" must be one of [, all, get, post, put, patch, delete, head, \
             options, propfind, proppatch, move, copy, mkcol, lock, unlock]",
        ),
    ] {
        let explained = &opened.explained;
        assert!(explained.iter().any(|l| l.words == line), "{explained:#?}");
        // `validate` keeps to Mockoon's wording.
        let repairs = &opened.repairs;
        assert!(repairs.iter().any(|r| r == problem), "{repairs:#?}");
    }
}

#[test]
fn duplicated_uuids_are_renewed_and_the_first_keeps_its_place() {
    let id = "11111111-1111-4111-8111-111111111111";
    let folder = "22222222-2222-4222-8222-222222222222";
    let environment = open(&json!({
        "lastMigration": 33,
        "uuid": id,
        "routes": [{"uuid": id, "responses": [{"uuid": id}]}, {"uuid": id}],
        "folders": [{"uuid": folder, "children": [{"type": "route", "uuid": id}]}],
        "rootChildren": [{"type": "folder", "uuid": folder}]
    }))
    .environment;

    let mut uuids = vec![
        &environment.uuid,
        &environment.routes[0].uuid,
        &environment.routes[0].responses[0].uuid,
        &environment.routes[1].uuid,
    ];
    uuids.sort();
    uuids.dedup();
    assert_eq!(uuids.len(), 4);
    assert_eq!(
        environment.folders[0].children[0].uuid,
        environment.routes[0].uuid
    );
    assert_eq!(
        environment.root_children[1].uuid,
        environment.routes[1].uuid
    );
}

#[test]
fn references_to_nothing_are_removed_and_orphans_go_to_the_root() {
    let uuid = |n: u8| format!("00000000-0000-4000-8000-00000000000{n}");
    let child = |kind: &str, n: u8| json!({"type": kind, "uuid": uuid(n)});
    let environment = open(&json!({
        "lastMigration": 33,
        "routes": [{"uuid": uuid(1)}, {"uuid": uuid(2)}],
        "folders": [
            {"uuid": uuid(3), "children": [child("route", 1), child("route", 9), child("file", 2)]},
            {"uuid": uuid(4)}
        ],
        "rootChildren": [child("folder", 3), child("route", 1), child("folder", 9)]
    }))
    .environment;

    assert_eq!(environment.folders[0].children.len(), 1);
    let root: Vec<_> = environment
        .root_children
        .iter()
        .map(|child| (child.kind, child.uuid.clone()))
        .collect();
    assert_eq!(
        root,
        [
            (ChildType::Folder, uuid(3)),
            (ChildType::Folder, uuid(4)),
            (ChildType::Route, uuid(2)),
        ]
    );
}

#[test]
fn a_second_copy_of_an_environment_keeps_its_folders() {
    let file = include_str!("data/full.json");
    let original = Environment::parse(file).expect("opens").environment;
    let mut copy = original.clone();
    let mut seen = std::collections::HashSet::new();
    original.clone().renew_duplicate_uuids(&mut seen);

    copy.renew_duplicate_uuids(&mut seen);

    assert_ne!(copy.uuid, original.uuid);
    assert_ne!(copy.routes[1].uuid, original.routes[1].uuid);
    assert_eq!(copy.folders[0].children[0].uuid, copy.routes[1].uuid);
    assert_eq!(copy.folders[0].children[1].uuid, copy.folders[1].uuid);
    assert_eq!(copy.root_children[1].uuid, copy.folders[0].uuid);
    assert_eq!(copy.root_children.len(), original.root_children.len());
}
