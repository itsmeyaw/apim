//! `mockaw validate`, run as a program.
//!
//! `data/repair.json`, `data/mock1.json` and the expected lines for them are Mockoon's, MIT license,
//! see `THIRD_PARTY_NOTICES.md`.

use std::process::Command;

use serde_json::{Value, json};

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn mockaw(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_mockaw"))
        .args(args)
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data"))
        .output()
        .expect("runs");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("utf-8"),
        stderr: String::from_utf8(output.stderr).expect("utf-8"),
    }
}

const FAILED: &str = "Error: Environments validation failed
Hint: `mockaw skill format` describes the file format.
";

#[test]
fn an_invalid_file_is_listed_problem_by_problem_and_fails() {
    let run = mockaw(&["validate", "--data", "repair.json", "mock1.json"]);

    assert_eq!(
        run.stdout,
        "⨯ Invalid environment: repair.json
  ⨯ \"lastMigration\" is required
  ⨯ \"rootChildren\" is required
  ⨯ \"folders\" is required
  ⨯ \"routes[0].type\" is required
  ⨯ \"routes[0].method\" is required
  ⨯ \"routes[0].responses[0].bodyType\" is required
  ⨯ \"routes[0].responses[0].databucketID\" is required
  ⨯ \"routes[0].responses[0].default\" is required
  ⨯ \"routes[0].responses[0].crudKey\" is required
  ⨯ \"routes[0].responses[0].callbacks\" is required
  ⨯ \"routes[0].responseMode\" is required
  ⨯ \"routes[0].streamingMode\" is required
  ⨯ \"routes[0].streamingInterval\" is required
  ⨯ \"data\" is required
  ⨯ \"callbacks\" is required
✓ Valid environment: mock1.json
"
    );
    assert_eq!(run.stderr, FAILED);
    assert_eq!(run.code, Some(2));
}

#[test]
fn valid_files_succeed_however_they_are_listed() {
    for args in [
        &["validate", "--data", "mock1.json", "mock1.json"][..],
        &["validate", "-d", "mock1.json", "-d", "mock1.json"][..],
    ] {
        let run = mockaw(args);

        assert_eq!(
            run.stdout,
            "✓ Valid environment: mock1.json
✓ Valid environment: mock1.json
✓ All environments are valid
"
        );
        assert_eq!(run.stderr, "");
        assert_eq!(run.code, Some(0));
    }
}

#[test]
fn a_newer_file_is_refused_and_not_changed() {
    let newer =
        include_str!("data/mock1.json").replace("\"lastMigration\": 33", "\"lastMigration\": 34");
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("newer.json");
    std::fs::write(&path, &newer).expect("write");
    let path_text = path.to_str().expect("utf-8");

    let run = mockaw(&["validate", "--data", path_text]);

    assert_eq!(
        run.stdout,
        format!(
            "⨯ Invalid environment: {path_text}\n  ⨯ this file is from a newer version \
             (lastMigration 34, newest supported is 33); update mockaw to open it\n"
        )
    );
    assert_eq!(run.code, Some(2));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), newer);
}

#[test]
fn a_file_that_cannot_be_loaded_stops_the_command() {
    let cases = [
        ("missing.json", "could not load file missing.json: "),
        (
            "../validate.rs",
            "could not load file ../validate.rs: not valid JSON: ",
        ),
        (
            "http://127.0.0.1:1/env.json",
            "could not load file http://127.0.0.1:1/env.json: Cannot fetch the URL: ",
        ),
    ];
    for (file, message) in cases {
        let run = mockaw(&["validate", "--data", "mock1.json", file]);

        assert_eq!(run.stdout, "", "{file}");
        assert!(
            run.stderr.starts_with(&format!("Error: {message}")),
            "{}",
            run.stderr
        );
        assert_eq!(run.code, Some(2), "{file}");
    }
}

#[test]
fn data_is_required() {
    let run = mockaw(&["validate"]);

    assert!(run.stderr.contains("--data"), "{}", run.stderr);
    assert_eq!(run.code, Some(2));
}

/// An Environment File with one mistake of each kind that only `--strict` looks for.
fn mistaken() -> Value {
    let mut file = parse(include_str!("../../../skills/mockaw/assets/example.json"));
    file["prot"] = json!(3000);
    file["routes"][0]["responses"][0]["staus"] = json!(200);
    file["routes"][0]["responses"][0]["headers"] =
        json!([{ "key": "X", "value": "{{#if true}}", "colour": "red" }]);
    file["routes"][0]["responses"][0]["bodyType"] = json!("INLINE");
    file["routes"][0]["responses"][0]["body"] = json!("{{data 'nobody'}} {{data 'users'}}");
    file["routes"][1]["endpoint"] = json!("users/(");
    file["routes"][1]["responses"][0]["body"] = json!("{{#each (range 3)}} {{oops");
    file["routes"][1]["responses"][0]["callbacks"] =
        json!([{ "uuid": "00000000-0000-4000-8000-000000000000", "latency": 0 }]);
    file["routes"][2]["responses"][0]["rules"] = json!([{
        "target": "data_bucket", "modifier": "nothing.0", "value": "1",
        "invert": false, "operator": "equals"
    }]);
    file["routes"][3]["responses"][0]["databucketID"] = json!("gone");
    file
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn parse(json: &str) -> Value {
    serde_json::from_str(json).expect("JSON")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn temporary(name: &str, content: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, content).expect("write");
    path.to_str().expect("utf-8").to_owned()
}

#[test]
fn only_strict_reports_what_the_server_would_stumble_over() {
    let file = temporary("mistaken.json", &mistaken().to_string());

    let plain = mockaw(&["validate", "--data", &file]);
    assert_eq!(plain.code, Some(0), "{}", plain.stdout);

    let strict = mockaw(&["validate", "--strict", "--data", &file]);
    let problems: Vec<&str> = strict.stdout.lines().skip(1).collect();
    assert_eq!(
        problems,
        [
            "  ⨯ \"routes[0].responses[0].headers[0].colour\" is not a known property",
            "  ⨯ \"routes[0].responses[0].staus\" is not a known property; did you mean \"statusCode\"?",
            "  ⨯ \"prot\" is not a known property; did you mean \"port\"?",
            "  ⨯ \"routes[0].responses[0].headers[0].value\" is not a Template: Parse error on line 1: \
             if is not closed",
            "  ⨯ \"routes[0].responses[0].body\" reads the Data Bucket \"nobody\", which does not exist",
            "  ⨯ \"routes[1].endpoint\" cannot be served: Unexpected ( at index 7",
            "  ⨯ \"routes[1].responses[0].body\" is not a Template: Parse error on line 1: unclosed tag",
            "  ⨯ \"routes[1].responses[0].callbacks[0].uuid\" names no Callback \"00000000-0000-4000-8000-000000000000\" of this Environment",
            "  ⨯ \"routes[2].responses[0].rules[0].modifier\" reads the Data Bucket \"nothing\", which \
             does not exist",
            "  ⨯ \"routes[3].responses[0].databucketID\" names no Data Bucket \"gone\" of this Environment",
        ]
    );
    assert_eq!(strict.stderr, FAILED);
    assert_eq!(strict.code, Some(2));
}

#[test]
fn strict_accepts_what_mockaw_and_mockoon_write() {
    let mut as_written = parse(include_str!("data/mock1.json"));
    as_written["routes"][0]["responses"][0]["mockawAsWritten"] = json!(true);
    let as_written = temporary("as-written.json", &as_written.to_string());

    let run = mockaw(&["validate", "--strict", "--data", "mock1.json", &as_written]);

    assert_eq!(run.code, Some(0), "{}", run.stdout);
}

#[test]
fn json_output_is_one_document_for_all_files() {
    let broken = temporary("broken.json", "{");
    let mut typo = parse(include_str!("data/mock1.json"));
    typo["port"] = json!("x");
    let typo = temporary("typo.json", &typo.to_string());

    let run = mockaw(&[
        "validate",
        "--json",
        "--data",
        "mock1.json",
        "missing.json",
        &broken,
        &typo,
    ]);

    let document = parse(&run.stdout);
    assert_eq!(document["valid"], false, "{}", run.stdout);
    let files = &document["files"];
    assert_eq!(
        files[0],
        json!({ "file": "mock1.json", "valid": true, "problems": [] })
    );
    assert_eq!(files[1]["valid"], false);
    assert_eq!(files[1]["problems"][0]["kind"], "unreadable");
    assert_eq!(files[2]["problems"][0]["kind"], "syntax");
    assert_eq!(
        files[3],
        json!({ "file": typo, "valid": false, "problems": [
            { "path": "port", "kind": "schema", "message": "must be a number" }
        ] })
    );
    assert_eq!(run.stderr, FAILED);
    assert_eq!(run.code, Some(2));

    let run = mockaw(&["validate", "--json", "--data", "mock1.json"]);
    assert_eq!(parse(&run.stdout)["valid"], true);
    assert_eq!((run.stderr.as_str(), run.code), ("", Some(0)));
}

/// A file that is there but is no mock can be corrected with the format at hand; one that is not
/// there cannot.
#[test]
fn the_hint_is_for_a_file_that_is_there() {
    let binary = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("binary.json");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).expect("write");
    let binary = binary.to_str().expect("utf-8");

    for json in [&[][..], &["--json"]] {
        for (file, hinted) in [
            (binary, true),
            ("missing.json", false),
            ("http://127.0.0.1:1/env.json", false),
        ] {
            let run = mockaw(&[&["validate", "--data", file][..], json].concat());

            assert_eq!(
                run.stderr.contains("Hint: "),
                hinted,
                "{file} {}",
                run.stderr
            );
            assert_eq!(run.code, Some(2), "{file}");
        }
    }
}

/// As after `| head` has ended: the verdict stays, and nothing is said about the pipe.
#[test]
fn output_into_a_closed_pipe_ends_quietly() {
    let initial = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("piped.json");
    drop(std::fs::remove_file(&initial));
    let initial = initial.to_str().expect("utf-8");
    for (args, code, stderr) in [
        (&["validate", "--data", "mock1.json"][..], 0, ""),
        (&["validate", "--data", "repair.json"], 2, FAILED),
        (&["validate", "--json", "--data", "repair.json"], 2, FAILED),
        (&["skill"], 0, ""),
        (&["skill", "schema"], 0, ""),
        (&["init", initial], 0, ""),
    ] {
        let (reader, writer) = std::io::pipe().expect("pipe");
        drop(reader);

        let output = Command::new(env!("CARGO_BIN_EXE_mockaw"))
            .args(args)
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data"))
            .stdout(writer)
            .output()
            .expect("runs");

        assert_eq!(String::from_utf8_lossy(&output.stderr), stderr, "{args:?}");
        assert_eq!(output.status.code(), Some(code), "{args:?}");
    }
}

/// What `validate --strict` says, line by line, about the example of the guide after `change`.
fn strict_lines(name: &str, change: impl FnOnce(&mut Value)) -> Vec<String> {
    let mut file = parse(include_str!("../../../skills/mockaw/assets/example.json"));
    change(&mut file);
    let file = temporary(name, &file.to_string());
    let run = mockaw(&["validate", "--strict", "--data", &file]);
    let problems = run
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("  ⨯ "));
    problems.map(str::to_owned).collect()
}

#[test]
fn strict_reports_a_parameter_written_the_openapi_way() {
    let lines = strict_lines("braces.json", |file| {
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
fn strict_accepts_other_optional_parts() {
    let lines = strict_lines("optional.json", |file| {
        file["routes"][0]["endpoint"] = json!("users{/:id}");
        file["routes"][1]["endpoint"] = json!("colo{u}r/{:id}/files/{id}.json/a{b}");
        file["routes"][2]["endpoint"] = json!("{/users}/(ab)?");
    });

    assert_eq!(lines, [""; 0]);
}

#[test]
fn strict_reports_calls_of_helpers_there_are_not() {
    let lines = strict_lines("helpers.json", |file| {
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
fn strict_accepts_lookups() {
    let lines = strict_lines("lookups.json", |file| {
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
fn strict_reports_a_data_bucket_of_broken_json() {
    let lines = strict_lines("broken-bucket.json", |file| {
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
fn strict_reports_broken_json_by_what_follows_the_first_bracket() {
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
        let lines = strict_lines("bracket.json", |file| {
            file["data"][0]["value"] = json!(value);
        });

        assert_eq!(lines.len(), 1, "{value}: {lines:?}");
    }
}

/// A Template may only give JSON once it has run, and other text is meant as text.
#[test]
fn strict_accepts_data_buckets_of_text_and_templates() {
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
        let lines = strict_lines("text-bucket.json", |file| {
            file["data"][0]["value"] = json!(value);
        });

        assert_eq!(lines, [""; 0], "{value}");
    }
}

#[test]
fn strict_names_a_missing_reference_and_the_closest_one() {
    let route = "d9673255-9321-47dd-872c-b1bbdb4f5d4";
    let lines = strict_lines("close.json", |file| {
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
fn strict_reports_a_uuid_used_twice() {
    let first = "d9673255-9321-47dd-872c-b1bbdb4f5d40";
    let lines = strict_lines("twice.json", |file| {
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
fn strict_accepts_a_uuid_that_nothing_can_mistake() {
    let lines = strict_lines("shared.json", |file| {
        file["data"][1]["uuid"] = file["data"][0]["uuid"].clone();
        file["routes"][0]["uuid"] = file["uuid"].clone();
        file["rootChildren"][0]["uuid"] = file["uuid"].clone();
        file["routes"][1]["responses"][0]["uuid"] =
            file["routes"][0]["responses"][0]["uuid"].clone();
    });

    assert_eq!(lines, [""; 0]);
}

/// The start of a specification is enough to know it by.
#[test]
fn a_specification_is_named_as_one_with_what_to_do() {
    let spec = [
        (
            "spec.yaml",
            "openapi: 3.0.0\ninfo: {title: t, version: '1'}\npaths: {}\n",
        ),
        ("spec.json", "{\"swagger\": \"2.0\", \"paths\": {}}"),
    ];
    let [yaml, json] = spec.map(|(name, content)| temporary(name, content));
    let told = |file: &str| {
        format!(
            "{file} is an OpenAPI file, not an Environment File; run \
             `mockaw import --input {file} --output FILE` first"
        )
    };

    let run = mockaw(&["validate", "--strict", "--data", &yaml]);
    assert_eq!(
        (run.stdout.as_str(), run.stderr.as_str(), run.code),
        ("", format!("Error: {}\n", told(&yaml)).as_str(), Some(2))
    );

    let run = mockaw(&["validate", "--strict", "--data", &json, "mock1.json"]);
    assert_eq!(
        run.stdout,
        format!(
            "⨯ Invalid environment: {json}\n  ⨯ {}\n✓ Valid environment: mock1.json\n",
            told(&json)
        )
    );
    assert_eq!(run.stderr, "Error: Environments validation failed\n");
    assert_eq!(run.code, Some(2));

    let run = mockaw(&["validate", "--json", "--data", &yaml]);
    let problem = &parse(&run.stdout)["files"][0]["problems"][0];
    assert_eq!(
        *problem,
        json!({ "kind": "openapi", "path": "", "message": told(&yaml) })
    );
}
