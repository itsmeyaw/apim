//! The file work of the library: copies of Mockoon's Environments, the example and `OpenAPI`
//! specifications. Everything here blocks.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use mockaw_core::openapi;
use mockaw_core::{Environment, replace_file};

use crate::mockoon;
use crate::state::{Candidate, Job, Report};

/// A small Environment that shows what a mock can do.
const EXAMPLE: &str = include_str!("example.json");

/// Writes a file in `folder` under `name`, or with a number added if that is taken. Nothing is
/// written over.
fn create(folder: &Path, name: &str, content: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let stem = name.strip_suffix(".json").unwrap_or(name);
    let mut number = 1;
    loop {
        let file = if number == 1 {
            format!("{stem}.json")
        } else {
            format!("{stem}-{number}.json")
        };
        let path = folder.join(file);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(content)?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error),
        }
    }
}

fn added(paths: Vec<PathBuf>, copied: Vec<Candidate>, problems: Vec<String>) -> Report {
    Report::Added {
        paths,
        copied,
        problems,
    }
}

fn copy(candidates: Vec<Candidate>, into: &Path) -> Report {
    let (mut paths, mut copied, mut problems) = (Vec::new(), Vec::new(), Vec::new());
    for candidate in candidates {
        let written = mockoon::content(&candidate.source).and_then(|content| {
            create(into, &candidate.file_name, &content).map_err(|error| error.to_string())
        });
        match written {
            Ok(path) => {
                paths.push(path);
                copied.push(candidate);
            }
            Err(error) => problems.push(format!("Cannot copy {}: {error}", candidate.name)),
        }
    }
    added(paths, copied, problems)
}

fn example(into: &Path) -> Report {
    let written = complete(EXAMPLE).and_then(|content| {
        create(into, "example.json", &content).map_err(|error| error.to_string())
    });
    match written {
        Ok(path) => added(vec![path], Vec::new(), Vec::new()),
        Err(error) => {
            let problem = format!("Cannot write the example: {error}");
            added(Vec::new(), Vec::new(), vec![problem])
        }
    }
}

/// The example names only what matters to it. The rest gets its default, so that opening the file
/// reports no repairs.
fn complete(example: &str) -> Result<Vec<u8>, String> {
    let opened = Environment::parse_or_repair(example).map_err(|error| error.to_string())?;
    let json = opened.environment.to_json();
    json.map(String::into_bytes)
        .map_err(|error| error.to_string())
}

fn import(specification: &Path, into: &Path) -> Result<(), String> {
    let text = fs::read_to_string(specification).map_err(|error| error.to_string())?;
    let mut load = openapi::file_loader(specification);
    let environment = openapi::import(&text, Some(&mut load)).map_err(|error| error.to_string())?;
    let json = environment.to_json().map_err(|error| error.to_string())?;
    replace_file(into, json.as_bytes()).map_err(|error| error.to_string())
}

/// `mockoon` are the folders searched when the job names none.
pub(crate) fn run(job: Job, mockoon: &[PathBuf]) -> Report {
    match job {
        Job::FindMockoon {
            folder,
            asked,
            search,
        } => {
            let candidates = match folder {
                Some(folder) => mockoon::find(&[folder]),
                None => mockoon::find(mockoon),
            };
            Report::Mockoon {
                candidates,
                asked,
                search,
            }
        }
        Job::CopyMockoon { candidates, into } => copy(candidates, &into),
        Job::Example { into } => example(&into),
        Job::Import {
            specification,
            into,
        } => match import(&specification, &into) {
            Ok(()) => added(vec![into], Vec::new(), Vec::new()),
            Err(error) => {
                let problem = format!("Cannot import {}: {error}", specification.display());
                added(Vec::new(), Vec::new(), vec![problem])
            }
        },
        Job::Export {
            environment,
            to,
            format,
        } => {
            let written = openapi::export(&environment, format)
                .map_err(|error| error.to_string())
                .and_then(|text| {
                    replace_file(&to, text.as_bytes()).map_err(|error| error.to_string())
                });
            let exported = written
                .map(|()| to.clone())
                .map_err(|error| format!("Cannot export to {}: {error}", to.display()));
            Report::Exported(exported)
        }
    }
}
