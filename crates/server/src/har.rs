//! Transactions as a HAR 1.2 file, after Mockoon's `har.lib.ts`, MIT licence, see
//! `THIRD_PARTY_NOTICES.md`.
//!
//! Without sensitive data, bodies and queries are left out and secrets hidden. The user name and
//! password of a URL are left out either way.

use std::io::{self, Write};
use std::sync::Arc;

use jiff::Timestamp;
use serde_json::{Value, json};

use crate::request::percent_decode;
use crate::response::{BINARY_BODY, encode_url};
use crate::transaction::{
    Body, Decoded, Headers, MAX_STORED_BODY, Transaction, readable, redact_header,
};

/// How much of the path a file name takes, as in Mockoon.
const NAMED: usize = 80;

/// What to tell of a HAR file that was written.
#[derive(Debug)]
pub struct Har {
    /// How many requests are in it.
    pub entries: usize,
    /// How many bodies in it are only the start.
    pub cut: usize,
}

/// Writes the requests of `transactions`, which a Mock Server at `origin` received or sent, to
/// `out`, one at a time. `sockets` are the WebSocket connections that were to be exported too, which
/// a HAR cannot hold.
pub fn har(
    transactions: &[Arc<Transaction>],
    origin: &str,
    sensitive: bool,
    sockets: usize,
    out: &mut dyn Write,
) -> io::Result<Har> {
    let creator = json!({ "name": "Mockaw", "version": env!("CARGO_PKG_VERSION") });
    write!(
        out,
        r#"{{"log":{{"version":"1.2","creator":{creator},"entries":["#
    )?;
    let (mut count, mut cut) = (0, 0);
    for transaction in transactions {
        let Some(entry) = entry(transaction, origin, sensitive, &mut cut) else {
            continue;
        };
        if count > 0 {
            out.write_all(b",")?;
        }
        serde_json::to_writer(&mut *out, &entry)?;
        count += 1;
    }
    // After the entries, as only then it is known how many are left out.
    let comment = Value::from(comment(sensitive, sockets, transactions.len() - count));
    write!(out, r#"],"comment":{comment}}}}}"#)?;
    Ok(Har {
        entries: count,
        cut,
    })
}

/// What a reader of the file should know about it.
fn comment(sensitive: bool, sockets: usize, unusable: usize) -> String {
    let mut said = vec![
        "Exported from the requests Mockaw kept, not a wire capture. Only the whole time of each \
         request is known; sizes on the wire and HTTP versions are not. Review URLs and headers \
         for sensitive data before sharing."
            .to_owned(),
    ];
    if !sensitive {
        let hidden = "Bodies, their sizes and query strings are left out, and known secrets are \
                      hidden.";
        said.push(hidden.to_owned());
    }
    match sockets {
        0 => {}
        1 => said.push("1 WebSocket connection is left out.".to_owned()),
        count => said.push(format!("{count} WebSocket connections are left out.")),
    }
    match unusable {
        0 => {}
        1 => said.push("1 request without a usable URL is left out.".to_owned()),
        count => said.push(format!(
            "{count} requests without a usable URL are left out."
        )),
    }
    said.join(" ")
}

/// `None` for a Callback that was sent to something that is not an HTTP URL.
fn entry(
    transaction: &Transaction,
    origin: &str,
    sensitive: bool,
    cut: &mut usize,
) -> Option<Value> {
    let url = url(transaction, origin, sensitive)?;
    // The Transaction's time is when the answer was ready.
    let began = transaction.time.checked_sub(transaction.duration)?;
    let began = Timestamp::try_from(began).ok()?;
    let took = transaction.duration.as_secs_f64() * 1000.0;
    let query = url.split_once('?').map_or("", |(_, query)| query);
    let request_type = mime_type(&transaction.request_headers, sensitive);
    let response_type = mime_type(&transaction.response_headers, sensitive);

    let mut request = json!({
        "method": transaction.method.to_ascii_uppercase(),
        "url": url,
        "httpVersion": "",
        "cookies": [],
        "headers": headers(&transaction.request_headers, sensitive),
        "queryString": query_string(query),
        "headersSize": -1,
        "bodySize": -1,
    });
    let sent = transaction.request_body.as_ref().filter(|_| sensitive);
    if let Some(body) = sent {
        let mut post = json!({ "mimeType": request_type });
        if !put_body(&mut post, body, cut).bytes.is_empty() {
            request["postData"] = post;
        }
    }

    let mut content = json!({ "size": 0, "mimeType": response_type });
    if sensitive {
        put_content(&mut content, transaction, cut);
    }
    let redirect = header(&transaction.response_headers, "location").filter(|_| sensitive);

    let mut entry = json!({
        "startedDateTime": began.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        "time": took,
        "request": request,
        "response": {
            "status": transaction.status,
            "statusText": transaction.status_message(),
            "httpVersion": "",
            "cookies": [],
            "headers": headers(&transaction.response_headers, sensitive),
            "content": content,
            "redirectURL": redirect.unwrap_or_default(),
            "headersSize": -1,
            "bodySize": -1,
        },
        "cache": {},
        "timings": { "send": 0, "wait": took, "receive": 0 },
    });
    if let Some(name) = &transaction.callback {
        // A name is the user's own text, and can tell what a secret would.
        entry["comment"] = if sensitive {
            format!("Sent by the Callback {name}").into()
        } else {
            "Sent by a Callback".into()
        };
    }
    Some(entry)
}

/// The response body and its `size`: how long all of it was, or -1 if that cannot be told.
fn put_content(content: &mut Value, transaction: &Transaction, cut: &mut usize) {
    let headers = &transaction.response_headers;
    let encoded = header(headers, "content-encoding").is_some();
    // A `Content-Length` of compressed bytes does not tell how long the content is.
    let declared = header(headers, "content-length")
        .filter(|_| !encoded)
        .and_then(|length| length.parse::<usize>().ok());
    let bodiless = transaction.method == "HEAD" || matches!(transaction.status, 204 | 304);
    let Some(body) = &transaction.response_body else {
        // Such as the page for an unknown path.
        if let Some(length) = declared.filter(|length| *length > 0 && !bodiless) {
            content["size"] = length.into();
            content["comment"] = "The body was not kept.".into();
        }
        return;
    };
    let decoded = put_body(content, body, cut);
    let size = if *decoded.bytes == *BINARY_BODY.as_bytes() {
        // Only marked: the file itself was never held.
        if bodiless { Some(0) } else { declared }
    } else if !decoded.cut {
        Some(decoded.bytes.len())
    } else if encoded {
        None
    } else {
        body.length().or(declared)
    };
    content["size"] = size.map_or_else(|| (-1).into(), Value::from);
}

/// Writes a body into a `postData` or `content` object as far as it can stand there, with a comment
/// about what is missing. Returns what was kept of it.
fn put_body<'a>(object: &mut Value, body: &'a Body, cut: &mut usize) -> Decoded<'a> {
    let decoded = body.decode(MAX_STORED_BODY);
    let text = readable(&decoded.bytes, decoded.cut);
    if let Some(text) = text {
        object["text"] = text.into();
    }
    *cut += usize::from(decoded.cut);
    let comment = match (text, decoded.cut) {
        (Some(_), false) => None,
        (Some(_), true) => Some("Cut: only the first 64 KiB of the body were kept."),
        (None, false) => Some("A binary body is left out."),
        (None, true) => {
            Some("A binary body, of which only the first 64 KiB were kept, is left out.")
        }
    };
    if let Some(comment) = comment {
        object["comment"] = comment.into();
    }
    decoded
}

/// The first header named `name`.
fn header(headers: &Headers, name: &str) -> Option<String> {
    headers
        .pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// The `Content-Type`, without its parameters unless asked for everything.
fn mime_type(headers: &Headers, sensitive: bool) -> String {
    let full = header(headers, "content-type").unwrap_or_default();
    if sensitive {
        full
    } else {
        full.split(';').next().unwrap_or_default().trim().to_owned()
    }
}

fn headers(headers: &Headers, sensitive: bool) -> Vec<Value> {
    let shown = headers.pairs().map(|(name, value)| {
        let value = if sensitive {
            value
        } else if name == "referer" || name == "location" {
            bare_reference(&value)
        } else {
            redact_header(&name, value)
        };
        json!({ "name": name, "value": value })
    });
    shown.collect()
}

/// The names and values of a query, decoded, one for each time they stand there.
fn query_string(query: &str) -> Vec<Value> {
    let decode = |text: &str| {
        let text = text.replace('+', " ");
        percent_decode(&text).unwrap_or(text)
    };
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    pairs
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            json!({ "name": decode(name), "value": decode(value) })
        })
        .collect()
}

/// The URL of an entry. `None` for a Callback that was not sent to an HTTP URL.
fn url(transaction: &Transaction, origin: &str, sensitive: bool) -> Option<String> {
    if transaction.callback.is_some() {
        return sent_url(&transaction.path, sensitive);
    }
    let slash = if transaction.path.starts_with('/') {
        ""
    } else {
        "/"
    };
    let mut url = format!("{origin}{slash}{}", encode_url(&transaction.path));
    if sensitive && !transaction.query.is_empty() {
        url.push('?');
        url.push_str(&encode_url(&transaction.query));
    }
    Some(url)
}

/// The scheme of a URL, if it has one.
fn scheme(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    let first = scheme.starts_with(|c: char| c.is_ascii_alphabetic());
    let rest = |c: char| c.is_ascii_alphanumeric() || "+.-".contains(c);
    (first && scheme.chars().all(rest)).then_some(scheme)
}

fn http(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// The host and port of an authority, without user name and password. `None` if that is not what is
/// left, as when an unescaped `/` in a password ended the authority early.
fn host_of(authority: &str) -> Option<&str> {
    let host = authority.rsplit('@').next()?;
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => rest.split_once(']')?,
        None => host.split_at(host.find(':').unwrap_or(host.len())),
    };
    let port = match port.strip_prefix(':') {
        Some(number) => number.chars().all(|c| c.is_ascii_digit()),
        None => port.is_empty(),
    };
    (port && !name.is_empty()).then_some(host)
}

/// Splits what follows `//` into the host and port, and the rest, without its fragment.
fn authority_and_rest(url: &str) -> Option<(&str, &str)> {
    let url = url.split('#').next().unwrap_or_default();
    let end = url.find(['/', '\\', '?']).unwrap_or(url.len());
    let (authority, rest) = url.split_at(end);
    Some((host_of(authority)?, rest))
}

/// The URL a Callback was sent to, without user name, password and fragment.
fn sent_url(url: &str, sensitive: bool) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    if !http(scheme) {
        return None;
    }
    let (host, mut rest) = authority_and_rest(rest)?;
    if !sensitive {
        rest = rest.split('?').next().unwrap_or_default();
    }
    let slash = if rest.starts_with('/') { "" } else { "/" };
    let scheme = scheme.to_ascii_lowercase();
    Some(format!("{scheme}://{host}{slash}{}", encode_url(rest)))
}

/// A `Referer` or `Location` without its credentials, query and fragment.
fn bare_reference(value: &str) -> String {
    let reference: String = value
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let reference = reference.trim();
    let slash = |c: char| c == '/' || c == '\\';
    let mut start = reference.chars();
    let authority_only = start.next().is_some_and(slash) && start.next().is_some_and(slash);
    let scheme = scheme(reference);
    if !authority_only && scheme.is_none() {
        let end = reference.find(['?', '#']).unwrap_or(reference.len());
        return reference[..end].to_owned();
    }
    let hidden = || "[REDACTED]".to_owned();
    if scheme.is_some_and(|scheme| !http(scheme)) {
        return hidden();
    }
    let after = scheme.map_or(reference, |scheme| &reference[scheme.len() + 1..]);
    let after = after.trim_start_matches(slash);
    let Some((host, rest)) = authority_and_rest(after) else {
        return hidden();
    };
    let path = rest.split('?').next().unwrap_or_default();
    let path = if path.is_empty() { "/" } else { path };
    let prefix = scheme.map_or_else(String::new, |s| format!("{}:", s.to_ascii_lowercase()));
    format!("{prefix}//{host}{path}")
}

/// A name for the file of one request: its method and path.
pub fn har_file_name(transaction: &Transaction) -> String {
    let path = if transaction.callback.is_some() {
        let url = sent_url(&transaction.path, false).unwrap_or_default();
        let after = url.split_once("://").map_or("", |(_, after)| after);
        after
            .find('/')
            .map_or_else(String::new, |at| after[at..].to_owned())
    } else {
        transaction.path.clone()
    };
    let words = |text: &str| {
        let mut words = String::new();
        for c in text.chars() {
            if c.is_ascii_alphanumeric() {
                words.push(c);
            } else if !words.ends_with('-') {
                words.push('-');
            }
        }
        words
    };
    let path = words(&path);
    let path = &path[..path.len().min(NAMED)];
    let path = path.strip_prefix('-').unwrap_or(path);
    let path = path.strip_suffix('-').unwrap_or(path);
    let path = if path.is_empty() { "root" } else { path };
    let method = words(&transaction.method).to_ascii_lowercase();
    format!("{method}-{path}.har")
}
