//! `mockaw dockerize`, run as a program.
//!
//! The first case and the expected messages are Mockoon's, MIT license, see
//! `THIRD_PARTY_NOTICES.md`.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

const IMAGE: &str = concat!("ghcr.io/itsmeyaw/mockaw:", env!("CARGO_PKG_VERSION"));

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dockerize-{name}"));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(&folder).expect("folder");
    folder
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn write(folder: &Path, file: &str, content: &str) {
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    std::fs::write(path, content).expect("write");
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn read(folder: &Path, file: &str) -> String {
    std::fs::read_to_string(folder.join(file)).expect("read")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn mockaw(folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mockaw"))
        .args(args)
        .current_dir(folder)
        .env("HOME", folder)
        .env("USERPROFILE", folder)
        .output()
        .expect("runs")
}

/// Answers one request with `body` and returns the URL to ask.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn serve_once(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut request = [0; 4096];
        let read = stream.read(&mut request).expect("request");
        assert!(read > 0);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .expect("answer");
    });
    format!("http://{address}/samples/generate-mock-data.json?token=a.b")
}

#[test]
fn writes_a_dockerfile_and_copies_the_data_files() {
    let folder = folder("copies");
    write(&folder, "mock1.json", "one");
    write(&folder, "mock1noext", "two");
    let url = serve_once("three");

    let output = mockaw(
        &folder,
        &[
            "dockerize",
            "--log-transaction",
            "--data",
            "./mock1.json",
            "./mock1noext",
            &url,
            "--port",
            "3010",
            "3011",
            "3012",
            "--output",
            "./tmp/Dockerfile",
        ],
    );

    assert!(output.status.success(), "{output:?}");
    let expected = format!(
        r#"FROM {IMAGE}
COPY --chown=65532:65532 ./mock1.json ./mock1.json
COPY --chown=65532:65532 ./mock1noext.json ./mock1noext.json
COPY --chown=65532:65532 ./generate-mock-data.json ./generate-mock-data.json

EXPOSE 3010 3011 3012

ENTRYPOINT ["mockaw","start","--disable-log-to-file","--data","./mock1.json","./mock1noext.json","./generate-mock-data.json","--port","3010","3011","3012","--log-transaction"]

# Usage: docker run -p <host_port>:<container_port> mockaw-test
"#
    );
    assert_eq!(read(&folder, "tmp/Dockerfile"), expected);
    assert_eq!(read(&folder, "tmp/mock1.json"), "one");
    assert_eq!(read(&folder, "tmp/mock1noext.json"), "two");
    assert_eq!(read(&folder, "tmp/generate-mock-data.json"), "three");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with("Dockerfile was generated and saved to "),
        "{stdout}"
    );
    for line in [
        "    docker build -t mockaw-image .\n",
        "    docker run -d -p 3010:3010 -p 3011:3011 -p 3012:3012 mockaw-image\n",
    ] {
        assert!(stdout.contains(line), "{stdout}");
    }
}

#[test]
fn refuses_a_port_count_that_differs_from_the_file_count() {
    let folder = folder("mismatch");
    write(&folder, "a.json", "a");

    let output = mockaw(
        &folder,
        &[
            "dockerize",
            "-d",
            "a.json",
            "-p",
            "1",
            "2",
            "-o",
            "out/Dockerfile",
        ],
    );

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "Error: The number of ports and data files must match\n"
    );
    assert!(!folder.join("out/Dockerfile").exists());
}

#[test]
fn gives_each_data_file_its_own_safe_name() {
    let folder = folder("names");
    write(&folder, "a/data.json", "a");
    write(&folder, "b/Data.json", "b");
    write(&folder, "my $mock.yaml", "c");

    let output = mockaw(
        &folder,
        &[
            "dockerize",
            "-d",
            "a/data.json",
            "b/Data.json",
            "my $mock.yaml",
            "-p",
            "1",
            "2",
            "3",
            "-o",
            "out/Dockerfile",
        ],
    );

    assert!(output.status.success(), "{output:?}");
    let dockerfile = read(&folder, "out/Dockerfile");
    assert!(
        dockerfile.contains(r#""--data","./data.json","./Data-1.json","./my--mock.json","--port""#),
        "{dockerfile}"
    );
    assert_eq!(read(&folder, "out/data.json"), "a");
    assert_eq!(read(&folder, "out/Data-1.json"), "b");
    assert_eq!(read(&folder, "out/my--mock.json"), "c");
}

#[test]
fn never_changes_a_data_file() {
    let folder = folder("in-place");
    write(&folder, "data.json", "mine");

    // Beside the data file, the copy is the file itself.
    let output = mockaw(
        &folder,
        &[
            "dockerize",
            "-d",
            "data.json",
            "-p",
            "1",
            "-o",
            "Dockerfile",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&folder, "data.json"), "mine");

    // Another file of the same name would take its place.
    write(&folder, "other/data.json", "theirs");
    let output = mockaw(
        &folder,
        &[
            "dockerize",
            "-d",
            "other/data.json",
            "data.json",
            "-p",
            "1",
            "2",
            "-o",
            "Dockerfile",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(read(&folder, "data.json"), "mine");

    // So would the Dockerfile itself.
    let output = mockaw(
        &folder,
        &["dockerize", "-d", "data.json", "-p", "1", "-o", "data.json"],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(read(&folder, "data.json"), "mine");
}

/// Scripts for Mockoon's image may pass the flag its entrypoint already has.
#[test]
fn start_takes_disable_log_to_file_twice() {
    let folder = folder("twice");

    let output = mockaw(
        &folder,
        &["start", "-X", "--disable-log-to-file", "-d", "no.json"],
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("could not load file no.json"), "{stderr}");
}
