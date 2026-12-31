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
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn get(port: u16, path: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let request = format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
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
    assert_eq!(get(port, "/api/test?x=1"), (200, "served".to_owned()));
    let logged = server.line();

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
    assert_eq!(file.lines().count(), 2, "{file}");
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
    assert_eq!(stderr, format!("Error: {message}\n"));
    let logged: Value = serde_json::from_str(stdout.trim_end()).expect("JSON");
    assert_eq!(logged["level"], "error");
    assert_eq!(logged["message"], message.as_str());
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

    let (code, stdout, stderr) = run(&folder, &["start", "-d", "env.json", "-p", "0"], "n\n");

    assert_eq!(code, Some(2));
    assert_eq!(
        stdout,
        "? \"old\" does not seem to be a valid Mockoon environment or is too old. \
         Let mockaw attempt to repair it? (y/n) "
    );
    assert!(stderr.contains("too old or damaged"), "{stderr}");

    for (flag, answer) in [("--repair", ""), ("-X", "yes\n")] {
        let mut server = Running::new(&folder, &["start", "-d", "env.json", "-p", "0", flag]);
        let mut stdin = server.child.stdin.take().expect("piped");
        stdin.write_all(answer.as_bytes()).expect("answer");
        drop(stdin);
        // The question and the first log line share a line.
        let line = server.lines.recv_timeout(PATIENCE).expect("a line");
        assert!(line.contains("Server started on port "), "{line}");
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
    assert_eq!(stderr, format!("{message}file not found\n"));
}

#[cfg(unix)]
#[test]
fn a_signal_stops_the_servers_and_succeeds() {
    for signal in ["-INT", "-TERM"] {
        let folder = folder("signal");
        write(&folder, "env.json", &environment("signal", "x"));
        let mut server = Running::new(&folder, &["start", "-d", "env.json", "-p", "0"]);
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
    assert_eq!(get(port, "/away"), (200, "secure".to_owned()));
    let logged = server.line();
    assert_eq!(logged["requestProxied"], true);
    assert_eq!(get(port, "/api/test"), (200, "own".to_owned()));

    let server = start("on.json", &["--proxy-verify-tls"], None);
    assert_eq!(get(server.started(), "/away").0, 504);
    let server = start("on.json", &["--proxy-verify-tls"], Some(&certificate));
    assert_eq!(get(server.started(), "/away"), (200, "secure".to_owned()));
}
