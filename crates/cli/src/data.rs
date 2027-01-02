//! The text of an Environment File, from a path or a URL.

pub(crate) use mockaw_server::is_url;

pub(crate) async fn load(file: &str) -> Result<String, String> {
    let text = mockaw_server::read_text(file, None).await;
    text.map_err(|reason| unreadable(file, &reason))
}

pub(crate) fn unreadable(file: &str, reason: &str) -> String {
    format!("could not load file {file}: {reason}")
}
