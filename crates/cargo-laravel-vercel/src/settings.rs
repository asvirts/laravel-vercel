//! Deployment settings from `[package.metadata.vercel]` and
//! `vercel-rust.toml`.
//!
//! Both sources share one schema:
//!
//! ```toml
//! # vercel-rust.toml                    # or [package.metadata.vercel]
//! [[crons]]
//! path = "/cron/cleanup"
//! schedule = "0 3 * * *"
//!
//! [function]
//! max-duration = 30                     # seconds
//! memory = 1024                         # MB
//! regions = ["iad1"]
//! include = ["resources/views"]         # files/dirs bundled with the function
//! ```
//!
//! When both are present, each key set in `vercel-rust.toml` replaces the same
//! key from `Cargo.toml`.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// File name of the standalone settings file.
pub const SETTINGS_FILE: &str = "vercel-rust.toml";

/// A cron job, as written to `config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cron {
    /// Path invoked on schedule; must start with `/`.
    pub path: String,
    /// Five-field cron expression, evaluated in UTC.
    pub schedule: String,
}

/// Function-level settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct FunctionSettings {
    /// Maximum execution time in seconds.
    #[serde(alias = "max_duration")]
    pub max_duration: Option<u32>,
    /// Memory in MB.
    pub memory: Option<u32>,
    /// Regions to deploy the function to.
    pub regions: Option<Vec<String>>,
    /// Project-relative files or directories to bundle with the function.
    pub include: Option<Vec<PathBuf>>,
}

/// One settings source, before merging.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSource {
    /// Cron jobs.
    pub crons: Option<Vec<Cron>>,
    /// Function settings.
    #[serde(default)]
    pub function: FunctionSettings,
}

/// Merged, validated settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Cron jobs.
    pub crons: Vec<Cron>,
    /// Function settings.
    pub function: FunctionSettings,
}

impl SettingsSource {
    /// Values from `self` override those from `base`.
    fn over(self, base: SettingsSource) -> SettingsSource {
        SettingsSource {
            crons: self.crons.or(base.crons),
            function: FunctionSettings {
                max_duration: self.function.max_duration.or(base.function.max_duration),
                memory: self.function.memory.or(base.function.memory),
                regions: self.function.regions.or(base.function.regions),
                include: self.function.include.or(base.function.include),
            },
        }
    }
}

impl Settings {
    /// Load settings from Cargo metadata and `<root>/vercel-rust.toml`.
    pub fn load(root: &Path, cargo_metadata: Option<&serde_json::Value>) -> Result<Self> {
        let from_cargo = match cargo_metadata {
            Some(value) => SettingsSource::deserialize(value)
                .context("invalid `[package.metadata.vercel]` in Cargo.toml")?,
            None => SettingsSource::default(),
        };

        let file = root.join(SETTINGS_FILE);
        let from_file = if file.is_file() {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            toml::from_str(&text).with_context(|| format!("invalid {}", file.display()))?
        } else {
            SettingsSource::default()
        };

        Self::from_sources(from_cargo, from_file)
    }

    /// Merge and validate two sources; `file` wins over `cargo`.
    pub fn from_sources(cargo: SettingsSource, file: SettingsSource) -> Result<Self> {
        let merged = file.over(cargo);
        let settings = Settings {
            crons: merged.crons.unwrap_or_default(),
            function: merged.function,
        };
        settings.validate()?;
        Ok(settings)
    }

    fn validate(&self) -> Result<()> {
        for cron in &self.crons {
            ensure!(
                cron.path.starts_with('/') && !cron.path.contains(char::is_whitespace),
                "cron path `{}` must start with `/` and contain no whitespace",
                cron.path
            );
            let fields = cron.schedule.split_whitespace().count();
            ensure!(
                fields == 5,
                "cron schedule `{}` for `{}` must have 5 fields (minute hour day month weekday), found {fields}",
                cron.schedule,
                cron.path
            );
        }
        if let Some(seconds) = self.function.max_duration {
            ensure!(seconds > 0, "function.max-duration must be greater than 0");
        }
        if let Some(memory) = self.function.memory {
            ensure!(memory > 0, "function.memory must be greater than 0");
        }
        for path in self.function.include.iter().flatten() {
            if !is_project_relative(path) {
                bail!(
                    "function.include entry `{}` must be a relative path inside the project",
                    path.display()
                );
            }
        }
        Ok(())
    }
}

/// Whether `path` is relative and never escapes its base directory.
pub fn is_project_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cron(path: &str, schedule: &str) -> Cron {
        Cron {
            path: path.into(),
            schedule: schedule.into(),
        }
    }

    #[test]
    fn parses_cargo_metadata() {
        let value = serde_json::json!({
            "crons": [{ "path": "/cron/a", "schedule": "0 * * * *" }],
            "function": { "max-duration": 10, "regions": ["iad1"] }
        });
        let settings = Settings::load(Path::new("/nonexistent"), Some(&value)).unwrap();
        assert_eq!(settings.crons, vec![cron("/cron/a", "0 * * * *")]);
        assert_eq!(settings.function.max_duration, Some(10));
        assert_eq!(settings.function.regions, Some(vec!["iad1".into()]));
    }

    #[test]
    fn file_overrides_cargo_per_key() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"
            [[crons]]
            path = "/cron/b"
            schedule = "*/5 * * * *"

            [function]
            memory = 512
            "#,
        )
        .unwrap();
        let value = serde_json::json!({
            "crons": [{ "path": "/cron/a", "schedule": "0 * * * *" }],
            "function": { "max_duration": 10, "memory": 1024 }
        });
        let settings = Settings::load(dir.path(), Some(&value)).unwrap();
        assert_eq!(settings.crons, vec![cron("/cron/b", "*/5 * * * *")]);
        assert_eq!(settings.function.max_duration, Some(10));
        assert_eq!(settings.function.memory, Some(512));
    }

    #[test]
    fn rejects_invalid_settings() {
        let bad = |crons| {
            Settings::from_sources(
                SettingsSource {
                    crons: Some(crons),
                    ..Default::default()
                },
                SettingsSource::default(),
            )
        };
        assert!(bad(vec![cron("cron/a", "0 * * * *")]).is_err());
        assert!(bad(vec![cron("/cron/a", "0 * * *")]).is_err());

        let value =
            serde_json::json!({ "crons": [{ "path": "/a", "schedule": "* * * * *", "extra": 1 }] });
        assert!(Settings::load(Path::new("/nonexistent"), Some(&value)).is_err());

        let value = serde_json::json!({ "function": { "include": ["../secrets"] } });
        assert!(Settings::load(Path::new("/nonexistent"), Some(&value)).is_err());
    }

    #[test]
    fn project_relative_paths() {
        assert!(is_project_relative(Path::new("resources/views")));
        assert!(is_project_relative(Path::new("./config")));
        assert!(!is_project_relative(Path::new("/etc/passwd")));
        assert!(!is_project_relative(Path::new("a/../../b")));
        assert!(!is_project_relative(Path::new("")));
    }
}
