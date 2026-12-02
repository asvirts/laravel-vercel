//! End-to-end runs of the `cargo-laravel-vercel` binary against a tiny
//! throwaway crate. The build targets the host so no cross toolchain is
//! needed.
#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn bin() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-laravel-vercel"));
    command.env("NO_COLOR", "1");
    command
}

fn host_triple() -> String {
    let output = Command::new("rustc").arg("-vV").output().unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap()
        .to_owned()
}

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A dependency-free crate with two binaries, cron metadata and a public dir.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        r#"
[package]
name = "fixture-app"
version = "0.1.0"
edition = "2024"

[workspace]

[[bin]]
name = "vercel"
path = "src/bin/vercel.rs"

[[bin]]
name = "other"
path = "src/bin/other.rs"

[package.metadata.vercel]
crons = [{ path = "/cron/tick", schedule = "*/5 * * * *" }]
"#,
    );
    write(
        root,
        "src/bin/vercel.rs",
        "fn main() { println!(\"vercel\"); }\n",
    );
    write(
        root,
        "src/bin/other.rs",
        "fn main() { println!(\"other\"); }\n",
    );
    write(root, "public/robots.txt", "User-agent: *\n");
    write(root, "vercel-rust.toml", "[function]\nmax-duration = 15\n");
    dir
}

#[test]
fn build_produces_a_deployable_output_directory() {
    let project = fixture();
    let target = host_triple();
    let target_dir = project.path().join("target");

    let output = bin()
        .args([
            "laravel-vercel",
            "build",
            "--skip-frontend",
            "--target",
            &target,
        ])
        .current_dir(project.path())
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .unwrap();
    assert_success(&output);

    let out = project.path().join(".vercel/output");
    assert_eq!(
        fs::read_to_string(out.join("static/robots.txt")).unwrap(),
        "User-agent: *\n"
    );

    // The deployed binary is the `vercel` bin, not `other`.
    let bootstrap = out.join("functions/index.func/bootstrap");
    let run = Command::new(&bootstrap).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "vercel\n");

    let config: Value =
        serde_json::from_str(&fs::read_to_string(out.join("config.json")).unwrap()).unwrap();
    assert_eq!(
        config,
        json!({
            "version": 3,
            "routes": [
                { "handle": "filesystem" },
                { "src": "/(.*)", "dest": "/index" }
            ],
            "crons": [{ "path": "/cron/tick", "schedule": "*/5 * * * *" }]
        })
    );

    let vc_config: Value = serde_json::from_str(
        &fs::read_to_string(out.join("functions/index.func/.vc-config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(vc_config["handler"], "bootstrap");
    assert_eq!(vc_config["runtime"], "executable");
    assert_eq!(vc_config["maxDuration"], 15);
}

#[test]
fn build_honours_bin_flag_and_reports_bad_names() {
    let project = fixture();
    let target = host_triple();
    let target_dir = project.path().join("target");

    let output = bin()
        .args([
            "build",
            "--skip-frontend",
            "--bin",
            "other",
            "--target",
            &target,
        ])
        .current_dir(project.path())
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .unwrap();
    assert_success(&output);
    let bootstrap = project
        .path()
        .join(".vercel/output/functions/index.func/bootstrap");
    let run = Command::new(&bootstrap).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "other\n");

    let output = bin()
        .args([
            "build",
            "--skip-frontend",
            "--bin",
            "nope",
            "--target",
            &target,
        ])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no binary named `nope`"));
}

#[test]
fn build_rejects_unsupported_architectures() {
    let project = fixture();
    let output = bin()
        .args([
            "build",
            "--skip-frontend",
            "--target",
            "i686-unknown-linux-gnu",
        ])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot run on Vercel"));
}

#[test]
fn init_scaffolds_an_entrypoint() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "Cargo.toml",
        "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );

    let output = bin()
        .args(["laravel-vercel", "init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_success(&output);
    let entrypoint = fs::read_to_string(dir.path().join("src/bin/vercel.rs")).unwrap();
    assert!(entrypoint.contains("laravel_vercel::run(app).await"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("laravel-vercel = "), "{stdout}");
    assert!(stdout.contains("cargo laravel-vercel build"), "{stdout}");

    // A second run refuses to overwrite.
    let output = bin()
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--force"));
}
