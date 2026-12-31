//! Every `mockaw` command of the README is one this program takes.

use clap::Parser as _;
use clap::error::ErrorKind;

use crate::Cli;

const README: &str = include_str!("../../../README.md");

/// The arguments of a shell line that runs `mockaw`, directly or through Cargo.
fn arguments(line: &str) -> Option<Vec<&str>> {
    let direct = line.trim_start().strip_prefix("mockaw ");
    let through_cargo = || Some(line.split_once("-p mockaw-cli -- ")?.1);
    let ends = |word: &&str| [">", ">>", "|", "&&", ";"].contains(word) || word.starts_with('#');
    let words = direct.or_else(through_cargo)?.split_whitespace();
    Some(words.take_while(|word| !ends(word)).collect())
}

/// The commands in code blocks and in inline code.
fn commands(text: &str) -> Vec<Vec<&str>> {
    let mut in_block = false;
    let mut commands = Vec::new();
    for line in text.lines() {
        if line.starts_with("```") {
            in_block = !in_block;
        } else if in_block {
            commands.extend(arguments(line));
        } else {
            let inline = line.split('`').skip(1).step_by(2);
            commands.extend(inline.filter_map(arguments));
        }
    }
    commands
}

#[test]
fn every_command_of_the_readme_is_understood() {
    let commands = commands(README);
    assert!(commands.len() >= 5, "{commands:?}");

    let refused: Vec<String> = commands
        .iter()
        .filter_map(|arguments| {
            let line = std::iter::once("mockaw").chain(arguments.iter().copied());
            let error = Cli::try_parse_from(line).err()?;
            let asked = [ErrorKind::DisplayHelp, ErrorKind::DisplayVersion];
            (!asked.contains(&error.kind())).then(|| format!("{arguments:?}: {error}"))
        })
        .collect();

    assert!(refused.is_empty(), "{}", refused.join("\n"));
}
