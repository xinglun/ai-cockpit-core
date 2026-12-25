use super::passed;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

pub struct Fixture {
    pub directory: TempDir,
    pub runner_variable: String,
}

impl Fixture {
    pub fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }

    pub fn new() -> Self {
        let root = Self::root();
        let directory = tempfile::tempdir().unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let info = Command::new(&rustc).arg("-vV").output().unwrap();
        passed(&info);
        let version = String::from_utf8(info.stdout).unwrap();
        let host = version
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .unwrap();
        let build = Command::new(rustc)
            .arg(root.join("crates/cockpit-cli/tests/common/coverage/cargo_probe.rs"))
            .arg("-o")
            .arg(directory.path().join("cargo-probe"))
            .output()
            .unwrap();
        passed(&build);
        Self {
            directory,
            runner_variable: format!(
                "CARGO_TARGET_{}_RUNNER",
                host.replace('-', "_").to_uppercase()
            ),
        }
    }
}
pub fn metadata() -> Value {
    json!({"packages":[
        {"name":"package-b","source":null,"version":"1.0.0","targets":[{"name":"package_b","kind":["lib"],"test":true}]},
        {"name":"external","source":"registry+example","version":"1.0.0"},
        {"name":"package-a","source":null,"version":"1.0.0","targets":[{"name":"package_a","kind":["lib"],"test":true}]}
    ]})
}

pub fn grouped(dir: &Path) -> Value {
    let manifest = dir.join("Cargo.toml");
    fs::write(&manifest, "[package]\nname = \"package-a\"\nversion = \"1.0.0\"\n[[test]]\nname = \"integration\"\ntest = false\nbench = true\n[[test]]\nname = \"disabled\"\ntest = false\nbench = false\n[[bench]]\nname = \"performance\"\ntest = false\n").unwrap();
    let mut metadata = metadata();
    let package = &mut metadata["packages"][2];
    package["manifest_path"] = json!(manifest);
    package["targets"] = json!(
        [
            ("library", "lib"),
            ("app", "bin"),
            ("integration", "test"),
            ("sample", "example"),
            ("performance", "bench"),
            ("disabled", "test"),
            ("build-script-build", "custom-build")
        ]
        .map(|(name, kind)| json!({"name":name,"kind":[kind],"test":false}))
    );
    metadata
}

pub fn native_test_invocation(row: &str) -> (&str, Vec<&str>) {
    let args: Vec<_> = row.split('\t').collect();
    let [
        "test",
        "--locked",
        "--offline",
        "-p",
        package,
        "--target",
        target,
        rest @ ..,
    ] = args.as_slice()
    else {
        panic!("expected a locked offline native Cargo test: {row}");
    };
    assert!(!target.is_empty(), "missing native Cargo test target");
    let boundary = rest
        .iter()
        .position(|arg| *arg == "--")
        .expect("libtest argument boundary");
    (package, rest[..boundary].to_vec())
}
