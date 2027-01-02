//! `reset_mock`: puts a running mock back to how it was at its start.

use serde::Deserialize;
use serde_json::json;

use super::schema::{changes, kind, object, only, uuid};
use super::{Done, Mocks, Tool, arguments};

#[derive(Deserialize)]
struct Reset {
    uuid: String,
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "reset_mock",
        description: "Puts a mock started in this session back to how it was at its start: \
             Data Buckets, sequences and global variables. A connection that stays \
             open keeps its own count (UNICAST, replies). Its requests are cleared \
             too, and requests still being answered are not added. Its file is not \
             changed."
            .to_owned(),
        input: only(json!({ "uuid": uuid() }), &["uuid"]),
        output: object(
            json!({
                "uuid": kind("string"),
                "name": kind("string"),
                "requestsCleared": kind("boolean"),
            }),
            &["uuid", "name", "requestsCleared"],
        ),
        annotations: changes(true, false),
        action: |mocks, given| Box::pin(async move { mocks.reset(&arguments::<Reset>(given)?) }),
    }
}

impl Mocks {
    fn reset(&self, asked: &Reset) -> Result<Done, String> {
        let uuid = &asked.uuid;
        let running = self.find(uuid)?;
        let name = &running.name;
        let reset = running.server.reset();
        reset.map_err(|error| format!("Failed to reset mock server '{name}': {error}"))?;
        running.log.info("Server reset");
        Ok(Done::new(
            format!(
                "Mock server '{name}' was reset: Data Buckets, sequences and global variables are \
                 as after a start. A connection that stays open keeps its own count (UNICAST, \
                 replies). Its requests were cleared too."
            ),
            json!({ "uuid": uuid, "name": name, "requestsCleared": true }),
        ))
    }
}
