//! The app's own file that remembers the open Environments and what of them the files do not
//! hold: `{"environments": ["/path/to/file.json"], "disabledRoutes": {"<environment>": ["<route>"]},
//! "collapsedFolders": {..}}`. Everything here blocks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use mockaw_core::replace_file;
use serde_json::{Value, json};

use crate::state::{Action, Remembered};

const FILE: &str = "environments.json";

fn parse(text: &str) -> Option<Remembered> {
    let value: Value = serde_json::from_str(text).ok()?;
    let paths = value.get("environments")?.as_array()?;
    let paths = paths
        .iter()
        .map(|p| p.as_str().map(PathBuf::from))
        .collect::<Option<_>>()?;
    // Lists written before these were remembered do not have them.
    let by_environment = |key| {
        let lists = value.get(key).cloned().unwrap_or_else(|| json!({}));
        serde_json::from_value::<BTreeMap<String, Vec<String>>>(lists).ok()
    };
    Some(Remembered {
        paths,
        disabled_routes: by_environment("disabledRoutes")?,
        collapsed_folders: by_environment("collapsedFolders")?,
    })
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
    let listed = |remembered, problem, writable| Action::ListRead {
        remembered,
        problem,
        writable,
    };
    let Some(path) = folder.map(|folder| folder.join(FILE)) else {
        let problem = "There is no home folder: open Environments are not remembered.";
        return listed(Remembered::default(), Some(problem.to_owned()), false);
    };
    let reason = match fs::read_to_string(&path) {
        Ok(text) => match parse(&text) {
            Some(remembered) => return listed(remembered, None, true),
            None => "it is not a list of files".to_owned(),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return listed(Remembered::default(), None, true);
        }
        Err(error) => error.to_string(),
    };
    let problem = format!("Cannot read {}: {reason}.", path.display());
    match set_aside(&path) {
        Ok(aside) => {
            let problem = format!("{problem} It was kept as {}.", aside.display());
            listed(Remembered::default(), Some(problem), true)
        }
        Err(error) => {
            let problem = format!("{problem} Open Environments are not remembered: {error}.");
            listed(Remembered::default(), Some(problem), false)
        }
    }
}

pub(crate) fn write(folder: &Path, remembered: &Remembered) -> Result<(), String> {
    let failed =
        |error: &dyn std::fmt::Display| format!("Cannot save the list of Environments: {error}");
    let text = serde_json::to_string_pretty(&json!({
        "environments": remembered.paths,
        "disabledRoutes": remembered.disabled_routes,
        "collapsedFolders": remembered.collapsed_folders,
    }));
    let text = text.map_err(|error| failed(&error))?;
    fs::create_dir_all(folder)
        .and_then(|()| replace_file(&folder.join(FILE), text.as_bytes()))
        .map_err(|error| failed(&error))
}
