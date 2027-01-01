//! Changes of a running Mock Server's Environment that overlap.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use mockaw_core::Environment;
use mockaw_server::{Event, MockServer, Options};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::task::{spawn_blocking, yield_now};
use tokio::time::timeout;

use crate::support::{Reply, environment, route, send, start, uuid};

/// An Admin API request.
fn admin(server: &MockServer, method: &str, path: &str, body: &str) -> String {
    let token = server.admin_token().unwrap_or_default();
    let length = body.len();
    format!(
        "{method} /mockoon-admin/{path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    )
}

/// A Data Bucket that counts how often all are rendered, and one that takes long after it.
fn slow_buckets() -> Value {
    let bucket = |name: &str, value: &str| json!({ "uuid": uuid(name), "id": name, "name": name, "value": value });
    json!({ "data": [
        bucket("runs", "{{setGlobalVar 'runs' (add (getGlobalVar 'runs') 1)}}"),
        bucket("slow", "{{#repeat 300000}}{{int 0 9}}{{/repeat}}"),
    ] })
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_update_during_a_slow_purge_is_kept_and_others_are_still_answered() {
    let routes = |body: &str| {
        [
            route("get", "x", body),
            route("get", "runs", "{{getGlobalVar 'runs'}}"),
        ]
    };
    let server = start(&routes("old"), slow_buckets()).await;
    let address = server.address();
    let edited = environment(&routes("new"), slow_buckets());
    let edited = edited.to_json().expect("JSON");
    let update = admin(&server.server, "PUT", "environment", &edited);
    let purge = admin(&server.server, "POST", "state/purge", "");

    let purge = tokio::spawn(async move { send(address, &purge).await });
    let running = async {
        while server.get("/runs").await.text() != "2" {
            yield_now().await;
        }
    };
    timeout(Duration::from_secs(30), running)
        .await
        .expect("the purge renders the Data Buckets");

    // Written here, so that it arrives before what follows.
    let mut updating = TcpStream::connect(address).await.expect("connects");
    updating.write_all(update.as_bytes()).await.expect("sends");
    for _ in 0..20 {
        assert_eq!(server.get("/x").await.status, 200);
    }
    assert!(!purge.is_finished(), "the requests waited for the purge");

    assert_eq!(purge.await.expect("purged").status, 200);
    let mut updated = String::new();
    updating
        .read_to_string(&mut updated)
        .await
        .expect("answers");
    assert!(updated.contains("Environment updated"), "{updated}");
    assert_eq!(server.get("/x").await.text(), "new");
}

/// What replaces the Environment while another update comes.
#[derive(Clone, Copy, Debug)]
enum Held {
    StatePurge,
    DataBucketPurge,
    Reset,
    Update,
}

/// `GET /x` answers `body`. One Route can be disabled, and one is invalid, so that each
/// replacement of the Environment reports it before the new one is served.
fn edition(body: &str) -> Environment {
    let routes = [
        route("get", "x", body),
        route("get", "off", "here"),
        route("get", "bad/[x]", "never"),
    ];
    environment(&routes, json!({}))
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn overlapped(held: Held) -> (Reply, Reply) {
    let hold = Arc::new(AtomicBool::new(false));
    let (entered, mut holding) = tokio::sync::mpsc::unbounded_channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let armed = Arc::clone(&hold);
    let events = move |event| {
        let replacing = matches!(event, Event::Error { route: Some(_), .. });
        if replacing && armed.swap(false, Ordering::SeqCst) {
            entered.send(()).expect("the test listens");
            let released = released.lock().expect("lock");
            tokio::task::block_in_place(|| released.recv()).expect("released");
        }
    };
    let server = MockServer::start(edition("old"), Options::default(), events);
    let server = Arc::new(server.await.expect("starts"));
    let address = server.address();

    hold.store(true, Ordering::SeqCst);
    let request = match held {
        Held::StatePurge => Some(admin(&server, "POST", "state/purge", "")),
        Held::DataBucketPurge => Some(admin(&server, "POST", "data-buckets/purge", "")),
        Held::Update => {
            let first = edition("first").to_json().expect("JSON");
            Some(admin(&server, "PUT", "environment", &first))
        }
        Held::Reset => None,
    };
    let resetting = Arc::clone(&server);
    let first = tokio::spawn(async move {
        match request {
            Some(request) => assert_eq!(send(address, &request).await.status, 200),
            None => spawn_blocking(move || resetting.reset())
                .await
                .expect("reset")
                .expect("reset"),
        }
    });
    timeout(Duration::from_secs(10), holding.recv())
        .await
        .expect("the Environment is being replaced");

    let updating = Arc::clone(&server);
    let mut second = spawn_blocking(move || {
        let off = uuid("get off here");
        updating.update(edition("second"), vec![off])
    });
    // Time enough to finish first, if nothing makes it wait.
    let early = timeout(Duration::from_millis(500), &mut second).await;
    release.send(()).expect("holding");
    first.await.expect("the first change");
    let second = match early {
        Ok(done) => done,
        Err(_waiting) => second.await,
    };
    second.expect("ran").expect("updated");

    let get = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
    (
        send(address, &get("/x")).await,
        send(address, &get("/off")).await,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_overlaps_another_change_is_served_whole() {
    for held in [
        Held::StatePurge,
        Held::DataBucketPurge,
        Held::Reset,
        Held::Update,
    ] {
        let (x, off) = overlapped(held).await;

        assert_eq!(x.text(), "second", "{held:?}");
        assert_eq!(off.status, 404, "{held:?}");
    }
}
