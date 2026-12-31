//! What a running mock has received, and putting it back to how it was at its start.

use mockaw_server::Transaction;
use serde::Deserialize;
use serde_json::{Value, json};

use super::limit::{self, cut_strings};
use super::{Done, Mocks};

/// How many requests each mock keeps, so that memory stays low.
pub(super) const KEPT: usize = 100;
/// Bytes of each text of a request in a result.
const TEXT: usize = 4096;

#[derive(Deserialize)]
pub(super) struct Requests {
    uuid: String,
    method: Option<String>,
    path: Option<String>,
    limit: Option<usize>,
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
    pub(super) fn requests(&self, asked: &Requests) -> Result<Done, String> {
        let kept = self.find(&asked.uuid)?.server.transactions().list();
        // A Callback is a request the mock sent.
        let received = kept.iter().filter(|request| request.callback.is_none());
        let matching: Vec<_> = received.clone().filter(|one| asked.wants(one)).collect();
        let wanted = asked.limit.unwrap_or(10).clamp(1, KEPT);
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
            "kept": received.count(),
        });
        if !cut.is_empty() {
            data["cut"] = cut.join(" ").into();
        }
        Ok(Done::new(data.to_string(), data))
    }

    pub(super) fn reset(&self, uuid: &str) -> Result<Done, String> {
        let running = self.find(uuid)?;
        let name = &running.name;
        let reset = running.server.reset();
        reset.map_err(|error| format!("Failed to reset mock server '{name}': {error}"))?;
        running.log.info("Server reset");
        Ok(Done::new(
            format!(
                "Mock server '{name}' was reset: Data Buckets, sequences and global variables are \
                 as after a start. Its requests were cleared too."
            ),
            json!({ "uuid": uuid, "name": name, "requestsCleared": true }),
        ))
    }
}
