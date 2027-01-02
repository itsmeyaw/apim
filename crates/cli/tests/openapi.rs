//! `mockaw import` and `mockaw export`, run as a program.
//!
//! The files in `data/openapi/` are Mockoon's, MIT license, see `THIRD_PARTY_NOTICES.md`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/openapi");

/// A folder for one test's output, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("mockaw-openapi-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).expect("creates");
        Self(path)
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn mockaw(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mockaw"))
        .args(args)
        .current_dir(DATA)
        .output()
        .expect("runs")
}

fn succeeds(args: &[&str], stderr: &str) {
    let run = mockaw(args);
    assert_eq!(
        (
            run.status.code(),
            String::from_utf8_lossy(&run.stderr).as_ref()
        ),
        (Some(0), stderr),
        "{args:?}"
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "");
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn without_ids(text: &str) -> Value {
    fn clear(value: &mut Value) {
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    if key == "uuid" {
                        *value = Value::Null;
                    } else {
                        clear(value);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(clear),
            _ => {}
        }
    }
    let mut value = serde_json::from_str(text).expect("json");
    clear(&mut value);
    value
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_imports_petstore(input: &str, flags: &[&str], name: &str) -> String {
    let folder = Folder::new(name);
    let output = folder.file("out.json");
    let mut args = vec!["import", "--input", input, "--output", &output];
    args.extend(flags);
    let routes = "3 Routes under /v1";
    succeeds(&args, &format!("Wrote {output}: {routes}\n"));

    let imported = fs::read_to_string(&output).expect("written");
    let expected = fs::read_to_string(format!("{DATA}/petstore-imported.json")).expect("reads");
    let actual = without_ids(&imported);
    let mut expected = without_ids(&expected);
    expected["lastMigration"] = actual["lastMigration"].clone();
    assert_eq!(actual, expected);
    imported
}

#[test]
fn imports_json_on_one_line() {
    let imported = assert_imports_petstore("petstore.json", &[], "json");

    assert!(!imported.contains('\n'));
}

#[test]
fn imports_yaml_prettified() {
    let imported = assert_imports_petstore("petstore.yaml", &["--prettify"], "yaml");

    assert!(imported.starts_with("{\n  "));
}

#[test]
fn import_takes_short_flags_and_disables_external_references() {
    let folder = Folder::new("short");
    let input = folder.file("api.json");
    let output = folder.file("out.json");
    fs::write(
        &input,
        r#"{"openapi": "3.0.0", "paths": {"/a": {"get": {"responses": {"200": {"content":
            {"application/json": {"schema": {"$ref": "missing.json"}}}}}}}}}"#,
    )
    .expect("writes");

    let args = [
        "import",
        "-i",
        &input,
        "-o",
        &output,
        "-p",
        "--disable-external-refs",
    ];
    succeeds(&args, &format!("Wrote {output}: 1 Route under /\n"));

    let run = mockaw(&["import", "-i", &input, "-o", &output]);
    assert_eq!(run.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("cannot load $ref missing.json"), "{stderr}");
}

#[test]
fn an_import_of_too_many_documents_is_refused() {
    let folder = Folder::new("documents");
    let input = folder.file("api.json");
    let output = folder.file("out.json");
    let parts: Vec<String> = (0..1000)
        .map(|part| {
            fs::write(folder.0.join(format!("{part}.json")), "{}").expect("writes");
            format!(r#""x{part}": {{"$ref": "{part}.json"}}"#)
        })
        .collect();
    fs::write(
        &input,
        format!(
            r#"{{"openapi": "3.0.0", "paths": {{}}, {}}}"#,
            parts.join(",")
        ),
    )
    .expect("writes");

    let run = mockaw(&["import", "-i", &input, "-o", &output]);

    assert_eq!(run.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("over the limit of 1000 documents"),
        "{stderr}"
    );
    assert!(!folder.0.join("out.json").exists());
}

#[test]
fn a_broken_file_is_reported_and_nothing_is_written() {
    let folder = Folder::new("broken");
    let input = folder.file("broken.yaml");
    let output = folder.file("out.json");
    fs::write(&input, "openapi: [").expect("writes");

    let run = mockaw(&["import", "-i", &input, "-o", &output]);

    assert_eq!(run.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.starts_with(
            "Error: This file is not a valid OpenAPI specification (JSON or YAML v2.0.0 and \
             v3.0.0) or Mockoon environment:\nOpenAPI parser: Invalid JSON or YAML format: "
        ),
        "{stderr}"
    );
    assert!(!PathBuf::from(output).exists());
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_exports(flags: &[&str], expected: &str, name: &str) -> String {
    let folder = Folder::new(name);
    let output = folder.file("out");
    let mut args = vec!["export", "--input", "mock-export.json", "--output", &output];
    args.extend(flags);
    succeeds(&args, "");

    let exported = fs::read_to_string(&output).expect("written");
    let expected = fs::read_to_string(format!("{DATA}/{expected}")).expect("reads");
    if expected.starts_with('{') {
        let actual: Value = serde_json::from_str(&exported).expect("json");
        let expected: Value = serde_json::from_str(&expected).expect("json");
        assert_eq!(actual, expected);
    } else {
        assert_eq!(exported, expected);
    }
    exported
}

#[test]
fn exports_json_on_one_line_by_default() {
    let exported = assert_exports(&[], "mock-exported.json", "export");

    assert!(!exported.contains('\n'));
}

#[test]
fn exports_prettified_json() {
    let flags = ["--format", "json", "--prettify"];
    let exported = assert_exports(&flags, "mock-exported-prettified.json", "pretty");

    assert!(exported.starts_with("{\n  "));
}

#[test]
fn exports_yaml() {
    assert_exports(&["-f", "yaml"], "mock-exported.yaml", "export-yaml");
}

#[test]
fn export_refuses_another_format_and_a_url() {
    let folder = Folder::new("refused");
    let output = folder.file("out");

    let format = mockaw(&[
        "export",
        "-i",
        "mock-export.json",
        "-o",
        &output,
        "-f",
        "xml",
    ]);
    let url = mockaw(&["export", "-i", "http://127.0.0.1:1/a.json", "-o", &output]);

    assert_eq!(format.status.code(), Some(2));
    assert_eq!(url.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&url.stderr);
    let expected = "Error: could not load file http://127.0.0.1:1/a.json: Cannot fetch the URL: ";
    assert!(stderr.starts_with(expected), "{stderr}");
}

/// Two Responses describe a body, one of which cannot be had.
const EXAMPLES: &str = r#"{"openapi": "3.0.0", "paths": {"/a": {"get": {"responses": {
    "200": {"content": {"application/json": {"examples": {
        "here": {"value": {"a": 1}},
        "far": {"externalValue": "http://127.0.0.1:1/a.json"}}}}},
    "404": {"content": {"application/xml": {"schema": {"type": "object"}}}}}}}}}"#;

#[test]
fn import_says_on_stderr_what_it_left_out() {
    let folder = Folder::new("warnings");
    let input = folder.file("api.json");
    let output = folder.file("out.json");
    fs::write(&input, EXAMPLES).expect("writes");

    let run = mockaw(&["import", "-i", &input, "-o", &output]);

    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&run.stderr),
        format!(
            "Warning: 1 Response(s) with an empty body although the specification describes one: \
             GET /a 404\n\
             Warning: 1 example(s) with externalValue not fetched: GET /a 200 far\n\
             Wrote {output}: 1 Route under /\n"
        )
    );
    let imported = without_ids(&fs::read_to_string(&output).expect("written"));
    assert_eq!(
        imported["routes"][0]["responses"][0]["body"],
        "{\n  \"a\": 1\n}"
    );
}

#[test]
fn import_says_on_stderr_what_it_replaced() {
    let folder = Folder::new("repairs");
    let input = folder.file("env.json");
    let output = folder.file("out.json");
    let written = fs::read_to_string(format!("{DATA}/mock-export.json")).expect("reads");
    let mut file: Value = serde_json::from_str(&written).expect("json");
    file["port"] = "abc".into();
    fs::write(&input, file.to_string()).expect("writes");

    let run = mockaw(&["import", "-i", &input, "-o", &output]);

    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "");
    let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(
        stderr.starts_with("Warning: \"port\" must be a number, so it is now 3000\nWrote "),
        "{stderr}"
    );

    // Many are invalid and one is missing: the first ten are named and the others counted.
    let response = |status: &str| serde_json::json!({ "statusCode": status });
    file["routes"][0]["responses"] = (0..11).map(|_| response("x")).collect();
    file.as_object_mut().expect("an object").remove("latency");
    fs::write(&input, file.to_string()).expect("writes");
    let run = mockaw(&["export", "-i", &input, "-o", &output]);
    let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
    assert_eq!(run.status.code(), Some(0), "{stderr}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 12, "{stderr}");
    assert_eq!(
        lines[1],
        "Warning: \"routes[0].responses[0].statusCode\" must be a number, so it is now 200"
    );
    assert_eq!(lines[10], "Warning: 2 more invalid value(s) replaced");
    // Each Response has 17 properties, of which one is there.
    assert_eq!(
        lines[11],
        "Warning: 177 missing value(s) replaced by the defaults"
    );
}

/// A pipe nothing reads, as after `| head` has ended.
#[cfg(unix)]
#[test]
fn output_into_a_closed_pipe_ends_quietly() {
    let (reader, writer) = std::io::pipe().expect("pipe");
    drop(reader);

    let run = Command::new(env!("CARGO_BIN_EXE_mockaw"))
        .args(["export", "-i", "mock-export.json", "-o", "/dev/stdout"])
        .current_dir(DATA)
        .stdout(writer)
        .output()
        .expect("runs");

    assert_eq!(String::from_utf8_lossy(&run.stderr), "");
    assert_eq!(run.status.code(), Some(0));
}
