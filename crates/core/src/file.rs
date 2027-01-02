//! Reading and writing Environment Files.

use std::collections::HashSet;
use std::path::Path;
use std::{fs, io};

use serde_json::{Map, Value};

use crate::migrations::{self, NEWEST};
use crate::model::Environment;
use crate::schema::Problem;
use crate::{save, schema};

/// An Environment read from a file.
#[derive(Debug)]
pub struct Opened {
    pub environment: Environment,
    /// What was wrong in the file and has been replaced by a default.
    pub repairs: Vec<String>,
    /// The same, worded for a person: what was there and what is there now.
    pub explained: Vec<String>,
    /// UUIDs of Routes an old file had switched off. The format no longer stores this.
    pub disabled_routes: Vec<String>,
    /// UUIDs of Folders an old file had collapsed. The format no longer stores this.
    pub collapsed_folders: Vec<String>,
}

/// Why a file cannot be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("cannot read the file: {0}")]
    Read(#[from] io::Error),
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not an Environment File: the JSON is not an object")]
    NotAnObject,
    #[error(
        "this file is from a newer version (lastMigration {0}, newest supported is \
         {NEWEST}); update mockaw to open it"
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

/// What is wrong with an Environment File as it is, without upgrading or repairing it, in Mockoon's
/// wording. Nothing wrong gives an empty list.
pub fn check(json: &str) -> Result<Vec<Problem>, serde_json::Error> {
    let problem = |path: &str, message: String| {
        vec![Problem {
            path: path.to_owned(),
            message,
        }]
    };
    Ok(match read(json) {
        Ok((mut object, version)) => match version.filter(|&v| v > f64::from(NEWEST)) {
            Some(newer) => problem("", OpenError::TooNew(newer).to_string()),
            None => schema::repair(&mut object).0,
        },
        Err(OpenError::Json(error)) => return Err(error),
        Err(_) => problem("value", "must be of type object".to_owned()),
    })
}

impl Environment {
    /// Reads the Environment File at `path`, see [`Environment::parse`].
    pub fn open(path: &Path) -> Result<Opened, OpenError> {
        Self::parse(&fs::read_to_string(path)?)
    }

    /// Writes the Environment File. A crash or a full disk leaves the old file as it was. A
    /// symbolic link stays one, permissions are kept and a read-only file is refused.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        save::replace_file(path, self.to_json()?.as_bytes())
    }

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
        if let Some(newer) = version.filter(|&v| v > f64::from(NEWEST)) {
            return Err(OpenError::TooNew(newer));
        }
        // Like Mockoon, a file without a version is repaired but not migrated.
        let moved = version.map(|from| migrations::migrate(&mut object, from));
        let moved = moved.unwrap_or_default();
        let (repairs, explained) = schema::repair(&mut object);
        let repairs = repairs.iter().map(ToString::to_string).collect();
        // Not `Environment::deserialize`, which is the plain derive and forgets the key order.
        let mut environment: Environment = serde_json::from_value(Value::Object(object))?;
        environment.renew_duplicate_uuids(&mut HashSet::new());
        Ok(Opened {
            environment,
            repairs,
            explained,
            disabled_routes: moved.disabled_routes,
            collapsed_folders: moved.collapsed_folders,
        })
    }

    /// The content of the Environment File, formatted as Mockoon writes it.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}
