//! `mockaw skill`: the guide for coding agents, in the Agent Skills format
//! (<https://agentskills.io/specification>). The texts are those of `skills/mockaw/`, compiled in,
//! so that they match the version.

use std::borrow::Cow;
use std::io::{self, Write as _};

use crate::unless_closed;

/// Print a guide for coding agents: how to make, check and run a mock.
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw skill\n  mockaw skill rules\n  \
    mkdir -p .agents/skills/mockaw && mockaw skill > .agents/skills/mockaw/SKILL.md")]
pub(crate) struct Args {
    /// One part in detail: format, rules, templates, data, testing, openapi or schema
    topic: Option<String>,
}

macro_rules! text {
    ($path:literal) => {
        include_str!(concat!("../../../skills/mockaw/", $path))
    };
}

const TOPICS: [(&str, &str); 6] = [
    ("format", text!("references/format.md")),
    ("rules", text!("references/rules.md")),
    ("templates", text!("references/templates.md")),
    ("data", text!("references/data.md")),
    ("testing", text!("references/testing.md")),
    ("openapi", text!("references/openapi.md")),
];

/// The topic that is made from the code and is JSON.
const SCHEMA: &str = "schema";

/// The guide, or one topic of it.
pub(crate) fn guide(topic: Option<&str>) -> Result<Cow<'static, str>, String> {
    let Some(topic) = topic else {
        return Ok(text!("SKILL.md").into());
    };
    if topic == SCHEMA {
        return Ok(format!("{:#}\n", mockaw_core::json_schema()).into());
    }
    let found = TOPICS.iter().find(|(name, _)| *name == topic);
    found.map(|&(_, text)| text.into()).ok_or_else(|| {
        let names = TOPICS.map(|(name, _)| name).join(", ");
        format!("there is no topic `{topic}`; the topics are: {names}, {SCHEMA}")
    })
}

pub(crate) fn run(args: &Args) -> Result<(), String> {
    let text = guide(args.topic.as_deref())?;
    let written = io::stdout().lock().write_all(text.as_bytes());
    unless_closed(written).map_err(|error| format!("cannot write: {error}"))
}
