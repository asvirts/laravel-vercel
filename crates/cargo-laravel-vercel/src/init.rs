//! `cargo laravel-vercel init`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::cli::InitArgs;
use crate::status;

/// Path of the generated entrypoint, relative to the project root.
pub const ENTRYPOINT: &str = "src/bin/vercel.rs";

/// What `init` learned about the project from its manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManifestInfo {
    /// The library crate name (package name with `-` replaced), if the
    /// package has a library.
    pub lib_crate: Option<String>,
    /// Whether `laravel-vercel` is already a dependency.
    pub has_adapter: bool,
    /// Whether `tokio` is already a dependency.
    pub has_tokio: bool,
    /// Whether `axum` is already a dependency.
    pub has_axum: bool,
}

impl ManifestInfo {
    /// Inspect a `Cargo.toml` in `root`.
    pub fn read(root: &Path, manifest: &str) -> Result<Self> {
        let value: toml::Table = toml::from_str(manifest).context("invalid Cargo.toml")?;
        let Some(package) = value.get("package").and_then(toml::Value::as_table) else {
            bail!(
                "Cargo.toml has no [package] section; run `init` in a package, not a virtual workspace"
            );
        };
        let name = package
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();

        let lib_path = value
            .get("lib")
            .and_then(|lib| lib.get("path"))
            .and_then(toml::Value::as_str)
            .map_or_else(|| root.join("src/lib.rs"), |path| root.join(path));
        let lib_name = value
            .get("lib")
            .and_then(|lib| lib.get("name"))
            .and_then(toml::Value::as_str)
            .unwrap_or(name);

        let dependencies = value.get("dependencies").and_then(toml::Value::as_table);
        let has = |dependency: &str| dependencies.is_some_and(|deps| deps.contains_key(dependency));

        Ok(Self {
            lib_crate: lib_path.is_file().then(|| lib_name.replace('-', "_")),
            has_adapter: has("laravel-vercel"),
            has_tokio: has("tokio"),
            has_axum: has("axum"),
        })
    }
}

/// The generated `src/bin/vercel.rs`.
pub fn entrypoint_source(info: &ManifestInfo) -> String {
    let router = match &info.lib_crate {
        Some(lib) => format!(
            "    // TODO: return your application's router here, for example:\n\
             \x20   //     let app = {lib}::app();\n\
             \x20   let app = Router::new().route(\"/\", get(|| async {{ \"Hello from Laravel Rust on Vercel!\" }}));\n"
        ),
        None => "    // TODO: replace with your application's router.\n\
                 \x20   let app = Router::new().route(\"/\", get(|| async { \"Hello from Laravel Rust on Vercel!\" }));\n"
            .to_owned(),
    };
    format!(
        "//! Vercel entrypoint, packaged by `cargo laravel-vercel build`.\n\
         //!\n\
         //! Run it locally with `cargo run --bin vercel` (listens on 127.0.0.1:3000).\n\
         \n\
         use axum::{{Router, routing::get}};\n\
         \n\
         #[tokio::main]\n\
         async fn main() -> Result<(), laravel_vercel::Error> {{\n\
         {router}\
         \n\
         \x20   laravel_vercel::run(app).await\n\
         }}\n"
    )
}

/// The setup instructions printed after scaffolding.
pub fn instructions(info: &ManifestInfo) -> String {
    let mut dependencies = Vec::new();
    if !info.has_adapter {
        dependencies.push(format!(
            "laravel-vercel = \"{}\"",
            env!("CARGO_PKG_VERSION")
        ));
    }
    if !info.has_axum {
        dependencies.push("axum = \"0.8\"".to_owned());
    }
    if !info.has_tokio {
        dependencies.push(
            "tokio = { version = \"1\", features = [\"macros\", \"rt-multi-thread\"] }".to_owned(),
        );
    }
    let dependencies = if dependencies.is_empty() {
        String::from("# (all required dependencies are already present)\n")
    } else {
        format!("[dependencies]\n{}\n", dependencies.join("\n"))
    };

    format!(
        r#"
1. Add to Cargo.toml:

{dependencies}
# Optional: cron jobs and function settings (or use vercel-rust.toml)
[package.metadata.vercel]
crons = [{{ path = "/cron/cleanup", schedule = "0 3 * * *" }}]

[package.metadata.vercel.function]
max-duration = 30

# Optional: smaller, faster binaries
[profile.release]
codegen-units = 1
lto = "fat"
strip = true

2. Configure the Vercel project (Settings -> Build & Deployment), or commit
   the same values as vercel.json:

   Framework Preset:  Other
   Install Command:   curl https://sh.rustup.rs -sSf | sh -s -- -y --profile minimal && . "$HOME/.cargo/env" && cargo install cargo-laravel-vercel --locked
   Build Command:     . "$HOME/.cargo/env" && cargo laravel-vercel build
   Output Directory:  (leave empty; .vercel/output is detected automatically)

3. Set CRON_SECRET in the project's environment variables if you use crons,
   and protect those routes with `laravel_vercel::verify_cron_secret`.

4. Build locally with `cargo laravel-vercel build` (add `--zigbuild` on macOS or
   Windows) and deploy with `vercel deploy --prebuilt`, or push to deploy.
"#
    )
}

/// Run `cargo laravel-vercel init`.
pub fn run(args: &InitArgs) -> Result<()> {
    let manifest_path = std::path::absolute(&args.manifest_path)?;
    let manifest = fs::read_to_string(&manifest_path).with_context(|| {
        format!(
            "could not read {}; run this command from your project root or pass --manifest-path",
            manifest_path.display()
        )
    })?;
    let root = manifest_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let info = ManifestInfo::read(&root, &manifest)?;

    let entrypoint = write_entrypoint(&root, &info, args.force)?;
    status("Created", &entrypoint.display().to_string());
    println!("{}", instructions(&info));
    Ok(())
}

/// Write the entrypoint into `root`, refusing to overwrite unless `force`.
pub fn write_entrypoint(root: &Path, info: &ManifestInfo, force: bool) -> Result<PathBuf> {
    let path = root.join(ENTRYPOINT);
    if path.exists() && !force {
        bail!(
            "{} already exists; pass --force to overwrite it",
            path.display()
        );
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(&path, entrypoint_source(info))
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
        [package]
        name = "my-app"
        version = "0.1.0"

        [dependencies]
        axum = "0.8"
    "#;

    #[test]
    fn reads_manifest_info() {
        let dir = tempfile::tempdir().unwrap();
        let info = ManifestInfo::read(dir.path(), MANIFEST).unwrap();
        assert_eq!(info.lib_crate, None);
        assert!(info.has_axum && !info.has_tokio && !info.has_adapter);

        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/lib.rs"), "").unwrap();
        let info = ManifestInfo::read(dir.path(), MANIFEST).unwrap();
        assert_eq!(info.lib_crate.as_deref(), Some("my_app"));
    }

    #[test]
    fn rejects_virtual_manifests() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ManifestInfo::read(dir.path(), "[workspace]\nmembers = []").is_err());
    }

    #[test]
    fn writes_entrypoint_once_unless_forced() {
        let dir = tempfile::tempdir().unwrap();
        let info = ManifestInfo {
            lib_crate: Some("my_app".into()),
            ..Default::default()
        };
        let path = write_entrypoint(dir.path(), &info, false).unwrap();
        let source = fs::read_to_string(&path).unwrap();
        assert!(source.contains("laravel_vercel::run(app).await"));
        assert!(source.contains("my_app::app()"));
        assert!(write_entrypoint(dir.path(), &info, false).is_err());
        assert!(write_entrypoint(dir.path(), &info, true).is_ok());
    }

    #[test]
    fn instructions_only_list_missing_dependencies() {
        let text = instructions(&ManifestInfo {
            has_axum: true,
            ..Default::default()
        });
        assert!(text.contains("laravel-vercel = "));
        assert!(text.contains("tokio = "));
        assert!(!text.contains("axum = \"0.8\""));
        assert!(text.contains("cargo laravel-vercel build"));
    }
}
