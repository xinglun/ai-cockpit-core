#![cfg(unix)]

use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn public_pair_keeps_roles_and_results_independent() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("tools")).unwrap();
    fs::create_dir(root.join("release-source")).unwrap();
    let helper = root.join("tools/cockpit-release");
    let fake = r#"#!/bin/sh
case "$1" in
  adopter-acceptance) side=install ;;
  adopter-upgrade-acceptance) side=upgrade ;;
  *) exit 31 ;;
esac
test -d "$TMPDIR" && test -f "$GITHUB_OUTPUT" || exit 32
printf '%s' "$TMPDIR" > "$RUNNER_TEMP/$side"
if [ "${EXPECT_OVERLAP:-}" = yes ]; then
  attempts=0
  while [ ! -f "$RUNNER_TEMP/install" ] || [ ! -f "$RUNNER_TEMP/upgrade" ]; do
    attempts=$((attempts+1))
    [ "$attempts" -lt 60 ] || exit 33
    sleep 0.1
  done
fi
if [ "$side" = upgrade ] && [ "${FAIL_UPGRADE:-}" = yes ]; then exit 17; fi
"#;
    fs::write(&helper, fake).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("tools/cockpit-release.sha256"),
        format!("{:x}  cockpit-release\n", Sha256::digest(fake)),
    )
    .unwrap();
    let invoke = |mode: &str, from: &str, fail: &str, readiness: (&str, &str)| {
        let temporary = tempfile::tempdir_in(root).unwrap();
        let output = temporary.path().join("outputs");
        fs::File::create_new(&output).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper"))
            .arg("run-public-pair")
            .env("GITHUB_WORKSPACE", root)
            .env("RUNNER_TEMP", temporary.path().canonicalize().unwrap())
            .env("GITHUB_OUTPUT", &output)
            .env("GITHUB_REPOSITORY", "fixture/repo")
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("RELEASE_PLAN_MODE", mode)
            .env("RELEASE_TAG", "v2.0.0")
            .env("FROM_TAG", from)
            .env("TO_TAG", "v2.0.0")
            .env("TARGET", "x86_64-unknown-linux-gnu")
            .env("EVENT_NAME", "workflow_dispatch")
            .env("FAIL_UPGRADE", fail)
            .env(
                "EXPECT_OVERLAP",
                if readiness == ("true", "true") && !from.is_empty() {
                    "yes"
                } else {
                    "no"
                },
            )
            .env("PUBLIC_INSTALL_READY", readiness.0)
            .env("PUBLIC_UPGRADE_READY", readiness.1)
            .output()
            .unwrap();
        (temporary, fs::read_to_string(output).unwrap(), result)
    };
    let (temp, outputs, status) = invoke("normal_release", "v1.0.0", "", ("true", "true"));
    assert!(status.status.success(), "{status:?}");
    assert_eq!(outputs, "install=success\nupgrade=success\n");
    assert_ne!(
        fs::read(temp.path().join("install")).unwrap(),
        fs::read(temp.path().join("upgrade")).unwrap()
    );
    let (_, outputs, status) = invoke("normal_release", "v1.0.0", "yes", ("true", "true"));
    assert!(!status.status.success(), "{status:?}");
    assert_eq!(outputs, "install=success\nupgrade=failure\n");
    let (temp, outputs, status) = invoke(
        "independent_public_acceptance",
        "v1.0.0",
        "",
        ("false", "true"),
    );
    assert!(status.status.success(), "{status:?}");
    assert_eq!(outputs, "install=skipped\nupgrade=success\n");
    assert!(!temp.path().join("install").exists());
    let (temp, outputs, status) = invoke("normal_release", "", "", ("true", "false"));
    assert!(!status.status.success(), "{status:?}");
    assert_eq!(outputs, "install=success\nupgrade=failure\n");
    assert!(!temp.path().join("upgrade").exists());

    let (temp, outputs, status) = invoke("normal_release", "v1.0.0", "", ("false", "true"));
    assert!(!status.status.success(), "{status:?}");
    assert_eq!(outputs, "install=failure\nupgrade=success\n");
    assert!(!temp.path().join("install").exists());
    let (temp, outputs, status) = invoke("source_only_release", "", "", ("true", "true"));
    assert!(status.status.success(), "{status:?}");
    assert_eq!(outputs, "install=success\nupgrade=success\n");
    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(temp.path().join("release-adopter-upgrade/acceptance.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(receipt["adopterAcceptance"], "not_applicable");
    assert_eq!(receipt["toTag"], "v2.0.0");
    assert_eq!(receipt["target"], "x86_64-unknown-linux-gnu");
    assert!(!temp.path().join("upgrade").exists());
}
