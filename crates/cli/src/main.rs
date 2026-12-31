//! The `mockaw` command.

mod data;
mod dockerize;
mod init;
mod log;
mod mcp;
mod openapi;
#[cfg(test)]
mod readme;
mod skill;
mod start;
mod strict;
mod validate;

use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Mock HTTP APIs described in Environment Files.
#[derive(Parser)]
#[command(name = "mockaw", version, arg_required_else_help = true)]
#[command(
    after_help = "Coding agents: `mockaw skill` prints a guide to making and testing a mock."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Start(Box<start::Args>),
    Validate(validate::Args),
    Init(init::Args),
    Skill(skill::Args),
    Dockerize(dockerize::Args),
    Mcp(mcp::Args),
    #[command(flatten)]
    Openapi(openapi::Command),
}

/// Mockoon's CLI exits with 2 for every failure, and so does a usage error.
const FAILURE: u8 = 2;

/// A reader such as `head` closes the pipe once it has what it wants. That is no failure.
fn unless_closed(written: io::Result<()>) -> io::Result<()> {
    written.or_else(|error| match error.kind() {
        io::ErrorKind::BrokenPipe => Ok(()),
        _ => Err(error),
    })
}

fn main() -> ExitCode {
    let command = Cli::parse().command;
    mockaw_server::raise_open_file_limit();
    let result = tokio::runtime::Runtime::new()
        .map_err(|error| format!("cannot start: {error}"))
        .and_then(|runtime| {
            runtime.block_on(async {
                match command {
                    Command::Start(args) => start::run(&args).await,
                    Command::Validate(args) => validate::run(&args).await,
                    Command::Init(args) => init::run(&args),
                    Command::Skill(args) => skill::run(&args),
                    Command::Dockerize(args) => dockerize::run(&args).await,
                    Command::Mcp(args) => mcp::run(&args).await,
                    Command::Openapi(command) => openapi::run(&command).await,
                }
            })
        });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing is left to tell the user if stderr cannot be written.
            drop(writeln!(io::stderr(), "Error: {message}"));
            ExitCode::from(FAILURE)
        }
    }
}
