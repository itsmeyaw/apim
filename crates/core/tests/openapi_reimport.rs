//! Importing a newer version of a specification into an Environment made from an older one. The
//! specifications are Mockoon's, MIT license, see `THIRD_PARTY_NOTICES.md`.

use mockaw_core::openapi;
use mockaw_core::{Environment, Method};
use serde_json::json;

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn import(specification: &str) -> Environment {
    openapi::import(specification, None)
        .expect("imports")
        .environment
}

fn codes(environment: &Environment, method: Method) -> Vec<(u16, bool)> {
    let route = environment.routes.iter().find(|r| r.method == method);
    route
        .into_iter()
        .flat_map(|r| &r.responses)
        .map(|r| (r.status_code, r.is_default))
        .collect()
}

#[test]
fn only_what_is_new_is_offered_and_added() {
    let mut environment = import(include_str!("data/openapi/reimport-initial.yaml"));
    let updated = import(include_str!("data/openapi/reimport-updated.yaml"));

    let plan = environment.plan_reimport(updated.clone());

    assert_eq!(plan.routes.len(), 1);
    assert_eq!(plan.routes[0].method, Method::Post);
    assert_eq!(plan.responses.len(), 1);
    assert_eq!(plan.responses[0].1.status_code, 404);

    environment.apply_reimport(plan);

    assert_eq!(
        codes(&environment, Method::Get),
        [(200, true), (404, false)]
    );
    assert_eq!(codes(&environment, Method::Post), [(201, true)]);
    assert_eq!(environment.root_children.len(), 2);
    assert!(environment.plan_reimport(updated).is_empty());
}

#[test]
fn examples_of_a_new_status_are_added_and_edited_bodies_are_kept() {
    let specification = |codes: &[&str]| {
        let response = |code: &&str| {
            let examples = json!({ "one": { "value": 1 }, "two": { "value": 2 } });
            let content = json!({ "application/json": { "examples": examples } });
            (code.to_string(), json!({ "content": content }))
        };
        let responses: serde_json::Map<_, _> = codes.iter().map(response).collect();
        let paths = json!({ "/a": { "get": { "responses": responses } } });
        import(&json!({ "openapi": "3.0.0", "paths": paths }).to_string())
    };
    let mut environment = specification(&["200"]);
    environment.routes[0].responses[0].body = "edited".to_owned();

    let plan = environment.plan_reimport(specification(&["200", "404"]));
    environment.apply_reimport(plan);

    let responses = environment.routes[0].responses.iter();
    let found: Vec<_> = responses
        .map(|r| (r.status_code, r.body.as_str(), r.is_default))
        .collect();
    assert_eq!(
        found,
        [
            (200, "edited", true),
            (200, "2", false),
            (404, "1", false),
            (404, "2", false)
        ]
    );
}
