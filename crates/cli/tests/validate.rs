//! `mockaw validate`, run as a program.
//!
//! `data/repair.json`, `data/mock1.json` and the expected lines for them are Mockoon's, MIT license,
//! see `THIRD_PARTY_NOTICES.md`.

use std::process::Command;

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
    assert_eq!(run.stderr, "Error: Environments validation failed\n");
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

/// As after `| head` has ended: the verdict stays, and nothing is said about the pipe.
#[test]
fn output_into_a_closed_pipe_ends_quietly() {
    for (file, code, stderr) in [
        ("mock1.json", 0, ""),
        ("repair.json", 2, "Error: Environments validation failed\n"),
    ] {
        let (reader, writer) = std::io::pipe().expect("pipe");
        drop(reader);

        let output = Command::new(env!("CARGO_BIN_EXE_mockaw"))
            .args(["validate", "--data", file])
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data"))
            .stdout(writer)
            .output()
            .expect("runs");

        assert_eq!(String::from_utf8_lossy(&output.stderr), stderr);
        assert_eq!(output.status.code(), Some(code));
    }
}
