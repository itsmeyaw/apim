//! The `mockaw` command.

mod openapi;
mod validate;

use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Mock HTTP APIs described in Environment Files.
#[derive(Parser)]
#[command(name = "mockaw", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Validate(validate::Args),
    #[command(flatten)]
    Openapi(openapi::Command),
}

/// Mockoon's CLI exits with 2 for every failure, and so does a usage error.
const FAILURE: u8 = 2;

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Validate(args) => validate::run(&args),
        Command::Openapi(command) => openapi::run(&command),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing is left to tell the user if stderr cannot be written.
            drop(writeln!(io::stderr(), "Error: {message}"));
            ExitCode::from(FAILURE)
        }
    }
}
