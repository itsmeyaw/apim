//! The app's own files. `environments.json` remembers the open Environments, what of them the
//! files do not hold and what was shown: `{"environments": ["/path/to/file.json"],
//! "disabledRoutes": {"/path/to/file.json": ["<route>"]}, "collapsedFolders": {..},
//! "selected": "/path/to/file.json", "view": "Routes", "selectedRoutes": {..},
//! "openRoutes": {"/path/to/file.json": ["<route>"]}, "columns": [264, 248]}`. `settings.json`
//! holds the settings. Everything here blocks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use mockaw_core::replace_file;
use mockaw_server::MAX_TRANSACTIONS;
use serde_json::{Map, Value, json};

use crate::state::{Action, Columns, Remembered, Settings, ThemeChoice, View, WatchMode};

const FILE: &str = "environments.json";
const SETTINGS: &str = "settings.json";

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
        serde_json::from_value::<BTreeMap<PathBuf, Vec<String>>>(lists).ok()
    };
    // What was shown is only a convenience: a value that cannot be used gets the default.
    let title = value.get("view").and_then(Value::as_str);
    let view = View::ALL.into_iter().find(|v| Some(v.title()) == title);
    let routes = value.get("selectedRoutes").cloned().unwrap_or_default();
    Some(Remembered {
        paths,
        disabled_routes: by_environment("disabledRoutes")?,
        collapsed_folders: by_environment("collapsedFolders")?,
        selected: value
            .get("selected")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        view: view.unwrap_or_default(),
        selected_routes: serde_json::from_value(routes).unwrap_or_else(|_| BTreeMap::new()),
        // Older lists have no tabs.
        open_routes: by_environment("openRoutes").unwrap_or_default(),
        columns: columns(&value).unwrap_or_default(),
    })
}

fn columns(value: &Value) -> Option<Columns> {
    let value = value.get("columns")?.clone();
    let [environments, list] = serde_json::from_value::<[f32; 2]>(value).ok()?;
    let usable = |width: f32, (least, most)| (least..=most).contains(&width);
    // Older versions kept shares of the window, which no width is as small as.
    (usable(environments, Columns::ENVIRONMENTS) && usable(list, Columns::LIST))
        .then_some(Columns { environments, list })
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
        let problem = "There is no home folder, so Mockaw does not remember the open Environments.";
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

/// Writes `object` with the `known` keys set. The others stay as they are.
fn write_object<const N: usize>(
    path: &Path,
    mut object: Map<String, Value>,
    known: [(&str, Value); N],
) -> io::Result<()> {
    object.extend(known.map(|(key, value)| (key.to_owned(), value)));
    let text = serde_json::to_string_pretty(&object)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    replace_file(path, text.as_bytes())
}

/// Keys this version does not know stay in the file.
pub(crate) fn write(folder: &Path, remembered: &Remembered) -> Result<(), String> {
    let failed =
        |error: &dyn std::fmt::Display| format!("Cannot save the list of Environments: {error}");
    let path = folder.join(FILE);
    // One that was damaged since the start holds nothing to keep.
    let object = object_in(&path).unwrap_or_else(|_| Map::new());
    let columns = [remembered.columns.environments, remembered.columns.list];
    let known = [
        ("environments", json!(remembered.paths)),
        ("disabledRoutes", json!(remembered.disabled_routes)),
        ("collapsedFolders", json!(remembered.collapsed_folders)),
        ("selected", json!(remembered.selected)),
        ("view", json!(remembered.view.title())),
        ("selectedRoutes", json!(remembered.selected_routes)),
        ("openRoutes", json!(remembered.open_routes)),
        ("columns", json!(columns)),
    ];
    write_object(&path, object, known).map_err(|error| failed(&error))
}

/// The settings in `object`. A missing or unusable value gets its default.
fn settings_in(object: &Map<String, Value>) -> Settings {
    let default = Settings::default();
    let text = |key| object.get(key).and_then(Value::as_str);
    let flag = |key, default| object.get(key).and_then(Value::as_bool).unwrap_or(default);
    let number = |key| object.get(key).and_then(Value::as_u64);
    let limit = number("maxTransactions").and_then(|n| usize::try_from(n).ok());
    let folder = text("storageFolder").map(PathBuf::from);
    Settings {
        theme: ThemeChoice::ALL
            .into_iter()
            .find(|t| Some(t.name()) == text("theme"))
            .unwrap_or(default.theme),
        watch: WatchMode::ALL
            .into_iter()
            .find(|w| Some(w.name()) == text("fileWatching"))
            .unwrap_or(default.watch),
        storage_folder: folder.filter(|folder| folder.is_absolute()),
        faker_seed: number("fakerSeed"),
        max_transactions: limit.map_or(default.max_transactions, |n| n.clamp(1, MAX_TRANSACTIONS)),
        env_vars_prefix: text("envVarsPrefix").map_or(default.env_vars_prefix, str::to_owned),
        admin_api: flag("adminApi", default.admin_api),
        proxy_verify_tls: flag("proxyVerifyTls", default.proxy_verify_tls),
        random_latency: flag("randomLatency", default.random_latency),
        check_for_updates: flag("checkForUpdates", default.check_for_updates),
        mockoon_offered: flag("mockoonOffered", default.mockoon_offered),
    }
}

fn object_in(path: &Path) -> Result<Map<String, Value>, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error.to_string()),
    }
}

/// The settings in `folder`, and what to tell the user if the file could not be used. It never
/// stops the start: a damaged file is kept aside and the defaults are used.
pub(crate) fn read_settings(folder: Option<&Path>) -> (Settings, Option<String>) {
    let Some(path) = folder.map(|folder| folder.join(SETTINGS)) else {
        return (Settings::default(), None);
    };
    match object_in(&path) {
        Ok(object) => (settings_in(&object), None),
        Err(reason) => {
            let mut problem = format!(
                "Cannot read {}: {reason}. The default settings are used.",
                path.display()
            );
            if let Ok(aside) = set_aside(&path) {
                problem = format!("{problem} The file was kept as {}.", aside.display());
            }
            (Settings::default(), Some(problem))
        }
    }
}

/// Keys this version does not know stay in the file.
pub(crate) fn write_settings(folder: &Path, settings: &Settings) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| format!("Cannot save the settings: {error}");
    let path = folder.join(SETTINGS);
    // A file that cannot be read now may hold what the user wrote by hand: it is left as it is.
    let object = object_in(&path).map_err(|reason| failed(&reason))?;
    let known = [
        ("theme", json!(settings.theme.name())),
        ("fileWatching", json!(settings.watch.name())),
        ("storageFolder", json!(settings.storage_folder)),
        ("fakerSeed", json!(settings.faker_seed)),
        ("maxTransactions", json!(settings.max_transactions)),
        ("envVarsPrefix", json!(settings.env_vars_prefix)),
        ("adminApi", json!(settings.admin_api)),
        ("proxyVerifyTls", json!(settings.proxy_verify_tls)),
        ("randomLatency", json!(settings.random_latency)),
        ("checkForUpdates", json!(settings.check_for_updates)),
        ("mockoonOffered", json!(settings.mockoon_offered)),
    ];
    write_object(&path, object, known).map_err(|error| failed(&error))
}
