//! `get_guide`: the guide of `mockaw skill`, or one topic of it.

use serde::Deserialize;
use serde_json::json;

use super::schema::{kind, object, only, reads, told};
use super::{Done, Tool, arguments};
use crate::skill;

#[derive(Deserialize)]
struct Guide {
    topic: Option<String>,
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "get_guide",
        description: "Gives the guide to mock files and to these tools: how to write Routes, \
             Responses, Rules, Templates and Data Buckets. Read it before you write or \
             change a mock. Without a topic, the overview."
            .to_owned(),
        input: only(
            json!({
                "topic": told(
                    "string",
                    "One part in detail: format, rules, templates, data, testing, openapi or \
                     schema (the JSON Schema of the file)",
                ),
            }),
            &[],
        ),
        output: object(json!({ "text": kind("string") }), &["text"]),
        annotations: reads(false),
        action: |_, given| Box::pin(async move { guide(&arguments(given)?) }),
    }
}

/// The guide of `mockaw skill`, or one topic of it.
fn guide(asked: &Guide) -> Result<Done, String> {
    let text = skill::guide(asked.topic.as_deref())?.into_owned();
    let data = json!({ "text": text });
    Ok(Done::new(text, data))
}
