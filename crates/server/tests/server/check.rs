//! What is wrong with an Environment.

use mockaw_server::problems;
use serde_json::{Value, json};

/// The example of the guide after `change`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn example(change: impl FnOnce(&mut Value)) -> String {
    let example = include_str!("../../../../skills/mockaw/assets/example.json");
    let mut file = serde_json::from_str(example).expect("JSON");
    change(&mut file);
    file.to_string()
}

/// What the strict check says of the example after `change`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn strict(change: impl FnOnce(&mut Value)) -> Vec<String> {
    let found = problems(&example(change), true).expect("JSON");
    found
        .iter()
        .map(|found| found.problem.to_string())
        .collect()
}

#[test]
fn reports_a_parameter_written_the_openapi_way() {
    let lines = strict(|file| {
        file["routes"][0]["endpoint"] = json!("users/{id}");
        file["routes"][1]["endpoint"] = json!("{user-id}/orders");
    });

    assert_eq!(
        lines,
        [
            "\"routes[0].endpoint\" holds \"{id}\", an optional part that matches the text \"id\"; \
             did you mean \":id\"?",
            "\"routes[1].endpoint\" holds \"{user-id}\", an optional part that matches the text \
             \"user-id\"; did you mean \":user_id\"?",
        ]
    );
}

#[test]
fn accepts_other_optional_parts() {
    let lines = strict(|file| {
        file["routes"][0]["endpoint"] = json!("users{/:id}");
        file["routes"][1]["endpoint"] = json!("colo{u}r/{:id}/files/{id}.json/a{b}");
        file["routes"][2]["endpoint"] = json!("{/users}/(ab)?");
    });

    assert_eq!(lines, [""; 0]);
}

#[test]
fn reports_calls_of_helpers_there_are_not() {
    let lines = strict(|file| {
        let response = &mut file["routes"][1]["responses"][0];
        response["body"] = json!(
            "{{bodyy 'x'}} {{add (lowercas 'a') 1}} {{#repaet 2}}{{/repaet}} {{bodyy 'y'}} \
             {{zzzzzz key=1}}"
        );
    });

    let at = "\"routes[1].responses[0].body\" calls";
    assert_eq!(
        lines,
        [
            format!("{at} \"bodyy\", which is not a helper; did you mean \"body\"?"),
            format!("{at} \"lowercas\", which is not a helper; did you mean \"lowercase\"?"),
            format!("{at} \"repaet\", which is not a helper; did you mean \"repeat\"?"),
            format!("{at} \"zzzzzz\", which is not a helper"),
        ]
    );
}

/// A name without arguments may be a value, and a name with a dot is never a helper.
#[test]
fn accepts_lookups() {
    let lines = strict(|file| {
        let response = &mut file["routes"][1]["responses"][0];
        response["body"] = json!(
            "{{name}} {{user.name}} {{this.name 1}} {{@index}} {{#items}}{{/items}} \
             {{#each (dataRaw 'users') as |one|}}{{one.name}} {{lowercase one.name}}{{/each}} \
             {{#if true}}{{else if false}}{{/if}} \\{{nothing 1}}"
        );
    });

    assert_eq!(lines, [""; 0]);
}

#[test]
fn reports_a_data_bucket_of_broken_json() {
    let lines = strict(|file| {
        file["data"][0]["value"] = json!("[{\"id\": 1,}]");
        file["data"][1]["value"] = json!(" { } {}");
    });

    let why = "starts like JSON but does not parse, so it is served as text:";
    assert_eq!(
        lines,
        [
            format!("\"data[0].value\" {why} trailing comma at line 1 column 11"),
            format!("\"data[1].value\" {why} trailing characters at line 1 column 6"),
        ]
    );
}

/// What follows the first bracket is what tells JSON from text.
#[test]
fn reports_broken_json_by_what_follows_the_first_bracket() {
    for value in [
        "{\"a\" 1}",
        "{\n  \"a\": 1,\n}",
        "{ }}",
        "[{},]",
        "[[1]",
        "[ \"a\",]",
        "[]x",
        "[1,",
        "[-1,]",
        "[true,]",
        "[false",
        "[\n null",
    ] {
        let lines = strict(|file| {
            file["data"][0]["value"] = json!(value);
        });

        assert_eq!(lines.len(), 1, "{value}: {lines:?}");
    }
}

/// A Template may only give JSON once it has run, and other text is meant as text.
#[test]
fn accepts_data_buckets_of_text_and_templates() {
    for value in [
        "",
        "hello, {world}",
        "[a](b)",
        "{note}",
        "{ 'a': 1 }",
        "[nope]",
        "[",
        "{",
        " [1, {\"a\": null}] ",
        "[{{#repeat 2}}1{{/repeat}}]",
    ] {
        let lines = strict(|file| {
            file["data"][0]["value"] = json!(value);
        });

        assert_eq!(lines, [""; 0], "{value}");
    }
}

#[test]
fn names_a_missing_reference_and_the_closest_one() {
    let route = "d9673255-9321-47dd-872c-b1bbdb4f5d4";
    let lines = strict(|file| {
        file["rootChildren"][0]["uuid"] = json!(format!("{route}1"));
        file["routes"][0]["responses"][0]["databucketID"] = json!("userz");
        file["routes"][2]["responses"][0]["body"] = json!("{{dataRaw 'todoz'}}");
    });

    assert_eq!(
        lines,
        [
            format!(
                "\"rootChildren[0].uuid\" names no Route \"{route}1\" of this Environment; \
                 did you mean \"{route}0\"?"
            ),
            "\"routes[0].responses[0].databucketID\" names no Data Bucket \"userz\" of this \
             Environment; did you mean \"users\"?"
                .to_owned(),
            "\"routes[2].responses[0].body\" reads the Data Bucket \"todoz\", which does not exist; \
             did you mean \"todos\"?"
                .to_owned(),
        ]
    );
}

#[test]
fn reports_a_uuid_used_twice() {
    let first = "d9673255-9321-47dd-872c-b1bbdb4f5d40";
    let lines = strict(|file| {
        file["routes"][1]["uuid"] = json!(first);
        file["rootChildren"][1]["uuid"] = json!(first);
        let folder = json!({ "uuid": first, "name": "a", "children": [] });
        file["folders"] = json!([folder, folder]);
    });

    let once = "which is used already, by";
    assert_eq!(
        lines,
        [
            format!("\"routes[1].uuid\" is \"{first}\", {once} \"routes[0].uuid\""),
            format!("\"folders[1].uuid\" is \"{first}\", {once} \"folders[0].uuid\""),
        ]
    );
}

/// Nothing refers to these by UUID, and opening the file gives the second a new one.
#[test]
fn accepts_a_uuid_that_nothing_can_mistake() {
    let lines = strict(|file| {
        file["data"][1]["uuid"] = file["data"][0]["uuid"].clone();
        file["routes"][0]["uuid"] = file["uuid"].clone();
        file["rootChildren"][0]["uuid"] = file["uuid"].clone();
        file["routes"][1]["responses"][0]["uuid"] =
            file["routes"][0]["responses"][0]["uuid"].clone();
    });

    assert_eq!(lines, [""; 0]);
}
