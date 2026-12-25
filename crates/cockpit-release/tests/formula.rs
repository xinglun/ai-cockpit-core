use cockpit_release::{
    formula::{FormulaSource, render_formula},
    manifest::ReleaseManifest,
};

fn manifest() -> ReleaseManifest {
    let targets = [
        ("aarch64-apple-darwin", "macos", "arm64", "tar.gz"),
        ("aarch64-unknown-linux-gnu", "linux", "arm64", "tar.gz"),
        ("x86_64-pc-windows-msvc", "windows", "x86_64", "zip"),
        ("x86_64-unknown-linux-gnu", "linux", "x86_64", "tar.gz"),
    ];
    let artifacts = targets
        .into_iter()
        .map(|(target, os, architecture, extension)| {
            serde_json::json!({
                "target": target,
                "os": os,
                "architecture": architecture,
                "runnerImage": match target {
                    "aarch64-apple-darwin" => "macos-15",
                    "aarch64-unknown-linux-gnu" => "ubuntu-24.04-arm",
                    "x86_64-pc-windows-msvc" => "windows-2025",
                    "x86_64-unknown-linux-gnu" => "ubuntu-24.04",
                    _ => unreachable!(),
                },
                "archive": {"filename": format!("ai-cockpit-v0.1.0-{target}.{extension}"), "bytes": 3, "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                "sbom": {"filename": format!("ai-cockpit-v0.1.0-{target}.spdx.json"), "bytes": 3, "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"},
                "provenanceSubject": format!("ai-cockpit-v0.1.0-{target}.{extension}"),
            })
        })
        .collect::<Vec<_>>();
    ReleaseManifest::parse_str(
        &serde_json::json!({
            "schemaVersion": 1,
            "product": "ai-cockpit",
            "package": "cockpit-cli",
            "version": "0.1.0",
            "tag": "v0.1.0",
            "commit": "0000000000000000000000000000000000000000",
            "cargoLockSha256": "1111111111111111111111111111111111111111111111111111111111111111",
            "artifacts": artifacts,
        })
        .to_string(),
    )
    .unwrap()
}

#[test]
fn production_formula_is_stable_and_contains_only_the_macos_arm_variant() {
    let manifest = manifest();
    let first = render_formula(
        &manifest,
        FormulaSource::Production {
            release_origin:
                "https://github.com/synthetic-example/fixture-release/releases/download/".into(),
        },
    )
    .unwrap();
    let second = render_formula(
        &manifest,
        FormulaSource::Production {
            release_origin:
                "https://github.com/synthetic-example/fixture-release/releases/download/".into(),
        },
    )
    .unwrap();
    assert_eq!(first, second);
    assert!(first.contains(r#"homepage "https://github.com/synthetic-example/fixture-release""#));
    assert!(first.contains("https://github.com/synthetic-example/fixture-release/releases/download/v0.1.0/ai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz"));
    assert!(first.contains("on_arm"));
    assert!(!first.contains("on_intel"));
    assert!(!first.contains("x86_64-apple-darwin"));
    assert!(first.contains("version \"0.1.0\""));
    assert!(
        first.contains(
            "sha256 \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\""
        )
    );
    assert!(first.contains("bin.install \"ai-cockpit\""));
}

#[test]
fn schema_two_formula_binds_each_macos_architecture_to_its_own_archive_and_digest() {
    let mut manifest = manifest();
    manifest.schema_version = 2;
    let mut intel = manifest.artifacts[0].clone();
    intel.target = "x86_64-apple-darwin".into();
    intel.architecture = "x86_64".into();
    intel.runner_image = "macos-15-intel".into();
    intel.archive.filename = "ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz".into();
    intel.archive.sha256 = "c".repeat(64);
    intel.sbom.filename = "ai-cockpit-v0.1.0-x86_64-apple-darwin.spdx.json".into();
    intel.provenance_subject = intel.archive.filename.clone();
    manifest.artifacts.insert(2, intel);
    let base = "https://github.com/synthetic-example/fixture-release/releases/download/";
    let formula = render_formula(
        &manifest,
        FormulaSource::Production {
            release_origin: base.into(),
        },
    )
    .unwrap();
    for (arch, target, hash) in [
        ("arm", "aarch64-apple-darwin", "a"),
        ("intel", "x86_64-apple-darwin", "c"),
    ] {
        assert!(formula.contains(&format!(
            "on_{arch} do\n      url \"{base}v0.1.0/ai-cockpit-v0.1.0-{target}.tar.gz\"\n      sha256 \"{}\"\n    end",
            hash.repeat(64),
        )));
    }
    assert!(formula.contains("supports macOS only"));
    assert!(!formula.contains("unknown-linux-gnu"));
}

#[test]
fn production_formula_rejects_non_https_origin() {
    let error = render_formula(
        &manifest(),
        FormulaSource::Production {
            release_origin:
                "http://github.com/synthetic-example/fixture-release/releases/download/".into(),
        },
    )
    .expect_err("production formula must require HTTPS");
    assert!(error.to_string().contains("HTTPS"));
}

#[test]
fn fixture_formula_requires_loopback_and_is_marked_test_only() {
    let formula = render_formula(
        &manifest(),
        FormulaSource::Fixture {
            base_url: "http://127.0.0.1:43127/".into(),
        },
    )
    .unwrap();
    assert!(formula.contains("TEST-ONLY"));
    assert!(formula.contains("http://127.0.0.1:43127/"));

    let error = render_formula(
        &manifest(),
        FormulaSource::Fixture {
            base_url: "http://192.168.1.2:43127/".into(),
        },
    )
    .expect_err("fixture must stay loopback");
    assert!(error.to_string().contains("loopback"));
}
