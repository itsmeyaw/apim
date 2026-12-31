//! Reading and writing Environment Files.

use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::model::Environment;
use crate::schema;

/// The newest format this version reads: Mockoon's last migration.
const NEWEST_MIGRATION: u32 = 33;

/// An Environment read from a file.
#[derive(Debug)]
pub struct Opened {
    pub environment: Environment,
    /// What was wrong in the file and has been replaced by a default.
    pub repairs: Vec<String>,
}

/// Why a file cannot be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not an Environment File: the JSON is not an object")]
    NotAnObject,
    #[error(
        "this file is from a newer version (lastMigration {0}, newest supported is \
         {NEWEST_MIGRATION}); update apim to open it"
    )]
    TooNew(f64),
    #[error("no lastMigration: this is not an Environment File, or it is too old or damaged")]
    NoVersion,
}

/// The JSON object in a file, and its `lastMigration` if that is a number.
fn read(json: &str) -> Result<(Map<String, Value>, Option<f64>), OpenError> {
    let Value::Object(object) = serde_json::from_str(json)? else {
        return Err(OpenError::NotAnObject);
    };
    let version = object.get("lastMigration").and_then(schema::as_number);
    Ok((object, version))
}

impl Environment {
    /// Reads an Environment File: upgrades an old one, repairs a damaged one and refuses a newer
    /// one. A file without `lastMigration` is refused, see [`Environment::parse_or_repair`].
    pub fn parse(json: &str) -> Result<Opened, OpenError> {
        let (object, version) = read(json)?;
        match version {
            Some(version) => Self::from_object(object, Some(version)),
            None => Err(OpenError::NoVersion),
        }
    }

    /// Like [`Environment::parse`], but also turns a JSON object without `lastMigration` into an
    /// Environment, as Mockoon does with `--repair`.
    pub fn parse_or_repair(json: &str) -> Result<Opened, OpenError> {
        let (object, version) = read(json)?;
        Self::from_object(object, version)
    }

    fn from_object(
        mut object: Map<String, Value>,
        version: Option<f64>,
    ) -> Result<Opened, OpenError> {
        if let Some(newer) = version.filter(|&v| v > f64::from(NEWEST_MIGRATION)) {
            return Err(OpenError::TooNew(newer));
        }
        let repairs = schema::repair(&mut object);
        // Not `Environment::deserialize`, which is the plain derive and forgets the key order.
        let mut environment: Environment = serde_json::from_value(Value::Object(object))?;
        environment.renew_duplicate_uuids(&mut HashSet::new());
        Ok(Opened {
            environment,
            repairs,
        })
    }

    /// The content of the Environment File, formatted as Mockoon writes it.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}
