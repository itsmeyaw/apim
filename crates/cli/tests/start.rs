//! `mockaw start`, run as a program.
//!
//! The expected messages are Mockoon's, MIT license, see `THIRD_PARTY_NOTICES.md`.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(30);

/// A folder of its own for each test, also used as the home folder.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("start-{name}"));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(&folder).expect("folder");
    folder
}

/// An Environment File with one Route, `GET /api/test`, answering `body`.
fn environment(name: &str, body: &str) -> Value {
    json!({
        "uuid": "70d8639e-ef20-4d52-9749-c47d9ffc5c67",
        "lastMigration": 33,
        "name": name,
        "endpointPrefix": "api",
        "port": 3000,
        "hostname": "",
        "cors": false,
        "headers": [],
        "routes": [{
            "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3",
            "type": "http",
            "method": "get",
            "endpoint": "test",
            "responses": [{ "uuid": "88b0679d-7a00-4875-8d29-e66eece1b539", "body": body }],
        }],
        "rootChildren": [{ "type": "route", "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3" }],
    })
}

/// What is said on stderr of a file with only what [`environment`] has.
const LACKS: &str = "Warning: 28 missing value(s) replaced by the defaults\n";

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn write(folder: &Path, file: &str, content: &Value) {
    std::fs::write(folder.join(file), content.to_string()).expect("write");
}

fn command(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mockaw"));
    command
        .args(args)
        .current_dir(folder)
        .env("HOME", folder)
        .env("USERPROFILE", folder)
        .env_remove("MOCKAW_TOKEN")
        .env_remove("MOCKOON_PRO_TOKEN")
        .env_remove("MOCKAW_ADMIN_API_TOKEN")
        .env_remove("MOCKOON_ADMIN_API_TOKEN")
        .env_remove("MOCKAW_ADMIN_API_CORS_ORIGIN")
        .env_remove("MOCKOON_ADMIN_API_CORS_ORIGIN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// A `mockaw start` that keeps running until dropped.
struct Running {
    child: Child,
    lines: Receiver<String>,
}

impl Running {
    fn new(folder: &Path, args: &[&str]) -> Self {
        Self::spawn(command(folder, args))
    }

    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn spawn(mut command: Command) -> Self {
        let mut child = command.spawn().expect("runs");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        let (send, lines) = channel();
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    /// The next log line.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn line(&self) -> Value {
        let line = self.lines.recv_timeout(PATIENCE).expect("a log line");
        serde_json::from_str(&line).expect("JSON")
    }

    /// Reads lines up to the next "Server started" and returns its port.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn started(&self) -> u16 {
        loop {
            let line = self.line();
            let message = line["message"].as_str().expect("message");
            if let Some(port) = message.strip_prefix("Server started on port ") {
                return port.parse().expect("a port");
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// The status and body of `GET path`.
fn get(port: u16, path: &str) -> (u16, String) {
    get_with(port, path, "")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn get_with(port: u16, path: &str, headers: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let request = format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n{headers}\r\n");
    stream.write_all(request.as_bytes()).expect("sends");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reads");
    let (head, body) = reply.split_once("\r\n\r\n").expect("a head");
    (head[9..12].parse().expect("status"), body.to_owned())
}

/// Runs to the end and returns the exit code, stdout and stderr.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn run(folder: &Path, args: &[&str], input: &str) -> (Option<i32>, String, String) {
    let mut child = command(folder, args).spawn().expect("runs");
    let mut stdin = child.stdin.take().expect("piped");
    stdin.write_all(input.as_bytes()).expect("input");
    drop(stdin);
    let output = child.wait_with_output().expect("ends");
    (
        output.status.code(),
        String::from_utf8(output.stdout).expect("utf-8"),
        String::from_utf8(output.stderr).expect("utf-8"),
    )
}

/// The most memory the program has held, in kB.
#[cfg(target_os = "linux")]
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn peak_memory(process: u32) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{process}/status")).expect("status");
    let peak = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let peak = peak.expect("VmHWM").trim().trim_end_matches(" kB");
    peak.parse().expect("a number")
}

#[cfg(target_os = "linux")]
#[test]
fn a_large_file_is_sent_without_being_held_in_memory() {
    let folder = folder("large-file");
    let size: u64 = 512 << 20;
    let file = std::fs::File::create(folder.join("large.bin"));
    assert!(file.and_then(|file| file.set_len(size)).is_ok());
    let mut large = environment("Large", "");
    large["routes"][0]["responses"][0]["bodyType"] = "FILE".into();
    large["routes"][0]["responses"][0]["filePath"] = "large.bin".into();
    write(&folder, "env.json", &large);
    let server = Running::new(&folder, &["start", "--data", "env.json", "--port", "0"]);
    let port = server.started();

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let request = b"GET /api/test HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n";
    stream.write_all(request).expect("sends");
    let received = std::io::copy(&mut stream, &mut std::io::sink()).expect("reads");

    assert!(received > size, "{received}");
    let peak = peak_memory(server.child.id());
    assert!(peak < 64 * 1024, "{peak} kB");
}

#[test]
fn an_environment_is_served_and_logged_as_json_lines() {
    let folder = folder("logs");
    write(&folder, "env.json", &environment("My Mock/API", "served"));
    let server = Running::new(&folder, &["start", "--data", "env.json", "--port", "0"]);

    let started = server.line();
    let message = started["message"].as_str().expect("message").to_owned();
    let port = message
        .strip_prefix("Server started on port ")
        .expect("started")
        .parse()
        .expect("port");
    // Mockoon's next line.
    let warned = server.line();
    assert_eq!(get(port, "/api/test?x=1"), (200, "served".to_owned()));
    let logged = server.line();

    assert_eq!(warned["level"], "warn");
    let warning = warned["message"].as_str().expect("message");
    let token = warning
        .strip_prefix("Admin API token (auto-generated): ")
        .expect("token");
    assert_eq!(token.len(), 64);
    assert_eq!(logged.get("transaction"), None);

    assert_eq!(started["app"], "mockaw-server");
    assert_eq!(started["level"], "info");
    assert_eq!(started["environmentName"], "My Mock/API");
    assert_eq!(
        started["environmentUUID"],
        "70d8639e-ef20-4d52-9749-c47d9ffc5c67"
    );
    let timestamp = started["timestamp"].as_str().expect("timestamp");
    assert!(
        timestamp.len() == 24 && timestamp.starts_with("20") && timestamp.ends_with('Z'),
        "{timestamp}"
    );
    assert_eq!(logged["message"], "Transaction recorded");
    assert_eq!(logged["requestMethod"], "GET");
    assert_eq!(logged["requestPath"], "/api/test");
    assert_eq!(logged["responseStatus"], 200);
    assert_eq!(logged["requestProxied"], false);
    // The file transport writes the same lines.
    let file = folder.join(".mockaw/logs/my-mock-api.log");
    let file = std::fs::read_to_string(file).expect("log file");
    assert_eq!(file.lines().count(), 3, "{file}");
    assert_eq!(
        serde_json::from_str::<Value>(file.lines().next().expect("line")).expect("JSON"),
        started
    );
}

#[test]
fn several_environments_run_at_once_with_their_overrides() {
    let folder = folder("several");
    write(&folder, "one.json", &environment("one", "1"));
    write(&folder, "two.json", &environment("two", "2"));
    let server = Running::new(
        &folder,
        &[
            "start",
            "-d",
            "one.json",
            "two.json",
            "-p",
            "0",
            "0",
            "-l",
            "127.0.0.1",
            "127.0.0.1",
            "-X",
        ],
    );

    let (one, two) = (server.started(), server.started());

    assert_eq!(get(one, "/api/test").1, "1");
    assert_eq!(get(two, "/api/test").1, "2");
    assert!(!folder.join(".mockaw").exists(), "-X writes no log file");
}

#[test]
fn a_port_in_use_is_a_clear_error() {
    let folder = folder("port");
    write(&folder, "env.json", &environment("taken", "x"));
    let taken = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = taken.local_addr().expect("address").port().to_string();

    let (code, stdout, stderr) = run(
        &folder,
        &["start", "-d", "env.json", "-p", &port, "-l", "127.0.0.1"],
        "",
    );

    let message = format!("Port {port} is already in use");
    assert_eq!(code, Some(2));
    assert_eq!(stderr, format!("{LACKS}Error: {message}\n"));
    let logged: Value = serde_json::from_str(stdout.trim_end()).expect("JSON");
    assert_eq!(logged["level"], "error");
    assert_eq!(logged["message"], message.as_str());
}

#[cfg(target_os = "linux")]
#[test]
fn the_limit_of_open_files_is_raised() {
    let folder = folder("open-files");
    write(&folder, "env.json", &environment("many", "x"));
    let mut shell = Command::new("sh");
    let script = r#"ulimit -S -n 64 && exec "$0" start -d env.json -p 0 -X"#;
    shell
        .args(["-c", script, env!("CARGO_BIN_EXE_mockaw")])
        .current_dir(&folder)
        .env("HOME", &folder)
        .stdout(Stdio::piped());
    let server = Running::spawn(shell);
    server.started();

    let limits = format!("/proc/{}/limits", server.child.id());
    let limits = std::fs::read_to_string(limits).expect("limits");
    let line = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max open files"));
    let mut numbers = line.expect("a line").split_whitespace();
    let mut number = || numbers.next().and_then(|text| text.parse::<u64>().ok());
    let (soft, hard) = (number().expect("soft"), number().expect("hard"));
    assert_eq!(soft, hard.min(10_240));
}

#[test]
fn route_flags_are_applied() {
    let folder = folder("flags");
    write(&folder, "env.json", &environment("flags", "x"));
    let base = ["start", "-d", "env.json", "-p", "0", "-X"];
    let server = Running::new(&folder, &[&base[..], &["--disable-routes", "tes"]].concat());
    assert_eq!(get(server.started(), "/api/test").0, 404);

    let server = Running::new(
        &folder,
        &[
            &base[..],
            &["--enable-route-metadata-headers", "--enable-random-latency"],
            &["--max-request-body-size", "1kb"],
        ]
        .concat(),
    );
    let port = server.started();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    stream
        .write_all(b"GET /api/test HTTP/1.1\r\nHost: t\r\nContent-Length: 1025\r\n\r\n")
        .expect("sends");
    let mut reply = [0; 12];
    stream.read_exact(&mut reply).expect("reads");
    assert_eq!(&reply, b"HTTP/1.1 413");
}

#[test]
fn faker_flags_seed_the_fake_data_and_name_a_locale() {
    let folder = folder("faker");
    let body = "{{faker 'person.fullName'}} {{int}}";
    write(&folder, "env.json", &environment("faker", body));
    let base = ["start", "-d", "env.json", "-p", "0", "-X"];
    let answer = |flags: &[&str]| {
        let server = Running::new(&folder, &[&base[..], flags].concat());
        get(server.started(), "/api/test").1
    };

    let seeded = answer(&["--faker-seed", "-12"]);
    assert_eq!(seeded, answer(&["-s", "-12"]));
    assert_ne!(seeded, answer(&["--faker-seed", "13"]));

    let server = Running::new(&folder, &[&base[..], &["--faker-locale", "fr"]].concat());
    let warning = "Faker locale `fr` is not available, so fake data is in English";
    while server.line()["message"] != warning {}

    let (code, _, stderr) = run(&folder, &[&base[..], &["-c", "xx"]].concat(), "");
    assert_eq!(code, Some(2));
    assert!(stderr.contains("Invalid Faker.js locale"), "{stderr}");
}

#[test]
fn a_bad_body_size_is_refused() {
    let folder = folder("size");
    write(&folder, "env.json", &environment("size", "x"));

    let (code, _, stderr) = run(
        &folder,
        &["start", "-d", "env.json", "--max-request-body-size", "lots"],
        "",
    );

    assert_eq!(code, Some(2));
    assert!(stderr.contains("lots"), "{stderr}");
}

#[test]
fn a_file_without_a_version_is_repaired_only_on_request() {
    let folder = folder("repair");
    let mut old = environment("old", "repaired");
    old.as_object_mut().expect("object").remove("lastMigration");
    write(&folder, "env.json", &old);

    // Without a terminal nobody is asked, even while stdin stays open.
    let mut child = command(&folder, &["start", "-d", "env.json", "-p", "0"])
        .spawn()
        .expect("runs");
    let open = child.stdin.take();
    let (send, ended) = channel();
    thread::spawn(move || send.send(child.wait_with_output()));
    let output = ended.recv_timeout(PATIENCE).expect("ends");
    let output = output.expect("output");
    drop(open);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "Error: env.json does not seem to be a valid Mockoon environment or is too old. \
         Add --repair to let mockaw attempt to repair it.\n"
    );

    let server = Running::new(&folder, &["start", "-d", "env.json", "-p", "0", "--repair"]);
    assert_eq!(get(server.started(), "/api/test").1, "repaired");
}

#[test]
fn a_specification_is_served_with_its_examples_and_warns_on_stderr() {
    let folder = folder("examples");
    let content = |media: Value| json!({ "get": { "responses": { "200": { "content": media } } } });
    let specification = json!({
        "openapi": "3.0.0",
        "paths": {
            "/whole": content(json!({ "application/json": { "example": { "a": "{{ b" } } })),
            "/part": content(json!({ "application/json": { "schema": {
                "type": "object",
                "properties": { "a": { "type": "string", "example": "{{{x}}} {{{{y" } },
            } } })),
            "/none": content(json!({ "application/xml": { "schema": { "type": "object" } } })),
        },
    });
    write(&folder, "api.json", &specification);

    let mut server = Running::new(&folder, &["start", "-d", "api.json", "-p", "0"]);
    let port = server.started();

    assert_eq!(get(port, "/whole").1, "{\n  \"a\": \"{{ b\"\n}");
    assert_eq!(get(port, "/part").1, "{\n  \"a\": \"{{{x}}} {{{{y\"\n}");
    server.child.kill().expect("kills");
    let mut stderr = String::new();
    let pipe = server.child.stderr.as_mut().expect("piped");
    pipe.read_to_string(&mut stderr).expect("reads");
    assert_eq!(
        stderr,
        "Warning: 1 Response(s) with an empty body although the specification describes one: \
         GET /none 200\n"
    );
}

#[test]
fn the_help_answers_the_usual_questions() {
    let folder = folder("help");

    let (code, stdout, _) = run(&folder, &["start", "--help"], "");

    assert_eq!(code, Some(0));
    for said in [
        "0 picks a free port, named by the \"Server started on port\" log line",
        "with their bodies",
        "GET /mockoon-admin/logs lists the requests, oldest first, 10 a page",
        "RANDOM response mode",
    ] {
        assert!(stdout.contains(said), "{said}: {stdout}");
    }
}

#[test]
fn files_that_cannot_be_started_say_why() {
    let folder = folder("bad");
    let mut newer = environment("newer", "x");
    newer["lastMigration"] = json!(34);
    write(&folder, "newer.json", &newer);

    for (file, message) in [
        ("missing.json", "could not load file missing.json: "),
        (
            "cloud://x",
            "could not load file cloud://x: Cloud URLs are no longer supported.",
        ),
    ] {
        let (code, _, stderr) = run(&folder, &["start", "-d", file], "");

        assert_eq!(code, Some(2), "{file}");
        assert!(stderr.starts_with(&format!("Error: {message}")), "{stderr}");
    }
    let (code, _, stderr) = run(&folder, &["start", "-d", "newer.json"], "");
    assert_eq!(code, Some(2));
    assert!(
        stderr.contains("Mockoon parser: this file is from a newer version"),
        "{stderr}"
    );
}

#[test]
fn an_openapi_file_is_served_with_the_files_it_refers_to() {
    let folder = folder("openapi");
    write(
        &folder,
        "pet.json",
        &json!({ "type": "object", "properties": {
        "name": { "type": "string", "example": "Rex" } } }),
    );
    let specification = |reference: &str| {
        json!({ "openapi": "3.0.0", "paths": { "/pet": { "get": {
        "responses": { "200": { "description": "", "content": { "application/json": {
            "schema": { "$ref": reference } } } } } } } } })
    };
    write(&folder, "api.json", &specification("pet.json"));
    let server = Running::new(&folder, &["start", "-d", "api.json", "-p", "0", "-X"]);

    let (status, body) = get(server.started(), "/pet");

    assert_eq!(status, 200);
    assert!(body.contains("Rex"), "{body}");

    // From a URL, what it refers to is fetched from beside it, never read from the disk.
    let beside = json!({ "type": "object", "properties": {
        "name": { "type": "string", "example": "Tom" } } });
    let (whole, part) = (specification("pet.json").to_string(), beside.to_string());
    let url = file_server(move |path| match path {
        "/pet.json" => part.clone(),
        _ => whole.clone(),
    })("api.json");
    let server = Running::new(&folder, &["start", "-d", &url, "-p", "0", "-X"]);
    let (status, body) = get(server.started(), "/pet");
    assert_eq!(status, 200);
    assert!(body.contains("Tom"), "{body}");

    let flag = "--disable-external-refs";
    let server = Running::new(&folder, &["start", "-d", &url, "-p", "0", "-X", flag]);
    let (status, body) = get(server.started(), "/pet");
    assert_eq!(status, 200);
    assert!(!body.contains("Tom"), "{body}");
}

/// Serves `body(path)` to one HTTP request after another and returns the URL of a file name.
/// Names that start with `private` need the token `secret`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn file_server(body: impl Fn(&str) -> String + Send + 'static) -> impl Fn(&str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let mut request = [0; 4096];
            let length = stream.read(&mut request).expect("request");
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let private = request.starts_with("GET /private");
            let status = if private && !request.contains("authorization: Bearer secret") {
                "401 Unauthorized"
            } else {
                "200 OK"
            };
            let path = request.split(' ').nth(1).unwrap_or("");
            let body = body(path);
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).expect("reply");
        }
    });
    move |file| format!("http://{address}/{file}")
}

#[test]
fn data_is_also_taken_from_a_url() {
    let folder = folder("url");
    let body = environment("remote", "from a URL").to_string();
    let urls = file_server(move |_| body.clone());
    let url = urls("private.json");

    let server = Running::new(&folder, &["start", "-d", &url, "-p", "0", "-k", "secret"]);
    assert_eq!(get(server.started(), "/api/test").1, "from a URL");

    let (code, _, stderr) = run(&folder, &["start", "-d", &url, "-p", "0"], "");
    assert_eq!(code, Some(2));
    assert_eq!(
        stderr,
        format!("Error: could not load file {url}: Authentication failed (401).\n")
    );
}

#[test]
fn validate_takes_a_url() {
    let folder = folder("validate-url");
    let url = file_server(|_| include_str!("data/mock1.json").to_owned())("env.json");

    let (code, stdout, stderr) = run(&folder, &["validate", "--data", &url], "");

    assert_eq!(code, Some(0), "{stderr}");
    assert!(
        stdout.starts_with(&format!("✓ Valid environment: {url}\n")),
        "{stdout}"
    );
}

#[test]
fn a_watched_file_is_served_again_after_a_change() {
    let folder = folder("watch");
    write(&folder, "env.json", &environment("watched", "before"));
    let server = Running::new(
        &folder,
        &[
            "start",
            "-d",
            "env.json",
            "-p",
            "0",
            "-X",
            "--watch",
            "--polling-interval",
            "50",
            "--admin-api-token",
            "secret",
        ],
    );
    assert_eq!(get(server.started(), "/api/test").1, "before");

    // A broken file leaves the server running.
    std::fs::write(folder.join("env.json"), "{").expect("write");
    let line = server.line();
    assert_eq!(line["level"], "info", "the request above: {line}");
    let line = server.line();
    assert_eq!(line["level"], "error", "{line}");

    write(
        &folder,
        "env.json",
        &environment("watched", "after the change"),
    );

    let port = server.started();
    assert_eq!(get(port, "/api/test").1, "after the change");
    // The token and the Transactions of before the change are still there.
    let (status, logs) = get_with(port, "/mockoon-admin/logs", BEARER);
    assert_eq!(status, 200);
    let logs: Value = serde_json::from_str(&logs).expect("JSON");
    assert_eq!(logs.as_array().map(Vec::len), Some(2), "{logs}");
}

const BEARER: &str = "Authorization: Bearer secret\r\n";

#[test]
fn a_generated_token_and_the_flags_hold_after_a_change() {
    let folder = folder("watch-kept");
    write(&folder, "env.json", &environment("kept", "{{baseUrl}} old"));
    let args = "start -d env.json -p 0 -X --watch --polling-interval 50 \
        --public-base-url https://example.com";
    let server = Running::new(&folder, &args.split_whitespace().collect::<Vec<_>>());
    // The line of a request may come before it.
    let token = || loop {
        let line = server.line();
        let message = line["message"].as_str().expect("message");
        if let Some(token) = message.strip_prefix("Admin API token (auto-generated): ") {
            break token.to_owned();
        }
    };
    let answer = |port| get(port, "/api/test").1;
    assert_eq!(answer(server.started()), "https://example.com/api old");
    let first = token();

    write(&folder, "env.json", &environment("kept", "{{baseUrl}} new"));

    assert_eq!(answer(server.started()), "https://example.com/api new");
    assert_eq!(token(), first);
}

#[test]
fn a_change_that_cannot_be_served_keeps_what_was_served() {
    let folder = folder("watch-unservable");
    let mut content = environment("watched", "before");
    content["hostname"] = "127.0.0.1".into();
    write(&folder, "env.json", &content);
    let args = "start -d env.json -p 0 -X --watch --polling-interval 50 --admin-api-token secret";
    let server = Running::new(&folder, &args.split(' ').collect::<Vec<_>>());
    assert_eq!(get(server.started(), "/api/test").1, "before");

    // An address no computer has.
    let mut unservable = environment("watched", "after the change");
    unservable["hostname"] = "192.0.2.1".into();
    write(&folder, "env.json", &unservable);

    let port = server.started();
    assert_eq!(get(port, "/api/test").1, "before");
    let (status, logs) = get_with(port, "/mockoon-admin/logs", BEARER);
    assert_eq!(status, 200, "the token is kept");
    let logs: Value = serde_json::from_str(&logs).expect("JSON");
    assert_eq!(logs.as_array().map(Vec::len), Some(2), "{logs}");

    content["routes"][0]["responses"][0]["body"] = "repaired".into();
    write(&folder, "env.json", &content);
    assert_eq!(get(server.started(), "/api/test").1, "repaired");
}

#[test]
fn a_watched_file_edited_while_another_one_loads_is_served_again() {
    let folder = folder("watch-startup");
    write(&folder, "env.json", &environment("edited", "before"));
    write(&folder, "same.json", &environment("same", "same"));
    let (ask, asked) = channel();
    let (answer, answered) = channel::<()>();
    let remote = environment("remote", "remote").to_string();
    let url = file_server(move |_| {
        assert!(ask.send(()).is_ok());
        assert!(answered.recv_timeout(PATIENCE).is_ok());
        remote.clone()
    })("env.json");
    let args = "-p 0 0 0 -X --disable-admin-api --watch --polling-interval 50";
    let mut args: Vec<_> = args.split(' ').collect();
    args.splice(0..0, ["start", "-d", "env.json", "same.json", &url]);
    let server = Running::new(&folder, &args);

    // The URL is asked for once the files before it have been read.
    asked.recv_timeout(PATIENCE).expect("asked");
    write(
        &folder,
        "env.json",
        &environment("edited", "after the change"),
    );
    answer.send(()).expect("answers");
    for _ in 0..3 {
        server.started();
    }

    // Only the edited file is ever served again.
    let restarted = || loop {
        let line = server.line();
        assert_eq!(line["environmentName"], "edited", "{line}");
        let message = line["message"].as_str().expect("message");
        if let Some(port) = message.strip_prefix("Server started on port ") {
            return port.parse().expect("a port");
        }
    };
    assert_eq!(get(restarted(), "/api/test").1, "after the change");
    // By now the other files have been looked at too.
    assert_eq!(server.line()["message"], "Transaction recorded");
    write(&folder, "env.json", &environment("edited", "and once more"));
    assert_eq!(get(restarted(), "/api/test").1, "and once more");
}

#[cfg(unix)]
#[test]
fn log_files_are_only_their_owners_to_read() {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = folder("log-mode");
    write(&folder, "env.json", &environment("private", "x"));
    let server = Running::new(&folder, &["start", "--data", "env.json", "--port", "0"]);
    server.started();

    let mode = |path: &str| {
        let found = std::fs::metadata(folder.join(path)).expect("there");
        found.permissions().mode() & 0o777
    };
    assert_eq!(mode(".mockaw/logs"), 0o700);
    assert_eq!(mode(".mockaw/logs/private.log"), 0o600);
}

#[test]
fn transactions_are_logged_in_full_on_request() {
    for flag in ["--log-transaction", "-t"] {
        let folder = folder("log-transaction");
        write(&folder, "env.json", &environment("full", "served"));
        let args = [
            "start",
            "-d",
            "env.json",
            "-p",
            "0",
            flag,
            "--admin-api-token",
            "x",
        ];
        let server = Running::new(&folder, &args);

        let port = server.started();
        get_with(port, "/api/test", BEARER);
        let logged = server.line();

        assert_eq!(logged["message"], "Transaction recorded");
        let transaction = &logged["transaction"];
        assert_eq!(transaction["request"]["method"], "GET");
        assert_eq!(transaction["request"]["route"], "/api/test");
        assert_eq!(transaction["response"]["body"], "served");
        assert_eq!(transaction["response"]["statusCode"], 200);
        let headers = transaction["request"]["headers"].to_string();
        assert!(headers.contains("Bearer [REDACTED]"), "{headers}");
    }
}

#[test]
fn the_admin_api_is_protected_by_the_given_tokens_or_disabled() {
    let folder = folder("admin");
    write(&folder, "one.json", &environment("one", "1"));
    write(&folder, "two.json", &environment("two", "2"));
    let base = ["start", "-d", "one.json", "two.json", "-p", "0", "0", "-X"];
    let status = |port, token: &str| {
        let header = format!("Authorization: Bearer {token}\r\n");
        get_with(port, "/mockoon-admin/logs", &header).0
    };

    for (tokens, first, second) in [
        (&["--admin-api-token", "a"][..], "a", "a"),
        (&["--admin-api-token", "a,b"], "a", "b"),
        (&["--admin-api-token", "a", "b"], "a", "b"),
    ] {
        let server = Running::new(&folder, &[&base[..], tokens].concat());
        let (one, two) = (server.started(), server.started());
        assert_eq!((status(one, first), status(two, second)), (200, 200));
        assert_eq!(status(one, "wrong"), 401);
    }

    let mut command = command(&folder, &base);
    command.env("MOCKOON_ADMIN_API_TOKEN", "a, b");
    let server = Running::spawn(command);
    let (one, two) = (server.started(), server.started());
    assert_eq!((status(one, "a"), status(two, "b")), (200, 200));

    let disabled = Running::new(&folder, &[&base[..], &["--disable-admin-api"]].concat());
    let one = disabled.started();
    assert_eq!(get(one, "/mockoon-admin/logs").0, 404);
    assert!(
        disabled.line()["message"]
            .as_str()
            .is_some_and(|message| message.starts_with("Server started"))
    );
}

#[test]
fn the_number_of_tokens_has_to_fit() {
    let folder = folder("tokens");
    write(&folder, "one.json", &environment("one", "1"));
    write(&folder, "two.json", &environment("two", "2"));

    let args = [
        "start",
        "-d",
        "one.json",
        "two.json",
        "--admin-api-token",
        "1,2,3",
    ];
    let (code, _, stderr) = run(&folder, &args, "");

    assert_eq!(code, Some(2));
    assert_eq!(
        stderr,
        "Error: The number of provided API tokens (3) must be 1 or match the number of \
         environments (2).\n"
    );
}

#[test]
fn origins_and_the_number_of_logs_are_set_by_flags() {
    let folder = folder("admin-flags");
    write(&folder, "env.json", &environment("admin", "x"));
    let args = [
        "start",
        "-d",
        "env.json",
        "-p",
        "0",
        "-X",
        "--admin-api-token",
        "secret",
        "--admin-api-cors-origin",
        "https://a.example,https://b.example",
        "--max-transaction-logs",
        "1",
    ];
    let server = Running::new(&folder, &args);
    let port = server.started();
    get(port, "/api/first");
    get(port, "/api/second");

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let request = format!(
        "GET /mockoon-admin/logs HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\
         Origin: https://b.example\r\n{BEARER}\r\n"
    );
    stream.write_all(request.as_bytes()).expect("sends");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reads");

    let (head, body) = reply.split_once("\r\n\r\n").expect("a head");
    let allowed = "access-control-allow-origin: https://b.example";
    assert!(head.to_ascii_lowercase().contains(allowed), "{head}");
    let logs: Value = serde_json::from_str(body).expect("JSON");
    assert_eq!(logs.as_array().map(Vec::len), Some(1));
    assert_eq!(logs[0]["request"]["urlPath"], "/api/second");
}

#[test]
fn tls_is_served_unless_disabled() {
    let folder = folder("tls");
    let mut secured = environment("secured", "served");
    secured["tlsOptions"] = json!({ "enabled": true, "type": "CERT", "pfxPath": "",
        "certPath": "", "keyPath": "", "caPath": "", "passphrase": "" });
    write(&folder, "env.json", &secured);
    let base = ["start", "-d", "env.json", "-p", "0", "-X"];

    let server = Running::new(&folder, &[&base[..], &["--disable-tls"]].concat());
    assert_eq!(get(server.started(), "/api/test").1, "served");

    let server = Running::new(&folder, &base);
    let mut stream = TcpStream::connect(("127.0.0.1", server.started())).expect("connects");
    stream
        .write_all(b"GET /api/test HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("sends");
    let mut reply = Vec::new();
    // Closed or reset, without an HTTP answer.
    drop(stream.read_to_end(&mut reply));
    assert!(!reply.starts_with(b"HTTP"), "{reply:?}");
    assert!(folder.join(".mockaw/tls/certificate.pem").is_file());

    secured["tlsOptions"]["certPath"] = json!("gone.pem");
    secured["tlsOptions"]["keyPath"] = json!("gone.pem");
    std::fs::create_dir(folder.join("sub")).expect("folder");
    write(&folder.join("sub"), "env.json", &secured);

    let (code, _, stderr) = run(&folder, &["start", "-d", "sub/env.json", "-p", "0"], "");

    assert_eq!(code, Some(2));
    // Looked for beside the Environment File.
    let file = Path::new("sub").join("gone.pem");
    let message = format!("Error: Cannot serve over TLS with {}: ", file.display());
    assert_eq!(stderr, format!("{LACKS}{message}file not found\n"));
}

#[cfg(unix)]
#[test]
fn a_signal_stops_the_servers_and_succeeds() {
    for signal in ["-INT", "-TERM"] {
        let folder = folder("signal");
        write(&folder, "env.json", &environment("signal", "x"));
        let args = ["start", "-d", "env.json", "-p", "0", "--disable-admin-api"];
        let mut server = Running::new(&folder, &args);
        server.started();

        let pid = server.child.id().to_string();
        let killed = Command::new("kill").args([signal, &pid]).status();
        assert!(killed.expect("kill").success());

        assert_eq!(server.line()["message"], "Server stopped");
        let gave_up = Instant::now() + PATIENCE;
        while server.child.try_wait().expect("waits").is_none() {
            assert!(Instant::now() < gave_up, "still running after {signal}");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(server.child.wait().expect("ended").success(), "{signal}");
    }
}

/// An HTTPS server with a certificate of its own, answering every request with `secure`. Returns
/// its URL and writes the certificate to `certificate`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn tls_target(certificate: &Path) -> String {
    let signed = rcgen::generate_simple_self_signed(["127.0.0.1".to_owned()]).expect("certificate");
    std::fs::write(certificate, signed.cert.pem()).expect("write");
    let key = PrivatePkcs8KeyDer::from(signed.signing_key.serialize_der());
    #[expect(deprecated, reason = "the same provider as the program under test")]
    let provider = rustls::crypto::ring::default_provider();
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![signed.cert.der().clone()], PrivateKeyDer::Pkcs8(key))
        .expect("config");
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let session = ServerConnection::new(Arc::clone(&config)).expect("a session");
            let mut stream = StreamOwned::new(session, stream);
            // Fails when the client does not trust the certificate.
            if stream.read(&mut [0; 4096]).is_ok() {
                let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\
                    Connection: close\r\n\r\nsecure";
                drop(stream.write_all(answer));
                stream.conn.send_close_notify();
                drop(stream.flush());
            }
        }
    });
    format!("https://{address}")
}

#[test]
fn proxy_flags_override_the_environment_and_check_certificates() {
    let folder = folder("proxy");
    let certificate = folder.join("target.pem");
    let mut forwarding = environment("proxy", "own");
    forwarding["proxyHost"] = json!(tls_target(&certificate));
    write(&folder, "off.json", &forwarding);
    forwarding["proxyMode"] = json!(true);
    write(&folder, "on.json", &forwarding);
    let start = |file: &str, flags: &[&str], trusted: Option<&Path>| {
        let base = ["start", "-d", file, "-p", "0", "-l", "127.0.0.1", "-X"];
        let mut command = command(&folder, &[&base[..], flags].concat());
        if let Some(certificate) = trusted {
            command.env("SSL_CERT_FILE", certificate);
        }
        Running::spawn(command)
    };

    let server = start("off.json", &[], None);
    assert_eq!(get(server.started(), "/away").0, 404);
    let server = start("on.json", &["--proxy", "disabled"], None);
    assert_eq!(get(server.started(), "/away").0, 404);

    let server = start("off.json", &["--proxy", "enabled"], None);
    let port = server.started();
    // The line with the generated Admin API token.
    server.line();
    assert_eq!(get(port, "/away"), (200, "secure".to_owned()));
    let logged = server.line();
    assert_eq!(logged["requestProxied"], true);
    assert_eq!(get(port, "/api/test"), (200, "own".to_owned()));

    let server = start("on.json", &["--proxy-verify-tls"], None);
    assert_eq!(get(server.started(), "/away").0, 504);
    let server = start("on.json", &["--proxy-verify-tls"], Some(&certificate));
    assert_eq!(get(server.started(), "/away"), (200, "secure".to_owned()));
}

/// Opens a WebSocket, sends one message, reads the reply and closes without a code.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn talk(port: u16, path: &str, message: &str) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    stream.set_read_timeout(Some(PATIENCE)).expect("sets");
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: t\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).expect("sends");
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).expect("reads");
        head.push(byte[0]);
    }
    // A client masks what it sends; a mask of zeros changes nothing.
    let length = u8::try_from(message.len()).expect("short");
    let frame = [&[0x81, 0x80 | length, 0, 0, 0, 0], message.as_bytes()].concat();
    stream.write_all(&frame).expect("sends");
    let mut reply = vec![0; 2 + message.len()];
    stream.read_exact(&mut reply).expect("reads");
    stream.write_all(&[0x88, 0x80, 0, 0, 0, 0]).expect("closes");
    drop(stream.read_to_end(&mut Vec::new()));
}

#[test]
fn web_socket_traffic_is_logged_as_mockoon_logs_it() {
    let folder = folder("web-socket");
    let mut file = environment("socket", "{{bodyRaw}}");
    file["routes"][0]["type"] = "ws".into();
    write(&folder, "env.json", &file);
    for full in [false, true] {
        let mut args = vec!["start", "-d", "env.json", "-p", "0", "--disable-admin-api"];
        args.extend(full.then_some("--log-transaction"));
        let server = Running::new(&folder, &args);
        talk(server.started(), "/api/test", "hello");

        let [opened, received, closed] = [server.line(), server.line(), server.line()];
        assert_eq!(opened["message"], "New WebSocket connection");
        assert_eq!(opened["url"], "/api/test");
        assert_eq!(opened["routeUUID"], "61ec2669-447e-4b55-a22b-2a1fda1e8da3");
        assert_eq!(received["message"], "WebSocket message received");
        assert_eq!(received["websocketUuid"], opened["websocketUuid"]);
        assert_eq!(closed["message"], "WebSocket closed");
        assert_eq!(closed["code"], 1005);
        assert_eq!(closed["reason"], "");
        assert_eq!(received["messageData"] == "hello", full);
        assert_eq!(
            closed["inflightRequest"]["request"]["urlPath"] == "/api/test",
            full
        );
    }
}

#[test]
fn callbacks_are_logged_and_limited_by_the_depth_flag() {
    let folder = folder("callbacks");
    let mut calling = environment("calling", "served");
    calling["routes"][0]["responses"][0]["callbacks"] =
        json!([{ "uuid": "5b0e6a1d-3c40-4f2b-9a53-1f0f6c6d2a11", "latency": 0 }]);
    calling["callbacks"] = json!([{
        "uuid": "5b0e6a1d-3c40-4f2b-9a53-1f0f6c6d2a11",
        "id": "abcd", "name": "again", "documentation": "", "method": "get",
        "uri": "/test", "headers": [], "bodyType": "INLINE", "body": "",
    }]);
    write(&folder, "env.json", &calling);
    let args = ["start", "-d", "env.json", "-p", "0", "-t"];
    let server = Running::new(
        &folder,
        &[&args[..], &["--max-callback-depth", "1"]].concat(),
    );

    get_with(server.started(), "/api/test", "");
    // The request, the Callback's own request, its answer and why it goes no further.
    let lines: Vec<Value> = std::iter::repeat_with(|| server.line())
        .filter(|line| line["level"] != "warn")
        .take(4)
        .collect();

    let invoked = lines
        .iter()
        .find(|line| line["message"] == "Callback invoked")
        .expect("invoked");
    assert_eq!(invoked["callbackName"], "again");
    assert_eq!(invoked["callbackMethod"], "get");
    assert_eq!(invoked["callbackStatus"], 200);
    let url = invoked["callbackUrl"].as_str().expect("url");
    assert!(url.ends_with("/api/test"), "{url}");
    assert_eq!(invoked["callback"]["responseBody"], "served");
    assert!(lines.iter().any(|line| {
        let message = line["message"].as_str();
        message.is_some_and(|message| message.contains("Max callback depth reached (1)"))
    }));
}

/// The file `mockaw init` writes, after `change`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn initial(folder: &Path, file: &str, change: impl FnOnce(&mut Value)) {
    assert_eq!(run(folder, &["init", file], "").0, Some(0));
    let written = std::fs::read_to_string(folder.join(file)).expect("read");
    let mut environment = serde_json::from_str(&written).expect("JSON");
    change(&mut environment);
    write(folder, file, &environment);
}

#[test]
fn says_once_on_stderr_that_the_strict_check_finds_problems() {
    let folder = folder("problems");
    let misspell = |file: &mut Value| {
        let response = &mut file["routes"][0]["responses"][0];
        response["statuscode"] = response["statusCode"].take();
        response
            .as_object_mut()
            .into_iter()
            .for_each(|response| drop(response.remove("statusCode")));
    };
    initial(&folder, "good.json", |_| {});
    initial(&folder, "it's a mock.json", misspell);
    // Mockaw brings an older file up to date, so what it lacks is no fault of it.
    initial(&folder, "old.json", |file| {
        file["lastMigration"] = json!(32);
        misspell(file);
    });
    write(
        &folder,
        "api.json",
        &json!({ "openapi": "3.0.0", "paths": {} }),
    );
    let files = ["good.json", "it's a mock.json", "old.json", "api.json"];
    let ports = ["-p", "0", "0", "0", "0"];

    let mut server = Running::new(&folder, &[&["start", "-d"][..], &files, &ports].concat());
    let first = server.started();
    for _ in 1..files.len() {
        server.started();
    }

    assert_eq!(get(first, "/users").0, 200);
    let (send, lines) = channel();
    let stderr = BufReader::new(server.child.stderr.take().expect("piped"));
    thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            drop(send.send(line));
        }
    });
    // A shell of POSIX reads the first as the name; `cmd` and PowerShell, the second.
    let named = if cfg!(windows) {
        r#""it's a mock.json""#
    } else {
        r"'it'\''s a mock.json'"
    };
    // One for each of the two files that lack it, as they are opened.
    for _ in 0..2 {
        assert_eq!(
            lines.recv_timeout(PATIENCE).expect("a line"),
            "Warning: 1 missing value(s) replaced by the defaults"
        );
    }
    assert_eq!(
        lines.recv_timeout(PATIENCE).expect("a line"),
        format!(
            "Warning: 2 problems found; list them with `mockaw validate --strict --data {named}`"
        )
    );
    server.child.kill().expect("kills");
    assert_eq!(lines.iter().collect::<Vec<_>>(), [""; 0]);
    let log = std::fs::read_to_string(folder.join(".mockaw/logs/example.log")).expect("a log");
    assert!(!log.contains("problem"), "{log}");
}
