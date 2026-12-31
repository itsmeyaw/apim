//! The text of an Environment File, from a path or a URL.

use std::fs;

pub(crate) fn is_url(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// `token` is sent as a bearer token to a URL.
pub(crate) async fn load(file: &str, token: Option<&str>) -> Result<String, String> {
    let text = if is_url(file) {
        mockaw_server::fetch_text(file, token)
            .await
            .map_err(|error| error.to_string())
    } else if file.to_ascii_lowercase().starts_with("cloud://") {
        Err("Cloud URLs are no longer supported. Use a local file or an HTTP(S) URL.".to_owned())
    } else {
        fs::read_to_string(file).map_err(|error| error.to_string())
    };
    text.map_err(|reason| format!("could not load file {file}: {reason}"))
}
