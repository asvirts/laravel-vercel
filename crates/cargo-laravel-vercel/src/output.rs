//! Writing the [Build Output API v3](https://vercel.com/docs/build-output-api)
//! bundle.
//!
//! ```text
//! .vercel/output/
//! ├── config.json                 routes + crons
//! ├── static/                     copied from public/
//! └── functions/
//!     └── index.func/
//!         ├── .vc-config.json     runtime config
//!         ├── bootstrap           the compiled binary (0o755)
//!         └── ...                 function.include files, Vite manifest
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::settings::{Cron, Settings};

/// Output directory, relative to the project root.
pub const OUTPUT_DIR: &str = ".vercel/output";
/// Name of the single function every dynamic route is sent to.
pub const FUNCTION_NAME: &str = "index";
/// File name of the compiled binary inside the function directory.
pub const HANDLER: &str = "bootstrap";
/// Files in the public directory's root that are never deployed: `hot` is
/// written by the Laravel Vite plugin while `vite dev` runs and would make
/// the app point at a dev server.
const SKIPPED_ROOT_FILES: &[&str] = &["hot"];
/// Files skipped anywhere in the public directory.
const SKIPPED_FILES: &[&str] = &[".DS_Store"];
/// Vite manifests (relative to the public directory) bundled with the
/// function, so server-side `vite()` helpers can resolve hashed asset names.
const VITE_MANIFESTS: &[&str] = &["build/manifest.json", "build/.vite/manifest.json"];

/// `.vercel/output/config.json`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputConfig {
    /// Always `3`.
    pub version: u8,
    /// Routing table.
    pub routes: Vec<Route>,
    /// Cron jobs, omitted when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crons: Vec<Cron>,
}

/// A Build Output API route.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Route {
    /// A routing phase marker such as `{ "handle": "filesystem" }`.
    Handle {
        /// Phase name.
        handle: String,
    },
    /// A rewrite from `src` (regex) to `dest`.
    Rewrite {
        /// Source pattern.
        src: String,
        /// Destination path.
        dest: String,
    },
}

impl OutputConfig {
    /// Static files first, then everything else to the Rust function.
    pub fn new(settings: &Settings) -> Self {
        Self {
            version: 3,
            routes: vec![
                Route::Handle {
                    handle: "filesystem".into(),
                },
                Route::Rewrite {
                    src: "/(.*)".into(),
                    dest: format!("/{FUNCTION_NAME}"),
                },
            ],
            crons: settings.crons.clone(),
        }
    }
}

/// `.vercel/output/functions/index.func/.vc-config.json`.
///
/// `vercel_runtime` 2.x serves HTTP behind Vercel's function IPC bridge, the
/// model Vercel calls the `executable` runtime. This matches what Vercel's own
/// Rust builder (`@vercel/rust`) emits for `vercel_runtime` 2.x functions;
/// the older `provided.al2` Lambda Runtime API model is not used.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionConfig {
    /// Always `executable`.
    pub runtime: String,
    /// The binary to start: `bootstrap`.
    pub handler: String,
    /// `x86_64` or `arm64`.
    pub architecture: String,
    /// Language hint for Vercel's dashboard.
    pub runtime_language: String,
    /// Responses are streamed by `vercel_runtime`.
    pub supports_response_streaming: bool,
    /// No language wrapper is used.
    pub supports_wrapper: bool,
    /// Maximum execution time in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_duration: Option<u32>,
    /// Memory in MB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<u32>,
    /// Deployment regions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regions: Option<Vec<String>>,
}

impl FunctionConfig {
    /// Function config for a binary built for `architecture`.
    pub fn new(architecture: &str, settings: &Settings) -> Self {
        Self {
            runtime: "executable".into(),
            handler: HANDLER.into(),
            architecture: architecture.into(),
            runtime_language: "rust".into(),
            supports_response_streaming: true,
            supports_wrapper: false,
            max_duration: settings.function.max_duration,
            memory: settings.function.memory,
            regions: settings.function.regions.clone(),
        }
    }
}

/// Everything needed to write the output directory.
#[derive(Debug, Clone)]
pub struct OutputPlan<'a> {
    /// Project root; `.vercel/output` is created here.
    pub project_root: &'a Path,
    /// Compiled binary to deploy.
    pub binary: &'a Path,
    /// Static assets directory (absolute, or relative to `project_root`).
    pub public_dir: &'a Path,
    /// Vercel architecture of `binary`.
    pub architecture: &'a str,
    /// Deployment settings.
    pub settings: &'a Settings,
}

/// What [`write_output`] produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputSummary {
    /// The `.vercel/output` directory.
    pub output_dir: PathBuf,
    /// Number of files copied to `static/`.
    pub static_files: usize,
    /// Number of extra files bundled into the function.
    pub function_files: usize,
    /// Whether the public directory existed.
    pub public_dir_found: bool,
}

/// Recreate `.vercel/output` from scratch for `plan`.
pub fn write_output(plan: &OutputPlan<'_>) -> Result<OutputSummary> {
    let output_dir = plan.project_root.join(OUTPUT_DIR);
    if output_dir.exists() {
        fs::remove_dir_all(&output_dir)
            .with_context(|| format!("failed to clean {}", output_dir.display()))?;
    }

    // Static assets.
    let static_dir = output_dir.join("static");
    create_dir(&static_dir)?;
    let public_dir = plan.project_root.join(plan.public_dir);
    let public_dir_found = public_dir.is_dir();
    let static_files = if public_dir_found {
        copy_dir(&public_dir, &static_dir, true)?
    } else {
        0
    };

    // Function.
    let function_dir = output_dir
        .join("functions")
        .join(format!("{FUNCTION_NAME}.func"));
    create_dir(&function_dir)?;
    let bootstrap = function_dir.join(HANDLER);
    fs::copy(plan.binary, &bootstrap).with_context(|| {
        format!(
            "failed to copy {} to {}",
            plan.binary.display(),
            bootstrap.display()
        )
    })?;
    make_executable(&bootstrap)?;

    let mut function_files = 0;
    for include in plan.settings.function.include.iter().flatten() {
        let source = plan.project_root.join(include);
        let destination = function_dir.join(include);
        function_files += copy_path(&source, &destination).with_context(|| {
            format!("failed to bundle function.include `{}`", include.display())
        })?;
    }
    if public_dir_found && let Ok(relative) = public_dir.strip_prefix(plan.project_root) {
        for manifest in VITE_MANIFESTS {
            let source = public_dir.join(manifest);
            let destination = function_dir.join(relative).join(manifest);
            if source.is_file() && !destination.exists() {
                function_files += copy_path(&source, &destination)?;
            }
        }
    }

    write_json(
        &function_dir.join(".vc-config.json"),
        &FunctionConfig::new(plan.architecture, plan.settings),
    )?;
    write_json(
        &output_dir.join("config.json"),
        &OutputConfig::new(plan.settings),
    )?;

    Ok(OutputSummary {
        output_dir,
        static_files,
        function_files,
        public_dir_found,
    })
}

fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("failed to create {}", path.display()))
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    fs::write(path, json).with_context(|| format!("failed to write {}", path.display()))
}

/// Copy a file or directory tree, returning the number of files copied.
fn copy_path(source: &Path, destination: &Path) -> Result<usize> {
    let metadata =
        fs::metadata(source).with_context(|| format!("{} does not exist", source.display()))?;
    if metadata.is_dir() {
        return copy_dir(source, destination, false);
    }
    if let Some(parent) = destination.parent() {
        create_dir(parent)?;
    }
    fs::copy(source, destination).with_context(|| {
        format!(
            "failed to copy {} to {}",
            source.display(),
            destination.display()
        )
    })?;
    Ok(1)
}

/// Recursively copy `source` into `destination`, following symlinks.
fn copy_dir(source: &Path, destination: &Path, is_public_root: bool) -> Result<usize> {
    create_dir(destination)?;
    let mut entries: Vec<_> = fs::read_dir(source)
        .with_context(|| format!("failed to read {}", source.display()))?
        .collect::<Result<_, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());

    let mut count = 0;
    for entry in entries {
        let name = entry.file_name();
        let skipped = SKIPPED_FILES.iter().any(|skip| name == *skip)
            || (is_public_root && SKIPPED_ROOT_FILES.iter().any(|skip| name == *skip));
        if skipped {
            continue;
        }
        let source = entry.path();
        let target = destination.join(&name);
        if fs::metadata(&source)?.is_dir() {
            count += copy_dir(&source, &target, false)?;
        } else {
            fs::copy(&source, &target).with_context(|| {
                format!(
                    "failed to copy {} to {}",
                    source.display(),
                    target.display()
                )
            })?;
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("failed to make {} executable", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    // This platform has no Unix file modes, so the executable bit cannot be
    // recorded here. `build` warns about it; deploy from Linux, macOS or CI.
    Ok(())
}
