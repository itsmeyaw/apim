//! What one `OpenAPI` import may load: `reference_loader`, against real files and HTTP.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mockaw_core::openapi::Document;
use mockaw_core::read_real_file;
use mockaw_server::reference_loader;
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use crate::support::{Server, route, start};

const MAX_BYTES: usize = 100 * 1024 * 1024;
const BODY: &str = r#"{"Pet": {"example": "Rex"}}"#;

/// Asks a loader for `references` one after the other, as the import of a specification of `read`
/// bytes, begun `ago`, would.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn load(
    read: usize,
    ago: Duration,
    references: Vec<String>,
) -> Vec<Result<Document, String>> {
    let started = Instant::now().checked_sub(ago).expect("a time");
    let mut load = reference_loader(
        "api.json",
        "x".repeat(read),
        started,
        MAX_BYTES,
        read_real_file,
    );
    spawn_blocking(move || references.iter().map(|r| load(None, r)).collect())
        .await
        .expect("loads")
}

async fn serving(latency: u64) -> Server {
    let mut pet = route("get", "pet", BODY);
    pet["responses"][0]["latency"] = json!(latency);
    start(&[pet], Value::Null).await
}

fn failure(result: &Result<Document, String>) -> &str {
    result.as_ref().err().map_or("loaded", String::as_str)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_url_counts_once_against_the_bytes_of_the_import() {
    let server = serving(0).await;
    // The scheme is compared without regard to case.
    let pet = format!("HTTP://{}/pet", server.address());
    let twice = vec![pet.clone(), pet.clone()];

    let loaded = load(MAX_BYTES - BODY.len(), Duration::ZERO, twice).await;
    let refused = load(MAX_BYTES - BODY.len() + 1, Duration::ZERO, vec![pet]).await;

    for document in loaded {
        assert_eq!(document.map(|d| d.content), Ok(BODY.to_owned()));
    }
    assert_eq!(
        failure(&refused[0]),
        "the import is over the limit of 100 MiB"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn files_count_against_the_bytes_of_the_import() {
    let folder = std::env::temp_dir().join(format!("mockaw-budget-{}", std::process::id()));
    fs::create_dir_all(&folder).expect("creates");
    fs::write(folder.join("pet.json"), BODY).expect("writes");
    let folder = fs::canonicalize(folder).expect("is there");
    let specification = folder.join("api.json").to_string_lossy().into_owned();
    let text = "x".repeat(MAX_BYTES - 1);
    let mut load = reference_loader(
        &specification,
        text,
        Instant::now(),
        MAX_BYTES,
        read_real_file,
    );

    let refused = spawn_blocking(move || load(None, "pet.json"))
        .await
        .expect("loads");

    assert_eq!(failure(&refused), "the import is over the limit of 100 MiB");
    fs::remove_dir_all(&folder).expect("removes");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_over_the_size_for_one_is_not_loaded_from_a_url_either() {
    const LARGEST: usize = 1 << 20;
    let server = start(
        &[
            route("get", "fits", &"x".repeat(LARGEST)),
            route("get", "large", &"x".repeat(LARGEST + 1)),
        ],
        Value::Null,
    )
    .await;
    let url = |name| format!("http://{}/{name}", server.address());
    let (fits, large) = (url("fits"), url("large"));
    let text = |left: usize| "x".repeat(MAX_BYTES - left);
    let mut ample = reference_loader(
        "api.json",
        text(2 * LARGEST),
        Instant::now(),
        LARGEST,
        read_real_file,
    );
    let mut short = reference_loader(
        "api.json",
        text(LARGEST - 1),
        Instant::now(),
        LARGEST,
        read_real_file,
    );

    let loaded =
        spawn_blocking(move || [ample(None, &large), ample(None, &fits), short(None, &large)]);
    let loaded = loaded.await.expect("loads");

    assert_eq!(failure(&loaded[0]), "it is larger than 1 MiB");
    assert_eq!(failure(&loaded[1]), "loaded");
    assert_eq!(
        failure(&loaded[2]),
        "the import is over the limit of 100 MiB"
    );
}

/// Each is changed once it was read, which would show if it were read again.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_read_twice_however_it_is_spelled() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("read-once");
    fs::create_dir_all(folder.join("sub")).expect("creates");
    for file in ["api.json", "pet.json"] {
        fs::write(folder.join(file), "first").expect("writes");
    }
    let folder = fs::canonicalize(folder).expect("is there");
    let specification = folder.join("api.json").to_string_lossy().into_owned();
    let text = "the specification".to_owned();
    let mut load = reference_loader(
        &specification,
        text,
        Instant::now(),
        MAX_BYTES,
        read_real_file,
    );
    let change = folder.clone();

    let loaded = spawn_blocking(move || {
        let pet = load(None, "pet.json");
        fs::write(change.join("pet.json"), "second").expect("writes");
        [
            pet,
            load(None, "sub/../pet.json"),
            load(None, "api.json"),
            load(change.join("pet.json").to_str(), "./api.json"),
        ]
    });
    let loaded = loaded.await.expect("loads");

    let held = |document: &Result<Document, String>| {
        let document = document.as_ref().expect("loads");
        let name = Path::new(&document.location).file_name();
        let name = name.expect("a name").to_string_lossy().into_owned();
        (name, document.content.clone())
    };
    let pet = ("pet.json".to_owned(), "first".to_owned());
    let itself = ("api.json".to_owned(), "the specification".to_owned());
    assert_eq!(
        loaded.iter().map(held).collect::<Vec<_>>(),
        [pet.clone(), pet, itself.clone(), itself]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_specification_from_a_url_is_not_fetched_again_for_itself() {
    let server = serving(0).await;
    let url = format!("HTTP://{}/pet", server.address());
    let text = "the specification".to_owned();
    let mut load = reference_loader(
        &url,
        text.clone(),
        Instant::now(),
        MAX_BYTES,
        read_real_file,
    );

    let itself = spawn_blocking(move || load(None, "pet")).await;

    assert_eq!(itself.expect("loads").map(|d| d.content), Ok(text));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_time_of_the_import_is_shared_by_all_it_loads() {
    let server = serving(30_000).await;
    let pet = format!("http://{}/pet", server.address());
    let late = "the import took longer than 120 s to load";

    // Already over: nothing is asked for.
    let over = load(0, Duration::from_secs(121), vec![pet.clone()]).await;
    // Runs out while the server takes its time.
    let during = load(0, Duration::from_millis(119_500), vec![pet]).await;

    assert_eq!(failure(&over[0]), late);
    assert_eq!(failure(&during[0]), late);
}
