//! Opening Environment Files and `OpenAPI` specifications, from paths and URLs.

use std::fs;
use std::path::PathBuf;

use mockaw_core::{Environment, Explained, OpenError};
use mockaw_server::{OpenFailure, OpenedFile, References, open, open_text, recognize};
use serde_json::{Value, json};

use crate::support::{route, start};

const LOSSY: &str = "openapi: 3.0.0\ninfo: { title: Pets }\npaths:\n  /pets:\n    get:\n      \
    responses:\n        '200': { description: ok }\n        2XX: { description: ok }\n";

/// An Environment File, after `change`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn environment_file(change: impl FnOnce(&mut Value)) -> String {
    let mut file = serde_json::to_value(Environment::starter("Shop".to_owned())).expect("JSON");
    change(&mut file);
    file.to_string()
}

fn opened(text: &str) -> Result<OpenedFile, OpenFailure> {
    open_text("file.json", text.to_owned(), References::Followed)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_specification_comes_with_what_its_import_left_out() {
    let server = start(&[route("get", "pets.yaml", LOSSY)], Value::Null).await;
    let url = format!("http://{}/pets.yaml", server.address());

    let opened = open(&url, None, References::Followed).await.expect("opens");

    assert!(opened.specification);
    assert_eq!(opened.environment.name, "Pets");
    assert_eq!(opened.text, LOSSY);
    assert_eq!(
        opened.left_out,
        ["1 status code(s) that are not a number left out: GET /pets 2XX"]
    );
    assert_eq!(opened.repairs, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_environment_file_comes_with_what_was_replaced() {
    let text = environment_file(|file| file["port"] = json!("abc"));

    let opened = opened(&text).expect("opens");

    assert!(!opened.specification);
    assert_eq!(
        (opened.environment.name.as_str(), opened.environment.port),
        ("Shop", 3000)
    );
    assert_eq!(opened.text, text);
    assert_eq!(opened.left_out, [""; 0]);
    assert_eq!(
        opened.repairs,
        [Explained {
            words: "\"port\" must be a number, so it is now 3000".to_owned(),
            missing: false
        }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_could_be_both_is_an_environment_file_everywhere() {
    let text = environment_file(|file| {
        file["openapi"] = json!("3.0.0");
        file["paths"] = json!({});
    });

    assert!(opened(&text).is_ok_and(|opened| !opened.specification));
    assert!(recognize(&text).is_ok_and(|opened| opened.is_some()));
    assert!(opened(LOSSY).is_ok_and(|opened| opened.specification));
    assert!(recognize(LOSSY).is_ok_and(|opened| opened.is_none()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_without_a_version_is_only_repaired_when_asked_to() {
    let text = environment_file(|file| file["lastMigration"] = Value::Null);

    let Err(OpenFailure::Neither {
        text, environment, ..
    }) = opened(&text)
    else {
        panic!("it was opened");
    };

    assert!(matches!(environment, OpenError::NoVersion));
    let repaired = OpenedFile::repair(text).expect("repairs");
    assert_eq!(repaired.environment.name, "Shop");
    assert_eq!(repaired.repairs.len(), 1, "{:?}", repaired.repairs);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_cannot_be_read_says_why() {
    for (from, why) in [
        ("missing.json", "(os error 2)"),
        ("cloud://x", "Cloud URLs are no longer supported."),
    ] {
        let failure = open(from, None, References::Followed).await.err();
        let failure = failure.map(|failure| failure.to_string());
        assert!(
            failure.as_ref().is_some_and(|said| said.contains(why)),
            "{failure:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reference_is_followed_to_files_up_to_a_size() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("open-references");
    fs::create_dir_all(&folder).expect("creates");
    // On Windows a path whose links were followed is written in another way.
    let folder = fs::canonicalize(folder).expect("is there");
    let pet = r#"{ "type": "string" }"#;
    fs::write(folder.join("pet.json"), pet).expect("writes");
    let schema = json!({ "schema": { "$ref": "pet.json" } });
    let answer = json!({ "200": { "content": { "application/json": schema } } });
    let paths = json!({ "/pet": { "get": { "responses": answer } } });
    let text = json!({ "openapi": "3.0.0", "paths": paths }).to_string();
    let from = folder.join("api.json").to_string_lossy().into_owned();
    let open = |largest| open_text(&from, text.clone(), References::FollowedUpTo(largest));

    assert!(open(pet.len()).is_ok());
    let failure = open(pet.len() - 1).err().map(|failure| failure.to_string());
    assert!(
        failure
            .as_ref()
            .is_some_and(|said| said.starts_with("cannot load $ref pet.json: it is larger than")),
        "{failure:?}"
    );
}

/// A link to a specification is in another folder than that, and its references start there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn references_start_from_where_the_path_to_a_specification_is() {
    use std::os::unix::fs::symlink;

    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("open-links");
    drop(fs::remove_dir_all(&folder));
    fs::create_dir_all(folder.join("real")).expect("creates");
    let answer = |file: &str| {
        let schema = json!({ "schema": { "$ref": format!("{file}#/Pet") } });
        json!({ "get": { "responses": { "200": { "content": { "application/json": schema } } } } })
    };
    let text = json!({
        "openapi": "3.0.0",
        "paths": { "/pet": answer("pet.json"), "/self": answer("./same.json") },
        "Pet": { "type": "string", "example": "itself" },
    });
    fs::write(folder.join("api.json"), text.to_string()).expect("writes");
    let pet = json!({ "Pet": { "type": "string", "example": "Rex" } });
    fs::write(folder.join("real/pet.json"), pet.to_string()).expect("writes");
    symlink("real", folder.join("link")).expect("links");
    fs::write(folder.join("real/same.json"), text.to_string()).expect("writes");
    symlink("../api.json", folder.join("real/api.json")).expect("links");

    let from = folder.join("link/../link/api.json");
    let from = from.to_str().expect("UTF-8");
    let opened = open(from, None, References::Followed).await;

    let routes = opened.expect("opens").environment.routes;
    let bodies = routes.iter().map(|route| &*route.responses[0].body);
    assert_eq!(bodies.collect::<Vec<_>>(), ["\"Rex\"", "\"itself\""]);
}
