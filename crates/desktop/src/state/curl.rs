//! A Transaction's request as a cURL command for a POSIX shell, after Mockoon's
//! `curl-command-builder.lib.ts`, MIT licence, see `THIRD_PARTY_NOTICES.md`.
//!
//! Everything in the command comes from a request that anyone may have sent, so each argument is
//! in single quotes, where a shell reads nothing.

use mockaw_core::{Method, Route, RouteType};
use mockaw_server::{MAX_STORED_BODY, Transaction};

use super::logs::readable;

fn quoted(argument: &str) -> String {
    format!("'{}'", argument.replace('\'', r"'\''"))
}

/// A command that sends a Mock Server at `address` a request: to `route`, or to the address alone.
pub(super) fn sample(address: &str, route: Option<&Route>) -> String {
    let mut command = "curl".to_owned();
    // The app's certificate is its own, which cURL does not trust.
    if address.starts_with("https:") {
        command.push_str(" -k");
    }
    let mut url = address.to_owned();
    if let Some(route) = route {
        match route.method {
            _ if route.kind != RouteType::Http => {}
            Method::Get | Method::All => {}
            Method::Head => command.push_str(" --head"),
            method => {
                command.push_str(" -X ");
                command.push_str(&method.as_str().to_uppercase());
            }
        }
        if !url.ends_with('/') {
            url.push('/');
        }
        url.push_str(&route.endpoint);
    }
    // A shell reads nothing into these. The address comes from the file, so anything else is quoted.
    let bare = |c: char| c.is_ascii_alphanumeric() || "/:._-".contains(c);
    if !url.chars().all(bare) {
        url = quoted(&url);
    }
    format!("{command} {url}")
}

/// The command that sends the request of `transaction` to `origin`, such as
/// `http://localhost:3000`, or why there is none.
pub(super) fn command(transaction: &Transaction, origin: &str) -> Result<String, String> {
    let body = match &transaction.request_body {
        Some(body) => {
            let decoded = body.decode(MAX_STORED_BODY);
            if decoded.cut {
                return Err(
                    "Only the start of the request's body was kept (64 KiB), so there is \
                            no command that sends the same request."
                        .to_owned(),
                );
            }
            readable(&decoded.bytes, false)
                .ok_or("The request's body is binary, which a command cannot hold.")?
                .to_owned()
        }
        None => String::new(),
    };
    let headers: Vec<(String, String)> = transaction.request_headers.pairs().collect();
    let has = |wanted: &str| headers.iter().any(|(name, _)| name == wanted);
    let compressed = headers.iter().any(|(name, value)| {
        let mut encodings = value.split([',', ';']).map(str::trim);
        name == "accept-encoding"
            && encodings.any(|e| ["gzip", "deflate", "br", "zstd", "compress"].contains(&e))
    });
    // `--globoff`: brackets and braces in the URL are not patterns.
    let mut command = vec!["curl --location --globoff".to_owned()];
    if compressed {
        command.push("--compressed".to_owned());
    }
    if transaction.method == "HEAD" {
        command.push("--head".to_owned());
    } else {
        command.push(format!("--request {}", quoted(&transaction.method)));
    }
    // A Callback's path is the whole URL it was sent to, with its query.
    let mut url = transaction.path.clone();
    if transaction.callback.is_none() {
        url.insert_str(0, origin);
        if !transaction.query.is_empty() {
            url.push('?');
            url.push_str(&transaction.query);
        }
    }
    command.push(quoted(&url));
    for (name, value) in &headers {
        // cURL works these out itself.
        let left_out = matches!(name.as_str(), "content-length" | "transfer-encoding")
            || (compressed && name == "accept-encoding");
        if !left_out {
            // `name:` would remove the header; `name;` sends it empty.
            let header = if value.is_empty() {
                format!("{name};")
            } else {
                format!("{name}: {value}")
            };
            command.push(format!("--header {}", quoted(&header)));
        }
    }
    if !body.is_empty() {
        // Otherwise cURL adds one for a form.
        if !has("content-type") {
            command.push("--header 'Content-Type:'".to_owned());
        }
        // Not `--data-binary`, which reads a file for a body that starts with `@`.
        command.push(format!("--data-raw {}", quoted(&body)));
    }
    Ok(command.join(" "))
}
