//! `mockaw validate`: the output of Mockoon's `validate` command, and our `--strict` and `--json`.

use std::io::{self, IsTerminal as _, Write};

use mockaw_core::Problem;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{data, strict};

/// Validate Environment Files.
#[derive(clap::Args)]
#[command(
    after_help = "Examples:\n  mockaw validate --data ~/data1.json ~/data2.json\n  \
    mockaw validate --strict --json --data ~/data.json"
)]
pub(crate) struct Args {
    /// Path(s) or URL(s) to your Environment File(s)
    #[arg(short, long, value_name = "FILE", required = true, num_args = 1..)]
    data: Vec<String>,
    /// Also report unknown properties, Route paths that cannot be served, Templates that do not
    /// parse and references to what does not exist
    #[arg(long)]
    strict: bool,
    /// Print one JSON document for all files
    #[arg(long)]
    json: bool,
}

const FAILED: &str = "Environments validation failed";
const HINT: &str = "Hint: `mockaw skill format` describes the file format.";

#[derive(Serialize)]
struct Entry {
    path: String,
    kind: &'static str,
    message: String,
}

impl From<strict::Found> for Entry {
    fn from((kind, Problem { path, message }): strict::Found) -> Self {
        Self {
            path,
            kind,
            message,
        }
    }
}

/// A file and what is wrong with it.
#[derive(Serialize)]
struct Checked<'a> {
    file: &'a str,
    valid: bool,
    problems: Vec<Entry>,
}

impl<'a> Checked<'a> {
    fn new(file: &'a str, problems: Vec<Entry>) -> Self {
        Self {
            file,
            valid: problems.is_empty(),
            problems,
        }
    }
}

/// The problems of one file, or why there is nothing to check.
async fn check(file: &str, stricter: bool) -> Result<Vec<Entry>, Entry> {
    let unchecked = |kind, message| Entry {
        path: String::new(),
        kind,
        message,
    };
    let json = data::load(file, None)
        .await
        .map_err(|message| unchecked("unreadable", message))?;
    let syntax = |error: serde_json::Error| {
        let message = format!("could not load file {file}: not valid JSON: {error}");
        unchecked("syntax", message)
    };
    let problems = mockaw_core::check(&json).map_err(syntax)?;
    let version = problems.iter().any(|problem| problem.path.is_empty());
    let mut found: Vec<Entry> = problems
        .into_iter()
        .map(|problem| {
            let kind = if version { "version" } else { "schema" };
            Entry::from((kind, problem))
        })
        .collect();
    // What a newer version means, or what is not an object, cannot be told.
    if stricter && !version {
        let value: Value = serde_json::from_str(&json).map_err(syntax)?;
        found.extend(strict::check(&value).into_iter().map(Entry::from));
    }
    Ok(found)
}

/// A tick or a cross, in Mockoon's colours on a terminal.
fn mark(valid: bool, colour: bool) -> &'static str {
    match (valid, colour) {
        (true, true) => "\x1b[32m✓\x1b[39m",
        (true, false) => "✓",
        (false, true) => "\x1b[31m⨯\x1b[39m",
        (false, false) => "⨯",
    }
}

fn report(out: &mut impl Write, checked: &[Checked<'_>], colour: bool) -> io::Result<()> {
    for Checked {
        file,
        valid,
        problems,
    } in checked
    {
        let verdict = if *valid { "Valid" } else { "Invalid" };
        writeln!(
            out,
            "{} {verdict} environment: {file}",
            mark(*valid, colour)
        )?;
        for Entry { path, message, .. } in problems {
            let problem = Problem {
                path: path.clone(),
                message: message.clone(),
            };
            writeln!(out, "  {} {problem}", mark(false, colour))?;
        }
    }
    if checked.iter().all(|file| file.valid) {
        writeln!(out, "{} All environments are valid", mark(true, colour))?;
    }
    Ok(())
}

pub(crate) async fn run(args: &Args) -> Result<(), String> {
    let mut checked = Vec::with_capacity(args.data.len());
    for file in &args.data {
        let problems = match check(file, args.strict).await {
            Ok(problems) => problems,
            Err(unchecked) if args.json => vec![unchecked],
            // As in Mockoon, one file that cannot be loaded stops the command before anything is
            // reported.
            Err(Entry { kind, message, .. }) if kind == "syntax" => {
                return Err(format!("{message}\n{HINT}"));
            }
            Err(unchecked) => return Err(unchecked.message),
        };
        checked.push(Checked::new(file, problems));
    }
    let valid = checked.iter().all(|file| file.valid);
    let mut out = io::stdout().lock();
    let written = if args.json {
        let document = json!({ "valid": valid, "files": checked });
        writeln!(out, "{document:#}")
    } else {
        let colour = out.is_terminal();
        report(&mut out, &checked, colour)
    };
    written.map_err(|error| format!("cannot write: {error}"))?;
    if valid {
        Ok(())
    } else {
        Err(format!("{FAILED}\n{HINT}"))
    }
}
