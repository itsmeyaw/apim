//! Importing a newer version of a specification into an Environment made from an older one. The
//! specifications are Mockoon's, MIT license, see `THIRD_PARTY_NOTICES.md`.

use mockaw_core::openapi;
use mockaw_core::{Environment, Method};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn import(specification: &str) -> Environment {
    openapi::import(specification, None).expect("imports")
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
