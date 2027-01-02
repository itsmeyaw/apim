//! `get_requests`: what a running mock has received.

use mockaw_server::Transaction;
use serde::Deserialize;
use serde_json::{Value, json};

use super::limit::{self, cut_strings};
use super::schema::{array, integer, kind, object, only, reads, told, uuid};
use super::{Done, Mocks, Tool, arguments};

/// How many requests each mock keeps, so that memory stays low.
pub(super) const KEPT: usize = 100;
/// How many are given when the client does not say.
const GIVEN: usize = 10;
/// Bytes of each text of a request in a result.
const TEXT: usize = 4096;

#[derive(Deserialize)]
struct Requests {
    uuid: String,
    method: Option<String>,
    path: Option<String>,
    limit: Option<usize>,
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "get_requests",
        description: limit::description(&format!(
            "Gives the requests that a mock started in this session received, newest \
             first, each with the answer it got, as in the log: secret headers are \
             hidden. Each mock keeps its newest {KEPT}.",
        )),
        input: only(
            json!({
                "uuid": uuid(),
                "method": told("string", "Only requests with this method"),
                "path": told(
                    "string",
                    "Only requests to this path, such as /users/42, or answered by the Route \
                     with this path, such as /users/:id",
                ),
                "limit": integer(
                    0,
                    None,
                    &format!("How many to give, at most {KEPT}; {GIVEN} without it"),
                ),
            }),
            &["uuid"],
        ),
        output: object(
            json!({
                "requests": array(&kind("object")),
                "matching": told("integer", "How many of the kept requests pass the filters"),
                "kept": told("integer", "How many requests are kept"),
                "cut": told("string", "What was left out and why"),
            }),
            &["requests", "matching", "kept"],
        ),
        annotations: reads(false),
        action: |mocks, given| {
            Box::pin(async move { mocks.requests(&arguments::<Requests>(given)?) })
        },
    }
}

impl Requests {
    /// Whether the request has the method and path asked for. The path is the one requested or the
    /// one of the Route that answered, without the query.
    fn wants(&self, request: &Transaction) -> bool {
        let method = self.method.as_ref();
        let path = self.path.as_ref().map(|path| path.trim_start_matches('/'));
        let is = |found: &str, path| found.strip_prefix('/') == Some(path);
        method.is_none_or(|method| method.eq_ignore_ascii_case(&request.method))
            && path.is_none_or(|path| {
                let route = request.route.as_ref();
                is(&request.path, path) || route.is_some_and(|route| is(&route.path, path))
            })
    }
}

/// The log's form of a request, with long texts cut.
fn entry(request: &Transaction) -> Value {
    let mut entry = request.log_entry();
    for side in ["request", "response"] {
        if cut_strings(&mut entry[side], TEXT) {
            entry[side]["truncated"] = true.into();
        }
    }
    entry
}

impl Mocks {
    fn requests(&self, asked: &Requests) -> Result<Done, String> {
        let kept = self.find(&asked.uuid)?.server.transactions().list();
        let matching: Vec<_> = kept.iter().filter(|one| asked.wants(one)).collect();
        let wanted = asked.limit.unwrap_or(GIVEN).clamp(1, KEPT);
        let wanted = wanted.min(matching.len());

        let mut size = 0;
        let mut entries = Vec::new();
        for request in matching.iter().rev().take(wanted) {
            let entry = entry(request);
            size += entry.to_string().len();
            if size > limit::RESULT {
                break;
            }
            entries.push(entry);
        }
        let mut cut = Vec::new();
        if entries.len() < wanted {
            cut.push(format!(
                "Only {} of the {wanted} asked for fit in one result; filter by method or path.",
                entries.len()
            ));
        }
        if kept.len() >= KEPT {
            cut.push(format!(
                "Only the newest {KEPT} requests are kept; older ones are dropped."
            ));
        }
        let mut data = json!({
            "requests": entries,
            "matching": matching.len(),
            "kept": kept.len(),
        });
        if !cut.is_empty() {
            data["cut"] = cut.join(" ").into();
        }
        Ok(Done::new(data.to_string(), data))
    }
}
