//! `cargo laravel-vercel build`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::cli::BuildArgs;
use crate::frontend::{self, FrontendPlan};
use crate::output::{self, OutputPlan};
use crate::project::{Project, select_binary};
use crate::settings::Settings;
use crate::target;
use crate::{status, warn};

/// Inputs for compiling the deployed binary.
#[derive(Debug, Clone)]
pub struct CompileRequest<'a> {
    /// Path to the `cargo` executable.
    pub cargo: &'a Path,
    /// Manifest of the project.
    pub manifest_path: &'a Path,
    /// Package that owns the binary.
    pub package: &'a str,
    /// Binary target name.
    pub bin: &'a str,
    /// Target triple (may carry a zigbuild glibc suffix).
    pub target: &'a str,
    /// Use `cargo zigbuild` instead of `cargo build`.
    pub zigbuild: bool,
}

impl CompileRequest<'_> {
    /// Arguments passed to `cargo`.
    pub fn args(&self) -> Vec<OsString> {
        let subcommand = if self.zigbuild { "zigbuild" } else { "build" };
        let mut args: Vec<OsString> = vec![
            subcommand.into(),
            "--release".into(),
            "--manifest-path".into(),
            self.manifest_path.into(),
            "--package".into(),
            self.package.into(),
            "--bin".into(),
            self.bin.into(),
            "--target".into(),
            self.target.into(),
        ];
        if std::env::var_os("NO_COLOR").is_none() && crate::stderr_is_terminal() {
            args.extend(["--color".into(), "always".into()]);
        }
        args
    }

    /// Run the compiler.
    pub fn run(&self) -> Result<()> {
        let args = self.args();
        status(
            "Compiling",
            &format!(
                "`{}` for {} (cargo {})",
                self.bin,
                self.target,
                if self.zigbuild { "zigbuild" } else { "build" }
            ),
        );
        let result = Command::new(self.cargo)
            .args(&args)
            .status()
            .with_context(|| format!("failed to run `{}`", self.cargo.display()))?;
        if !result.success() {
            let mut message = format!("compiling `{}` for {} failed", self.bin, self.target);
            if !self.zigbuild && !target::host_is_linux() {
                message.push_str(
                    "\n\nhint: cross-compiling to Linux from this OS needs a linker; try \
                     `--zigbuild` (requires `cargo install cargo-zigbuild` and zig), and \
                     `rustup target add <TRIPLE>`",
                );
            }
            bail!(message);
        }
        Ok(())
    }
}

/// Where Cargo places a release binary for `target`.
pub fn binary_path(target_directory: &Path, target: &str, bin: &str) -> PathBuf {
    target_directory
        .join(target::base_triple(target))
        .join("release")
        .join(bin)
}

/// Path to the `cargo` executable: `$CARGO` when run as a Cargo subcommand.
pub fn cargo_program() -> PathBuf {
    std::env::var_os("CARGO")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cargo"))
}

/// Run `cargo laravel-vercel build`.
pub fn run(args: &BuildArgs) -> Result<()> {
    let cargo = cargo_program();
    let project = Project::load(&cargo, &args.manifest_path)?;
    let settings = Settings::load(&project.root, project.vercel_metadata.as_ref())?;
    let bin = select_binary(&project.bins, args.bin.as_deref())?;

    let Some(architecture) = target::vercel_architecture(&args.target) else {
        bail!(
            "target `{}` cannot run on Vercel; use x86_64-unknown-linux-gnu or aarch64-unknown-linux-gnu",
            args.target
        );
    };
    if !target::is_vercel_compatible(&args.target) {
        warn(&format!(
            "`{}` is not a Linux target; the deployed function will not start on Vercel",
            args.target
        ));
    }

    // 1. Frontend assets.
    if args.skip_frontend {
        status("Skipping", "frontend build (--skip-frontend)");
    } else {
        let plan = frontend::plan(&project.root)?;
        match &plan {
            FrontendPlan::NoPackageJson => status("Skipping", "frontend build (no package.json)"),
            FrontendPlan::NoBuildScript => status(
                "Skipping",
                "frontend build (package.json has no `build` script)",
            ),
            FrontendPlan::Build { .. } => frontend::run(&project.root, &plan)?,
        }
    }

    // 2. The Rust binary.
    CompileRequest {
        cargo: &cargo,
        manifest_path: &project.manifest_path,
        package: &bin.package,
        bin: &bin.name,
        target: &args.target,
        zigbuild: args.zigbuild,
    }
    .run()?;
    let binary = binary_path(&project.target_directory, &args.target, &bin.name);
    if !binary.is_file() {
        bail!(
            "expected the compiled binary at {}, but it does not exist",
            binary.display()
        );
    }

    // 3. `.vercel/output`.
    status("Writing", output::OUTPUT_DIR);
    let summary = output::write_output(&OutputPlan {
        project_root: &project.root,
        binary: &binary,
        public_dir: &args.public_dir,
        architecture,
        settings: &settings,
    })?;

    if !summary.public_dir_found {
        warn(&format!(
            "no static assets: `{}` does not exist",
            project.root.join(&args.public_dir).display()
        ));
    }
    if cfg!(windows) {
        warn(
            "Windows cannot mark `bootstrap` as executable; deploy this output from Linux, macOS or CI",
        );
    }

    status(
        "Finished",
        &format!(
            "{} ({} static file{}, {} cron{}, {architecture})",
            summary.output_dir.display(),
            summary.static_files,
            plural(summary.static_files),
            settings.crons.len(),
            plural(settings.crons.len()),
        ),
    );
    Ok(())
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_cargo_arguments() {
        let request = CompileRequest {
            cargo: Path::new("cargo"),
            manifest_path: Path::new("/app/Cargo.toml"),
            package: "app",
            bin: "vercel",
            target: "x86_64-unknown-linux-gnu.2.34",
            zigbuild: true,
        };
        let args: Vec<String> = request
            .args()
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .take(10)
            .collect();
        assert_eq!(
            args,
            [
                "zigbuild",
                "--release",
                "--manifest-path",
                "/app/Cargo.toml",
                "--package",
                "app",
                "--bin",
                "vercel",
                "--target",
                "x86_64-unknown-linux-gnu.2.34"
            ]
        );
    }

    #[test]
    fn locates_binary_without_glibc_suffix() {
        assert_eq!(
            binary_path(Path::new("/t"), "x86_64-unknown-linux-gnu.2.34", "vercel"),
            Path::new("/t/x86_64-unknown-linux-gnu/release/vercel")
        );
    }
}
