//! `list_mocks`: the mock files in the folders that may be read.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use mockaw_core::file_within;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::schema::{array, kind, object, only, reads, told};
use super::{Done, MAX_FILE, Mocks, TOO_LARGE, Tool, limit, read};

pub(super) fn tool() -> Tool {
    let listed = object(
        json!({
            "uuid": told("string", "Missing for an OpenAPI specification"),
            "name": kind("string"),
            "port": kind("integer"),
            "file": kind("string"),
            "sharedUuid": told("boolean", "Another listed file has the same UUID"),
            "openapi": told("boolean", "An OpenAPI specification"),
        }),
        &["name", "file"],
    );
    Tool {
        name: "list_mocks",
        description: limit::description(
            "Lists the local mock files: Environment Files with their UUID, name, \
             port and path, and OpenAPI specifications. Looks in the Mockaw app's \
             data folder and the folders given with --data-dir.",
        ),
        input: only(json!({}), &[]),
        output: object(
            json!({ "mocks": array(&listed), "cut": told("string", "What was left out and why") }),
            &["mocks"],
        ),
        annotations: reads(false),
        action: |mocks, _| Box::pin(async move { Ok(mocks.list()) }),
    }
}

/// The properties that a list reads from a JSON file; the rest is skipped over.
#[derive(Deserialize)]
struct Head {
    uuid: Option<Value>,
    name: Option<Value>,
    port: Option<Value>,
    openapi: Option<IgnoredAny>,
    swagger: Option<IgnoredAny>,
    info: Option<Value>,
}

/// What a list says of a file.
struct Listed {
    /// `None` for an `OpenAPI` specification, which gets one when it is read.
    uuid: Option<String>,
    name: String,
    /// As the file says, which may not be a number.
    port: Value,
}

/// Whether a YAML text is a specification: it has the property at its start of a line.
fn yaml_specification(text: &str) -> bool {
    text.trim_start_matches('\u{feff}').lines().any(|line| {
        let line = line.trim_start_matches(['"', '\'']);
        ["openapi", "swagger"].iter().any(|key| {
            let rest = line.strip_prefix(key);
            rest.is_some_and(|rest| rest.trim_start_matches(['"', '\'', ' ']).starts_with(':'))
        })
    })
}

impl Mocks {
    /// What a list says of each file, and the files that are too large to be read for it.
    fn found(&self) -> (Vec<(PathBuf, Listed)>, Vec<String>) {
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        let mut large = Vec::new();
        for file in self.folders.iter().flat_map(|folder| mock_files(folder)) {
            let Some(real) = file_within(&self.folders, &file) else {
                continue;
            };
            // The same file may be in two of the folders, or be linked to.
            if !seen.insert(real.clone()) {
                continue;
            }
            if fs::metadata(&real).is_ok_and(|real| real.len() > MAX_FILE as u64) {
                large.push(file.display().to_string());
            } else if let Some(listed) = describe(&real) {
                found.push((file, listed));
            }
        }
        (found, large)
    }

    fn list(&self) -> Done {
        let (found, mut large) = self.found();
        let mut uuids = HashMap::new();
        for uuid in found
            .iter()
            .filter_map(|(_, listed)| listed.uuid.as_deref())
        {
            *uuids.entry(uuid.to_owned()).or_insert(0_usize) += 1;
        }
        let mut lines = Vec::new();
        let mut mocks = Vec::new();
        let mut size = 0;
        for (file, listed) in &found {
            let shared = listed.uuid.as_ref().and_then(|uuid| uuids.get(uuid));
            let (line, data) = entry(file, listed, shared.is_some_and(|&files| files > 1));
            size += line.len();
            // Those that do not fit are only counted.
            if size > limit::RESULT {
                continue;
            }
            lines.push(line);
            mocks.push(data);
        }
        let text = if found.is_empty() {
            let folders = self.list_folders();
            format!("No mocks found. Searched directories: {folders}")
        } else {
            lines.join("\n")
        };
        let mut done = Done::new(text, json!({ "mocks": mocks }));
        let mut cut = Vec::new();
        if size > limit::RESULT {
            cut.push(format!(
                "Only {} of the {} mocks are listed. Name a narrower folder with --data-dir.",
                lines.len(),
                found.len()
            ));
        }
        if !large.is_empty() {
            let count = large.len();
            large.truncate(10);
            cut.push(format!(
                "Files left out, as they are {TOO_LARGE} ({count}): {}",
                large.join(", ")
            ));
        }
        if !cut.is_empty() {
            let cut = cut.join(" ");
            done.data["cut"] = cut.as_str().into();
            done.text.push(cut);
        }
        done
    }
}

/// One file as `list_mocks` writes it, in words and as data.
fn entry(file: &Path, listed: &Listed, shared: bool) -> (String, Value) {
    let mut data = json!({ "name": listed.name, "file": file.to_string_lossy() });
    let Some(uuid) = &listed.uuid else {
        data["openapi"] = true.into();
        let (name, file) = (&listed.name, file.display());
        let line = format!("- OpenAPI specification: {name} (file: {file})");
        return (line, data);
    };
    data["uuid"] = uuid.as_str().into();
    if listed.port.is_u64() {
        data["port"] = listed.port.clone();
    }
    let mut line = format!(
        "- [{uuid}] {} (port: {}, file: {})",
        listed.name,
        listed.port,
        file.display()
    );
    if shared {
        data["sharedUuid"] = true.into();
        line.push_str(" [same UUID as another file]");
    }
    (line, data)
}

/// What a list says of a file. `None` if it is neither a mock nor a specification.
fn describe(file: &Path) -> Option<Listed> {
    let content = read(file).ok()?;
    let named = || {
        file.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    };
    let specification = |name| Listed {
        uuid: None,
        name,
        port: Value::Null,
    };
    if file
        .extension()
        .is_some_and(|extension| extension != "json")
    {
        let found = str::from_utf8(&content).is_ok_and(yaml_specification);
        return found.then(|| specification(named()));
    }
    let head: Head = serde_json::from_slice(&content).ok()?;
    if head.openapi.is_some() || head.swagger.is_some() {
        let title = head.info.as_ref().and_then(|info| info["title"].as_str());
        return Some(specification(title.map_or_else(named, str::to_owned)));
    }
    let uuid = head.uuid?;
    let uuid = uuid.as_str().filter(|uuid| !uuid.is_empty())?;
    Some(Listed {
        uuid: Some(uuid.to_owned()),
        name: head
            .name
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        port: head.port.unwrap_or_default(),
    })
}

/// The files directly in `folder` that may be mocks, by name. A folder that cannot be read has
/// none.
fn mock_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|extension| {
                ["json", "yaml", "yml"].iter().any(|one| extension == *one)
            })
        })
        .collect();
    files.sort();
    files
}
