//! Building frontend assets (Vite, etc.) with the project's package manager.

use std::fmt;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// A JavaScript package manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManager {
    /// npm
    Npm,
    /// pnpm
    Pnpm,
    /// Yarn
    Yarn,
    /// Bun
    Bun,
}

impl PackageManager {
    /// Detect the package manager for the project in `dir`: the
    /// `packageManager` field of `package.json` wins, then lockfiles, then npm.
    pub fn detect(dir: &Path, package_json: &serde_json::Value) -> Self {
        let declared = package_json
            .get("packageManager")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.split('@').next())
            .and_then(Self::from_name);
        if let Some(manager) = declared {
            return manager;
        }

        let lockfiles = [
            ("pnpm-lock.yaml", Self::Pnpm),
            ("yarn.lock", Self::Yarn),
            ("bun.lock", Self::Bun),
            ("bun.lockb", Self::Bun),
            ("package-lock.json", Self::Npm),
        ];
        lockfiles
            .into_iter()
            .find(|(file, _)| dir.join(file).is_file())
            .map_or(Self::Npm, |(_, manager)| manager)
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "npm" => Some(Self::Npm),
            "pnpm" => Some(Self::Pnpm),
            "yarn" => Some(Self::Yarn),
            "bun" => Some(Self::Bun),
            _ => None,
        }
    }

    /// The executable name. On Windows the Node-based managers are `.cmd`
    /// shims, which `Command` does not resolve on its own.
    pub fn program(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Self::Npm, false) => "npm",
            (Self::Npm, true) => "npm.cmd",
            (Self::Pnpm, false) => "pnpm",
            (Self::Pnpm, true) => "pnpm.cmd",
            (Self::Yarn, false) => "yarn",
            (Self::Yarn, true) => "yarn.cmd",
            (Self::Bun, _) => "bun",
        }
    }
}

impl fmt::Display for PackageManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        })
    }
}

/// What [`plan`] decided to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontendPlan {
    /// No `package.json`.
    NoPackageJson,
    /// `package.json` has no `build` script.
    NoBuildScript,
    /// Run `<manager> install` (if `install`) and then `<manager> run build`.
    Build {
        /// The package manager to use.
        manager: PackageManager,
        /// Whether dependencies must be installed first.
        install: bool,
    },
}

/// Decide how to build the frontend of the project in `dir`.
pub fn plan(dir: &Path) -> Result<FrontendPlan> {
    let path = dir.join("package.json");
    if !path.is_file() {
        return Ok(FrontendPlan::NoPackageJson);
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let package_json: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;

    let has_build = package_json
        .get("scripts")
        .and_then(|scripts| scripts.get("build"))
        .is_some();
    if !has_build {
        return Ok(FrontendPlan::NoBuildScript);
    }

    Ok(FrontendPlan::Build {
        manager: PackageManager::detect(dir, &package_json),
        install: !dir.join("node_modules").is_dir(),
    })
}

/// Execute a [`FrontendPlan::Build`] in `dir`. Other plans do nothing.
pub fn run(dir: &Path, plan: &FrontendPlan) -> Result<()> {
    let FrontendPlan::Build { manager, install } = *plan else {
        return Ok(());
    };
    if install {
        run_step(dir, manager, &["install"])?;
    }
    run_step(dir, manager, &["run", "build"])
}

fn run_step(dir: &Path, manager: PackageManager, args: &[&str]) -> Result<()> {
    crate::status("Running", &format!("{manager} {}", args.join(" ")));
    let status = Command::new(manager.program())
        .args(args)
        .current_dir(dir)
        .status()
        .with_context(|| {
            format!("failed to start `{manager}`; is it installed? (use --skip-frontend to skip this step)")
        })?;
    if !status.success() {
        bail!("`{manager} {}` failed with {status}", args.join(" "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn plans_nothing_without_package_json() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(plan(dir.path()).unwrap(), FrontendPlan::NoPackageJson);
    }

    #[test]
    fn plans_nothing_without_build_script() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();
        assert_eq!(plan(dir.path()).unwrap(), FrontendPlan::NoBuildScript);
    }

    #[test]
    fn detects_package_manager_and_install_need() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"build":"vite build"}}"#,
        )
        .unwrap();
        assert_eq!(
            plan(dir.path()).unwrap(),
            FrontendPlan::Build {
                manager: PackageManager::Npm,
                install: true
            }
        );

        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();
        fs::create_dir(dir.path().join("node_modules")).unwrap();
        assert_eq!(
            plan(dir.path()).unwrap(),
            FrontendPlan::Build {
                manager: PackageManager::Pnpm,
                install: false
            }
        );
    }

    #[test]
    fn package_manager_field_wins_over_lockfiles() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("yarn.lock"), "").unwrap();
        let json = serde_json::json!({ "packageManager": "bun@1.2.0" });
        assert_eq!(
            PackageManager::detect(dir.path(), &json),
            PackageManager::Bun
        );
        assert_eq!(
            PackageManager::detect(dir.path(), &serde_json::json!({})),
            PackageManager::Yarn
        );
        fs::remove_file(dir.path().join("yarn.lock")).unwrap();
        fs::write(dir.path().join("bun.lockb"), "").unwrap();
        assert_eq!(
            PackageManager::detect(dir.path(), &serde_json::json!({})),
            PackageManager::Bun
        );
    }
}
