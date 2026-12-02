//! Command-line interface definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

use crate::target::DEFAULT_TARGET;

/// Package Laravel Rust (Axum) applications for Vercel.
#[derive(Debug, Parser)]
#[command(
    name = "cargo laravel-vercel",
    bin_name = "cargo laravel-vercel",
    version,
    about
)]
pub struct Cli {
    /// The subcommand to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Available subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Build the project and write a Build Output API v3 bundle to
    /// `.vercel/output/`.
    Build(BuildArgs),
    /// Scaffold a `src/bin/vercel.rs` entrypoint and print setup instructions.
    Init(InitArgs),
}

/// Arguments for `cargo laravel-vercel build`.
#[derive(Debug, Clone, Args)]
pub struct BuildArgs {
    /// Binary target to deploy. Defaults to a bin named `vercel`, or the only
    /// binary in the project.
    #[arg(long, value_name = "NAME")]
    pub bin: Option<String>,

    /// Target triple to compile for. Vercel runs `x86_64` and `arm64` Linux;
    /// a glibc version suffix such as `x86_64-unknown-linux-gnu.2.34` is
    /// accepted with `--zigbuild`.
    #[arg(long, value_name = "TRIPLE", default_value = DEFAULT_TARGET)]
    pub target: String,

    /// Compile with `cargo zigbuild` (for cross-compiling from macOS or
    /// Windows; requires `cargo-zigbuild` and `zig`).
    #[arg(long)]
    pub zigbuild: bool,

    /// Skip installing and building frontend assets (`<pm> run build`).
    #[arg(long)]
    pub skip_frontend: bool,

    /// Directory with static assets, copied to `.vercel/output/static/`.
    #[arg(long, value_name = "PATH", default_value = "public")]
    pub public_dir: PathBuf,

    /// Path to the `Cargo.toml` of the project to deploy.
    #[arg(long, value_name = "PATH", default_value = "Cargo.toml")]
    pub manifest_path: PathBuf,
}

/// Arguments for `cargo laravel-vercel init`.
#[derive(Debug, Clone, Args)]
pub struct InitArgs {
    /// Path to the `Cargo.toml` of the project to set up.
    #[arg(long, value_name = "PATH", default_value = "Cargo.toml")]
    pub manifest_path: PathBuf,

    /// Overwrite `src/bin/vercel.rs` if it already exists.
    #[arg(long)]
    pub force: bool,
}

/// Strip the subcommand name Cargo inserts when invoked as
/// `cargo laravel-vercel ...` (argv is then
/// `cargo-laravel-vercel laravel-vercel ...`), so the binary can also be run
/// directly as `cargo-laravel-vercel ...`.
pub fn normalize_args<I>(args: I) -> Vec<std::ffi::OsString>
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut args: Vec<_> = args.into_iter().collect();
    if args.get(1).is_some_and(|arg| arg == "laravel-vercel") {
        args.remove(1);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Cli {
        Cli::parse_from(normalize_args(args.iter().map(Into::into)))
    }

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_as_cargo_subcommand_and_directly() {
        for args in [
            &["cargo-laravel-vercel", "laravel-vercel", "build"][..],
            &["cargo-laravel-vercel", "build"][..],
        ] {
            let Command::Build(build) = parse(args).command else {
                panic!("expected build");
            };
            assert_eq!(build.target, DEFAULT_TARGET);
            assert_eq!(build.public_dir, PathBuf::from("public"));
            assert!(!build.zigbuild && !build.skip_frontend && build.bin.is_none());
        }
    }

    #[test]
    fn parses_build_flags() {
        let Command::Build(build) = parse(&[
            "cargo-laravel-vercel",
            "laravel-vercel",
            "build",
            "--bin",
            "web",
            "--target",
            "aarch64-unknown-linux-gnu",
            "--zigbuild",
            "--skip-frontend",
            "--public-dir",
            "static",
        ])
        .command
        else {
            panic!("expected build");
        };
        assert_eq!(build.bin.as_deref(), Some("web"));
        assert_eq!(build.target, "aarch64-unknown-linux-gnu");
        assert!(build.zigbuild && build.skip_frontend);
        assert_eq!(build.public_dir, PathBuf::from("static"));
    }
}
