//! What one `OpenAPI` import may load: `reference_loader`, against real files and HTTP.

use std::time::{Duration, Instant};

use mockaw_core::openapi::Document;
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
    let mut load = reference_loader("api.json", read, started, MAX_BYTES);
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
    std::fs::create_dir_all(&folder).expect("creates");
    std::fs::write(folder.join("pet.json"), BODY).expect("writes");
    let specification = folder.join("api.json").to_string_lossy().into_owned();
    let mut load = reference_loader(&specification, MAX_BYTES - 1, Instant::now(), MAX_BYTES);

    let refused = spawn_blocking(move || load(None, "pet.json"))
        .await
        .expect("loads");

    assert_eq!(failure(&refused), "the import is over the limit of 100 MiB");
    std::fs::remove_dir_all(&folder).expect("removes");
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
