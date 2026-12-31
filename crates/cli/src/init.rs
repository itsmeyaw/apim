//! `mockaw init`: a small complete Environment File to start from.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::PathBuf;

use mockaw_core::Environment;

use crate::unless_closed;

/// Write a small working Environment File to start from.
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw init mock.json\n  mockaw init mock.json --port 4000")]
pub(crate) struct Args {
    /// The file to write; one that exists is not overwritten
    file: PathBuf,
    /// The port the file names
    #[arg(short, long)]
    port: Option<u16>,
}

/// The file, with the UUIDs it was written with.
const EXAMPLE: &str = include_str!("../../../skills/mockaw/assets/example.json");

/// The example with UUIDs of its own.
fn example(port: Option<u16>) -> Result<String, String> {
    let opened = Environment::parse(EXAMPLE).map_err(|error| error.to_string())?;
    let mut environment = opened.environment;
    // Once to collect them, so that the second time each is taken and gets a new one.
    let mut taken = HashSet::new();
    environment.clone().renew_duplicate_uuids(&mut taken);
    environment.renew_duplicate_uuids(&mut taken);
    if let Some(port) = port {
        environment.port = port;
    }
    environment.to_json().map_err(|error| error.to_string())
}

pub(crate) fn run(args: &Args) -> Result<(), String> {
    let (json, file) = (example(args.port)?, args.file.display());
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args.file)
        .and_then(|mut file| file.write_all(json.as_bytes()));
    written.map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            format!("{file} exists already, and init does not overwrite a file")
        }
        _ => format!("cannot write {file}: {error}"),
    })?;
    let told = writeln!(
        io::stdout(),
        "Wrote {file}. Start it with `mockaw start --data {file}`; `mockaw skill format` \
         explains it."
    );
    unless_closed(told).map_err(|error| format!("cannot write: {error}"))
}
