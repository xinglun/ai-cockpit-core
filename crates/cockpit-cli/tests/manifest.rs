use std::{fs, io::Write, path::Path};

use cockpit_release::manifest::{ReleaseManifest, write_checksums};
use sha2::{Digest, Sha256};

const COMMIT: &str = "0000000000000000000000000000000000000000";
const LOCK_DIGEST: &str = "1111111111111111111111111111111111111111111111111111111111111111";

fn artifact(target: &str, os: &str, architecture: &str, archive: &str, sbom: &str) -> String {
    let runner = match target {
        "aarch64-apple-darwin" => "macos-15",
        "aarch64-unknown-linux-gnu" => "ubuntu-24.04-arm",
        "x86_64-pc-windows-msvc" => "windows-2025",
        "x86_64-unknown-linux-gnu" => "ubuntu-24.04",
        _ => unreachable!(),
    };
    format!(
        r#"{{"target":"{target}","os":"{os}","architecture":"{architecture}","runnerImage":"{runner}","archive":{{"filename":"{archive}","bytes":3,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}},"sbom":{{"filename":"{sbom}","bytes":3,"sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}},"provenanceSubject":"{archive}"}}"#
    )
}

fn valid_json() -> String {
    let artifacts = [
        artifact(
            "aarch64-apple-darwin",
            "macos",
            "arm64",
            "ai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz",
            "ai-cockpit-v0.1.0-aarch64-apple-darwin.spdx.json",
        ),
        artifact(
            "aarch64-unknown-linux-gnu",
            "linux",
            "arm64",
            "ai-cockpit-v0.1.0-aarch64-unknown-linux-gnu.tar.gz",
            "ai-cockpit-v0.1.0-aarch64-unknown-linux-gnu.spdx.json",
        ),
        artifact(
            "x86_64-pc-windows-msvc",
            "windows",
            "x86_64",
            "ai-cockpit-v0.1.0-x86_64-pc-windows-msvc.zip",
            "ai-cockpit-v0.1.0-x86_64-pc-windows-msvc.spdx.json",
        ),
        artifact(
            "x86_64-unknown-linux-gnu",
            "linux",
            "x86_64",
            "ai-cockpit-v0.1.0-x86_64-unknown-linux-gnu.tar.gz",
            "ai-cockpit-v0.1.0-x86_64-unknown-linux-gnu.spdx.json",
        ),
    ]
    .join(",");
    format!(
        r#"{{"schemaVersion":1,"product":"ai-cockpit","package":"cockpit-cli","version":"0.1.0","tag":"v0.1.0","commit":"{COMMIT}","cargoLockSha256":"{LOCK_DIGEST}","artifacts":[{artifacts}]}}"#
    )
}

#[test]
fn valid_manifest_has_four_sorted_targets_and_stable_bytes() {
    let json = valid_json();
    let manifest = ReleaseManifest::parse_str(&json).expect("valid manifest");
    assert_eq!(manifest.artifacts().len(), 4);
    assert_eq!(
        manifest.canonical_bytes().unwrap(),
        manifest.canonical_bytes().unwrap()
    );
    assert!(manifest.canonical_bytes().unwrap().ends_with(b"\n"));
}

#[test]
fn unknown_top_level_field_is_rejected() {
    let json = valid_json().replace("\"artifacts\"", "\"futurePolicy\":true,\"artifacts\"");
    let error = ReleaseManifest::parse_str(&json).expect_err("unknown field must fail");
    assert!(error.to_string().contains("unknown"));
}

#[test]
fn unknown_nested_field_is_rejected() {
    let json = valid_json().replace(
        "\"target\":\"aarch64",
        "\"extra\":true,\"target\":\"aarch64",
    );
    let error = ReleaseManifest::parse_str(&json).expect_err("unknown nested field must fail");
    assert!(error.to_string().contains("unknown"));
}

#[test]
fn duplicate_target_is_rejected() {
    let json = valid_json().replace(
        "\"target\":\"x86_64-pc-windows-msvc\"",
        "\"target\":\"aarch64-apple-darwin\"",
    );
    let error = ReleaseManifest::parse_str(&json).expect_err("duplicate target must fail");
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn malformed_digest_is_rejected() {
    let json = valid_json().replace(
        LOCK_DIGEST,
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    );
    let error = ReleaseManifest::parse_str(&json).expect_err("uppercase digest must fail");
    assert!(error.to_string().contains("digest"));
}

#[test]
fn missing_target_is_rejected() {
    let mut value: serde_json::Value = serde_json::from_str(&valid_json()).unwrap();
    value["artifacts"].as_array_mut().unwrap().pop();
    let json = serde_json::to_string(&value).unwrap();
    let error = ReleaseManifest::parse_str(&json).expect_err("wrong cardinality must fail");
    assert!(error.to_string().contains("target") || error.to_string().contains("artifact"));
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn staged_manifest(dist: &Path) -> String {
    let targets = [
        (
            "aarch64-apple-darwin",
            "macos",
            "arm64",
            "ai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz",
            "ai-cockpit-v0.1.0-aarch64-apple-darwin.spdx.json",
        ),
        (
            "aarch64-unknown-linux-gnu",
            "linux",
            "arm64",
            "ai-cockpit-v0.1.0-aarch64-unknown-linux-gnu.tar.gz",
            "ai-cockpit-v0.1.0-aarch64-unknown-linux-gnu.spdx.json",
        ),
        (
            "x86_64-pc-windows-msvc",
            "windows",
            "x86_64",
            "ai-cockpit-v0.1.0-x86_64-pc-windows-msvc.zip",
            "ai-cockpit-v0.1.0-x86_64-pc-windows-msvc.spdx.json",
        ),
        (
            "x86_64-unknown-linux-gnu",
            "linux",
            "x86_64",
            "ai-cockpit-v0.1.0-x86_64-unknown-linux-gnu.tar.gz",
            "ai-cockpit-v0.1.0-x86_64-unknown-linux-gnu.spdx.json",
        ),
    ];
    let mut artifacts = Vec::new();
    let mut checksums = Vec::new();
    for (target, os, architecture, archive, sbom) in targets {
        let archive_bytes = b"archive";
        let sbom_bytes = b"sbom";
        fs::write(dist.join(archive), archive_bytes).unwrap();
        fs::write(dist.join(sbom), sbom_bytes).unwrap();
        artifacts.push(serde_json::json!({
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
            "archive": {"filename": archive, "bytes": archive_bytes.len(), "sha256": digest(archive_bytes)},
            "sbom": {"filename": sbom, "bytes": sbom_bytes.len(), "sha256": digest(sbom_bytes)},
            "provenanceSubject": archive,
        }));
        checksums.push((archive, digest(archive_bytes)));
        checksums.push((sbom, digest(sbom_bytes)));
    }
    let json = serde_json::json!({
        "schemaVersion": 1,
        "product": "ai-cockpit",
        "package": "cockpit-cli",
        "version": "0.1.0",
        "tag": "v0.1.0",
        "commit": COMMIT,
        "cargoLockSha256": LOCK_DIGEST,
        "artifacts": artifacts,
    })
    .to_string();
    let manifest = ReleaseManifest::parse_str(&json).unwrap();
    let manifest_bytes = manifest.canonical_bytes().unwrap();
    fs::write(dist.join("release-manifest.json"), &manifest_bytes).unwrap();
    fs::create_dir_all(dist.join("Formula")).unwrap();
    let formula_bytes = b"class AiCockpit\nend\n";
    fs::write(dist.join("Formula/ai-cockpit.rb"), formula_bytes).unwrap();
    checksums.push(("release-manifest.json", digest(&manifest_bytes)));
    checksums.push(("ai-cockpit.rb", digest(formula_bytes)));
    checksums.sort_unstable_by(|left, right| left.0.cmp(right.0));
    let checksum_text = checksums
        .iter()
        .map(|(filename, hash)| format!("{hash}  {filename}"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dist.join("SHA256SUMS"), format!("{checksum_text}\n")).unwrap();
    json
}

#[test]
fn staged_files_and_checksums_are_verified() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    let validated = manifest.validate_staged(dist.path()).unwrap();
    assert_eq!(validated.files.len(), 10);
}

#[test]
fn manifest_build_requires_intel_and_translates_dist_to_schema_two() {
    let dist = tempfile::tempdir().unwrap();
    let stage =
        || ReleaseManifest::from_staged_dist("0.1.0", "v0.1.0", COMMIT, LOCK_DIGEST, dist.path());
    assert!(stage().is_err(), "missing staged files must fail closed");

    let legacy = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    assert!(
        stage().is_err(),
        "historical assets cannot produce a new release"
    );
    let archive = "ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz";
    let sbom = "ai-cockpit-v0.1.0-x86_64-apple-darwin.spdx.json";
    fs::write(dist.path().join(archive), b"intel archive").unwrap();
    assert!(stage().is_err(), "Intel SBOM is required");
    fs::write(dist.path().join(sbom), b"intel sbom").unwrap();
    let manifest = stage().unwrap();
    assert_eq!(manifest.schema_version, 2);
    let [arm, linux_arm, intel, windows, linux] = manifest.artifacts() else {
        panic!("expected five sorted platform records");
    };
    assert_eq!(
        [arm, linux_arm, windows, linux],
        legacy.artifacts().iter().collect::<Vec<_>>().as_slice()
    );
    assert_eq!(intel.target, "x86_64-apple-darwin");
    assert_eq!(intel.os, "macos");
    assert_eq!(intel.architecture, "x86_64");
    assert_eq!(intel.runner_image, "macos-15-intel");
    assert_eq!(intel.archive.filename, archive);
    assert_eq!(intel.sbom.filename, sbom);
    assert_eq!(intel.provenance_subject, archive);
    assert_eq!(intel.archive.sha256, digest(b"intel archive"));
    assert_eq!(intel.sbom.sha256, digest(b"intel sbom"));
    let mut incomplete = manifest.clone();
    incomplete.artifacts.remove(2);
    assert!(incomplete.validate().is_err(), "schema 2 requires Intel");
    let mut wrong_runner = manifest.clone();
    wrong_runner.artifacts[2].runner_image = "macos-15".into();
    assert!(
        wrong_runner.validate().is_err(),
        "Intel requires its own runner"
    );
}

#[test]
fn checksum_extra_file_is_rejected() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(dist.path().join("SHA256SUMS"))
        .unwrap()
        .write_all(
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  unexpected.txt\n",
        )
        .unwrap();
    let error = manifest
        .validate_staged(dist.path())
        .expect_err("extra checksum entry must fail");
    assert!(error.to_string().contains("SHA256SUMS"));
}

#[test]
fn orphan_publishable_sbom_is_rejected_even_when_not_listed_in_checksums() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    fs::write(dist.path().join("ai-cockpit-build.spdx.json"), b"orphan").unwrap();
    let error = manifest
        .validate_staged(dist.path())
        .expect_err("orphan publishable SBOM must fail closed");
    assert!(error.to_string().contains("orphan"), "{error}");
}

#[test]
fn checksums_must_cover_the_public_manifest_and_formula_exactly_once() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    let checksum_path = dist.path().join("SHA256SUMS");
    let incomplete = fs::read_to_string(&checksum_path)
        .unwrap()
        .lines()
        .filter(|line| {
            !line.ends_with("  release-manifest.json") && !line.ends_with("  ai-cockpit.rb")
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(checksum_path, format!("{incomplete}\n")).unwrap();

    let error = manifest
        .validate_staged(dist.path())
        .expect_err("manifest and Formula missing from SHA256SUMS must fail closed");
    assert!(error.to_string().contains("SHA256SUMS"), "{error}");
}

#[test]
fn checksum_writer_covers_every_non_self_public_asset_once_in_stable_order() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    fs::remove_file(dist.path().join("SHA256SUMS")).unwrap();
    write_checksums(&manifest, dist.path()).unwrap();
    let lines = fs::read_to_string(dist.path().join("SHA256SUMS")).unwrap();
    let filenames = lines
        .lines()
        .map(|line| line.split_whitespace().nth(1).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(filenames.len(), 10);
    assert!(filenames.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(
        filenames
            .iter()
            .filter(|name| **name == "ai-cockpit.rb")
            .count(),
        1
    );
    assert_eq!(
        filenames
            .iter()
            .filter(|name| **name == "release-manifest.json")
            .count(),
        1
    );
    assert!(!filenames.contains(&"SHA256SUMS"));
    manifest.validate_staged(dist.path()).unwrap();
}

#[test]
fn missing_and_digest_mismatched_checksum_entries_are_rejected() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    let checksum_path = dist.path().join("SHA256SUMS");
    let mut lines = fs::read_to_string(&checksum_path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    lines.remove(0);
    fs::write(&checksum_path, format!("{}\n", lines.join("\n"))).unwrap();
    assert!(manifest.validate_staged(dist.path()).is_err());

    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    let checksum_path = dist.path().join("SHA256SUMS");
    let checksums = fs::read_to_string(&checksum_path).unwrap().replacen(
        &digest(b"class AiCockpit\nend\n"),
        "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        1,
    );
    fs::write(checksum_path, checksums).unwrap();
    assert!(manifest.validate_staged(dist.path()).is_err());
}

#[test]
fn checksum_order_and_duplicate_lines_are_rejected() {
    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    let checksum_path = dist.path().join("SHA256SUMS");
    let mut lines: Vec<_> = fs::read_to_string(&checksum_path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    lines.reverse();
    fs::write(&checksum_path, format!("{}\n", lines.join("\n"))).unwrap();
    let error = manifest
        .validate_staged(dist.path())
        .expect_err("unsorted checksum lines must fail");
    assert!(error.to_string().contains("sorted"));

    let dist = tempfile::tempdir().unwrap();
    let manifest = ReleaseManifest::parse_str(&staged_manifest(dist.path())).unwrap();
    let checksum_path = dist.path().join("SHA256SUMS");
    let first = fs::read_to_string(&checksum_path)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_string();
    fs::OpenOptions::new()
        .append(true)
        .open(&checksum_path)
        .unwrap()
        .write_all(format!("{first}\n").as_bytes())
        .unwrap();
    let error = manifest
        .validate_staged(dist.path())
        .expect_err("duplicate checksum lines must fail");
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn archive_and_sbom_must_have_distinct_filenames() {
    let mut value: serde_json::Value = serde_json::from_str(&valid_json()).unwrap();
    let archive_name = value["artifacts"][0]["archive"]["filename"].clone();
    value["artifacts"][0]["sbom"]["filename"] = archive_name;
    let error = ReleaseManifest::parse_str(&serde_json::to_string(&value).unwrap())
        .expect_err("archive and SBOM filename collision must fail");
    assert!(error.to_string().contains("filename"));
}

#[test]
fn runner_image_must_match_target() {
    let json = valid_json().replace(
        "runnerImage\":\"macos-15\"",
        "runnerImage\":\"wrong-image\"",
    );
    let error = ReleaseManifest::parse_str(&json).expect_err("runner image must be bound");
    assert!(error.to_string().contains("runner"));
}

#[test]
fn archive_filename_must_be_exact_target_template() {
    let json = valid_json().replace(
        "ai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz",
        "ai-cockpit-v0.1.0-aarch64-apple-darwin.extra.tar.gz",
    );
    let error = ReleaseManifest::parse_str(&json).expect_err("archive template must be exact");
    assert!(error.to_string().contains("archive filename"));
}

#[test]
fn sbom_filename_must_be_exact_target_template() {
    let json = valid_json().replace(
        "ai-cockpit-v0.1.0-aarch64-apple-darwin.spdx.json",
        "ai-cockpit-v0.1.0-aarch64-apple-darwin.extra.spdx.json",
    );
    let error = ReleaseManifest::parse_str(&json).expect_err("SBOM template must be exact");
    assert!(error.to_string().contains("SBOM filename"));
}

#[test]
fn version_must_be_canonical_semver() {
    let json = valid_json()
        .replace("v0.1.0", "v01.2.3")
        .replace("\"version\":\"0.1.0\"", "\"version\":\"01.2.3\"");
    let error = ReleaseManifest::parse_str(&json).expect_err("non-canonical semver must fail");
    assert!(error.to_string().contains("version"));
}

#[test]
fn validate_archive_list_matches_the_release_target_sequence() {
    let fixture = tempfile::tempdir().unwrap();
    let dist = fixture.path().join("dist");
    fs::create_dir(&dist).unwrap();
    staged_manifest(&dist);
    let manifest = dist.join("release-manifest.json");
    let listing = fixture.path().join("archives.tsv");
    let binary = std::env::var_os("COCKPIT_RELEASE_TEST_BIN")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_cockpit-release").into());
    let run = || {
        std::process::Command::new(&binary)
            .args(["validate", "--manifest"])
            .arg(&manifest)
            .arg("--dist")
            .arg(&dist)
            .arg("--archive-list")
            .arg(&listing)
            .output()
            .unwrap()
    };

    let output = run();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"validated 10 files\n");
    assert_eq!(
        fs::read_to_string(&listing).unwrap(),
        concat!(
            "aarch64-apple-darwin\tai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz\n",
            "aarch64-unknown-linux-gnu\tai-cockpit-v0.1.0-aarch64-unknown-linux-gnu.tar.gz\n",
            "x86_64-pc-windows-msvc\tai-cockpit-v0.1.0-x86_64-pc-windows-msvc.zip\n",
            "x86_64-unknown-linux-gnu\tai-cockpit-v0.1.0-x86_64-unknown-linux-gnu.tar.gz\n",
        ),
    );

    fs::remove_file(&listing).unwrap();
    fs::write(&manifest, b"{").unwrap();
    let failed = run();
    assert!(!failed.status.success(), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(!listing.exists());
}

#[test]
fn aggregate_writes_an_exactly_valid_public_bundle_and_stops_on_missing_input() {
    let fixture = tempfile::tempdir().unwrap();
    let dist = fixture.path();
    staged_manifest(dist);
    fs::remove_file(dist.join("release-manifest.json")).unwrap();
    fs::remove_file(dist.join("SHA256SUMS")).unwrap();
    fs::remove_file(dist.join("Formula/ai-cockpit.rb")).unwrap();
    let aggregate = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .env("GITHUB_REPOSITORY", "synthetic-example/fixture-release")
            .args([
                "aggregate",
                "--repository",
                "synthetic-example/fixture-release",
                "--dist",
            ])
            .arg(dist)
            .args([
                "--version",
                "0.1.0",
                "--tag",
                "v0.1.0",
                "--commit",
                COMMIT,
                "--cargo-lock-sha256",
                LOCK_DIGEST,
            ])
            .output()
            .unwrap()
    };

    let manifest_path = dist.join("release-manifest.json");
    let missing_intel = aggregate();
    assert_eq!(missing_intel.status.code(), Some(1), "{missing_intel:?}");
    assert!(!manifest_path.exists());

    let intel_archive = dist.join("ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz");
    let intel_sbom = dist.join("ai-cockpit-v0.1.0-x86_64-apple-darwin.spdx.json");
    fs::write(&intel_archive, b"intel archive").unwrap();
    fs::write(&intel_sbom, b"intel sbom").unwrap();
    let assembled = aggregate();
    assert!(assembled.status.success(), "{assembled:?}");
    assert_eq!(assembled.stdout, b"validated 12 files\n");
    let manifest =
        ReleaseManifest::parse_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(manifest.schema_version, 2);
    assert_eq!(manifest.validate_staged(dist).unwrap().files.len(), 12);
    let formula = fs::read_to_string(dist.join("Formula/ai-cockpit.rb")).unwrap();
    assert!(formula.contains("on_intel do"));
    assert!(formula.contains("ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz"));

    fs::remove_file(manifest_path).unwrap();
    fs::remove_file(intel_sbom).unwrap();
    let failed = aggregate();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(!dist.join("release-manifest.json").exists());
}

#[test]
fn selected_target_manifest_requires_exactly_one_known_platform() {
    let dist = tempfile::tempdir().unwrap();
    let root = dist.path();
    let stage = |target| {
        ReleaseManifest::from_staged_dist_for_target(
            "0.1.0",
            "v0.1.0",
            COMMIT,
            LOCK_DIGEST,
            root,
            target,
        )
    };
    let target = "x86_64-pc-windows-msvc";
    let archive = "ai-cockpit-v0.1.0-x86_64-pc-windows-msvc.zip";
    let sbom = "ai-cockpit-v0.1.0-x86_64-pc-windows-msvc.spdx.json";
    assert!(
        stage("unknown-target")
            .unwrap_err()
            .to_string()
            .contains("unsupported target")
    );
    fs::write(root.join(archive), b"archive").unwrap();
    assert!(
        stage(target).is_err(),
        "selected bundle still requires the matching SBOM"
    );
    fs::write(root.join(sbom), b"sbom").unwrap();

    let manifest = stage(target).unwrap();
    assert_eq!(manifest.schema_version, 3);
    assert!(manifest.is_selected_target());
    assert!(!manifest.includes_formula());
    assert_eq!(manifest.artifacts().len(), 1);
    let artifact = &manifest.artifacts()[0];
    assert_eq!(artifact.target, target);
    assert_eq!(artifact.archive.filename, archive);
    assert_eq!(artifact.sbom.filename, sbom);
    assert_eq!(artifact.provenance_subject, archive);
    let bytes = manifest.canonical_bytes().unwrap();
    assert_eq!(
        ReleaseManifest::parse_str(std::str::from_utf8(&bytes).unwrap()).unwrap(),
        manifest
    );
    let mut invalid = manifest.clone();
    invalid.artifacts.clear();
    assert!(invalid.validate().is_err());
    invalid.artifacts = vec![artifact.clone(), artifact.clone()];
    assert!(invalid.validate().is_err());
    invalid.artifacts = vec![artifact.clone()];
    invalid.artifacts[0].target = "unknown-target".into();
    assert!(invalid.validate().is_err());
    invalid.artifacts = vec![artifact.clone()];
    invalid.schema_version = 2;
    assert!(invalid.validate().is_err());
}

#[test]
fn selected_target_bundle_rejects_stale_platform_assets_formula_and_checksums() {
    let dist = tempfile::tempdir().unwrap();
    let root = dist.path();
    let target = "x86_64-apple-darwin";
    let archive = "ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz";
    let sbom = "ai-cockpit-v0.1.0-x86_64-apple-darwin.spdx.json";
    fs::write(root.join(archive), b"archive").unwrap();
    fs::write(root.join(sbom), b"sbom").unwrap();
    let manifest = ReleaseManifest::from_staged_dist_for_target(
        "0.1.0",
        "v0.1.0",
        COMMIT,
        LOCK_DIGEST,
        root,
        target,
    )
    .unwrap();
    fs::write(
        root.join("release-manifest.json"),
        manifest.canonical_bytes().unwrap(),
    )
    .unwrap();
    write_checksums(&manifest, root).unwrap();
    let validated = manifest.validate_staged(root).unwrap();
    assert_eq!(
        validated
            .files
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [sbom, archive, "release-manifest.json"]
    );

    let bad_arch = root.join("ai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz");
    let formula = root.join("Formula/ai-cockpit.rb");
    fs::create_dir_all(formula.parent().unwrap()).unwrap();
    for orphan in [&bad_arch, &formula] {
        fs::write(orphan, b"stale").unwrap();
        let error = manifest.validate_staged(root).unwrap_err().to_string();
        assert!(
            error.contains("orphan")
                && error.contains(orphan.file_name().unwrap().to_str().unwrap()),
            "{error}"
        );
        fs::remove_file(orphan).unwrap();
    }

    let checksums = root.join("SHA256SUMS");
    let lines = fs::read_to_string(&checksums).unwrap();
    fs::write(
        &checksums,
        lines.lines().skip(1).collect::<Vec<_>>().join("\n"),
    )
    .unwrap();
    assert!(
        manifest.validate_staged(root).is_err(),
        "SBOM checksum omitted"
    );
    fs::write(&checksums, lines).unwrap();
    fs::write(root.join(archive), b"altered").unwrap();
    let error = manifest.validate_staged(root).unwrap_err().to_string();
    assert!(error.contains("digest mismatch"), "{error}");
}
