//! `.vercel/output` generation in a temporary project directory.

use std::fs;
use std::path::{Path, PathBuf};

use cargo_laravel_vercel::output::{OutputPlan, write_output};
use cargo_laravel_vercel::settings::{Cron, FunctionSettings, Settings};
use serde_json::{Value, json};

struct Fixture {
    dir: tempfile::TempDir,
    binary: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "public/favicon.ico", "icon");
        write(root, "public/css/app.css", "body {}");
        write(
            root,
            "public/build/manifest.json",
            r#"{"resources/js/app.js":{}}"#,
        );
        write(root, "public/build/assets/app-1a2b3c.js", "console.log(1)");
        write(root, "public/hot", "http://localhost:5173");
        write(root, "public/.DS_Store", "junk");
        write(root, "resources/views/welcome.html", "<h1>hi</h1>");
        write(root, "config/app.toml", "name = 'app'");
        write(root, "target/fake-binary", "#!/bin/sh\necho hi\n");
        Self {
            binary: root.join("target/fake-binary"),
            dir,
        }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn output(&self) -> PathBuf {
        self.root().join(".vercel/output")
    }

    fn build(&self, settings: &Settings) -> cargo_laravel_vercel::output::OutputSummary {
        write_output(&OutputPlan {
            project_root: self.root(),
            binary: &self.binary,
            public_dir: Path::new("public"),
            architecture: "x86_64",
            settings,
        })
        .unwrap()
    }
}

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn settings_with_crons() -> Settings {
    Settings {
        crons: vec![
            Cron {
                path: "/cron/cleanup".into(),
                schedule: "0 3 * * *".into(),
            },
            Cron {
                path: "/cron/report".into(),
                schedule: "*/15 * * * *".into(),
            },
        ],
        function: FunctionSettings {
            max_duration: Some(30),
            memory: Some(1024),
            regions: Some(vec!["iad1".into()]),
            include: Some(vec!["resources/views".into(), "config/app.toml".into()]),
        },
    }
}

#[test]
fn writes_build_output_api_v3_layout() {
    let fixture = Fixture::new();
    let summary = fixture.build(&Settings::default());
    let output = fixture.output();

    assert_eq!(summary.output_dir, output);
    assert!(summary.public_dir_found);
    assert_eq!(summary.static_files, 4);

    // Static assets, minus the Vite dev-server marker and OS junk.
    assert_eq!(
        fs::read_to_string(output.join("static/css/app.css")).unwrap(),
        "body {}"
    );
    assert!(output.join("static/favicon.ico").is_file());
    assert!(output.join("static/build/manifest.json").is_file());
    assert!(output.join("static/build/assets/app-1a2b3c.js").is_file());
    assert!(!output.join("static/hot").exists());
    assert!(!output.join("static/.DS_Store").exists());

    // The function bundle.
    let function = output.join("functions/index.func");
    assert_eq!(
        fs::read(function.join("bootstrap")).unwrap(),
        fs::read(&fixture.binary).unwrap()
    );
    // The Vite manifest is bundled so server-side code can read it.
    assert!(function.join("public/build/manifest.json").is_file());
    assert_eq!(summary.function_files, 1);
}

#[cfg(unix)]
#[test]
fn bootstrap_is_executable() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    fixture.build(&Settings::default());
    let mode = fs::metadata(fixture.output().join("functions/index.func/bootstrap"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[test]
fn writes_config_json() {
    let fixture = Fixture::new();
    fixture.build(&Settings::default());

    assert_eq!(
        read_json(&fixture.output().join("config.json")),
        json!({
            "version": 3,
            "routes": [
                { "handle": "filesystem" },
                { "src": "/(.*)", "dest": "/index" }
            ]
        })
    );
}

#[test]
fn writes_crons_into_config_json() {
    let fixture = Fixture::new();
    fixture.build(&settings_with_crons());

    let config = read_json(&fixture.output().join("config.json"));
    assert_eq!(config["version"], 3);
    assert_eq!(
        config["crons"],
        json!([
            { "path": "/cron/cleanup", "schedule": "0 3 * * *" },
            { "path": "/cron/report", "schedule": "*/15 * * * *" }
        ])
    );
    assert_eq!(config["routes"][0], json!({ "handle": "filesystem" }));
    assert_eq!(
        config["routes"][1],
        json!({ "src": "/(.*)", "dest": "/index" })
    );
}

#[test]
fn writes_vc_config_json() {
    let fixture = Fixture::new();
    fixture.build(&Settings::default());

    assert_eq!(
        read_json(
            &fixture
                .output()
                .join("functions/index.func/.vc-config.json")
        ),
        json!({
            "runtime": "executable",
            "handler": "bootstrap",
            "architecture": "x86_64",
            "runtimeLanguage": "rust",
            "supportsResponseStreaming": true,
            "supportsWrapper": false
        })
    );
}

#[test]
fn applies_function_settings() {
    let fixture = Fixture::new();
    let summary = fixture.build(&settings_with_crons());
    let function = fixture.output().join("functions/index.func");

    let config = read_json(&function.join(".vc-config.json"));
    assert_eq!(config["maxDuration"], 30);
    assert_eq!(config["memory"], 1024);
    assert_eq!(config["regions"], json!(["iad1"]));
    assert_eq!(config["handler"], "bootstrap");

    assert_eq!(
        fs::read_to_string(function.join("resources/views/welcome.html")).unwrap(),
        "<h1>hi</h1>"
    );
    assert!(function.join("config/app.toml").is_file());
    // Two included files plus the Vite manifest.
    assert_eq!(summary.function_files, 3);
}

#[test]
fn cleans_previous_output() {
    let fixture = Fixture::new();
    write(fixture.root(), ".vercel/output/static/stale.txt", "old");
    write(
        fixture.root(),
        ".vercel/output/functions/old.func/bootstrap",
        "old",
    );
    write(fixture.root(), ".vercel/project.json", "{}");

    fixture.build(&Settings::default());

    assert!(!fixture.output().join("static/stale.txt").exists());
    assert!(!fixture.output().join("functions/old.func").exists());
    // Only `.vercel/output` is cleaned; Vercel's project link survives.
    assert!(fixture.root().join(".vercel/project.json").is_file());
}

#[test]
fn tolerates_missing_public_dir() {
    let fixture = Fixture::new();
    fs::remove_dir_all(fixture.root().join("public")).unwrap();

    let summary = fixture.build(&Settings::default());

    assert!(!summary.public_dir_found);
    assert_eq!(summary.static_files, 0);
    assert!(fixture.output().join("static").is_dir());
    assert!(fixture.output().join("config.json").is_file());
}

#[test]
fn fails_on_missing_include() {
    let fixture = Fixture::new();
    let settings = Settings {
        function: FunctionSettings {
            include: Some(vec!["does/not/exist".into()]),
            ..Default::default()
        },
        ..Default::default()
    };
    let error = write_output(&OutputPlan {
        project_root: fixture.root(),
        binary: &fixture.binary,
        public_dir: Path::new("public"),
        architecture: "arm64",
        settings: &settings,
    })
    .unwrap_err();
    assert!(format!("{error:#}").contains("does/not/exist"), "{error:#}");
}
