//! What opening a file refuses, and what it says about it.

use mockaw_core::{Environment, OpenError};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn refusal(file: &str) -> String {
    Environment::parse(file).expect_err("refused").to_string()
}

#[test]
fn a_file_newer_than_mockoon_migration_33_is_refused() {
    let file =
        include_str!("data/full.json").replace("\"lastMigration\": 33", "\"lastMigration\": 34");

    assert_eq!(
        refusal(&file),
        "this file is from a newer version (lastMigration 34, newest supported is 33); \
         update mockaw to open it"
    );
    // Mockoon compares with JavaScript's `>`, which also reads numbers in strings.
    assert!(matches!(
        Environment::parse(r#"{"lastMigration": "34"}"#),
        Err(OpenError::TooNew(_))
    ));
}

#[test]
fn json_errors_say_where() {
    assert_eq!(
        refusal("{\n  \"name\": }"),
        "not valid JSON: expected value at line 2 column 11"
    );
}

#[test]
fn json_that_is_not_an_object_is_not_an_environment() {
    assert_eq!(
        refusal("[1, 2]"),
        "not an Environment File: the JSON is not an object"
    );
}

#[test]
fn a_file_without_a_version_is_only_opened_on_request() {
    let file = r#"{"name": "Hand written"}"#;

    assert_eq!(
        refusal(file),
        "no lastMigration: this is not an Environment File, or it is too old or damaged"
    );
    let opened = Environment::parse_or_repair(file).expect("repaired");
    assert_eq!(opened.environment.name, "Hand written");
    assert_eq!(opened.environment.last_migration, 33);
}
