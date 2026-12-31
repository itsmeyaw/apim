//! Reading and writing Environment Files.

use crate::model::Environment;

/// An Environment read from a file.
#[derive(Debug)]
pub struct Opened {
    pub environment: Environment,
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl Environment {
    pub fn parse(json: &str) -> Result<Opened, OpenError> {
        Ok(Opened {
            environment: serde_json::from_str(json)?,
        })
    }

    /// The content of the Environment File, formatted as Mockoon writes it.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}
