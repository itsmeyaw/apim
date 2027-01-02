//! `mockaw import` and `mockaw export`, with the flags of Mockoon's commands.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use mockaw_core::openapi::{self, Format};
use mockaw_core::{OpenError, replace_file, was_missing};
use mockaw_server::{OpenFailure, OpenedFile, References};

use crate::{data, unless_closed};

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    Import(Import),
    Export(Export),
}

/// Import a Swagger v2/OpenAPI v3 specification file (YAML or JSON).
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw import --input ~/data.json --output ./output.json")]
pub(crate) struct Import {
    /// Path or URL to your Swagger v2/OpenAPI v3 file
    #[arg(short, long, value_name = "FILE")]
    input: String,
    /// Generated Environment File path and name (e.g. `./environment.json`)
    #[arg(short, long, value_name = "FILE")]
    output: String,
    /// Prettify output
    #[arg(short, long)]
    prettify: bool,
    /// Do not follow `$ref` references to other files or URLs
    #[arg(long)]
    disable_external_refs: bool,
}

/// Export a mock API to an OpenAPI v3 specification file (JSON or YAML).
#[expect(clippy::doc_markdown, reason = "the help shows this text as it is")]
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw export --input ~/data.json --output ./output.json")]
pub(crate) struct Export {
    /// Path to your Environment File
    #[arg(short, long, value_name = "FILE")]
    input: String,
    /// Generated OpenAPI v3 path and name (e.g. `./output.json`)
    #[arg(short, long, value_name = "FILE")]
    output: String,
    /// Output format
    #[arg(short, long, default_value = "json", value_parser = ["json", "yaml"])]
    format: String,
    /// Prettify output (JSON only)
    #[arg(short, long)]
    prettify: bool,
}

const INVALID: &str = "This file is not a valid OpenAPI specification (JSON or YAML v2.0.0 and \
                       v3.0.0) or Mockoon environment";

/// How many of the replaced values of a file are named.
const REPAIRS: usize = 10;

/// Opens a specification or an Environment File, as Mockoon's commands accept either. `token` is
/// sent to a URL. `repair` is asked about a file without a version. What was left out and what was
/// replaced is said on stderr.
pub(crate) async fn load(
    file: &str,
    token: Option<&str>,
    external_refs: bool,
    repair: impl FnOnce(&str) -> Result<bool, String>,
) -> Result<OpenedFile, String> {
    let references = if external_refs {
        References::Followed
    } else {
        References::Ignored
    };
    let opened = mockaw_server::open(file, token, references).await;
    let opened = opened.or_else(|failure| rescue(file, failure, repair))?;
    warn(&opened.left_out);
    warn(&repairs(&opened));
    Ok(opened)
}

/// Opens a file after all if it only lacks a version and `repair` allows it, or says what is wrong
/// with it, in Mockoon's words.
pub(crate) fn rescue(
    file: &str,
    failure: OpenFailure,
    repair: impl FnOnce(&str) -> Result<bool, String>,
) -> Result<OpenedFile, String> {
    let (text, specification, environment) = match failure {
        OpenFailure::Unreadable(reason) => return Err(data::unreadable(file, &reason)),
        OpenFailure::Neither {
            text,
            specification,
            environment,
        } => (text, specification, environment),
    };
    let error = format!("{INVALID}:\nOpenAPI parser: {specification}");
    // It was meant to be a specification.
    if file.contains(".yml") || file.contains(".yaml") {
        return Err(error);
    }
    let repaired = match environment {
        OpenError::NoVersion if repair(&text)? => OpenedFile::repair(text),
        reason => Err(reason),
    };
    repaired.map_err(|reason| format!("{error}\nMockoon parser: {reason}"))
}

/// What was replaced in a file, in no more lines than someone reads. What was missing is only
/// counted, as a file written by hand can lack much.
pub(crate) fn repairs(opened: &OpenedFile) -> Vec<String> {
    let all = opened.repairs.iter();
    let (missing, invalid): (Vec<&String>, Vec<&String>) = all.partition(|line| was_missing(line));
    let mut lines: Vec<String> = invalid.iter().take(REPAIRS).copied().cloned().collect();
    if let Some(more @ 1..) = invalid.len().checked_sub(REPAIRS) {
        lines.push(format!("{more} more invalid value(s) replaced"));
    }
    if !missing.is_empty() {
        let count = missing.len();
        lines.push(format!("{count} missing value(s) replaced by the defaults"));
    }
    lines
}

pub(crate) fn warn(lines: &[String]) {
    for line in lines {
        // Nothing is left to tell the user if stderr cannot be written.
        drop(writeln!(io::stderr(), "Warning: {line}"));
    }
}

fn write(file: &str, content: &str) -> Result<(), String> {
    let path = Path::new(file);
    // A device or a pipe, such as `/dev/stdout`, cannot be replaced.
    let special = fs::metadata(path).is_ok_and(|found| !found.is_file() && !found.is_dir());
    let written = if special {
        unless_closed(fs::write(path, content))
    } else {
        replace_file(path, content.as_bytes())
    };
    written.map_err(|error| format!("cannot write {file}: {error}"))
}

pub(crate) async fn run(command: &Command) -> Result<(), String> {
    match command {
        Command::Import(args) => {
            let external_refs = !args.disable_external_refs;
            let opened = load(&args.input, None, external_refs, |_| Ok(false)).await?;
            let environment = opened.environment;
            let json = if args.prettify {
                environment.to_json()
            } else {
                serde_json::to_string(&environment)
            };
            write(&args.output, &json.map_err(|error| error.to_string())?)?;
            let routes = environment.routes.len();
            let noun = if routes == 1 { "Route" } else { "Routes" };
            let (output, prefix) = (&args.output, &environment.endpoint_prefix);
            // Nothing is left to tell the user if stderr cannot be written.
            drop(writeln!(
                io::stderr(),
                "Wrote {output}: {routes} {noun} under /{prefix}"
            ));
            Ok(())
        }
        Command::Export(args) => {
            let opened = load(&args.input, None, true, |_| Ok(false)).await?;
            let format = match args.format.as_str() {
                "yaml" => Format::Yaml,
                _ if args.prettify => Format::PrettyJson,
                _ => Format::Json,
            };
            let specification =
                openapi::export(&opened.environment, format).map_err(|error| error.to_string())?;
            write(&args.output, &specification)
        }
    }
}
