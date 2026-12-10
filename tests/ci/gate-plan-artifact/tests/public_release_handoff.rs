#![cfg(unix)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};

#[test]
fn fresh_public_handoff_observes_every_asset_before_the_local_writer() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let public = root.join("public");
    let dist = root.join("dist");
    let runner = root.join("runner");
    let tools = root.join("tools");
    let mock = root.join("mock");
    for directory in [&public, &dist.join("Formula"), &runner, &tools, &mock] {
        fs::create_dir_all(directory).unwrap();
    }
    let tag = "v1.2.3";
    let commit = "a".repeat(40);
    let targets = [
        "linux-x64",
        "linux-arm64",
        "macos-x64",
        "macos-arm64",
        "windows-x64",
    ];
    let mut assets = vec![
        "release-manifest.json".to_owned(),
        "SHA256SUMS".into(),
        "ai-cockpit.rb".into(),
    ];
    for target in targets {
        let extension = if target == "windows-x64" {
            "zip"
        } else {
            "tar.gz"
        };
        assets.push(format!("{target}.{extension}"));
        assets.push(format!("{target}.spdx.json"));
    }
    let manifest = serde_json::to_vec(&json!({"tag":tag,"commit":commit})).unwrap();
    for asset in &assets {
        let bytes = if asset == "release-manifest.json" {
            manifest.as_slice()
        } else {
            asset.as_bytes()
        };
        fs::write(public.join(asset), bytes).unwrap();
        let candidate = if asset == "ai-cockpit.rb" {
            dist.join("Formula").join(asset)
        } else {
            dist.join(asset)
        };
        fs::write(candidate, bytes).unwrap();
    }
    let observation = json!({
        "id":17, "tag_name":tag, "draft":false, "prerelease":false,
        "assets": assets.iter().map(|asset| json!({
            "name": asset,
            "browser_download_url": format!("https://github.com/fixture/project/releases/download/{tag}/{asset}")
        })).collect::<Vec<_>>()
    });
    fs::write(
        root.join("provider.json"),
        serde_json::to_vec(&observation).unwrap(),
    )
    .unwrap();
    fs::write(root.join("expected-assets"), assets.join("\n")).unwrap();

    let source = root.join("transport.rs");
    fs::write(
        &source,
        include_str!("fixtures/public_handoff_transport.rs"),
    )
    .unwrap();
    let executable = tools.join("cockpit-release");
    assert!(
        Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2024", "-Dwarnings"])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .unwrap()
            .success()
    );
    for name in ["gh", "curl", "git", "date"] {
        fs::copy(&executable, mock.join(name)).unwrap();
    }
    let digest = hex::encode(Sha256::digest(fs::read(&executable).unwrap()));
    fs::write(
        tools.join("cockpit-release.sha256"),
        format!("{digest}  cockpit-release\n"),
    )
    .unwrap();
    let invoke = |operation: &str, mode: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper"))
            .env("PATH", &mock)
            .env("GITHUB_WORKSPACE", &root)
            .env("GITHUB_REPOSITORY", "fixture/project")
            .env("GITHUB_SHA", &commit)
            .env("GITHUB_RUN_ID", "31")
            .env("RUNNER_TEMP", &runner)
            .env("PLAN_MODE", mode)
            .env("RELEASE_TAG", tag)
            .env("TAG", tag)
            .env("FIXTURE_COMMIT", &commit)
            .arg(operation)
            .output()
            .unwrap()
    };
    let handoff = dist.join("homebrew-handoff.json");
    let log = root.join("transport.log");
    for mode in ["normal_release", "source_only_release"] {
        let good = invoke("write-public-handoff", mode);
        assert!(good.status.success(), "{good:?}");
        let events = fs::read_to_string(&log).unwrap();
        assert_eq!(events.lines().filter(|line| *line == "gh").count(), 1);
        assert_eq!(
            events
                .lines()
                .filter(|line| line.starts_with("download "))
                .count(),
            assets.len()
        );
        assert!(events.ends_with("verified\nhandoff\n"), "{events}");
        assert!(handoff.is_file());
        fs::remove_file(&handoff).unwrap();
        fs::remove_file(&log).unwrap();
    }
    fs::write(public.join("windows-x64.zip"), b"different asset").unwrap();
    let bad = invoke("write-public-handoff", "normal_release");
    assert!(!bad.status.success(), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("public Release validation failed"),
        "{bad:?}"
    );
    assert!(!handoff.exists());
    assert_eq!(
        fs::read(dist.join("windows-x64.zip")).unwrap(),
        b"windows-x64.zip"
    );
    assert!(!fs::read_to_string(&log).unwrap().contains("handoff"));
    fs::write(public.join("windows-x64.zip"), b"windows-x64.zip").unwrap();
    fs::write(
        public.join("SHA256SUMS"),
        b"valid public but not the accepted candidate bytes",
    )
    .unwrap();
    let drift = invoke("write-public-handoff", "source_only_release");
    assert!(!drift.status.success(), "{drift:?}");
    assert!(
        String::from_utf8_lossy(&drift.stderr)
            .contains("differs from the independently staged candidate"),
        "{drift:?}"
    );
    assert!(!handoff.exists());
    assert_eq!(fs::read(dist.join("SHA256SUMS")).unwrap(), b"SHA256SUMS");

    fs::write(public.join("SHA256SUMS"), b"SHA256SUMS").unwrap();
    let recovered = invoke("recover-public-handoff", "post_release_acceptance");
    assert!(recovered.status.success(), "{recovered:?}");
    let state: Value =
        serde_json::from_slice(&fs::read(dist.join("provider-release-state.json")).unwrap())
            .unwrap();
    assert_eq!(state["providerReleaseId"], 17);
    assert!(!handoff.exists());
}
