//! Mockoon's Environments on this computer. Its files are only ever read.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use mockaw_core::{BodyType, Environment};
use serde_json::Value;

use crate::state::Candidate;

/// The folders where Mockoon keeps its settings on `os` (`std::env::consts::OS`), given the
/// environment variables.
pub fn mockoon_folders(os: &str, var: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let set = |name: &str| {
        let value = var(name).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    match os {
        "macos" => {
            let support = set("HOME").map(|home| home.join("Library/Application Support/mockoon"));
            support.into_iter().collect()
        }
        "windows" => {
            let installed = set("APPDATA").map(|folder| folder.join("mockoon"));
            let mut folders: Vec<PathBuf> = installed.into_iter().collect();
            // The Microsoft Store package keeps its own copy of the application data.
            if let Some(local) = set("LOCALAPPDATA") {
                folders.extend(store_packages(&local.join("Packages")));
            }
            folders
        }
        _ => {
            let config = set("XDG_CONFIG_HOME").filter(|folder| folder.is_absolute());
            let home = set("HOME");
            let config = config.or_else(|| Some(home.as_ref()?.join(".config")));
            let mut folders: Vec<PathBuf> = config.map(|c| c.join("mockoon")).into_iter().collect();
            if let Some(home) = home {
                folders.push(home.join("snap/mockoon/common"));
                folders.push(home.join(".var/app/com.mockoon.app/config/mockoon"));
            }
            folders
        }
    }
}

fn store_packages(packages: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(packages) else {
        return Vec::new();
    };
    let names = entries.filter_map(Result::ok).filter(|entry| {
        let name = entry.file_name();
        name.to_string_lossy().starts_with("1kB.mockoon_")
    });
    names
        .map(|entry| entry.path().join("LocalCache/Roaming/mockoon"))
        .collect()
}

/// A file name as Mockoon's storage library writes it: like `encodeURIComponent`, with spaces.
fn encoded(name: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'() ".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let digits = [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]];
            encoded.push('%');
            encoded.extend(digits.map(char::from));
        }
    }
    encoded
}

/// The file of an entry of Mockoon's list. A package may write paths that only it sees, so the
/// storage folder is searched for the same name too.
fn file_of(listed: &Path, storage: &Path) -> Option<PathBuf> {
    let name = listed.file_name()?;
    let encoded = encoded(&name.to_string_lossy());
    let beside = listed.parent().map(|folder| folder.join(&encoded));
    let candidates = [
        Some(listed.to_path_buf()),
        beside,
        Some(storage.join(name)),
        Some(storage.join(&encoded)),
    ];
    candidates.into_iter().flatten().find(|file| file.is_file())
}

fn strings(value: Option<&Value>, uuid: &str) -> Vec<String> {
    let list = value.and_then(|value| value.get(uuid)?.as_array());
    let strings = list.into_iter().flatten().filter_map(Value::as_str);
    strings.map(str::to_owned).collect()
}

fn candidate(entry: &Value, settings: &Value, storage: &Path) -> Option<Candidate> {
    let listed = PathBuf::from(entry.get("path")?.as_str()?);
    let uuid = entry
        .get("uuid")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut file_name = listed.file_name()?.to_string_lossy().into_owned();
    if !file_name.to_ascii_lowercase().ends_with(".json") {
        file_name.push_str(".json");
    }
    let (source, read) = match file_of(&listed, storage) {
        Some(file) => {
            let read = Environment::open(&file).map_err(|error| error.to_string());
            (file, read)
        }
        None => (listed, Err("its file is missing".to_owned())),
    };
    let (name, problem) = match read {
        Ok(opened) => (opened.environment.name, None),
        Err(problem) => (file_name.clone(), Some(problem)),
    };
    Some(Candidate {
        source,
        file_name,
        name,
        uuid: uuid.to_owned(),
        problem,
        disabled_routes: strings(settings.get("disabledRoutes"), uuid),
        collapsed_folders: strings(settings.get("collapsedFolders"), uuid),
        chosen: false,
    })
}

/// The Environments Mockoon lists in these folders. A folder may also be the storage folder
/// itself.
pub(crate) fn find(folders: &[PathBuf]) -> Vec<Candidate> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for folder in folders {
        let storages = [folder.join("storage"), folder.clone()];
        let read = storages.into_iter().find_map(|storage| {
            let text = fs::read_to_string(storage.join("settings.json")).ok()?;
            let settings: Value = serde_json::from_str(&text).ok()?;
            settings.get("environments")?.as_array()?;
            Some((storage, settings))
        });
        let Some((storage, settings)) = read else {
            continue;
        };
        let entries = settings.get("environments").and_then(Value::as_array);
        for entry in entries.into_iter().flatten() {
            if let Some(candidate) = candidate(entry, &settings, &storage)
                && seen.insert(candidate.source.clone())
            {
                found.push(candidate);
            }
        }
    }
    found
}

/// Points relative file paths at `folder`, so that a copy elsewhere serves the same files. Whether
/// anything changed.
fn anchor(environment: &mut Environment, folder: &Path) -> bool {
    let mut changed = false;
    let mut anchor = |path: &mut String| {
        // A Template may render to an absolute path.
        let relative =
            !path.is_empty() && !path.starts_with("{{") && !Path::new(path.as_str()).is_absolute();
        if relative {
            *path = folder.join(path.as_str()).to_string_lossy().into_owned();
            changed = true;
        }
    };
    let responses = environment.routes.iter_mut().flat_map(|r| &mut r.responses);
    for response in responses.filter(|r| r.body_type == BodyType::File) {
        anchor(&mut response.file_path);
    }
    let callbacks = environment.callbacks.iter_mut();
    for callback in callbacks.filter(|c| c.body_type == BodyType::File) {
        anchor(&mut callback.file_path);
    }
    let tls = &mut environment.tls_options;
    for path in [
        &mut tls.pfx_path,
        &mut tls.cert_path,
        &mut tls.key_path,
        &mut tls.ca_path,
    ] {
        anchor(path);
    }
    changed
}

/// What the copy of `source` holds: the same bytes, unless relative paths had to be changed.
pub(crate) fn content(source: &Path) -> Result<Vec<u8>, String> {
    let text = fs::read_to_string(source).map_err(|error| error.to_string())?;
    let mut opened = Environment::parse(&text).map_err(|error| error.to_string())?;
    let folder = source.parent().unwrap_or(Path::new("."));
    if !anchor(&mut opened.environment, folder) {
        return Ok(text.into_bytes());
    }
    let json = opened.environment.to_json();
    json.map(String::into_bytes)
        .map_err(|error| error.to_string())
}
