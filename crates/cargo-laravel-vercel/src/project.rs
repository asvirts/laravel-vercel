//! Reading the project layout from `cargo metadata` and choosing the binary
//! to deploy.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The subset of `cargo metadata --format-version 1 --no-deps` used here.
#[derive(Debug, Deserialize)]
pub struct Metadata {
    /// Workspace member packages.
    pub packages: Vec<Package>,
    /// Where Cargo writes build artifacts (honours `CARGO_TARGET_DIR`).
    pub target_directory: PathBuf,
}

/// A package from `cargo metadata`.
#[derive(Debug, Deserialize)]
pub struct Package {
    /// Package name.
    pub name: String,
    /// Absolute path to its `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Its build targets.
    pub targets: Vec<Target>,
    /// `[package.metadata]`, if any.
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
}

/// A build target from `cargo metadata`.
#[derive(Debug, Deserialize)]
pub struct Target {
    /// Target name.
    pub name: String,
    /// Target kinds, e.g. `["bin"]` or `["lib"]`.
    pub kind: Vec<String>,
}

/// A binary target and the package it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinTarget {
    /// Owning package.
    pub package: String,
    /// Binary name.
    pub name: String,
}

/// The project being deployed.
#[derive(Debug)]
pub struct Project {
    /// Directory containing the manifest; `.vercel/output` is written here.
    pub root: PathBuf,
    /// Absolute path of the manifest.
    pub manifest_path: PathBuf,
    /// Cargo's target directory.
    pub target_directory: PathBuf,
    /// Binaries that can be deployed.
    pub bins: Vec<BinTarget>,
    /// `[package.metadata.vercel]` of the root package, if it has one.
    pub vercel_metadata: Option<serde_json::Value>,
}

impl Project {
    /// Load the project for `manifest_path` by running `cargo metadata`.
    pub fn load(cargo: &Path, manifest_path: &Path) -> Result<Self> {
        let manifest_path = std::path::absolute(manifest_path)
            .with_context(|| format!("invalid manifest path {}", manifest_path.display()))?;
        if !manifest_path.is_file() {
            bail!(
                "could not find `{}`; run this command from your project root or pass --manifest-path",
                manifest_path.display()
            );
        }

        let output = Command::new(cargo)
            .args([
                "metadata",
                "--format-version",
                "1",
                "--no-deps",
                "--manifest-path",
            ])
            .arg(&manifest_path)
            .output()
            .with_context(|| format!("failed to run `{} metadata`", cargo.display()))?;
        if !output.status.success() {
            bail!(
                "`cargo metadata` failed:\n{}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let metadata: Metadata = serde_json::from_slice(&output.stdout)
            .context("failed to parse `cargo metadata` output")?;
        Ok(Self::from_metadata(metadata, manifest_path))
    }

    /// Build a project from already-parsed metadata.
    pub fn from_metadata(metadata: Metadata, manifest_path: PathBuf) -> Self {
        let root = manifest_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();

        // A package manifest deploys that package; a virtual workspace
        // manifest considers every member.
        let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let manifest = canonical(&manifest_path);
        let root_package = metadata
            .packages
            .iter()
            .find(|package| canonical(&package.manifest_path) == manifest);
        let candidates: Vec<&Package> = match root_package {
            Some(package) => vec![package],
            None => metadata.packages.iter().collect(),
        };

        let bins = candidates
            .iter()
            .flat_map(|package| {
                package
                    .targets
                    .iter()
                    .filter(|target| target.kind.iter().any(|kind| kind == "bin"))
                    .map(|target| BinTarget {
                        package: package.name.clone(),
                        name: target.name.clone(),
                    })
            })
            .collect();

        let vercel_metadata = root_package
            .and_then(|package| package.metadata.as_ref())
            .and_then(|metadata| metadata.get("vercel"))
            .cloned();

        Self {
            root,
            manifest_path,
            target_directory: metadata.target_directory,
            bins,
            vercel_metadata,
        }
    }
}

/// Choose the binary to deploy: the one named by `--bin`, otherwise a binary
/// named `vercel`, otherwise the only binary.
pub fn select_binary<'a>(bins: &'a [BinTarget], requested: Option<&str>) -> Result<&'a BinTarget> {
    let names = || {
        bins.iter()
            .map(|bin| format!("`{}` (package `{}`)", bin.name, bin.package))
            .collect::<Vec<_>>()
            .join(", ")
    };

    if bins.is_empty() {
        bail!("no binary targets found; add `src/bin/vercel.rs` (run `cargo laravel-vercel init`)");
    }

    if let Some(name) = requested {
        let mut matches = bins.iter().filter(|bin| bin.name == name);
        return match (matches.next(), matches.next()) {
            (Some(bin), None) => Ok(bin),
            (Some(_), Some(_)) => bail!("binary `{name}` exists in several packages: {}", names()),
            (None, _) => bail!("no binary named `{name}`; available: {}", names()),
        };
    }

    let vercel: Vec<_> = bins.iter().filter(|bin| bin.name == "vercel").collect();
    match (vercel.as_slice(), bins) {
        ([bin], _) => Ok(bin),
        ([], [bin]) => Ok(bin),
        _ => bail!(
            "found several binaries; choose one with `--bin <NAME>` (available: {})",
            names()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(package: &str, name: &str) -> BinTarget {
        BinTarget {
            package: package.into(),
            name: name.into(),
        }
    }

    #[test]
    fn selects_requested_binary() {
        let bins = [bin("app", "server"), bin("app", "worker")];
        assert_eq!(select_binary(&bins, Some("worker")).unwrap().name, "worker");
        assert!(select_binary(&bins, Some("missing")).is_err());
    }

    #[test]
    fn prefers_vercel_binary() {
        let bins = [bin("app", "server"), bin("app", "vercel")];
        assert_eq!(select_binary(&bins, None).unwrap().name, "vercel");
    }

    #[test]
    fn uses_the_only_binary() {
        let bins = [bin("app", "app")];
        assert_eq!(select_binary(&bins, None).unwrap().name, "app");
    }

    #[test]
    fn rejects_ambiguity_and_absence() {
        let bins = [bin("app", "server"), bin("app", "worker")];
        let error = select_binary(&bins, None).unwrap_err().to_string();
        assert!(error.contains("--bin"), "{error}");
        assert!(select_binary(&[], None).is_err());
        let twins = [bin("a", "vercel"), bin("b", "vercel")];
        assert!(select_binary(&twins, None).is_err());
        assert!(select_binary(&twins, Some("vercel")).is_err());
    }

    #[test]
    fn reads_bins_and_metadata_for_the_root_package() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("Cargo.toml");
        std::fs::write(&manifest, "").unwrap();
        let json = serde_json::json!({
            "packages": [{
                "name": "app",
                "manifest_path": manifest,
                "targets": [
                    { "name": "app", "kind": ["lib"] },
                    { "name": "vercel", "kind": ["bin"] }
                ],
                "metadata": { "vercel": { "crons": [] } }
            }, {
                "name": "other",
                "manifest_path": dir.path().join("other/Cargo.toml"),
                "targets": [{ "name": "other", "kind": ["bin"] }]
            }],
            "target_directory": dir.path().join("target")
        });
        let metadata: Metadata = serde_json::from_value(json).unwrap();
        let project = Project::from_metadata(metadata, manifest);
        assert_eq!(project.bins, vec![bin("app", "vercel")]);
        assert_eq!(project.root, dir.path());
        assert_eq!(
            project.vercel_metadata,
            Some(serde_json::json!({ "crons": [] }))
        );
    }
}
