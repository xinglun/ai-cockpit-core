#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use std::{fs, path::Path, process::Command};

use cockpit_release::{
    archive::{ArchiveTarget, PackageInput, package_archive},
    manifest::{ReleaseManifest, sha256_file, write_checksums},
    sbom::bind_sbom_file,
};
use flate2::read::GzDecoder;

#[test]
fn selected_linux_release_smoke_runs_the_verified_archive_executable() {
    const TARGET: &str = "x86_64-unknown-linux-gnu";
    const OTHER_TARGET: &str = "aarch64-unknown-linux-gnu";
    const VERSION: &str = env!("CARGO_PKG_VERSION");
    let helper = Path::new(env!("CARGO_BIN_EXE_cockpit-release"));
    let scratch = tempfile::tempdir().unwrap();
    let dist = scratch.path().join("dist");
    fs::create_dir(&dist).unwrap();
    let license = scratch.path().join("LICENSE");
    let readme = scratch.path().join("README");
    fs::write(&license, "Fixture license\n").unwrap();
    fs::write(&readme, "Local package smoke fixture\n").unwrap();
    let stem = format!("ai-cockpit-v{VERSION}-{TARGET}");
    let archive_name = format!("{stem}.tar.gz");
    let archive = dist.join(&archive_name);
    let sbom = dist.join(format!("{stem}.spdx.json"));
    let target = ArchiveTarget::from_rust_target(TARGET).unwrap();
    package_archive(
        &PackageInput {
            executable: helper.to_owned(),
            license,
            readme,
            target,
        },
        &archive,
    )
    .unwrap();
    fs::write(
        &sbom,
        serde_json::to_vec(&serde_json::json!({
            "spdxVersion": "SPDX-2.3",
            "dataLicense": "CC0-1.0",
            "SPDXID": "SPDXRef-DOCUMENT",
            "name": "offline smoke fixture",
            "documentNamespace": "https://example.invalid/selected-smoke",
            "creationInfo": {
                "created": "2026-08-24T00:00:00Z",
                "creators": ["Tool: test"]
            },
            "packages": [],
            "files": [],
            "relationships": []
        }))
        .unwrap(),
    )
    .unwrap();
    bind_sbom_file(&sbom, &archive, target, VERSION).unwrap();

    let manifest = ReleaseManifest::from_staged_dist_for_target(
        VERSION,
        &format!("v{VERSION}"),
        &"a".repeat(40),
        &"b".repeat(64),
        &dist,
        TARGET,
    )
    .unwrap();
    fs::write(
        dist.join("release-manifest.json"),
        manifest.canonical_bytes().unwrap(),
    )
    .unwrap();
    write_checksums(&manifest, &dist).unwrap();
    manifest.validate_staged(&dist).unwrap();

    let validated = Command::new(helper)
        .args(["validate", "--manifest"])
        .arg(dist.join("release-manifest.json"))
        .arg("--dist")
        .arg(&dist)
        .arg("--inspect-archives")
        .output()
        .unwrap();
    assert!(validated.status.success(), "{validated:?}");
    assert!(
        String::from_utf8_lossy(&validated.stdout).contains(r#"["LICENSE","README","ai-cockpit"]"#)
    );
    let verify_archive = |target: &str| {
        Command::new(helper)
            .arg("verify-smoke-archive")
            .arg("--dist")
            .arg(&dist)
            .args(["--target", target])
            .output()
            .unwrap()
    };
    let verified = verify_archive(TARGET);
    assert!(verified.status.success(), "{verified:?}");
    assert_eq!(
        String::from_utf8(verified.stdout).unwrap().trim(),
        archive_name
    );
    let smoke = Command::new(helper)
        .arg("run-smoke-archive")
        .arg("--dist")
        .arg(&dist)
        .args(["--target", TARGET])
        .output()
        .unwrap();
    assert!(smoke.status.success(), "{smoke:?}");
    assert_eq!(
        String::from_utf8_lossy(&smoke.stdout).trim(),
        format!("cockpit-release {VERSION}")
    );
    let failure_path = scratch.path().join("failure-diagnostics");
    let missing_archive = Command::new(helper)
        .arg("run-smoke-archive")
        .arg("--dist")
        .arg(&dist)
        .args(["--target", OTHER_TARGET])
        .env("CI_FAILURE_DIAGNOSTIC_DIR", &failure_path)
        .env("CI_FAILURE_DIAGNOSTIC_SCOPE", "fixture-native-smoke")
        .env("GITHUB_SHA", "a".repeat(40))
        .env("GITHUB_WORKFLOW_SHA", "b".repeat(40))
        .env("GITHUB_ACTION", "fixture_step")
        .env("GITHUB_RUN_ID", "42")
        .env("GITHUB_RUN_ATTEMPT", "1")
        .output()
        .unwrap();
    assert_eq!(
        missing_archive.status.code(),
        Some(1),
        "{missing_archive:?}"
    );
    let entries = fs::read_dir(&failure_path)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(entries.len(), 1);
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(entries[0].path()).unwrap()).unwrap();
    assert_eq!(record["stage"], "archive_smoke");
    assert_eq!(record["target"], OTHER_TARGET);
    assert_eq!(record["reason"], "smoke_failed_before_exit");
    assert_eq!(record["complete"], false);
    assert_eq!(record["coverageClaimed"], false);
    assert_eq!(record["runId"], 42);
    assert_eq!(record["workflowSha"], "b".repeat(40));
    assert_eq!(record["candidateRevision"], "a".repeat(40));
    assert!(record.get("stderr").is_none());
    let wrong_target = verify_archive(OTHER_TARGET);
    assert_eq!(wrong_target.status.code(), Some(1), "{wrong_target:?}");
    assert!(wrong_target.stdout.is_empty(), "{wrong_target:?}");
    assert!(
        String::from_utf8_lossy(&wrong_target.stderr)
            .contains(&format!("no archive for target {OTHER_TARGET}")),
        "{wrong_target:?}"
    );

    let inspected = Command::new(helper)
        .args(["inspect", "--target", TARGET, "--archive"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(inspected.status.success(), "{inspected:?}");

    let installed = scratch.path().join("installed");
    let mut tar = tar::Archive::new(GzDecoder::new(fs::File::open(&archive).unwrap()));
    tar.unpack(&installed).unwrap();
    let installed_executable = installed.join(target.executable_name);
    let stdout = Command::new(installed_executable)
        .arg("--version")
        .output()
        .unwrap();
    assert!(stdout.status.success(), "{stdout:?}");
    assert_eq!(
        String::from_utf8(stdout.stdout).unwrap().trim(),
        format!("cockpit-release {VERSION}")
    );

    let mut tampered_archive = fs::read(&archive).unwrap();
    tampered_archive[0] ^= 1;
    fs::write(&archive, tampered_archive).unwrap();
    let sums = dist.join("SHA256SUMS");
    let expected = &manifest.artifacts()[0].archive.sha256;
    let tampered = sha256_file(&archive).unwrap();
    fs::write(
        &sums,
        fs::read_to_string(&sums)
            .unwrap()
            .replace(expected, &tampered),
    )
    .unwrap();
    let rejected = verify_archive(TARGET);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("archive checksum mismatch"),
        "{rejected:?}"
    );
}
