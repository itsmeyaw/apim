//! Responses whose body is a file.
//!
//! Some cases are those of Mockoon's file serving tests, MIT licence, see
//! `THIRD_PARTY_NOTICES.md`.

use std::fs;
use std::path::{Path, PathBuf};

use mockaw_server::{Event, Options};
use serde_json::{Value, json};

use crate::support::{Reply, Server, environment, send, start_with, uuid};

/// A folder of its own for one test, holding `files`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("files-{name}"));
    if folder.exists() {
        fs::remove_dir_all(&folder).expect("removes");
    }
    fs::create_dir_all(&folder).expect("creates");
    for (name, content) in files {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().expect("parent")).expect("creates");
        fs::write(file, content).expect("writes");
    }
    folder
}

/// A Route at `endpoint` whose Response sends `path`. `changes` replaces properties of the
/// Response.
fn file_route(endpoint: &str, path: &str, changes: Value) -> Value {
    let mut response = json!({
        "uuid": uuid(&format!("{endpoint} {path}")), "body": "", "statusCode": 200,
        "default": true, "bodyType": "FILE", "filePath": path,
    });
    if let (Some(target), Value::Object(changes)) = (response.as_object_mut(), changes) {
        target.extend(changes);
    }
    json!({
        "uuid": uuid(&format!("route {endpoint}")), "type": "http", "method": "all",
        "endpoint": endpoint, "responses": [response],
    })
}

async fn serving(folder: &Path, routes: &[Value], changes: Value) -> Server {
    let options = Options {
        folder: folder.to_owned(),
        ..Options::default()
    };
    start_with(environment(routes, changes), options).await
}

/// A server whose one Route, at `/f`, sends `path`.
async fn one(folder: &Path, path: &str, changes: Value) -> Server {
    serving(folder, &[file_route("f", path, changes)], json!({})).await
}

async fn get_with(server: &Server, path: &str, headers: &str) -> Reply {
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n{headers}\r\n");
    send(server.address(), &request).await
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn errors(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock").clone();
    events
        .into_iter()
        .filter_map(|event| match event {
            Event::Error { message, .. } => Some(message),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_file_is_sent_as_an_attachment_with_the_type_of_its_name() {
    let folder = folder("attachment", &[("test.data", b"a\0b"), ("a b.png", b"png")]);
    let routes = [
        file_route("f", "test.data", json!({})),
        file_route("png", "./a b.png", json!({})),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    let reply = server.get("/f").await;
    assert_eq!((reply.status, reply.body.as_slice()), (200, &b"a\0b"[..]));
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"test.data\"")
    );
    assert_eq!(reply.header("content-length"), Some("3"));
    assert_eq!(reply.header("content-type"), None);
    assert_eq!(reply.header("etag"), None);
    assert_eq!(reply.header("last-modified"), None);
    assert_eq!(reply.header("accept-ranges"), None);

    let reply = server.get("/png").await;
    assert_eq!(reply.header("content-type"), Some("image/png"));
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"a%20b.png\"")
    );
}

#[tokio::test]
async fn a_file_name_is_percent_encoded_in_the_disposition() {
    let folder = folder("utf8", &[("おはよう.data", b"x")]);
    let server = one(&folder, "おはよう.data", json!({})).await;

    assert_eq!(
        server.get("/f").await.header("content-disposition"),
        Some("attachment; filename=\"%E3%81%8A%E3%81%AF%E3%82%88%E3%81%86.data\"")
    );
}

#[tokio::test]
async fn a_file_sent_as_the_body_has_no_disposition() {
    let folder = folder("as-body", &[("a.pdf", b"pdf")]);
    let server = one(&folder, "a.pdf", json!({ "sendFileAsBody": true })).await;

    let reply = server.get("/f").await;
    assert_eq!(reply.header("content-type"), Some("application/pdf"));
    assert_eq!(reply.header("content-disposition"), None);
    assert_eq!(reply.text(), "pdf");
}

#[tokio::test]
async fn the_type_of_the_response_wins_over_that_of_the_file_and_the_environment_does_not() {
    let folder = folder("types", &[("a.png", b"x")]);
    let own = json!({ "headers": [{ "key": "content-type", "value": "a/b" }] });
    let routes = [
        file_route("own", "a.png", own),
        file_route("f", "a.png", json!({})),
    ];
    let changes = json!({ "headers": [{ "key": "Content-Type", "value": "application/json" }] });
    let server = serving(&folder, &routes, changes).await;

    assert_eq!(server.get("/own").await.header("content-type"), Some("a/b"));
    assert_eq!(
        server.get("/f").await.header("content-type"),
        Some("image/png")
    );
}

#[tokio::test]
async fn head_and_the_status_of_the_response_apply_to_a_file() {
    let folder = folder("status", &[("a.bin", b"12345")]);
    let routes = [
        file_route("f", "a.bin", json!({ "statusCode": 201 })),
        file_route("none", "a.bin", json!({ "statusCode": 204 })),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    let reply = server.request("HEAD", "/f").await;
    assert_eq!((reply.status, reply.body.len()), (201, 0));
    assert_eq!(reply.header("content-length"), Some("5"));

    let reply = server.get("/none").await;
    assert_eq!((reply.status, reply.body.len()), (204, 0));
}

#[tokio::test]
async fn a_range_gives_that_part() {
    let folder = folder(
        "ranges",
        &[("a.txt", b"0123456789"), ("a.bin", b"0123456789")],
    );
    let routes = [
        file_route("f", "a.bin", json!({})),
        file_route(
            "txt",
            "a.txt",
            json!({ "disableTemplating": true,
            "headers": [{ "key": "Content-Type", "value": "a/b" }] }),
        ),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    for (range, body, content_range) in [
        ("bytes=2-4", "234", "bytes 2-4/10"),
        ("bytes=7-", "789", "bytes 7-9/10"),
        ("bytes=-3", "789", "bytes 7-9/10"),
        ("bytes=8-100", "89", "bytes 8-9/10"),
        ("bytes=0-0", "0", "bytes 0-0/10"),
        // Only the first part that can be given.
        ("bytes=4-5,0-1", "45", "bytes 4-5/10"),
        ("bytes=20-30, 0-1", "01", "bytes 0-1/10"),
        // The unit is not looked at.
        ("lines= 1 - 2 ", "12", "bytes 1-2/10"),
    ] {
        let reply = get_with(&server, "/f", &format!("Range: {range}\r\n")).await;
        assert_eq!((reply.status, reply.text()), (206, body), "{range}");
        assert_eq!(
            reply.header("content-range"),
            Some(content_range),
            "{range}"
        );
        assert_eq!(reply.header("accept-ranges"), Some("bytes"), "{range}");
        assert_eq!(
            reply.header("content-length"),
            Some(body.len().to_string().as_str()),
            "{range}"
        );
    }
    // Mockoon gives the type of the file to a part.
    let reply = get_with(&server, "/txt", "Range: bytes=0-1\r\n").await;
    assert_eq!(
        reply.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    // Mockoon sends no validators, so `If-Range` changes nothing.
    let reply = get_with(&server, "/f", "Range: bytes=0-1\r\nIf-Range: \"x\"\r\n").await;
    assert_eq!(reply.status, 206);
}

#[tokio::test]
async fn a_range_that_cannot_be_given_is_416_and_a_malformed_one_400() {
    let folder = folder(
        "bad-ranges",
        &[("a.bin", b"0123456789"), ("empty.bin", b"")],
    );
    let routes = [
        file_route("f", "a.bin", json!({})),
        file_route("empty", "empty.bin", json!({})),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    for (path, range, status) in [
        ("/f", "bytes=10-", 416),
        ("/f", "bytes=5-4", 416),
        ("/f", "bytes=-0", 416),
        // A longer suffix than the file, as in Mockoon's parser.
        ("/f", "bytes=-11", 416),
        ("/f", "bytes=99999999999999999999999-", 416),
        ("/empty", "bytes=0-", 416),
        ("/f", "bytes", 400),
        ("/f", "bytes=1", 400),
        ("/f", "bytes=a-b", 400),
        ("/f", "bytes=-", 400),
        ("/f", "bytes=0-1,x", 400),
    ] {
        let reply = get_with(&server, path, &format!("Range: {range}\r\n")).await;
        let message = match status {
            416 => "Requested range not satisfiable",
            _ => "Malformed range header",
        };
        assert_eq!((reply.status, reply.text()), (status, message), "{range}");
        assert_eq!(reply.header("content-range"), None, "{range}");
        assert_eq!(
            reply.header("content-type"),
            Some("text/plain; charset=utf-8"),
            "{range}"
        );
    }
}

#[tokio::test]
async fn a_text_file_is_a_template_unless_templating_is_disabled() {
    let files: &[(&str, &[u8])] = &[
        ("a.json", b"{\"v\": \"{{queryParam 'v'}}\"}"),
        ("a.handlebars", b"{{queryParam 'v'}}{{status 418}}"),
        ("a.bin", b"{{queryParam 'v'}}"),
    ];
    let folder = folder("templates", files);
    let routes = [
        file_route("json", "a.json", json!({})),
        file_route("hb", "a.handlebars", json!({ "sendFileAsBody": true })),
        file_route("bin", "a.bin", json!({})),
        file_route("off", "a.json", json!({ "disableTemplating": true })),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    let reply = get_with(&server, "/json?v=1", "Range: bytes=0-1\r\n").await;
    // A rendered file has no ranges.
    assert_eq!((reply.status, reply.text()), (200, "{\"v\": \"1\"}"));
    assert_eq!(
        reply.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"a.json\"")
    );
    let reply = server.get("/hb?v=2").await;
    assert_eq!((reply.status, reply.text()), (418, "2"));
    assert_eq!(server.get("/bin?v=3").await.text(), "{{queryParam 'v'}}");
    assert_eq!(
        server.get("/off?v=4").await.text(),
        "{\"v\": \"{{queryParam 'v'}}\"}"
    );
}

#[tokio::test]
async fn a_failing_template_file_says_why_and_keeps_the_status() {
    let folder = folder("broken", &[("a.txt", b"{{#if}}")]);
    let server = one(&folder, "a.txt", json!({ "statusCode": 201 })).await;

    let reply = server.get("/f").await;
    assert_eq!(reply.status, 201);
    assert!(
        reply
            .text()
            .starts_with("Error while serving the file content: "),
        "{}",
        reply.text()
    );
    assert_eq!(errors(&server), [reply.text()]);
}

#[tokio::test]
async fn a_status_that_cannot_be_sent_gives_500_from_a_file_as_from_an_inline_body() {
    let folder = folder("status-101", &[("a.txt", b"{{status 101}}")]);
    let server = one(&folder, "a.txt", json!({})).await;

    let reply = server.get("/f").await;

    assert_eq!(
        (reply.status, reply.text()),
        (
            500,
            "Error while serving the file content: status 101 cannot be sent"
        )
    );
}

#[tokio::test]
async fn a_template_file_over_32_mib_is_not_read() {
    let folder = folder("huge-template", &[]);
    let large = fs::File::create(folder.join("a.txt")).and_then(|file| file.set_len(33 << 20));
    assert!(large.is_ok(), "{large:?}");
    let server = one(&folder, "a.txt", json!({})).await;

    let reply = server.get("/f").await;
    assert!(
        reply.text().contains("32 MiB") && reply.text().contains("disable templating"),
        "{}",
        reply.text()
    );
}

#[tokio::test]
async fn a_missing_file_says_so_or_gives_the_body_with_404() {
    let folder = folder("missing", &[("a-folder/x", b"")]);
    let fallback = json!({ "fallbackTo404": true, "body": "{{queryParam 'v'}}42" });
    let routes = [
        file_route("f", "no.txt", json!({})),
        file_route("bin", "no.bin", json!({})),
        file_route("folder", "a-folder", json!({})),
        file_route("fallback", "no.png", fallback.clone()),
        file_route("folder-404", "a-folder", fallback),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    for path in ["/f", "/bin", "/folder"] {
        let reply = server.get(path).await;
        assert_eq!(reply.status, 200, "{path}");
        assert!(
            reply
                .text()
                .starts_with("Error while serving the file content: "),
            "{}",
            reply.text()
        );
        assert_eq!(
            reply.header("content-type"),
            Some("text/plain; charset=utf-8")
        );
    }
    assert_eq!(errors(&server).len(), 3);

    let reply = server.get("/fallback?v=1").await;
    assert_eq!((reply.status, reply.text()), (404, "142"));
    // Mockoon keeps what it had set for the file, and adds a charset to what it sends as text.
    assert_eq!(
        reply.header("content-type"),
        Some("image/png; charset=utf-8")
    );
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"no.png\"")
    );
    assert_eq!(server.get("/folder-404").await.status, 404);
}

#[tokio::test]
async fn a_file_body_without_a_path_is_the_inline_body() {
    let folder = folder("no-path", &[]);
    let server = one(&folder, "", json!({ "body": "inline" })).await;

    let reply = server.get("/f").await;
    assert_eq!((reply.status, reply.text()), (200, "inline"));
    assert_eq!(reply.header("content-disposition"), None);
}

#[tokio::test]
async fn a_path_without_a_template_may_leave_the_environment_folder() {
    let root = folder("escape", &[("secret.txt", b"secret"), ("env/a.txt", b"a")]);
    let absolute = root.join("secret.txt");
    let routes = [
        file_route("up", "../secret.txt", json!({})),
        file_route("absolute", &absolute.to_string_lossy(), json!({})),
        file_route("backslashes", "..\\secret.txt", json!({})),
    ];
    let server = serving(&root.join("env"), &routes, json!({})).await;

    for path in ["/up", "/absolute", "/backslashes"] {
        assert_eq!(server.get(path).await.text(), "secret", "{path}");
    }
}

/// Files in and around the folder of the Environment, and Routes whose paths take the name from
/// the request. Gives the server and the absolute `public` folder.
async fn guarded(name: &str) -> (Server, String) {
    let root = folder(
        name,
        &[
            ("secret.txt", b"secret"),
            ("env/a.txt", b"a"),
            ("env/..inside.txt", b"dots"),
            ("env/static/file1.json", b"one"),
            ("env/static_secret.txt", b"secret"),
            ("public/file1.json", b"public"),
            ("public_backup/secret.txt", b"secret"),
        ],
    );
    // Slashes, as a request target cannot hold a backslash.
    let public = root.join("public").to_string_lossy().replace('\\', "/");
    let name = "{{queryParam 'name'}}";
    let routes = [
        file_route("relative", &format!("./{name}"), json!({})),
        file_route("static", &format!("./static/{name}"), json!({})),
        file_route("middle", &format!("./static/file{name}.json"), json!({})),
        file_route("absolute", &format!("{public}/{name}"), json!({})),
        file_route(
            "absolute-middle",
            &format!("{public}\\file{name}.json"),
            json!({}),
        ),
        file_route(
            "bare",
            name,
            json!({ "fallbackTo404": true, "body": "gone" }),
        ),
    ];
    (serving(&root.join("env"), &routes, json!({})).await, public)
}

#[tokio::test]
async fn a_templated_path_reads_within_its_folder() {
    let (server, _) = guarded("within").await;

    for (path, body) in [
        ("/relative?name=a.txt", "a"),
        ("/relative?name=..inside.txt", "dots"),
        ("/static?name=file1.json", "one"),
        ("/middle?name=1", "one"),
        ("/absolute?name=file1.json", "public"),
        ("/absolute-middle?name=1", "public"),
        ("/bare?name=a.txt", "a"),
    ] {
        assert_eq!(server.get(path).await.text(), body, "{path}");
    }
}

#[tokio::test]
async fn a_request_cannot_lead_a_templated_path_out_of_its_folder() {
    let (server, public) = guarded("escapes").await;
    let relative = "Error while serving the content: Access to relative path outside of the \
                    allowed base directory";
    let absolute = "Error while serving the content: Access to absolute path outside of the \
                    original static base directory";

    for (path, problem) in [
        ("/relative?name=../secret.txt", relative),
        ("/relative?name=%2E%2E%2Fsecret.txt", relative),
        ("/static?name=../static_secret.txt", relative),
        ("/middle?name=/../../secret", relative),
        ("/absolute?name=../public_backup/secret.txt", absolute),
        ("/absolute-middle?name=/../../secret", absolute),
        ("/bare?name=../secret.txt", relative),
        (
            &format!("/bare?name={public}/file1.json"),
            "Error while serving the content: Templated file path requires a non-root base \
             directory",
        ),
    ] {
        let reply = server.get(path).await;
        assert_eq!(reply.status, 200, "{path}");
        assert!(
            reply.text().starts_with(problem),
            "{path}: {}",
            reply.text()
        );
        assert_eq!(reply.header("content-disposition"), None, "{path}");
    }
    // An error of the file system is a missing file.
    let long = "a".repeat(300);
    let reply = server.get(&format!("/bare?name={long}")).await;
    assert_eq!((reply.status, reply.text()), (404, "gone"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_cannot_lead_a_templated_path_out_of_its_folder() {
    use std::os::unix::fs::symlink;

    let root = folder(
        "links",
        &[("outside/secret.txt", b"secret"), ("env/a.json", b"{}")],
    );
    assert!(symlink(root.join("outside"), root.join("env/escape")).is_ok());
    assert!(symlink(root.join("env/a.json"), root.join("env/link.txt")).is_ok());
    let server = one(&root.join("env"), "./{{queryParam 'name'}}", json!({})).await;

    let reply = server.get("/f?name=escape/secret.txt").await;
    assert!(
        reply.text().contains("outside of the allowed base"),
        "{}",
        reply.text()
    );
    // The name and the type are those of the link.
    let reply = server.get("/f?name=link.txt").await;
    assert_eq!(reply.text(), "{}");
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"link.txt\"")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn pipes_and_devices_are_refused_without_waiting() {
    let folder = folder("special", &[]);
    for name in ["pipe", "pipe.txt"] {
        let made = std::process::Command::new("mkfifo")
            .arg(folder.join(name))
            .status();
        assert!(made.is_ok_and(|status| status.success()));
    }
    let routes = [
        file_route("pipe", "pipe", json!({})),
        file_route("text", "pipe.txt", json!({})),
        file_route("device", "/dev/zero", json!({})),
    ];
    let server = serving(&folder, &routes, json!({})).await;

    for path in ["/pipe", "/text", "/device"] {
        let reply = server.get(path).await;
        assert!(
            reply.text().contains("not a regular file"),
            "{}",
            reply.text()
        );
    }
}

#[tokio::test]
async fn allowed_folders_bound_what_a_server_reads() {
    let root = folder("allowed", &[("secret.txt", b"secret"), ("env/a.txt", b"a")]);
    let fallback = json!({ "fallbackTo404": true, "body": "gone" });
    let routes = [
        file_route("inside", "a.txt", json!({})),
        file_route("up", "../secret.txt", json!({})),
        file_route("missing", "../missing.txt", json!({})),
        file_route("bin", &root.join("secret.txt").to_string_lossy(), json!({})),
        file_route("fallback", "../secret.txt", fallback),
    ];
    let options = Options {
        folder: root.join("env"),
        allowed_folders: Some(vec![root.join("env")]),
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({})), options).await;

    assert_eq!(server.get("/inside").await.text(), "a");
    let outside = server.get("/up").await.text().replace("secret", "missing");
    // An answer does not tell whether a file is there.
    assert_eq!(server.get("/missing").await.text(), outside);
    assert!(!server.get("/bin").await.text().ends_with("secret"));
    assert_eq!(server.get("/fallback").await.status, 404);
}

#[tokio::test]
async fn a_transaction_marks_a_file_instead_of_holding_it() {
    let folder = folder(
        "marker",
        &[("a.bin", b"\0\x01"), ("a.txt", b"text {{add 1 1}}")],
    );
    let routes = [
        file_route("bin", "a.bin", json!({})),
        file_route("txt", "a.txt", json!({})),
    ];
    let server = serving(&folder, &routes, json!({})).await;
    server.get("/bin").await;
    server.get("/txt").await;

    let bodies: Vec<String> = server
        .server
        .transactions()
        .list()
        .iter()
        .filter_map(|transaction| {
            let body = transaction.response_body.as_ref()?;
            Some(body.text().0.into_owned())
        })
        .collect();
    assert_eq!(bodies, ["#######BINARY-CONTENT#######", "text 2"]);
}

/// The file takes no room on the disk, but would not fit into memory.
#[cfg(unix)]
#[tokio::test]
async fn the_end_of_a_file_of_100_gib_is_sent_at_once() {
    use std::io::{Seek as _, SeekFrom, Write as _};

    let folder = folder("sparse", &[]);
    let size: u64 = 100 << 30;
    let written = fs::File::create(folder.join("a.bin")).and_then(|mut file| {
        file.seek(SeekFrom::Start(size - 3))?;
        file.write_all(b"end")
    });
    assert!(written.is_ok(), "{written:?}");
    let server = one(&folder, "a.bin", json!({})).await;

    let reply = get_with(&server, "/f", "Range: bytes=-3\r\n").await;
    assert_eq!((reply.status, reply.text()), (206, "end"));
    let reply = server.request("HEAD", "/f").await;
    assert_eq!(
        reply.header("content-length"),
        Some(size.to_string().as_str())
    );
}
