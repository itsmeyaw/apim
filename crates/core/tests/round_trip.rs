//! Environment File in, Environment File out.

use mockaw_core::Environment;

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn saved_again(file: &str) -> String {
    Environment::parse(file)
        .expect("opens")
        .environment
        .to_json()
        .expect("serialises")
}

#[test]
fn a_file_written_by_mockoon_is_saved_byte_for_byte() {
    for file in [
        include_str!("data/full.json"),
        include_str!("data/demo.json"),
    ] {
        assert_eq!(saved_again(file), file);
    }
}

/// Files that went through Mockoon's migrations have their keys in another order, and a file edited
/// by hand or by another tool can have properties we do not know.
#[test]
fn key_order_and_unknown_properties_survive() {
    let file = include_str!("data/full.json")
        .replacen(
            "  \"name\": \"Everything\",\n  \"endpointPrefix\": \"api\",\n",
            "  \"endpointPrefix\": \"api\",\n  \"name\": \"Everything\",\n",
            1,
        )
        .replacen(
            "  \"cors\": false,\n",
            "  \"cors\": false,\n  \"x-team\": {\n    \"owner\": \"payments\",\n    \"tags\": []\n  },\n",
            1,
        )
        .replacen(
            "          \"latency\": 50,\n",
            "          \"latency\": 50,\n          \"note\": \"kept\",\n",
            1,
        );

    assert_ne!(file, include_str!("data/full.json"));
    assert_eq!(saved_again(&file), file);
}
