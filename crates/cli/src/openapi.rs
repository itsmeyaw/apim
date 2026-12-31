//! `mockaw import` and `mockaw export`, with the flags of Mockoon's commands.

use std::fs;
use std::path::Path;

use mockaw_core::openapi::{self, Format};
use mockaw_core::{Environment, replace_file};

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    Import(Import),
    Export(Export),
}

/// Import a Swagger v2/OpenAPI v3 specification file (YAML or JSON).
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw import --input ~/data.json --output ./output.json")]
pub(crate) struct Import {
    /// Path to your Swagger v2/OpenAPI v3 file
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

/// Reads a specification or an Environment File, as Mockoon's commands accept either.
fn load(file: &str, external_refs: bool) -> Result<Environment, String> {
    let failed = |reason: String| format!("could not load file {file}: {reason}");
    let lower = file.to_ascii_lowercase();
    if ["http://", "https://", "cloud://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return Err(failed("URLs are not supported yet".to_owned()));
    }
    let text = fs::read_to_string(file).map_err(|error| failed(error.to_string()))?;

    let mut files = openapi::file_loader(Path::new(file));
    let load: Option<&mut openapi::LoadReference<'_>> = external_refs.then_some(&mut files as _);
    let error = match openapi::import(&text, load) {
        Ok(environment) => return Ok(environment),
        Err(error) => format!("{INVALID}:\nOpenAPI parser: {error}"),
    };
    // Only a JSON file can be an Environment File.
    if file.contains(".yml") || file.contains(".yaml") {
        return Err(error);
    }
    let opened = Environment::parse(&text);
    let opened = opened.map_err(|reason| format!("{error}\nMockoon parser: {reason}"))?;
    Ok(opened.environment)
}

fn write(file: &str, content: &str) -> Result<(), String> {
    let path = Path::new(file);
    // A device or a pipe, such as `/dev/stdout`, cannot be replaced.
    let special = fs::metadata(path).is_ok_and(|found| !found.is_file() && !found.is_dir());
    let written = if special {
        fs::write(path, content)
    } else {
        replace_file(path, content.as_bytes())
    };
    written.map_err(|error| format!("cannot write {file}: {error}"))
}

pub(crate) fn run(command: &Command) -> Result<(), String> {
    match command {
        Command::Import(args) => {
            let environment = load(&args.input, !args.disable_external_refs)?;
            let json = if args.prettify {
                environment.to_json()
            } else {
                serde_json::to_string(&environment)
            };
            write(&args.output, &json.map_err(|error| error.to_string())?)
        }
        Command::Export(args) => {
            let environment = load(&args.input, true)?;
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
