//! How a URL is shown: without the user name and password in it.

use std::borrow::Cow;
use std::net::Ipv6Addr;

use crate::response::encode_url;

/// Both start an authority, as in a browser.
const SLASHES: [char; 2] = ['/', '\\'];

/// A `proxyHost` as it may be shown: without the user name and password in it.
///
/// Everything up to the last `@` goes, and not only what a URL parser takes for them, as a password
/// that is not escaped may hold `/`, `?`, `#` or `@`, and the scheme may be missing.
pub fn without_credentials(url: &str) -> Cow<'_, str> {
    hide(url, after_scheme(url), url.len()).map_or(Cow::Borrowed(url), Cow::Owned)
}

/// The URL of a Callback, as its Template gave it, as it may be shown.
///
/// A later `@` may be part of a path or a query, as in `https://host/?mail=a@b`. What follows a
/// host is therefore shown. Without a host in its place, everything up to the last `@` goes.
/// What cannot be told apart is shown: `first.last:12/x@host`, `name/x@host` and the end of
/// `u:p@s.s/w@host` may be passwords.
pub(crate) fn callback_url(url: &str) -> Cow<'_, str> {
    let read = as_read(url);
    let after_slashes = |at: usize| read.len() - read[at..].trim_start_matches(SLASHES).len();
    let start = if url.starts_with('/') {
        match after_slashes(0) {
            // A path of the own server.
            1 => return Cow::Borrowed(url),
            start => start,
        }
    } else if let Some(scheme) = scheme(&read).filter(|scheme| http(scheme)) {
        after_slashes(scheme.len() + 1)
    } else {
        after_scheme(&read)
    };
    let rest = &read[start..];
    let authority = &rest[..rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len())];
    let end = match authority.rsplit_once('@') {
        // Without a scheme it is never sent, so there is no host to show.
        _ if start == 0 => read.len(),
        Some((_, host)) if is_clear_host(host) => start + authority.len(),
        None if is_clear_host(authority) || is_bare_name(authority) => return Cow::Borrowed(url),
        _ => read.len(),
    };
    hide(&read, start, end).map_or(Cow::Borrowed(url), Cow::Owned)
}

/// What a URL parser reads of `url`: it skips spaces around it, and tabs and line ends inside.
pub(crate) fn as_read(url: &str) -> String {
    url.trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect()
}

/// The URL without what stands from `start` to the last `@` before `end`, if there is one.
fn hide(url: &str, start: usize, end: usize) -> Option<String> {
    let at = start + url[start..end].rfind('@')?;
    Some(format!("{}[REDACTED]{}", &url[..start], &url[at..]))
}

/// Where the text after a scheme and its `://` starts. 0 if there is none.
fn after_scheme(url: &str) -> usize {
    let scheme = scheme(url.trim_start());
    url.find("://")
        .filter(|&at| scheme == Some(url[..at].trim_start()))
        .map_or(0, |at| at + 3)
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
    name_and_port(host).map(|_| host)
}

/// Whether this can hardly be a part of a user name and password: a name with a dot, `localhost` or
/// an address in brackets, with a valid port or none.
fn is_clear_host(text: &str) -> bool {
    name_and_port(text).is_some_and(|(name, port)| {
        let known = if text.starts_with('[') {
            name.parse::<Ipv6Addr>().is_ok()
        } else {
            name.contains('.') || name.eq_ignore_ascii_case("localhost")
        };
        known && port.is_none_or(|port| port.parse::<u16>().is_ok())
    })
}

/// A name without a port, such as `host`. After an `@` it may as well be the end of a password.
fn is_bare_name(text: &str) -> bool {
    !text.is_empty() && !text.contains(':')
}

/// The name of a host, without the brackets of an address, and its port.
fn name_and_port(host: &str) -> Option<(&str, Option<&str>)> {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => rest.split_once(']')?,
        None => host.split_at(host.find(':').unwrap_or(host.len())),
    };
    let number = port.strip_prefix(':');
    let valid = number.map_or(port.is_empty(), |n| n.chars().all(|c| c.is_ascii_digit()));
    (valid && !name.is_empty()).then_some((name, number))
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
    let reference = as_read(value);
    let reference = reference.trim();
    let slash = |c: char| SLASHES.contains(&c);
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

#[cfg(test)]
mod tests {
    use super::callback_url;

    /// Here and not with the other URLs, as sending to these would look their hosts up.
    #[test]
    fn a_callback_shows_what_reads_as_a_host() {
        for (url, shown) in [
            ("https://host/?mail=a@b", "https://host/?mail=a@b"),
            ("http://[::1]/a@b", "http://[::1]/a@b"),
            (
                "http://u:p@a.test/?mail=a@b",
                "http://[REDACTED]@a.test/?mail=a@b",
            ),
            ("http://u:p@host/?mail=a@b", "http://[REDACTED]@b"),
            ("http://u:p@ss/w@host", "http://[REDACTED]@host"),
            ("http://u:p@[a.b]/w@host", "http://[REDACTED]@host"),
            // These may be passwords too.
            ("http://first.last:12/x@host", "http://first.last:12/x@host"),
            ("http://u:p@s.s/w@host", "http://[REDACTED]@s.s/w@host"),
        ] {
            assert_eq!(callback_url(url), shown, "{url}");
        }
    }
}
