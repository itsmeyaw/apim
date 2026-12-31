//! `mockaw validate`: the output of Mockoon's `validate` command.

use std::io::{self, IsTerminal as _, Write};

use crate::{data, unless_closed};

/// Validate Environment Files.
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw validate --data ~/data1.json ~/data2.json")]
pub(crate) struct Args {
    /// Path(s) or URL(s) to your Environment File(s)
    #[arg(short, long, value_name = "FILE", required = true, num_args = 1..)]
    data: Vec<String>,
}

/// A file and what is wrong with it.
type Checked<'a> = (&'a str, Vec<String>);

async fn check(file: &str) -> Result<Checked<'_>, String> {
    let json = data::load(file, None).await?;
    let problems = mockaw_core::check(&json)
        .map_err(|error| format!("could not load file {file}: not valid JSON: {error}"))?;
    Ok((file, problems))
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
    for (file, problems) in checked {
        let valid = problems.is_empty();
        let verdict = if valid { "Valid" } else { "Invalid" };
        writeln!(out, "{} {verdict} environment: {file}", mark(valid, colour))?;
        for problem in problems {
            writeln!(out, "  {} {problem}", mark(false, colour))?;
        }
    }
    if checked.iter().all(|(_, problems)| problems.is_empty()) {
        writeln!(out, "{} All environments are valid", mark(true, colour))?;
    }
    Ok(())
}

pub(crate) async fn run(args: &Args) -> Result<(), String> {
    // As in Mockoon, one file that cannot be loaded stops the command before anything is reported.
    let mut checked = Vec::with_capacity(args.data.len());
    for file in &args.data {
        checked.push(check(file).await?);
    }
    let mut out = io::stdout().lock();
    let colour = out.is_terminal();
    unless_closed(report(&mut out, &checked, colour))
        .map_err(|error| format!("cannot write: {error}"))?;
    if checked.iter().all(|(_, problems)| problems.is_empty()) {
        Ok(())
    } else {
        Err("Environments validation failed".to_owned())
    }
}
