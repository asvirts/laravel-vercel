//! `cargo laravel-vercel`: package Laravel Rust (Axum) apps for Vercel.

use std::process::ExitCode;

use cargo_laravel_vercel::cli::{Cli, normalize_args};
use clap::Parser;

fn main() -> ExitCode {
    let cli = Cli::parse_from(normalize_args(std::env::args_os()));
    match cargo_laravel_vercel::run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
