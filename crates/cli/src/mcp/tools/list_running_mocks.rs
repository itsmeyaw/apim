//! `list_running_mocks`: the mocks of this session.

use serde_json::json;

use super::schema::{array, object, only, reads, running, told};
use super::{Done, Mocks, Tool, limit};

pub(super) fn tool() -> Tool {
    Tool {
        name: "list_running_mocks",
        description: limit::description(
            "Lists the mock servers started in this session, with their UUID, name \
             and port.",
        ),
        input: only(json!({}), &[]),
        output: object(
            json!({
                "mocks": array(&running()),
                "cut": told("string", "What was left out and why"),
            }),
            &["mocks"],
        ),
        annotations: reads(false),
        action: |mocks, _| Box::pin(async move { Ok(mocks.list_running()) }),
    }
}

impl Mocks {
    fn list_running(&self) -> Done {
        if self.running.is_empty() {
            let text = "No mock servers are currently running.".to_owned();
            return Done::new(text, json!({ "mocks": [] }));
        }
        let mut lines = Vec::new();
        let mut mocks = Vec::new();
        let mut size = 0;
        for running in &self.running {
            let mut data = running.data();
            // So that a long name does not push other mocks out.
            limit::cut_strings(&mut data, 256);
            size += limit::size(&data);
            if size > limit::RESULT {
                break;
            }
            lines.push(format!(
                "- [{}] {} (port: {})",
                running.uuid,
                data["name"].as_str().unwrap_or_default(),
                data["port"]
            ));
            mocks.push(data);
        }
        let mut done = Done::new(lines.join("\n"), json!({ "mocks": mocks }));
        if lines.len() < self.running.len() {
            let cut = format!(
                "Only {} of the {} running mocks are listed.",
                lines.len(),
                self.running.len()
            );
            done.data["cut"] = cut.as_str().into();
            done.text.push(cut);
        }
        done
    }
}
