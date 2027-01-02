//! How a URL is shown: without the user name and password in it.

use std::borrow::Cow;

use crate::response::encode_url;

/// A `proxyHost` as it may be shown: without the user name and password in it.
///
/// Everything up to the last `@` goes, and not only what a URL parser takes for them, as a password
/// that is not escaped may hold `/`, `?`, `#` or `@`, and the scheme may be missing.
pub fn without_credentials(url: &str) -> Cow<'_, str> {
    let start = url.find("://").map_or(0, |at| at + 3);
    match url.rfind('@').filter(|&at| at >= start) {
        Some(at) => Cow::Owned(format!("{}[REDACTED]{}", &url[..start], &url[at..])),
        None => Cow::Borrowed(url),
    }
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
pub(crate) fn sent_url(url: &str, sensitive: bool) -> Option<String> {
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
pub(crate) fn bare_reference(value: &str) -> String {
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
