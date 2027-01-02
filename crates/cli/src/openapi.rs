//! `mockaw import` and `mockaw export`, with the flags of Mockoon's commands.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Instant;

use mockaw_core::openapi::{self, Format};
use mockaw_core::{Environment, OpenError, replace_file};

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

/// Reads a specification or an Environment File, as Mockoon's commands accept either. `token` is
/// sent to a URL. `repair` is asked about a file without a version. What an import leaves out is
/// said on stderr.
pub(crate) async fn load(
    file: &str,
    token: Option<&str>,
    external_refs: bool,
    repair: impl FnOnce(&str) -> Result<bool, String>,
) -> Result<Environment, String> {
    let loaded = load_written(file, token, external_refs, repair).await?;
    Ok(loaded.0)
}

/// Like [`load`], with the text of the file too if it is an Environment File and no specification.
pub(crate) async fn load_written(
    file: &str,
    token: Option<&str>,
    external_refs: bool,
    repair: impl FnOnce(&str) -> Result<bool, String>,
) -> Result<(Environment, Option<String>), String> {
    let started = Instant::now();
    let text = data::load(file, token).await?;

    // The import runs on a thread of its own, which may wait for the runtime.
    let mut references = mockaw_server::reference_loader(file, text.len(), started);
    let load: Option<&mut openapi::LoadReference<'_>> =
        external_refs.then_some(&mut references as _);
    let error = match openapi::import(&text, load) {
        Ok(imported) => {
            for warning in imported.warnings {
                // Nothing is left to tell the user if stderr cannot be written.
                drop(writeln!(io::stderr(), "Warning: {warning}"));
            }
            return Ok((imported.environment, None));
        }
        Err(error) => format!("{INVALID}:\nOpenAPI parser: {error}"),
    };
    // Only a JSON file can be an Environment File.
    if file.contains(".yml") || file.contains(".yaml") {
        return Err(error);
    }
    let opened = match Environment::parse(&text) {
        Err(OpenError::NoVersion) if repair(&text)? => Environment::parse_or_repair(&text),
        opened => opened,
    };
    let opened = opened.map_err(|reason| format!("{error}\nMockoon parser: {reason}"))?;
    Ok((opened.environment, Some(text)))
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
            let environment = load(&args.input, None, external_refs, |_| Ok(false)).await?;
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
            let environment = load(&args.input, None, true, |_| Ok(false)).await?;
            let format = match args.format.as_str() {
                "yaml" => Format::Yaml,
                _ if args.prettify => Format::PrettyJson,
                _ => Format::Json,
            };
            let specification =
                openapi::export(&environment, format).map_err(|error| error.to_string())?;
            write(&args.output, &specification)
        }
    }
}
