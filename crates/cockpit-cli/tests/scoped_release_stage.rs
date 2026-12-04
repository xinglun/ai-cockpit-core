use cockpit_release::{
    manifest::{ReleaseManifest, sha256_file, write_checksums},
    workflow_targets::official_release_targets,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const CLI: &str = env!("CARGO_BIN_EXE_ai-cockpit");
const REVISION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn plan(input: &Path, output: &Path, target: Option<&str>) -> Output {
    let mut request = json!({
        "schemaVersion":1, "repositoryId":"offline-fixture",
        "event":"workflow_dispatch", "headRevision":REVISION,
        "baseRevision":"fixture-base", "sourceRevision":REVISION,
        "version":"1.2.3", "toTag":"v1.2.3", "publishCandidate":true,
        "workItemId":"WI-TEST-offline-plan",
        "contractPath":".ai/work-items/active/WI-TEST-offline-plan.contract.json",
        "contractDigest":format!("sha256:{}", "b".repeat(64)),
    });
    if let Some(target) = target {
        request["publishTarget"] = json!(target);
    }
    fs::write(input, request.to_string()).unwrap();
    Command::new(CLI)
        .args(["release-plan", "--input"])
        .arg(input)
        .arg("--output")
        .arg(output)
        .output()
        .unwrap()
}

fn stage(plan: &Path, source: &Path, output: &Path) -> Output {
    Command::new(CLI)
        .args(["__stage-platform-release", "--plan"])
        .arg(plan)
        .arg("--dist")
        .arg(source)
        .arg("--output")
        .arg(output)
        .output()
        .unwrap()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn check_intel_binding(plan: &Path, dist: &Path, fixture: &Path) {
    let assets: Vec<Value> = fs::read_dir(dist)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            json!({
                "name": entry.file_name().to_str().unwrap(),
                "size": entry.metadata().unwrap().len(),
                "digest": format!("sha256:{}", sha256_file(&entry.path()).unwrap())
            })
        })
        .collect();
    let snapshot = fixture.join("offline-provider-fixture.json");
    let mut provider =
        json!({"id":42,"tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":assets});
    let write_snapshot = |value: &Value| fs::write(&snapshot, value.to_string()).unwrap();
    write_snapshot(&provider);
    let preview = |prior: Option<&Path>| {
        let mut command = Command::new(CLI);
        command
            .args(["__preview-selected-release-binding", "--plan"])
            .arg(plan)
            .arg("--dist")
            .arg(dist)
            .arg("--release-json")
            .arg(&snapshot)
            .args(["--tag-commit", REVISION]);
        if let Some(prior) = prior {
            command.arg("--prior-handoff").arg(prior);
        }
        command.output().unwrap()
    };
    let handoff = preview(None);
    assert!(handoff.status.success(), "{handoff:?}");
    let prior = fixture.join("offline-handoff.json");
    fs::write(&prior, &handoff.stdout).unwrap();
    let closure = preview(Some(&prior));
    assert!(closure.status.success(), "{closure:?}");
    let result: Value = serde_json::from_slice(&closure.stdout).unwrap();
    assert_eq!(result["closeAuthorized"], false);
    assert_eq!(result["publishable"], false);
    let binding: Value = serde_json::from_str(result["bindingJson"].as_str().unwrap()).unwrap();
    assert_eq!(binding["kind"], "selected_release_close_binding");
    assert_eq!(binding["target"], "x86_64-apple-darwin");

    provider["id"] = json!(43);
    write_snapshot(&provider);
    let rejected = preview(Some(&prior));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("handoff does not match"));

    let mut wrong_plan = read(&prior);
    wrong_plan["planDigest"] = json!("different-plan");
    fs::write(&prior, wrong_plan.to_string()).unwrap();
    let rejected = preview(Some(&prior));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("different release plan"));

    provider["assets"].as_array_mut().unwrap().push(json!({
        "name":"unselected-platform.tar.gz","size":1,"digest":format!("sha256:{}", "a".repeat(64))
    }));
    write_snapshot(&provider);
    let rejected = preview(None);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("asset count mismatch"));
}

#[test]
fn scoped_plan_stages_only_its_bound_platform_without_enabling_publication() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("full");
    fs::create_dir_all(source.join("Formula")).unwrap();
    for target in official_release_targets() {
        let extension = if target.ends_with("-windows-msvc") {
            "zip"
        } else {
            "tar.gz"
        };
        fs::write(
            source.join(format!("ai-cockpit-v1.2.3-{target}.{extension}")),
            target,
        )
        .unwrap();
        fs::write(
            source.join(format!("ai-cockpit-v1.2.3-{target}.spdx.json")),
            target,
        )
        .unwrap();
    }
    fs::write(source.join("Formula/ai-cockpit.rb"), "offline test input").unwrap();
    let manifest =
        ReleaseManifest::from_staged_dist("1.2.3", "v1.2.3", REVISION, &"c".repeat(64), &source)
            .unwrap();
    let full_manifest = manifest.canonical_bytes().unwrap();
    fs::write(source.join("release-manifest.json"), &full_manifest).unwrap();
    write_checksums(&manifest, &source).unwrap();

    let input = root.join("request.json");
    let plan_path = root.join("plan.json");
    let full = plan(&input, &plan_path, None);
    assert!(full.status.success(), "{full:?}");
    let envelope = read(&plan_path);
    assert!(envelope["plan"]["request"].get("publishTarget").is_none());
    assert!(
        envelope["plan"]["allowedStages"]
            .as_array()
            .unwrap()
            .contains(&json!("publish"))
    );
    let rejected = stage(&plan_path, &source, &root.join("not-selected"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(!root.join("not-selected").exists());

    let invalid = plan(
        &input,
        &root.join("invalid.json"),
        Some("x86_64-apple-invalid"),
    );
    assert!(!invalid.status.success(), "{invalid:?}");
    assert!(!root.join("invalid.json").exists());

    for target in official_release_targets() {
        let selected = plan(&input, &plan_path, Some(target));
        assert!(selected.status.success(), "{selected:?}");
        let envelope = read(&plan_path);
        assert_eq!(envelope["plan"]["request"]["publishTarget"], target);
        assert!(
            !envelope["plan"]["allowedStages"]
                .as_array()
                .unwrap()
                .contains(&json!("publish"))
        );
        let output = root.join(target);
        let staged = stage(&plan_path, &source, &output);
        assert!(staged.status.success(), "{staged:?}");
        let summary: Value = serde_json::from_slice(&staged.stdout).unwrap();
        assert_eq!(summary["target"], target);
        assert_eq!(summary["planDigest"], envelope["planDigest"]);
        assert_eq!(summary["publishable"], false);
        let scoped = ReleaseManifest::parse_str(
            &fs::read_to_string(output.join("release-manifest.json")).unwrap(),
        )
        .unwrap();
        assert!(scoped.is_selected_target());
        assert_eq!(scoped.artifacts()[0].target, target);
        scoped.validate_staged(&output).unwrap();
        assert_eq!(fs::read_dir(&output).unwrap().count(), 4);
        assert!(!output.join("Formula").exists());
        if target == "x86_64-apple-darwin" {
            check_intel_binding(&plan_path, &output, root);
        }
        assert_eq!(stage(&plan_path, &source, &output).status.code(), Some(1));
        scoped.validate_staged(&output).unwrap();
    }
    assert_eq!(
        fs::read(source.join("release-manifest.json")).unwrap(),
        full_manifest
    );
    manifest.validate_staged(&source).unwrap();

    let mut tampered = read(&plan_path);
    tampered["plan"]["request"]["publishTarget"] = json!("x86_64-apple-darwin");
    fs::write(&plan_path, tampered.to_string()).unwrap();
    let rejected = stage(&plan_path, &source, &root.join("tampered"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("digest"));
    assert!(!root.join("tampered").exists());
}

#[test]
fn macos_target_build_requires_the_exact_source_and_stages_without_other_platforms() {
    for target in ["x86_64-apple-darwin", "aarch64-apple-darwin"] {
        verify_target_build_source_staging(target);
    }
}

fn verify_target_build_source_staging(target: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let checkout = root.join("checkout");
    fs::create_dir(&checkout).unwrap();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(&checkout)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let lock = checkout.join("Cargo.lock");
    fs::write(&lock, "fixture lock\n").unwrap();
    git(&["add", "Cargo.lock"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "fixture source",
    ]);
    let revision = git(&["rev-parse", "HEAD"]).trim().to_owned();
    let raw = root.join("raw");
    fs::create_dir(&raw).unwrap();
    let stem = format!("ai-cockpit-v1.2.3-{target}");
    fs::write(raw.join(format!("{stem}.tar.gz")), b"archive fixture").unwrap();
    fs::write(raw.join(format!("{stem}.spdx.json")), b"SBOM fixture").unwrap();
    let request = root.join("request.json");
    let envelope = root.join("plan.json");
    assert!(plan(&request, &envelope, Some(target)).status.success());
    let stage_build = |output: &Path| {
        Command::new(CLI)
            .args(["__stage-platform-release", "--plan"])
            .arg(&envelope)
            .arg("--target-build-source")
            .arg(&checkout)
            .arg("--dist")
            .arg(&raw)
            .arg("--output")
            .arg(output)
            .output()
            .unwrap()
    };
    let bad_output = root.join("wrong-source");
    let rejected = stage_build(&bad_output);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(!bad_output.exists());

    let mut input = read(&request);
    input["headRevision"] = json!(revision);
    input["sourceRevision"] = json!(revision);
    fs::write(&request, input.to_string()).unwrap();
    let scoped_plan = Command::new(CLI)
        .args(["release-plan", "--input"])
        .arg(&request)
        .arg("--output")
        .arg(&envelope)
        .output()
        .unwrap();
    assert!(scoped_plan.status.success(), "{scoped_plan:?}");
    let wrong_target = if target == "aarch64-apple-darwin" {
        "x86_64-apple-darwin"
    } else {
        "aarch64-apple-darwin"
    };
    let wrong_stem = format!("ai-cockpit-v1.2.3-{wrong_target}");
    let archive = raw.join(format!("{stem}.tar.gz"));
    let wrong_archive = raw.join(format!("{wrong_stem}.tar.gz"));
    fs::rename(&archive, &wrong_archive).unwrap();
    let wrong_platform_output = root.join("wrong-platform");
    assert!(!stage_build(&wrong_platform_output).status.success());
    assert!(!wrong_platform_output.exists());
    fs::rename(&wrong_archive, &archive).unwrap();

    let output = root.join("result");
    let staged = stage_build(&output);
    assert!(staged.status.success(), "{staged:?}");
    let manifest = ReleaseManifest::parse_str(
        &fs::read_to_string(output.join("release-manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest.commit, revision);
    assert_eq!(manifest.cargo_lock_sha256, sha256_file(&lock).unwrap());
    assert_eq!(manifest.artifacts()[0].target, target);
    manifest.validate_staged(&output).unwrap();
    assert_eq!(fs::read_dir(&output).unwrap().count(), 4);

    input["publishSelectedPlatform"] = json!(true);
    input["fromTag"] = json!("v1.2.2");
    fs::write(&request, input.to_string()).unwrap();
    let selected_publication = Command::new(CLI)
        .args(["release-plan", "--input"])
        .arg(&request)
        .arg("--output")
        .arg(&envelope)
        .output()
        .unwrap();
    if target == "aarch64-apple-darwin" {
        assert!(
            !selected_publication.status.success(),
            "{selected_publication:?}"
        );
        assert!(String::from_utf8_lossy(&selected_publication.stderr).contains("Intel macOS"));
    } else {
        assert!(
            selected_publication.status.success(),
            "{selected_publication:?}"
        );
        assert!(
            read(&envelope)["plan"]["allowedStages"]
                .as_array()
                .unwrap()
                .contains(&json!("publish"))
        );
        let for_publication = root.join("result-for-publication");
        let staged = stage_build(&for_publication);
        assert!(staged.status.success(), "{staged:?}");
        let summary: Value = serde_json::from_slice(&staged.stdout).unwrap();
        assert_eq!(summary["publishable"], false);
        assert_eq!(
            fs::read(for_publication.join("release-manifest.json")).unwrap(),
            fs::read(output.join("release-manifest.json")).unwrap(),
        );
    }

    fs::write(lock, "edited fixture lock\n").unwrap();
    let dirty_output = root.join("dirty-lock");
    let rejected = stage_build(&dirty_output);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(!dirty_output.exists());
}

#[test]
fn apple_silicon_publication_binary_requires_an_injected_trusted_host() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .args([
            "validate-staged-apple-silicon-publication",
            "--dist",
            "dist",
            "--release-plan",
            "release-plan.json",
            "--plan-digest",
            "unverified",
            "--source-commit",
            "unverified",
            "--source-repository-id",
            "unverified",
            "--workflow-head",
            "unverified",
            "--run-id",
            "11",
            "--run-attempt",
            "2",
            "--install",
            "install",
            "--upgrade",
            "upgrade",
            "--from-tag",
            "v0.0.9",
            "--previous-release-json",
            "predecessor.json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("no independently verified Apple Silicon publication host")
    );
    assert!(output.stdout.is_empty());
}
