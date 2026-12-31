//! The app's own file that remembers the open Environments:
//! `{"environments": ["/path/to/file.json"]}`. Everything here blocks.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use mockaw_core::replace_file;
use serde_json::{Value, json};

use crate::state::Action;

const FILE: &str = "environments.json";

fn parse(text: &str) -> Option<Vec<PathBuf>> {
    let value: Value = serde_json::from_str(text).ok()?;
    let paths = value.get("environments")?.as_array()?;
    paths
        .iter()
        .map(|p| p.as_str().map(PathBuf::from))
        .collect()
}

/// Moves a list that cannot be used out of the way, so that the next save does not destroy it.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let aside = path.with_extension(format!("{seconds}.bak"));
    fs::rename(path, &aside)?;
    Ok(aside)
}

/// The [`Action::ListRead`] for the list in `folder`.
pub(crate) fn read(folder: Option<&Path>) -> Action {
    let listed = |paths, problem, writable| Action::ListRead {
        paths,
        problem,
        writable,
    };
    let Some(path) = folder.map(|folder| folder.join(FILE)) else {
        let problem = "There is no home folder: open Environments are not remembered.";
        return listed(Vec::new(), Some(problem.to_owned()), false);
    };
    let reason = match fs::read_to_string(&path) {
        Ok(text) => match parse(&text) {
            Some(paths) => return listed(paths, None, true),
            None => "it is not a list of files".to_owned(),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return listed(Vec::new(), None, true);
        }
        Err(error) => error.to_string(),
    };
    let problem = format!("Cannot read {}: {reason}.", path.display());
    match set_aside(&path) {
        Ok(aside) => {
            let problem = format!("{problem} It was kept as {}.", aside.display());
            listed(Vec::new(), Some(problem), true)
        }
        Err(error) => {
            let problem = format!("{problem} Open Environments are not remembered: {error}.");
            listed(Vec::new(), Some(problem), false)
        }
    }
}

pub(crate) fn write(folder: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let failed =
        |error: &dyn std::fmt::Display| format!("Cannot save the list of Environments: {error}");
    let text = serde_json::to_string_pretty(&json!({ "environments": paths }));
    let text = text.map_err(|error| failed(&error))?;
    fs::create_dir_all(folder)
        .and_then(|()| replace_file(&folder.join(FILE), text.as_bytes()))
        .map_err(|error| failed(&error))
}
