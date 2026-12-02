//! Library behind the `cargo laravel-vercel` subcommand.
//!
//! The binary is a thin wrapper around [`run`]; the modules are public so the
//! build steps can be tested (and reused) without spawning the CLI.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod build;
pub mod cli;
pub mod frontend;
pub mod init;
pub mod output;
pub mod project;
pub mod settings;
pub mod target;

use std::io::IsTerminal;

use anyhow::Result;

/// Execute a parsed command line.
pub fn run(cli: cli::Cli) -> Result<()> {
    match cli.command {
        cli::Command::Build(args) => build::run(&args),
        cli::Command::Init(args) => init::run(&args),
    }
}

pub(crate) fn stderr_is_terminal() -> bool {
    std::io::stderr().is_terminal()
}

/// Print a Cargo-style status line (`   Compiling foo`) to stderr.
pub(crate) fn status(label: &str, message: &str) {
    if stderr_is_terminal() && std::env::var_os("NO_COLOR").is_none() {
        eprintln!("\x1b[1;32m{label:>12}\x1b[0m {message}");
    } else {
        eprintln!("{label:>12} {message}");
    }
}

/// Print a Cargo-style warning to stderr.
pub(crate) fn warn(message: &str) {
    if stderr_is_terminal() && std::env::var_os("NO_COLOR").is_none() {
        eprintln!("\x1b[1;33mwarning\x1b[0m: {message}");
    } else {
        eprintln!("warning: {message}");
    }
}
