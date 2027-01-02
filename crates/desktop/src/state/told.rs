//! What a file or a Mock Server was found to have wrong, in words for the one who uses the window.

use mockaw_core::{Environment, Opened, Route, RouteType};

/// A message in few words, and as it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub words: String,
    pub full: String,
}

/// The method of `route` as it is shown, or what it is instead.
pub fn method_label(route: &Route) -> String {
    match route.kind {
        RouteType::Http => route.method.as_str().to_uppercase(),
        RouteType::Crud => "CRUD".to_owned(),
        RouteType::Ws => "WS".to_owned(),
    }
}

impl Told {
    /// A message that is in few words as it came.
    pub fn plain(words: &str) -> Self {
        Self {
            words: words.to_owned(),
            full: words.to_owned(),
        }
    }

    /// A value that was replaced when `environment` was opened. Its place is named instead of
    /// counted, and what would have been allowed is left out.
    pub(super) fn repair(full: String, environment: &Environment) -> Self {
        let words = full
            .strip_prefix('"')
            .and_then(|rest| rest.split_once("\" "))
            .and_then(|(path, what)| {
                let what = match what.split_once(", so it is now ") {
                    Some((allowed, now)) if allowed.starts_with("must be \"") => {
                        format!("was not valid, so it is now {now}")
                    }
                    _ => what.to_owned(),
                };
                Some(format!("{} {what}", place(path, environment)?))
            });
        Self {
            words: words.unwrap_or_else(|| full.clone()),
            full,
        }
    }

    /// What a Mock Server reported. Only what it says of Callbacks needs other words.
    pub fn problem(full: &str) -> Self {
        Self {
            words: callback(full).unwrap_or_else(|| full.to_owned()),
            full: full.to_owned(),
        }
    }
}

/// Takes what was replaced in the file that was `opened`.
pub(super) fn repairs(opened: &mut Opened) -> Vec<Told> {
    let explained = std::mem::take(&mut opened.explained).into_iter();
    explained
        .map(|repair| Told::repair(repair.words, &opened.environment))
        .collect()
}

/// `name`, or its number where it has none.
fn called(kind: &str, name: Option<&str>, index: usize) -> String {
    match name.filter(|name| !name.trim().is_empty()) {
        Some(name) => format!("{kind} {name}"),
        None => format!("{kind} {}", index + 1),
    }
}

/// What `routes[0].responses[1].statusCode` is in `environment`. `None` for a list not known here.
fn place(path: &str, environment: &Environment) -> Option<String> {
    let (mut places, mut property) = (Vec::new(), Vec::new());
    let mut route = None;
    for part in path.split('.') {
        let Some((list, index)) = part.strip_suffix(']').and_then(|p| p.split_once('[')) else {
            property.push(part);
            continue;
        };
        let index: usize = index.parse().ok()?;
        // Only the lists of which nothing is ever removed are looked up, as the numbers are those
        // from before that.
        places.push(match list {
            "routes" => {
                let found = environment.routes.get(index)?;
                route = Some(found);
                format!("Route {} /{}", method_label(found), found.endpoint)
            }
            "responses" => {
                // As Logs name it.
                let number = called("Response", None, index);
                let response = route?.responses.get(index);
                match response.map_or("", |response| response.label.trim()) {
                    "" => number,
                    label => format!("{number} ({label})"),
                }
            }
            "data" => {
                let bucket = environment.data.get(index);
                called("Data Bucket", bucket.map(|b| &*b.name), index)
            }
            "callbacks" if route.is_none() => {
                let callback = environment.callbacks.get(index);
                called("Callback", callback.map(|c| &*c.name), index)
            }
            "folders" => {
                let folder = environment.folders.get(index);
                called("Folder", folder.map(|f| &*f.name), index)
            }
            "callbacks" => called("Callback", None, index),
            "headers" => called("Header", None, index),
            "proxyReqHeaders" => called("Proxy request header", None, index),
            "proxyResHeaders" => called("Proxy response header", None, index),
            "rules" => called("Rule", None, index),
            "children" => called("Item", None, index),
            "rootChildren" => format!("{} of the Route list", called("Item", None, index)),
            _ => return None,
        });
    }
    let places = places.join(", ");
    Some(match (property.join("."), places.is_empty()) {
        (property, true) => format!("\"{property}\""),
        (property, false) if property.is_empty() => places,
        (property, false) => format!("\"{property}\" of {places}"),
    })
}

/// How the server reports a Callback that got no answer, which Logs list as failed too.
pub(super) fn callback_failure(name: &str, reason: &str) -> String {
    format!("Error while executing callback: {reason} (callback `{name}`)")
}

fn callback(full: &str) -> Option<String> {
    let named = |rest: &str| {
        let (why, name) = rest.strip_suffix("`)")?.rsplit_once(" (callback `")?;
        Some((reason(why), name.to_owned()))
    };
    if let Some(rest) = full.strip_prefix("Error while attaching file to callback request: ") {
        let (why, name) = named(rest)?;
        return Some(format!("Callback {name} failed: no file to attach: {why}"));
    }
    let rest = full.strip_prefix("Error while executing callback: ")?;
    if let Some((why, name)) = named(rest) {
        return Some(format!("Callback {name} failed: {why}"));
    }
    let unsent = rest.strip_prefix('`');
    Some(
        match unsent.and_then(|r| r.split_once("` was not sent: ")) {
            Some((name, why)) => format!("Callback {name} was not sent: {why}"),
            None => rest.to_owned(),
        },
    )
}

/// `why` without the layers of the network code around it.
fn reason(why: &str) -> String {
    let inner = why.strip_prefix("client error (");
    let why = inner
        .and_then(|rest| rest.split_once("): "))
        .map_or(why, |(_, cause)| cause);
    let why = why.strip_prefix("tcp connect error: ").unwrap_or(why);
    let why = why
        .rsplit_once(" (os error ")
        .map_or(why, |(cause, _)| cause);
    let mut letters = why.chars();
    match (letters.next(), letters.next()) {
        (Some(first), Some(second)) if second.is_lowercase() => {
            let rest = &why[first.len_utf8()..];
            format!("{}{rest}", first.to_lowercase())
        }
        _ => why.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Told, callback_failure, repairs};
    use mockaw_core::Environment;

    #[test]
    fn a_failed_callback_is_told_in_few_words() {
        let refused =
            "client error (Connect): tcp connect error: Connection refused (os error 111)";
        let file = "Error while attaching file to callback request: No such file (callback `A`)";
        let waiting = "Error while executing callback: `A` was not sent: too many are waiting";
        for (full, words) in [
            (
                &*callback_failure("Reserve stock", refused),
                "Callback Reserve stock failed: connection refused",
            ),
            (
                &callback_failure("A", "no answer within 30 seconds"),
                "Callback A failed: no answer within 30 seconds",
            ),
            (file, "Callback A failed: no file to attach: no such file"),
            (waiting, "Callback A was not sent: too many are waiting"),
            (
                "Error while executing callback: Max callback depth reached (5).",
                "Max callback depth reached (5).",
            ),
            (
                "/a: Error while serving the content",
                "/a: Error while serving the content",
            ),
            ("Proxy Mode is off: x", "Proxy Mode is off: x"),
        ] {
            let told = Told::problem(full);
            assert_eq!((&*told.words, &*told.full), (words, full));
        }
    }

    #[test]
    fn what_was_repaired_is_named() {
        let file = r#"{"lastMigration":33,"latency":"x",
            "data":[{"name":"Books","value":1}],
            "headers":[{"key":1}],
            "rootChildren":[{"type":"file"}],
            "routes":[
                {"method":"get","endpoint":"search","responseMode":"x","responses":[]},
                {"method":"post","endpoint":"orders","responses":[
                    {"label":"","statusCode":4220},
                    {"label":"Out of stock","statusCode":4220,"rules":[{"target":"x"}]}]}]}"#;
        let mut opened = Environment::parse_or_repair(file).expect("an Environment");
        let explained = opened.explained.clone();
        let told = repairs(&mut opened);
        for words in [
            "\"latency\" must be a number, so it is now 0",
            "\"value\" of Data Bucket Books must be a string, so it is now \"[\\n]\"",
            "\"key\" of Header 1 must be a string, so it is now empty",
            "Item 1 of the Route list could not be used and was removed",
            "\"responseMode\" of Route GET /search was not valid, so it is now not set",
            "\"statusCode\" of Route POST /orders, Response 1 must be less than or equal to 999, \
             so it is now 200",
            "\"target\" of Route POST /orders, Response 2 (Out of stock), Rule 1 was not valid, \
             so it is now \"body\"",
        ] {
            assert!(
                told.iter().any(|told| told.words == words),
                "{words} not in {told:#?}"
            );
        }
        let full = told.iter().map(|told| &told.full);
        assert!(full.eq(explained.iter().map(|repair| &repair.words)));
    }
}
