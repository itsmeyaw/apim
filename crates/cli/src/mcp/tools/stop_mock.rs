//! `stop_mock`: ends a mock of this session.

use serde::Deserialize;
use serde_json::json;

use super::schema::{changes, kind, object, only, uuid};
use super::{Done, Mocks, Tool, arguments, stop_server};

#[derive(Deserialize)]
struct Stop {
    uuid: String,
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "stop_mock",
        description: "Stops a mock server started in this session.".to_owned(),
        input: only(json!({ "uuid": uuid() }), &["uuid"]),
        output: object(
            json!({ "uuid": kind("string"), "name": kind("string") }),
            &["uuid", "name"],
        ),
        annotations: changes(true, false),
        action: |mocks, given| {
            Box::pin(async move { mocks.stop(&arguments::<Stop>(given)?).await })
        },
    }
}

impl Mocks {
    async fn stop(&mut self, asked: &Stop) -> Result<Done, String> {
        let index = self.position(&asked.uuid)?;
        let running = self.running.remove(index);
        let stopped = Done::new(
            format!("Mock server '{}' stopped.", running.name),
            json!({ "uuid": running.uuid, "name": running.name }),
        );
        stop_server(running).await;
        Ok(stopped)
    }
}
