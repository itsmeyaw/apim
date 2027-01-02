//! `mockaw validate`: the output of Mockoon's `validate` command, and our `--strict` and `--json`.

use std::io::{self, IsTerminal as _, Write};

use mockaw_core::openapi::is_specification;
use mockaw_core::{NEWEST_MIGRATION, Problem};
use mockaw_server::ProblemKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{data, unless_closed};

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
    /// Also report unknown properties, Route paths that cannot be served, statuses and headers that
    /// cannot be sent, Templates that do not parse or call an unknown helper, broken JSON in Data
    /// Buckets, references to what does not exist and UUIDs used twice
    #[arg(long)]
    strict: bool,
    /// Print one JSON document for all files
    #[arg(long)]
    json: bool,
}

const FAILED: &str = "Environments validation failed";
const HINT: &str = "Hint: `mockaw skill format` describes the file format.";

/// A problem and its kind.
#[derive(Serialize)]
struct Entry {
    kind: &'static str,
    #[serde(flatten)]
    problem: Problem,
}

impl Entry {
    /// Why a file has nothing to check.
    fn unchecked(kind: &'static str, message: String) -> Self {
        let path = String::new();
        let problem = Problem { path, message };
        Self { kind, problem }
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
    let json = data::load(file, None)
        .await
        .map_err(|message| Entry::unchecked("unreadable", message))?;
    examine(file, &json, stricter)
}

/// The problems in `json`, the text of `file`.
fn examine(file: &str, json: &str, stricter: bool) -> Result<Vec<Entry>, Entry> {
    let syntax = |error: serde_json::Error| {
        let message = format!("could not load file {file}: not valid JSON: {error}");
        Entry::unchecked("syntax", message)
    };
    let specification = || {
        let message = format!(
            "{file} is an OpenAPI file, not an Environment File; run \
             `mockaw import --input {file} --output FILE` first"
        );
        is_specification(json).then(|| Entry::unchecked("openapi", message))
    };
    let found = mockaw_server::problems(json, stricter)
        .map_err(|error| specification().unwrap_or_else(|| syntax(error)))?;
    // What a specification lacks of an Environment File says nothing to anyone.
    if found
        .iter()
        .any(|found| matches!(found.kind, ProblemKind::Schema | ProblemKind::Version))
        && let Some(found) = specification()
    {
        return Ok(vec![found]);
    }
    let found = found.into_iter();
    Ok(found
        .map(|found| Entry {
            kind: found.kind.name(),
            problem: found.problem,
        })
        .collect())
}

/// Whether the file is of the newest format. An older one is brought up to date when opened, so
/// what it lacks is no fault of it.
fn is_current(json: &str) -> bool {
    #[derive(Deserialize)]
    struct Written {
        #[serde(rename = "lastMigration")]
        last_migration: Option<Value>,
    }
    let written = serde_json::from_str::<Written>(json).ok();
    let version = written.and_then(|written| written.last_migration);
    version.is_some_and(|version| version == NEWEST_MIGRATION)
}

/// A file name as one word of a command: for a shell of POSIX, or on Windows for `cmd` and
/// PowerShell, where no name holds `"`.
fn quoted(file: &str) -> String {
    let plain =
        |c: char| c.is_ascii_alphanumeric() || "_./:-".contains(c) || (cfg!(windows) && c == '\\');
    if file.chars().all(plain) {
        file.to_owned()
    } else if cfg!(windows) {
        format!("\"{file}\"")
    } else {
        format!("'{}'", file.replace('\'', r"'\''"))
    }
}

/// One line that says `validate --strict` has something to tell about these files, each given by
/// its name and text.
fn summary(files: &[(String, String)]) -> Option<String> {
    let mut count = 0;
    let mut listed = String::new();
    for (file, json) in files.iter().filter(|(_, json)| is_current(json)) {
        let found = examine(file, json, true).map_or(0, |found| found.len());
        if found > 0 {
            count += found;
            listed = format!("{listed} {}", quoted(file));
        }
    }
    let noun = if count == 1 { "problem" } else { "problems" };
    (count > 0).then(|| {
        format!(
            "Warning: {count} {noun} found; list them with \
             `mockaw validate --strict --data{listed}`"
        )
    })
}

/// Says [`summary`] on stderr, on a thread that nothing waits for, so that no file is large enough
/// to hold up what serves it.
pub(crate) fn warn_of_problems(files: Vec<(String, String)>) {
    std::thread::spawn(move || {
        if let Some(line) = summary(&files) {
            // Nothing is left to tell the user if stderr cannot be written.
            drop(writeln!(io::stderr(), "{line}"));
        }
    });
}

/// `message`, with the hint where there is a file to correct: not one that cannot be read at all.
fn hinted(message: String, checked: &[Checked<'_>]) -> String {
    let there = |checked: &Checked<'_>| {
        let mut problems = checked.problems.iter();
        problems.any(|entry| match entry.kind {
            // Its message says what to do.
            "openapi" => false,
            // Bytes that can be read but are not text are the file's fault, not the path's.
            "unreadable" => std::fs::read(checked.file).is_ok(),
            _ => true,
        })
    };
    if checked.iter().any(there) {
        format!("{message}\n{HINT}")
    } else {
        message
    }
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
        for Entry { problem, .. } in problems {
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
            Err(unchecked) => {
                let message = unchecked.problem.message.clone();
                return Err(hinted(message, &[Checked::new(file, vec![unchecked])]));
            }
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
    unless_closed(written).map_err(|error| format!("cannot write: {error}"))?;
    if valid {
        Ok(())
    } else {
        Err(hinted(FAILED.to_owned(), &checked))
    }
}
