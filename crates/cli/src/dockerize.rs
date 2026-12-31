//! `mockaw dockerize`: the flags and output of Mockoon's command.

use std::fs;
use std::io::{self, Write as _};
use std::path::{self, Path, PathBuf};

use mockaw_core::replace_file;

use crate::{data, unless_closed};

/// The image `Dockerfile` at the repository root builds. It is not published yet.
const IMAGE: &str = concat!("ghcr.io/itsmeyaw/mockaw:", env!("CARGO_PKG_VERSION"));

/// Create a Dockerfile to build a self-contained image of one or more mock APIs.
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  \
    mockaw dockerize --data ~/data.json --port 3000 --output ./folder/Dockerfile\n  \
    mockaw dockerize --data ~/data1.json ~/data2.json --port 3000 3001 --output ./Dockerfile\n  \
    mockaw dockerize --data https://file-server/data.json --port 3000 --output ./Dockerfile")]
pub(crate) struct Args {
    /// Path(s) or URL(s) to your Environment or `OpenAPI` File(s)
    #[arg(short, long, value_name = "FILE", required = true, num_args = 1..)]
    data: Vec<String>,
    /// Ports to expose, one for each data file
    #[arg(short, long, required = true, num_args = 1..)]
    port: Vec<u16>,
    /// Generated Dockerfile path and name (e.g. `./folder/Dockerfile`)
    #[arg(short, long, value_name = "FILE")]
    output: PathBuf,
    /// Log the full HTTP transaction (request and response)
    #[arg(short = 't', long)]
    log_transaction: bool,
}

/// The name of the copy of `source`: Mockoon's `<name>.json`, without characters a `COPY` line
/// reads as something else, and not yet `taken`.
fn copy_name(source: &str, taken: &[String]) -> String {
    let path = if data::is_url(source) {
        source.find(['?', '#']).map_or(source, |end| &source[..end])
    } else {
        source
    };
    let stem = Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy());
    let safe = |c: char| {
        if c.is_alphanumeric() || "._-".contains(c) {
            c
        } else {
            '-'
        }
    };
    let stem: String = stem
        .as_deref()
        .unwrap_or("data")
        .chars()
        .map(safe)
        .collect();
    let mut name = format!("{stem}.json");
    let mut number = 0;
    // Without regard to case, as macOS and Windows compare file names.
    while taken
        .iter()
        .any(|other| other.to_lowercase() == name.to_lowercase())
    {
        number += 1;
        name = format!("{stem}-{number}.json");
    }
    name
}

/// Refuses to write `content` over a `--data` file that holds something else.
fn check_target(target: &Path, content: &str, files: &[(&str, String)]) -> Result<(), String> {
    let Ok(found) = fs::canonicalize(target) else {
        return Ok(());
    };
    let lost = files.iter().find(|(source, own)| {
        !data::is_url(source)
            && own != content
            && fs::canonicalize(source).is_ok_and(|source| source == found)
    });
    match lost {
        Some((source, _)) => Err(format!(
            "{source} would be overwritten; choose another --output folder"
        )),
        None => Ok(()),
    }
}

fn dockerfile(args: &Args, names: &[String]) -> Result<String, String> {
    let ports: Vec<String> = args.port.iter().map(u16::to_string).collect();
    let mut entrypoint = vec![
        "mockaw".to_owned(),
        "start".to_owned(),
        "--disable-log-to-file".to_owned(),
        "--data".to_owned(),
    ];
    entrypoint.extend(names.iter().map(|name| format!("./{name}")));
    entrypoint.push("--port".to_owned());
    entrypoint.extend(ports.iter().cloned());
    if args.log_transaction {
        entrypoint.push("--log-transaction".to_owned());
    }
    let entrypoint = serde_json::to_string(&entrypoint).map_err(|error| error.to_string())?;
    // The image runs as user 65532, which must be able to read a file only its owner could.
    let copies: Vec<String> = names
        .iter()
        .map(|name| format!("COPY --chown=65532:65532 ./{name} ./{name}\n"))
        .collect();
    Ok(format!(
        "FROM {IMAGE}\n{}\nEXPOSE {}\n\nENTRYPOINT {entrypoint}\n\n\
         # Usage: docker run -p <host_port>:<container_port> mockaw-test\n",
        copies.concat(),
        ports.join(" ")
    ))
}

pub(crate) async fn run(args: &Args) -> Result<(), String> {
    if args.data.len() != args.port.len() {
        return Err("The number of ports and data files must match".to_owned());
    }
    let cannot_write =
        |path: &Path, error: io::Error| format!("cannot write {}: {error}", path.display());
    let output = path::absolute(&args.output).map_err(|error| cannot_write(&args.output, error))?;
    let folder = output.parent().unwrap_or(&output);
    // A copy must not take the Dockerfile's place.
    let mut names: Vec<String> = output
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .into_iter()
        .collect();
    let mut files = Vec::with_capacity(args.data.len());
    // All are read before anything is written, as a copy may land on its own source.
    for source in &args.data {
        let content = data::load(source, None).await?;
        names.push(copy_name(source, &names));
        files.push((source.as_str(), content));
    }
    let names = &names[names.len() - files.len()..];
    let dockerfile = dockerfile(args, names)?;

    let mut targets: Vec<(PathBuf, &str)> = names
        .iter()
        .zip(&files)
        .map(|(name, (_, content))| (folder.join(name), content.as_str()))
        .collect();
    targets.push((output.clone(), &dockerfile));
    for (target, content) in &targets {
        check_target(target, content, &files)?;
    }
    fs::create_dir_all(folder).map_err(|error| cannot_write(folder, error))?;
    for (target, content) in &targets {
        replace_file(target, content.as_bytes()).map_err(|error| cannot_write(target, error))?;
    }

    let publish: Vec<String> = args
        .port
        .iter()
        .map(|port| format!("-p {port}:{port}"))
        .collect();
    let told = writeln!(
        io::stdout(),
        "Dockerfile was generated and saved to {}\n\
         Run the following commands to build the image and run the container:\n    \
         cd {}\n    docker build -t mockaw-image .\n    docker run -d {} mockaw-image",
        output.display(),
        folder.display(),
        publish.join(" ")
    );
    unless_closed(told).map_err(|error| format!("cannot write to stdout: {error}"))
}
