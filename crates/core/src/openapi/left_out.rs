//! What an import leaves out, told as one line for each kind.

use super::deref::Tree;

/// How many places a line names.
const NAMED: usize = 3;

/// How many examples one Response of the specification gives Responses for, so that a small file
/// cannot use up the memory.
pub(super) const MAX_EXAMPLES: usize = 100;

/// Places of the specification, such as `GET /pets 200`, by what is missing there.
#[derive(Default)]
pub(super) struct LeftOut {
    /// Responses with an empty body although the specification describes one.
    pub(super) empty: Vec<String>,
    /// Examples whose value is in an `externalValue`.
    external: Vec<String>,
    /// Examples without any value, such as a `$ref` that was not followed.
    without_value: Vec<String>,
    /// Media types whose examples lost to those of another one.
    pub(super) media_types: Vec<String>,
    /// Status codes such as `2XX`.
    pub(super) statuses: Vec<String>,
    /// How many examples were over the limit, and of which Responses.
    over_limit: (usize, Vec<String>),
}

impl LeftOut {
    /// Notes the example `name`, which has no `value`.
    pub(super) fn example(&mut self, place: &str, name: &str, example: &Tree) {
        let list = if example.get("externalValue").is_some() {
            &mut self.external
        } else {
            &mut self.without_value
        };
        list.push(format!("{place} {name}"));
    }

    /// Notes that a Response has `count` examples more than are taken.
    pub(super) fn over_limit(&mut self, place: &str, count: usize) {
        self.over_limit.0 += count;
        self.over_limit.1.push(place.to_owned());
    }

    pub(super) fn warnings(&self) -> Vec<String> {
        let over_limit =
            format!("example(s) over the limit of {MAX_EXAMPLES} for one response left out");
        [
            (
                self.empty.len(),
                &self.empty,
                "Response(s) with an empty body although the specification describes one",
            ),
            (
                self.external.len(),
                &self.external,
                "example(s) with externalValue not fetched",
            ),
            (
                self.without_value.len(),
                &self.without_value,
                "example(s) without a value left out",
            ),
            (self.over_limit.0, &self.over_limit.1, over_limit.as_str()),
            (
                self.media_types.len(),
                &self.media_types,
                "other media type(s) with examples left out",
            ),
            (
                self.statuses.len(),
                &self.statuses,
                "status code(s) that are not a number left out",
            ),
        ]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, places, what)| line(count, places, what))
        .collect()
    }
}

fn line(count: usize, places: &[String], what: &str) -> String {
    let named: Vec<String> = places.iter().take(NAMED).map(|p| printable(p)).collect();
    let more = match places.len().checked_sub(NAMED) {
        Some(more) if more > 0 => format!(" and {more} more"),
        _ => String::new(),
    };
    format!("{count} {what}: {}{more}", named.join(", "))
}

/// Text of a specification, safe for a terminal and short.
fn printable(text: &str) -> String {
    let shown = text.chars().take(80);
    shown
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
