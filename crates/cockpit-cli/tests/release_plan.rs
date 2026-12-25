#[path = "support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

use std::{fs, process::Command};

#[test]
fn cli_emits_the_canonical_release_plan_envelope() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("request.json");
    let output = directory.path().join("plan.json");
    fs::write(
        &input,
        serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": "repo-1",
            "event": "workflow_dispatch",
            "headRevision": "head-sha",
            "baseRevision": "base-sha",
            "sourceRevision": "source-sha",
            "version": "0.2.105",
            "fromTag": "v0.2.104",
            "toTag": "v0.2.105",
            "publishExistingTag": false,
            "postReleaseAcceptance": false,
            "closeOnly": false,
            "workItemId": null,
            "sourceWorkItemId": null,
            "contractPath": null,
            "contractDigest": null,
            "sourceContractPath": null,
            "sourceContractDigest": null,
            "recoveryEvidence": [],
            "reuseRunId": null,
            "reuseAcceptanceRunId": null,
            "handoffRunId": "123",
            "requestedMode": null
        })
        .to_string(),
    )
    .expect("request");

    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["release-plan", "--input"])
        .arg(&input)
        .args(["--output"])
        .arg(&output)
        .output()
        .expect("release-plan");
    assert!(
        result.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let envelope: serde_json::Value =
        serde_json::from_slice(&fs::read(&output).expect("plan output")).expect("plan JSON");
    assert_eq!(envelope["schemaVersion"], 1);
    assert_eq!(
        envelope["plan"]["request"]["mode"],
        "independent_public_acceptance"
    );
    assert!(envelope["planDigest"].as_str().is_some());

    #[cfg(unix)]
    verify_lifecycle_handoff(directory.path(), &output, &envelope);
}

#[cfg(unix)]
fn verify_lifecycle_handoff(
    root: &std::path::Path,
    output: &std::path::Path,
    envelope: &serde_json::Value,
) {
    let target = root.join("target");
    fs::create_dir_all(target.join("release")).unwrap();
    let candidate = target.join("release/ai-cockpit");
    crate::isolated_executable_copy::copy(
        env!("CARGO_BIN_EXE_ai-cockpit"),
        &candidate,
        std::time::Duration::from_secs(120),
    )
    .unwrap();
    fs::copy(output, target.join("release-input-preflight.json")).unwrap();
    let launch = |revision: &str| {
        Command::new(&candidate)
            .current_dir(root)
            .arg("__write-release-lifecycle-handoff")
            .env("GITHUB_SHA", revision)
            .env("GITHUB_RUN_ID", "928")
            .env("GITHUB_RUN_ATTEMPT", "3")
            .output()
            .unwrap()
    };
    let result = launch("wrong-revision");
    let handoff_path = target.join("release-lifecycle-handoff.json");
    assert!(!result.status.success());
    assert!(!handoff_path.exists());
    assert!(String::from_utf8_lossy(&result.stderr).contains("workflow revision"));

    let result = launch("head-sha");
    assert!(result.status.success(), "{result:?}");
    let handoff: serde_json::Value =
        serde_json::from_slice(&fs::read(handoff_path).unwrap()).unwrap();
    assert_eq!(handoff["kind"], "release_lifecycle_handoff");
    assert_eq!(handoff["state"], "ready");
    assert_eq!(handoff["planDigest"], envelope["planDigest"]);
    assert_eq!(
        handoff["workflow"],
        serde_json::json!({"revision": "head-sha", "runId": 928, "attempt": 3}),
    );
    assert_eq!(
        handoff["runtimeIdentity"]["digest"],
        cockpit_core::Digest::sha256_bytes(&fs::read(&candidate).unwrap()).as_str(),
    );
    assert_eq!(
        handoff["runtimeIdentity"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        handoff["runtimeIdentity"]["artifact"],
        "target/release/ai-cockpit"
    );
    assert_eq!(
        handoff["sourceVerification"]["releaseSourceRevision"],
        "source-sha"
    );
    assert_eq!(handoff["governance"]["baseRevision"], "base-sha");
    assert!(handoff["governance"]["contractDigest"].is_null());

    let outputs = target.join("github-output");
    let promote = |stage: bool, publish: bool, apple_silicon: bool| {
        fs::write(&outputs, b"").unwrap();
        let result = Command::new(&candidate)
            .current_dir(root)
            .arg("__export-workflow-release-plan")
            .env("GITHUB_SHA", "head-sha")
            .env("GITHUB_OUTPUT", &outputs)
            .env("STAGE_INTEL_CANDIDATE", stage.to_string())
            .env("PUBLISH_INTEL_CANDIDATE", publish.to_string())
            .env("STAGE_APPLE_SILICON_CANDIDATE", apple_silicon.to_string())
            .output()
            .unwrap();
        (result, fs::read_to_string(&outputs).unwrap())
    };
    let (result, fields) = promote(false, false, false);
    assert!(result.status.success(), "{result:?}");
    assert!(fields.contains("plan_mode=independent_public_acceptance\n"));
    assert!(fields.contains("source_base_revision=base-sha\n"));
    assert!(fields.contains("publish_target=\n"));
    let (result, fields) = promote(true, false, false);
    assert!(!result.status.success());
    assert!(fields.is_empty());

    let mut request: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("request.json")).unwrap()).unwrap();
    request["handoffRunId"] = serde_json::Value::Null;
    request["publishCandidate"] = true.into();
    request["workItemId"] = "WI-TEST-intel-release".into();
    request["publishTarget"] = "x86_64-apple-darwin".into();
    for publish in [false, true] {
        request["publishSelectedPlatform"] = publish.into();
        let plan = cockpit_protocol::ReleasePlan::resolve_input(
            serde_json::from_value(request.clone()).unwrap(),
        )
        .unwrap();
        let envelope = cockpit_protocol::ReleasePlanEnvelope::new(plan).unwrap();
        fs::write(
            target.join("release-input-preflight.json"),
            serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        let (result, fields) = promote(!publish, publish, false);
        assert!(result.status.success(), "{result:?}");
        assert!(fields.contains("publish_target=x86_64-apple-darwin\n"));
        assert!(fields.contains(&format!("allows_publish={publish}\n")));
        assert!(fields.contains(&format!("allows_close={publish}\n")));
        let (result, fields) = promote(publish, !publish, false);
        assert!(!result.status.success());
        assert!(fields.is_empty());
    }
    request["publishTarget"] = "aarch64-apple-darwin".into();
    request["publishSelectedPlatform"] = false.into();
    let plan =
        cockpit_protocol::ReleasePlan::resolve_input(serde_json::from_value(request).unwrap())
            .unwrap();
    fs::write(
        target.join("release-input-preflight.json"),
        serde_json::to_vec(&cockpit_protocol::ReleasePlanEnvelope::new(plan).unwrap()).unwrap(),
    )
    .unwrap();
    let (result, fields) = promote(false, false, true);
    assert!(result.status.success(), "{result:?}");
    assert!(fields.contains("publish_target=aarch64-apple-darwin\n"));
    assert!(fields.contains("allows_publish=false\n"));
    assert!(fields.contains("allows_close=false\n"));
    for flags in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
    ] {
        let (result, fields) = promote(flags.0, flags.1, flags.2);
        assert!(!result.status.success());
        assert!(fields.is_empty());
    }
}

#[cfg(unix)]
mod archive_source_resolution {
    use cockpit_core::Digest;
    use serde_json::{Value, json};
    use std::{
        fs,
        path::Path,
        process::{Command, Output},
    };

    const WORK_ITEM: &str = "WI-TEST-release";

    struct Fixture {
        directory: tempfile::TempDir,
        source: String,
        head: String,
        contract_digest: String,
        work_item_id: String,
    }

    fn write(root: &Path, relative: &str, bytes: &[u8]) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn commit(root: &Path, message: &str) -> String {
        git(root, &["add", "-A"]);
        git(root, &["commit", "-qm", message]);
        git(root, &["rev-parse", "HEAD"])
    }

    impl Fixture {
        fn new() -> Self {
            Self::new_for(WORK_ITEM)
        }

        fn new_for(work_item_id: &str) -> Self {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            git(root, &["init", "-q"]);
            git(root, &["config", "user.name", "Fixture"]);
            git(root, &["config", "user.email", "fixture@example.invalid"]);
            let repository_id = format!("sha256:{}", "a".repeat(64));
            write(
                root,
                ".ai/agent-interface.json",
                &serde_json::to_vec(&json!({"repositoryId":repository_id})).unwrap(),
            );
            write(root, "product.txt", b"release source\n");
            let base = commit(root, "base");
            let active = format!(".ai/work-items/active/{work_item_id}");
            let archive = format!(".ai/work-items/archive/{work_item_id}");
            let contract = serde_json::to_vec(&json!({
                "workItemId": work_item_id,
                "repositoryId": repository_id,
                "state": "implementation_active",
                "baseRevision": base,
                "scope": ["product.txt"],
                "resourceContext": {"baseBranch":"main","baseRemote":"origin","branch":"release-test",
                    "pullRequest":"https://github.com/example/repo/pull/1","provider":"github","worktree":root},
            }))
            .unwrap();
            let contract_digest = Digest::sha256_bytes(&contract).to_string();
            let summary = b"{}\n";
            write(root, &format!("{active}.contract.json"), &contract);
            write(root, &format!("{active}.summary.json"), summary);
            commit(root, "active work item");
            let report = b"{\"usage\":{\"coverage\":\"unknown\"}}";
            let markdown = b"finish report\n";
            let outcome = format!(
                "{{\n  \"state\": \"verified\",\n  \"taskReportDigest\": \"{}\",\n  \"taskReportMarkdownDigest\": \"{}\"\n}}",
                Digest::sha256_bytes(report),
                Digest::sha256_bytes(markdown),
            );
            let records = [
                ("contract", "contract.json", contract.as_slice()),
                ("summary", "summary.json", summary.as_slice()),
                ("events", "events.jsonl", b"{\"type\":\"finish\"}\n"),
                ("outcome", "outcome.json", b"{\"state\":\"verified\"}"),
                ("taskReport", "task-report.json", report),
                ("taskReportMarkdown", "task-report.md", markdown),
            ];
            for (_, suffix, bytes) in &records[2..] {
                write(root, &format!("{active}.{suffix}"), bytes);
            }
            let source = commit(root, "finish records");
            let mut files = serde_json::Map::new();
            for (key, suffix, source_bytes) in records {
                let bytes = if key == "outcome" {
                    outcome.as_bytes()
                } else {
                    source_bytes
                };
                fs::remove_file(root.join(format!("{active}.{suffix}"))).unwrap();
                let path = format!("{archive}.{suffix}");
                write(root, &path, bytes);
                files.insert(format!("{key}Path"), json!(path));
                files.insert(format!("{key}Digest"), json!(Digest::sha256_bytes(bytes)));
            }
            write(
                root,
                &format!("{archive}.archive.json"),
                &serde_json::to_vec(&json!({
                    "state": "archived", "workItemId": work_item_id, "files": files
                }))
                .unwrap(),
            );
            let head = commit(root, "archive finish records");
            Self {
                directory,
                source,
                head,
                contract_digest,
                work_item_id: work_item_id.into(),
            }
        }

        fn run(&self, source_work_item: &str) -> Output {
            self.command()
                .args([
                    "--publish-candidate",
                    "true",
                    "--source-work-item-id",
                    source_work_item,
                ])
                .output()
                .unwrap()
        }

        fn command(&self) -> Command {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            command
                .args(["__resolve-release-plan", "--repo"])
                .arg(self.directory.path())
                .args([
                    "--event",
                    "workflow_dispatch",
                    "--head",
                    &self.head,
                    "--from-tag",
                    "v1.0.0",
                    "--to-tag",
                    "v1.1.0",
                    "--work-item-id",
                    &self.work_item_id,
                    "--contract-path",
                    &format!(".ai/work-items/archive/{}.contract.json", self.work_item_id),
                    "--release-source-revision",
                    &self.source,
                    "--output",
                    "plan.json",
                ])
                .env("GIT_ALLOW_PROTOCOL", "file");
            command
        }
    }

    #[test]
    fn release_plan_resolution_fresh_source_uses_full_route_and_rejects_preview() {
        use cockpit_protocol::{ReleasePlan, ReleasePlanEnvelope};

        let directory = tempfile::tempdir().unwrap();
        let workflow = directory.path();
        let source = workflow.join("release-source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "-q"]);
        git(&source, &["config", "user.name", "Fixture"]);
        git(
            &source,
            &["config", "user.email", "fixture@example.invalid"],
        );
        let manifest = "tests/ci/repository_gate_manifest.json";
        write(&source, manifest, br#"{
            "schemaVersion":2,
            "gates":[{"category":"ci","command":["git","--version"],"id":"check","minimumProfile":"light"}],
            "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
            "profileOrder":["light","standard","strict"],
            "releaseOwnedPatterns":["release/**"],
            "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
            "unknownProfile":"strict"
        }"#);
        write(&source, ".gitignore", b"/target/\n");
        let base = commit(&source, "fixture baseline");
        write(&source, "docs/guide.md", b"fixture release documentation");
        let revision = commit(&source, "fixture source");
        let tree = git(&source, &["rev-parse", "HEAD^{tree}"]);
        let mut evidence = json!({
            "target": {
                "repositoryId": 101,
                "defaultBranch": "main",
                "sourceRevision": &revision,
                "sourceTree": tree,
                "pullRequest": 2,
                "requiredWorkflow": 3
            },
            "baseRevision": &base,
            "reviewedRevision": "d".repeat(40),
            "testedRevision": "e".repeat(40),
            "requiredCiRun": 4
        });
        let envelope = ReleasePlanEnvelope::new(
            ReleasePlan::resolve_input(
                serde_json::from_value(json!({
                    "schemaVersion": 1,
                    "repositoryId": "101",
                    "event": "workflow_dispatch",
                    "headRevision": &revision,
                    "sourceRevision": &revision,
                    "baseRevision": &base,
                    "version": "1.2.3",
                    "toTag": "v1.2.3",
                    "requestedMode": "source_only_preview",
                    "sourceReleaseEvidence": evidence.clone()
                }))
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        write(
            workflow,
            "target/release-input-preflight.json",
            &serde_json::to_vec(&envelope).unwrap(),
        );
        let plan_route = |digest: &str| {
            Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .current_dir(workflow)
                .args(["__release-source-quality-preflight", "plan-route"])
                .env("RELEASE_PLAN_DIGEST", digest)
                .output()
                .unwrap()
        };
        assert!(!plan_route("wrong").status.success());
        assert!(!workflow.join("target/release-quality-route.json").exists());
        let retired = plan_route(envelope.plan_digest.as_str());
        assert!(!retired.status.success(), "{retired:?}");
        assert!(String::from_utf8_lossy(&retired.stderr).contains("retired or acceptance-only"));
        assert!(!workflow.join("target/release-quality-route.json").exists());
        let manifest_bytes = fs::read(source.join(manifest)).unwrap();
        write(workflow, manifest, &manifest_bytes);
        evidence["target"]["sourceRevision"] = json!(base);
        evidence["target"]["sourceTree"] =
            json!(git(&source, &["rev-parse", &format!("{base}^{{tree}}")]));
        evidence["branchBinding"] = json!({
            "branch": "release/v1.2.3", "candidateRevision": revision,
            "candidateTree": git(&source, &["rev-parse", "HEAD^{tree}"]),
            "workflowRevision": revision, "manifestDigest": Digest::sha256_bytes(&manifest_bytes),
            "runId": 1, "runAttempt": 1, "actor": "fixture-owner"
        });
        let envelope = ReleasePlanEnvelope::new(
            ReleasePlan::resolve_input(
                serde_json::from_value(json!({
                    "schemaVersion": 1, "repositoryId": "101", "event": "workflow_dispatch",
                    "headRevision": revision, "sourceRevision": revision, "baseRevision": base,
                    "version": "1.2.3", "toTag": "v1.2.3", "requestedMode": "source_only_release", "publishCandidate": true,
                    "sourceReleaseEvidence": evidence
                }))
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        write(
            workflow,
            "target/release-input-preflight.json",
            &serde_json::to_vec(&envelope).unwrap(),
        );
        let planned = plan_route(envelope.plan_digest.as_str());
        assert!(planned.status.success(), "{planned:?}");
        let stdout = String::from_utf8(planned.stdout).unwrap();
        let (_, plan) = stdout
            .lines()
            .find_map(|line| line.split_once("release pre-CI plan (not evidence): "))
            .unwrap_or_else(|| panic!("missing full-route planning boundary: {stdout}"));
        let plan: Value = serde_json::from_str(plan).unwrap();
        assert_eq!(plan["selection"], "full");
        assert_eq!(plan["testedRevision"], revision);
        assert_eq!(plan["selectedGateIds"], json!(["check"]));
        assert_eq!(plan["selectorValidation"], "pending_native");
        assert_eq!(plan["coverageClaimed"], false);

        let route: Value = serde_json::from_slice(
            &fs::read(workflow.join("target/release-quality-route.json")).unwrap(),
        )
        .unwrap();
        assert!(route["requestedProfile"].is_null());
        assert_eq!(route["requiredGateIds"], json!(["check"]));
        assert_eq!(route["executionOrder"], json!(["check"]));
        assert_eq!(route["stage"], "release");
        assert_eq!(route["headRevision"], revision);
        assert!(route["contractPath"].is_null());
        assert_eq!(git(&source, &["tag", "--list"]), "");
        assert!(!workflow.join("dist").exists());

        #[cfg(target_os = "linux")]
        {
            let runtime = workflow.join("target/release/ai-cockpit");
            fs::create_dir_all(runtime.parent().unwrap()).unwrap();
            crate::isolated_executable_copy::copy(
                env!("CARGO_BIN_EXE_ai-cockpit"),
                &runtime,
                std::time::Duration::from_secs(120),
            )
            .unwrap();
            write(workflow, manifest, b"incompatible workflow manifest");
            let result = Command::new(runtime)
                .current_dir(workflow)
                .args(["__release-source-quality-preflight", "dispatch-current"])
                .env("EXPECTED_RELEASE_SOURCE", &revision)
                .env("GITHUB_SHA", &revision)
                .env(
                    "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
                    envelope.plan_digest.as_str(),
                )
                .output()
                .unwrap();
            assert!(!result.status.success());
            assert!(
                String::from_utf8_lossy(&result.stderr)
                    .contains("unknown release source preflight operation"),
                "{result:?}"
            );
            assert!(!source.join("target/repository-gates.json").exists());
        }
    }

    #[test]
    fn normal_release_dispatch_rejects_another_manifest_before_running_gates() {
        use cockpit_protocol::{ReleasePlan, ReleasePlanEnvelope};

        let directory = tempfile::tempdir().unwrap();
        let workflow = directory.path();
        let source = workflow.join("release-source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "-q"]);
        git(&source, &["config", "user.name", "Fixture"]);
        git(
            &source,
            &["config", "user.email", "fixture@example.invalid"],
        );
        let manifest = "tests/ci/repository_gate_manifest.json";
        let stale_manifest = br#"{
            "schemaVersion":2,
            "gates":[
                {"category":"ci","command":["git","--version"],"id":"ci_hci_dependency_audit_cli","minimumProfile":"light"},
                {"category":"ci","command":["git","--help"],"id":"ci_hci_first_source_release_public_rerun","minimumProfile":"light"}
            ],
            "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
            "profileOrder":["light","standard","strict"],
            "releaseOwnedPatterns":["release/**"],
            "stageFloors":{"task":"light","pre_ci":"light","pull_request":"strict","merge":"strict","release":"strict"},
            "unknownProfile":"strict"
        }"#;
        write(&source, manifest, stale_manifest);
        let revision = commit(&source, "selected source");
        write(workflow, manifest, b"different current manifest");

        let envelope = ReleasePlanEnvelope::new(
            ReleasePlan::resolve_input(
                serde_json::from_value(json!({
                    "schemaVersion": 1,
                    "repositoryId": "ordinary-release-fixture",
                    "event": "workflow_dispatch",
                    "headRevision": revision,
                    "sourceRevision": revision,
                    "baseRevision": revision,
                    "workItemId": "WI-SELECTED-release",
                    "version": "1.2.3",
                    "toTag": "v1.2.3",
                    "publishCandidate": true
                }))
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        write(
            workflow,
            "target/release-input-preflight.json",
            &serde_json::to_vec(&envelope).unwrap(),
        );
        let plan_route = || {
            Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .current_dir(workflow)
                .args(["__release-source-quality-preflight", "plan-route"])
                .env("EXPECTED_RELEASE_SOURCE", &revision)
                .env("RELEASE_PLAN_DIGEST", envelope.plan_digest.as_str())
                .env("GITHUB_SHA", &revision)
                .env(
                    "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
                    envelope.plan_digest.as_str(),
                )
                .output()
                .unwrap()
        };
        let rejected = plan_route();
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr)
                .contains("release source requires the registered workflow manifest"),
            "{rejected:?}"
        );
        assert!(!source.join("target/repository-gates.json").exists());
        write(workflow, manifest, stale_manifest);
        let rejected = plan_route();
        assert!(!rejected.status.success(), "{rejected:?}");
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            stderr
                .contains("release native applicability inventory rejected before platform fanout"),
            "{stderr}"
        );
        for target in [
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "x86_64-apple-darwin",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ] {
            for gate in [
                "ci_hci_first_source_release_public_rerun",
                "ci_hci_dependency_audit_cli",
            ] {
                assert!(
                    stderr.contains(&format!(
                        "{target}: release applicability command changed for {gate}"
                    )),
                    "{stderr}"
                );
            }
        }
        assert!(!source.join("target/release-quality-route.json").exists());
        assert!(!workflow.join("target/release-quality-route.json").exists());
        assert!(!source.join("target/repository-gates.json").exists());
    }

    #[test]
    fn release_source_preflight_plans_a_strict_route_and_keeps_policy_failure_evidence() {
        use cockpit_protocol::{ReleasePlan, ReleasePlanEnvelope};

        let directory = tempfile::tempdir().unwrap();
        let workflow = directory.path();
        let source = workflow.join("release-source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "-q"]);
        git(&source, &["config", "user.name", "Fixture"]);
        git(
            &source,
            &["config", "user.email", "fixture@example.invalid"],
        );
        write(&source, "tests/ci/repository_gate_manifest.json", br#"{
            "schemaVersion":2,
            "gates":[{"category":"ci","command":["git","--version"],"id":"check","minimumProfile":"light"}],
            "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
            "profileOrder":["light","standard","strict"],
            "releaseOwnedPatterns":["release/**"],
            "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
            "unknownProfile":"strict"
        }"#);
        write(
            workflow,
            "tests/ci/repository_gate_manifest.json",
            &fs::read(source.join("tests/ci/repository_gate_manifest.json")).unwrap(),
        );
        write(&source, ".gitignore", b"/target/\n");
        let base = commit(&source, "manifest");
        write(&source, "docs/guide.md", b"release documentation");
        let revision = commit(&source, "selected release source");
        let envelope = ReleasePlanEnvelope::new(
            ReleasePlan::resolve_input(
                serde_json::from_value(json!({
                    "schemaVersion": 1,
                    "repositoryId": "ordinary-release-fixture",
                    "event": "workflow_dispatch",
                    "headRevision": revision,
                    "sourceRevision": revision,
                    "baseRevision": base,
                    "workItemId": "WI-SELECTED-release",
                    "version": "1.2.3",
                    "toTag": "v1.2.3",
                    "publishCandidate": true
                }))
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        write(
            workflow,
            "target/release-input-preflight.json",
            &serde_json::to_vec(&envelope).unwrap(),
        );
        let call = |mode: &str, baseline: &str, expected: &str| {
            Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .current_dir(workflow)
                .args(["__release-source-quality-preflight", mode])
                .env("GITHUB_WORKFLOW_SHA", baseline)
                .env("RELEASE_PLAN_DIGEST", envelope.plan_digest.as_str())
                .env("SOURCE_REVISION", expected)
                .output()
                .unwrap()
        };
        let planned = call("plan-route", &base, &revision);
        assert!(planned.status.success(), "{planned:?}");
        let receipt = |file: &str| -> serde_json::Value {
            serde_json::from_slice(&fs::read(workflow.join("target").join(file)).unwrap()).unwrap()
        };
        let route = receipt("release-quality-route.json");
        assert_eq!(route["selectedProfile"], "strict");
        assert_eq!(route["stage"], "release");
        assert_eq!(route["headRevision"], revision);
        let binding = receipt("release-governance-binding.json");
        assert_eq!(
            binding["sourceVerification"]["releaseSourceRevision"],
            revision
        );
        assert_eq!(binding["governance"]["workItemId"], "WI-SELECTED-release");
        let verified = call("enforce-source-policy", &base, &revision);
        assert!(verified.status.success(), "{verified:?}");
        for (policy_base, expected, failure) in [
            (
                "unavailable",
                revision.as_str(),
                "rust_only_source_policy_baseline_unavailable",
            ),
            (
                base.as_str(),
                base.as_str(),
                "rust_only_source_route_binding_invalid",
            ),
        ] {
            let rejected = call("enforce-source-policy", policy_base, expected);
            assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
            assert_eq!(
                receipt("release-preflight-failure.json")["failureCode"],
                failure
            );
        }
    }

    #[test]
    fn release_plan_resolution_workspace_versions_use_a_cold_cache_and_bind_exact_source() {
        let fixture = tempfile::tempdir().unwrap();
        let workspace = fixture.path().canonicalize().unwrap();
        let source = workspace.join("release-source");
        fs::create_dir(&source).unwrap();
        let cargo_home = workspace.join("empty-cargo-home");
        fs::create_dir(&cargo_home).unwrap();
        git(&source, &["init", "-q"]);
        git(&source, &["config", "user.name", "Fixture"]);
        git(
            &source,
            &["config", "user.email", "fixture@example.invalid"],
        );
        write(
            &source,
            "Cargo.toml",
            b"[workspace]\nmembers=['cli','lib']\nresolver='3'\n",
        );
        write(
            &source,
            "cli/Cargo.toml",
            b"[package]\nname='cockpit-cli'\nversion='1.2.3'\n[dependencies]\nhex='0.4'\n",
        );
        write(&source, "cli/src/lib.rs", b"");
        write(&source, "lib/src/lib.rs", b"");
        let cargo = std::path::Path::new(env!("CARGO"));
        let inherited_path = std::env::var_os("PATH").unwrap_or_default();
        let cargo_path = std::env::join_paths(
            std::iter::once(cargo.parent().unwrap().to_path_buf())
                .chain(std::env::split_paths(&inherited_path)),
        )
        .unwrap();
        let lock = |version: &str| {
            let lock = format!(
                r#"version = 4

[[package]]
name = "cockpit-cli"
version = "1.2.3"
dependencies = ["hex"]

[[package]]
name = "companion"
version = "{version}"

[[package]]
name = "hex"
version = "0.4.3"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "7f24254aa9a54b5c858eaee2f5bccdb46aaf0e486a595ed5fd8f86ba55232a70"
"#
            );
            write(&source, "Cargo.lock", lock.as_bytes());
        };
        let check = |selected: &str| {
            Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .current_dir(&workspace)
                .args(["__release-source-quality-preflight", "workspace-versions"])
                .env("EXPECTED_RELEASE_SOURCE", selected)
                .env("PATH", &cargo_path)
                .env("CARGO_HOME", &cargo_home)
                .env("CARGO_NET_OFFLINE", "true")
                .output()
                .unwrap()
        };
        write(
            &source,
            "lib/Cargo.toml",
            b"[package]\nname='companion'\nversion='1.2.3'\n",
        );
        lock("1.2.3");
        let initial = commit(&source, "aligned versions");
        let accepted = check(&initial);
        assert!(accepted.status.success(), "{accepted:?}");
        let version_only = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .current_dir(&source)
            .arg("workspace-version")
            .env("PATH", &cargo_path)
            .env("CARGO_HOME", &cargo_home)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(version_only.status.success(), "{version_only:?}");
        assert_eq!(version_only.stdout, b"1.2.3\n");
        assert!(!cargo_home.join("registry").exists());
        lock("1.2.4");
        let dirty = check(&initial);
        assert!(!dirty.status.success());
        assert!(String::from_utf8_lossy(&dirty.stderr).contains("unchanged Cargo manifests"));
        let stale_lock = commit(&source, "stale tracked member lock");
        let stale = check(&stale_lock);
        assert!(!stale.status.success());
        assert!(
            String::from_utf8_lossy(&stale.stderr)
                .contains("Cargo.lock has workspace package companion at 1.2.4, expected 1.2.3")
        );
        write(
            &source,
            "lib/Cargo.toml",
            b"[package]\nname='companion'\nversion='1.2.4'\n",
        );
        let mismatched = commit(&source, "changed companion version");
        let wrong_revision = check(&initial);
        assert!(!wrong_revision.status.success());
        assert!(
            String::from_utf8_lossy(&wrong_revision.stderr).contains("resolved source revision")
        );
        let rejected = check(&mismatched);
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr)
                .contains("workspace package companion has version 1.2.4, expected 1.2.3")
        );
    }

    #[test]
    fn historical_gate_runner_is_bound_to_selected_source_for_both_manifest_cases() {
        use cockpit_protocol::{ReleasePlan, ReleasePlanEnvelope, ReleaseRequestInput};
        use cockpit_verification::gate_plan::{GateManifest, GatePlanInput, plan_gate_route};

        const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
        const RUNNER: &str = "tests/ci/run_repository_gates.py";
        const CONTRACT: &str = ".ai/work-items/archive/WI-TEST-release.contract.json";
        let contract = br#"{"workItemId":"WI-TEST-release","risk":"high"}"#;
        let contract_digest = Digest::sha256_bytes(contract);
        let current = include_bytes!("../../../tests/ci/repository_gate_manifest.json");
        for (same_manifest, expected) in [(true, "legacy"), (false, "legacy"), (true, "native")] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            git(root, &["init", "-q"]);
            git(root, &["config", "user.name", "Fixture"]);
            git(root, &["config", "user.email", "fixture@example.invalid"]);
            write(root, "product.txt", b"base\n");
            let base = commit(root, "base");
            let mut source_manifest = current.to_vec();
            if !same_manifest {
                source_manifest.push(b'\n');
            }
            if expected == "legacy" {
                write(
                    root,
                    RUNNER,
                    b"# historical runner fixture, never executed\n",
                );
            }
            write(root, MANIFEST, &source_manifest);
            write(root, CONTRACT, contract);
            write(root, "Cargo.toml", b"[package]\nname = \"cockpit-cli\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[[bin]]\nname = \"ai-cockpit\"\npath = \"src/main.rs\"\n");
            write(
                root,
                "Cargo.lock",
                b"version = 4\n[[package]]\nname = \"cockpit-cli\"\nversion = \"0.0.0\"\n",
            );
            write(root, "src/main.rs", br#"
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let workspace = std::env::current_dir().unwrap();
    let source = workspace.join("release-source");
    let runtime = workspace.join("target/release/ai-cockpit");
    assert_eq!(std::env::var_os("AI_COCKPIT_ISOLATION_BIN").unwrap(), runtime.as_os_str());
    assert_eq!(&args[..3], ["__repository-gate-execute", "--hosted-session", "--repo"]);
    assert_eq!(args[3], source.to_str().unwrap());
    for (flag, expected) in [
        ("--manifest", source.join("tests/ci/repository_gate_manifest.json")),
        ("--route-receipt", source.join("target/release-quality-route.json")),
        ("--report", source.join("target/repository-gates.json")),
        ("--contract-gate-report", source.join("target/rust-contract-quality-gate.json")),
        ("--runtime-shadow-policy-bin", workspace.join("target/release/cockpit-runtime-shadow-policy")),
    ] {
        assert_eq!(args.windows(2).find(|pair| pair[0] == flag).unwrap()[1], expected.to_str().unwrap());
    }
    let digest = std::fs::read_to_string(workspace.join("target/release/cockpit-runtime-shadow-policy.sha256")).unwrap();
    assert_eq!(args.windows(2).find(|args| args[0] == "--runtime-shadow-policy-sha256").unwrap()[1], digest.trim_end());
    assert!(!args.iter().any(|arg| arg == "--release-plan"));
    let marker = source.join("target/historical-executor-invoked");
    use std::io::Write;
    std::fs::OpenOptions::new().write(true).create_new(true).open(marker).unwrap().write_all(b"once").unwrap();
    std::process::exit(21);
}
"#);
            let source = commit(root, "historical source");
            git(root, &["tag", "-a", "v1.1.0", "-m", "selected release"]);
            write(root, "product.txt", b"current workflow source\n");
            write(root, MANIFEST, current);
            let workflow = commit(root, "current workflow source");
            git(root, &["tag", "v1.2.0"]);
            git(root, &["checkout", "--detach", &source]);

            let make_plan = |version: &str| {
                let request: ReleaseRequestInput = serde_json::from_value(json!({
                    "schemaVersion": 1, "repositoryId": "repo-1", "event": "workflow_dispatch",
                    "headRevision": workflow, "sourceRevision": source, "baseRevision": base,
                    "version": version, "fromTag": "v1.0.0", "toTag": format!("v{version}"),
                    "workItemId": WORK_ITEM, "contractPath": CONTRACT, "contractDigest": contract_digest,
                    "recoveryEvidence": [{"class": "archived_recovery", "path": CONTRACT, "digest": contract_digest}],
                    "publishExistingTag": true, "postReleaseAcceptance": false, "closeOnly": false
                }))
                .unwrap();
                ReleasePlanEnvelope::new(ReleasePlan::resolve_input(request).unwrap()).unwrap()
            };
            let plan = make_plan("1.1.0");
            write(
                root,
                "target/plan.json",
                &serde_json::to_vec(&plan).unwrap(),
            );
            let manifest: GateManifest = serde_json::from_slice(&source_manifest).unwrap();
            let route_input = GatePlanInput {
                base_revision: base.clone(),
                head_revision: source.clone(),
                stage: "release".into(),
                risk: "high".into(),
                requested_profile: None,
                changed_paths: vec![MANIFEST.into()],
                manifest_digest: Digest::sha256_bytes(&source_manifest).to_string(),
                contract_path: Some(CONTRACT.into()),
                contract_digest: Some(contract_digest.to_string()),
                ..GatePlanInput::default()
            };
            let route = plan_gate_route(&manifest, &route_input).unwrap();
            write(
                root,
                "target/route.json",
                &serde_json::to_vec(&route).unwrap(),
            );
            let select = |plan_file: &str, envelope: &ReleasePlanEnvelope| {
                Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                    .args(["__select-historical-gate-runner", "--repo"])
                    .arg(root)
                    .args(["--plan", plan_file, "--route-receipt", "target/route.json"])
                    .env("GITHUB_ACTIONS", "true")
                    .env("GITHUB_SHA", &workflow)
                    .env(
                        "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
                        envelope.plan_digest.as_str(),
                    )
                    .output()
                    .unwrap()
            };
            let selected = select("target/plan.json", &plan);
            if expected == "legacy" {
                assert!(!selected.status.success(), "{selected:?}");
                assert!(selected.stdout.is_empty());
                assert!(
                    String::from_utf8_lossy(&selected.stderr)
                        .contains("retired Python gate runner"),
                    "{selected:?}"
                );
            } else {
                assert!(selected.status.success(), "{selected:?}");
                assert_eq!(String::from_utf8_lossy(&selected.stdout).trim(), expected);
            }

            let wrong_manifest = plan_gate_route(
                &manifest,
                &GatePlanInput {
                    manifest_digest: Digest::sha256_bytes(b"different manifest").to_string(),
                    ..route_input.clone()
                },
            )
            .unwrap();
            write(
                root,
                "target/route.json",
                &serde_json::to_vec(&wrong_manifest).unwrap(),
            );
            let manifest_error = select("target/plan.json", &plan);
            assert!(!manifest_error.status.success());
            assert!(String::from_utf8_lossy(&manifest_error.stderr).contains("manifest digest"));
            write(
                root,
                "target/route.json",
                &serde_json::to_vec(&route).unwrap(),
            );

            let mut incomplete_manifest = manifest.clone();
            let removable = incomplete_manifest
                .gates
                .iter()
                .position(|gate| {
                    !manifest
                        .gates
                        .iter()
                        .any(|candidate| candidate.depends_on.contains(&gate.id))
                })
                .expect("current manifest contains a leaf");
            incomplete_manifest.gates.remove(removable);
            let incomplete = plan_gate_route(&incomplete_manifest, &route_input).unwrap();
            write(
                root,
                "target/route.json",
                &serde_json::to_vec(&incomplete).unwrap(),
            );
            let incomplete_error = select("target/plan.json", &plan);
            assert!(!incomplete_error.status.success(), "{incomplete_error:?}");
            assert!(
                String::from_utf8_lossy(&incomplete_error.stderr)
                    .contains("complete gate inventory"),
                "{incomplete_error:?}"
            );
            write(
                root,
                "target/route.json",
                &serde_json::to_vec(&route).unwrap(),
            );

            let wrong_tag = make_plan("1.2.0");
            write(
                root,
                "target/wrong-tag.json",
                &serde_json::to_vec(&wrong_tag).unwrap(),
            );
            let tag_error = select("target/wrong-tag.json", &wrong_tag);
            assert!(!tag_error.status.success());
            assert!(String::from_utf8_lossy(&tag_error.stderr).contains("selected historical tag"));

            let missing = select("target/missing.json", &plan);
            assert!(!missing.status.success());
            assert!(String::from_utf8_lossy(&missing.stderr).contains("resolve release plan"));
            #[cfg(unix)]
            {
                let work = tempfile::tempdir().unwrap();
                let workspace = work.path().canonicalize().unwrap();
                let runtime = workspace.join("target/release/ai-cockpit");
                fs::create_dir_all(runtime.parent().unwrap()).unwrap();
                crate::isolated_executable_copy::copy(
                    env!("CARGO_BIN_EXE_ai-cockpit"),
                    &runtime,
                    std::time::Duration::from_secs(120),
                )
                .unwrap();
                let selected = workspace.join("release-source");
                git(
                    &workspace,
                    &[
                        "clone",
                        "--quiet",
                        "--no-local",
                        root.to_str().unwrap(),
                        "release-source",
                    ],
                );
                git(&selected, &["checkout", "--detach", &source]);
                write(
                    &selected,
                    "target/release-quality-route.json",
                    &serde_json::to_vec(&route).unwrap(),
                );
                write(
                    &workspace,
                    "target/release-input-preflight.json",
                    &serde_json::to_vec(&wrong_tag).unwrap(),
                );
                let rejection = Command::new(&runtime)
                    .current_dir(&workspace)
                    .args(["__release-source-quality-preflight", "dispatch-quality"])
                    .env("GITHUB_ACTIONS", "true")
                    .env("GITHUB_SHA", &workflow)
                    .env("EXPECTED_RELEASE_SOURCE", &source)
                    .env(
                        "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
                        wrong_tag.plan_digest.as_str(),
                    )
                    .output()
                    .unwrap();
                assert!(!rejection.status.success());
                assert!(
                    String::from_utf8_lossy(&rejection.stderr)
                        .contains("unknown release source preflight operation"),
                    "{rejection:?}"
                );
                assert!(
                    !selected
                        .join("target/release-input-preflight.json")
                        .exists()
                );
                assert!(!selected.join("target/release/ai-cockpit").exists());
                if expected == "native" {
                    let shadow = b"synthetic historical checker";
                    write(
                        &workspace,
                        "target/release/cockpit-runtime-shadow-policy",
                        shadow,
                    );
                    write(
                        &workspace,
                        "target/release/cockpit-runtime-shadow-policy.sha256",
                        format!("{}\n", Digest::sha256_bytes(shadow)).as_bytes(),
                    );
                    let runner = tempfile::tempdir().unwrap();
                    write(
                        &workspace,
                        "target/release-input-preflight.json",
                        &serde_json::to_vec(&plan).unwrap(),
                    );
                    let success = Command::new(&runtime)
                        .current_dir(&workspace)
                        .args(["__release-source-quality-preflight", "dispatch-quality"])
                        .env("GITHUB_ACTIONS", "true")
                        .env("GITHUB_SHA", &workflow)
                        .env("EXPECTED_RELEASE_SOURCE", &source)
                        .env("RUNNER_TEMP", runner.path())
                        .env(
                            "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
                            plan.plan_digest.as_str(),
                        )
                        .output()
                        .unwrap();
                    assert!(!success.status.success(), "{success:?}");
                    assert!(
                        String::from_utf8_lossy(&success.stderr)
                            .contains("unknown release source preflight operation")
                    );
                    assert!(!selected.join("target/historical-executor-invoked").exists());
                    assert!(fs::read_dir(runner.path()).unwrap().next().is_none());
                }
            }
            let wrong_binding = select("target/plan.json", &wrong_tag);
            assert!(!wrong_binding.status.success());
            assert!(
                String::from_utf8_lossy(&wrong_binding.stderr)
                    .contains("validated historical ReleasePlan")
            );

            git(root, &["checkout", "--detach", &workflow]);
            let current_source = select("target/plan.json", &plan);
            assert!(!current_source.status.success());
            assert!(
                String::from_utf8_lossy(&current_source.stderr).contains("selected historical tag")
            );
        }
    }

    #[test]
    fn release_plan_resolution_binds_archive_and_source_commits() {
        let fixture = Fixture::new();
        let output = fixture.run(WORK_ITEM);
        assert!(output.status.success(), "{output:?}");
        let plan: Value =
            serde_json::from_slice(&fs::read(fixture.directory.path().join("plan.json")).unwrap())
                .unwrap();
        let request = &plan["plan"]["request"];
        assert_eq!(request["headRevision"], fixture.head);
        assert_eq!(request["sourceRevision"], fixture.source);
        assert_eq!(request["contractDigest"], fixture.contract_digest);
        assert_eq!(request["contractDigest"], request["sourceContractDigest"]);
    }

    #[test]
    fn release_plan_resolution_accepts_historical_dotted_work_item_identity() {
        let id = "WI-TEST.release";
        let fixture = Fixture::new_for(id);
        let output = fixture.run(id);
        assert!(output.status.success(), "{output:?}");
        let plan: Value =
            serde_json::from_slice(&fs::read(fixture.directory.path().join("plan.json")).unwrap())
                .unwrap();
        assert_eq!(plan["plan"]["request"]["workItemId"], id);
        assert_eq!(plan["plan"]["request"]["sourceWorkItemId"], id);
    }

    #[test]
    fn archived_release_plan_requires_local_git_binding() {
        let fixture = Fixture::new();
        let repo = fixture.directory.path();
        let output = fixture.run(WORK_ITEM);
        assert!(output.status.success(), "{output:?}");
        let plan: Value =
            serde_json::from_slice(&fs::read(repo.join("plan.json")).unwrap()).unwrap();
        let request = &plan["plan"]["request"];
        let fields = [
            ("--repository-id", "repositoryId"),
            ("--head-revision", "headRevision"),
            ("--base-revision", "baseRevision"),
            ("--source-revision", "sourceRevision"),
            ("--from-tag", "fromTag"),
            ("--to-tag", "tag"),
            ("--work-item-id", "workItemId"),
            ("--source-work-item-id", "sourceWorkItemId"),
            ("--contract-path", "contractPath"),
            ("--contract-digest", "contractDigest"),
            ("--source-contract-path", "sourceContractPath"),
            ("--source-contract-digest", "sourceContractDigest"),
        ];
        let unresolved = repo.join("unbound.json");
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .current_dir(repo)
            .args([
                "__release-plan-from-fields",
                "--event",
                "workflow_dispatch",
                "--handoff-run-id",
                "",
                "--reuse-run-id",
                "",
                "--reuse-acceptance-run-id",
                "",
                "--publish-existing-tag",
                "false",
                "--publish-candidate",
                "true",
                "--post-release-acceptance",
                "false",
                "--close-only",
                "false",
                "--output",
            ])
            .arg(&unresolved);
        for (flag, field) in fields {
            command.args([flag, request[field].as_str().unwrap()]);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr)
                .contains("archive release requires a local Git binding")
        );
        assert!(!unresolved.exists());
    }

    #[test]
    fn release_plan_resolution_is_reproducible_and_rejects_incomplete_arguments() {
        let fixture = Fixture::new();
        let output = fixture.directory.path().join("plan.json");
        let first = fixture.run(WORK_ITEM);
        assert!(first.status.success(), "{first:?}");
        let expected = fs::read(&output).unwrap();
        let again = fixture.run(WORK_ITEM);
        assert!(again.status.success(), "{again:?}");
        assert_eq!(fs::read(&output).unwrap(), expected);
        let missing = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("__resolve-release-plan")
            .output()
            .unwrap();
        assert!(!missing.status.success(), "{missing:?}");
        assert!(String::from_utf8_lossy(&missing.stderr).contains("__resolve-release-plan"));
    }

    #[test]
    fn release_plan_resolution_rejects_retired_recovery_even_with_evidence() {
        let fixture = Fixture::new();
        let repo = fixture.directory.path();
        let output = repo.join("plan.json");
        let first = repo.join("first.json");
        let second = repo.join("second.json");
        fs::write(&first, b"ordinary fixture record one").unwrap();
        fs::write(&second, b"ordinary fixture record two").unwrap();
        let paths = [first, second];
        for available in [true, false] {
            if !available {
                fs::remove_file(&paths[1]).unwrap();
            }
            let mut command = fixture.command();
            command.args(["--publish-existing-tag", "true"]);
            for path in &paths {
                command.arg("--recovery-evidence").arg(path);
            }
            let resolved = command.output().unwrap();
            let report: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
            assert_eq!(resolved.status.code(), Some(2), "{resolved:?}");
            assert_eq!(report["failureCode"], "historical_release_recovery_retired");
            assert!(report.get("plan").is_none());
        }
    }

    #[test]
    fn release_plan_resolution_rejects_an_unrelated_source_work_item() {
        let fixture = Fixture::new();
        let output = fixture.run("WI-OTHER");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("source_work_item_id_mismatch"),
            "{output:?}"
        );
        let report: Value =
            serde_json::from_slice(&fs::read(fixture.directory.path().join("plan.json")).unwrap())
                .unwrap();
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failureCode"], "source_work_item_id_mismatch");
        assert_eq!(report["headRevision"], fixture.head);
        assert!(report.get("plan").is_none());
    }
    const FINISH_FILES: [&str; 6] = [
        "contract.json",
        "summary.json",
        "events.jsonl",
        "outcome.json",
        "task-report.json",
        "task-report.md",
    ];

    impl Fixture {
        fn root(&self) -> &Path {
            self.directory.path()
        }

        fn active(suffix: &str) -> String {
            format!(".ai/work-items/active/{WORK_ITEM}.{suffix}")
        }

        fn archived(suffix: &str) -> String {
            format!(".ai/work-items/archive/{WORK_ITEM}.{suffix}")
        }

        fn set_archived(&self, key: &str, suffix: &str, bytes: &[u8]) {
            write(self.root(), &Self::archived(suffix), bytes);
            let path = Self::archived("archive.json");
            let mut manifest: Value =
                serde_json::from_slice(&fs::read(self.root().join(&path)).unwrap()).unwrap();
            manifest["files"][format!("{key}Digest")] = json!(Digest::sha256_bytes(bytes));
            write(self.root(), &path, &serde_json::to_vec(&manifest).unwrap());
        }

        fn restore_archive_on_new_finish(&mut self) {
            let root = self.directory.path();
            self.source = git(root, &["rev-parse", "HEAD"]);
            git(
                root,
                &["checkout", &self.head, "--", ".ai/work-items/archive"],
            );
            for suffix in FINISH_FILES {
                let path = root.join(Self::active(suffix));
                if path.exists() {
                    fs::remove_file(path).unwrap();
                }
            }
        }

        fn native_guard(&self) -> Command {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            command
                .args(["__verify-release-transition", "--repo"])
                .arg(self.root())
                .args([
                    "--source",
                    &self.source,
                    "--merge",
                    &self.head,
                    "--work-item",
                    &self.work_item_id,
                ])
                .env("GIT_ALLOW_PROTOCOL", "file");
            command
        }

        fn verify_local(&self, accepted: bool, release_diagnostic: &str) {
            let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .args(["__candidate-archive-transition", "--repo"])
                .arg(self.root())
                .args([
                    "--source",
                    &self.source,
                    "--archive",
                    &self.head,
                    "--work-item",
                    WORK_ITEM,
                ])
                .env("GIT_ALLOW_PROTOCOL", "file")
                .output()
                .unwrap();
            assert_eq!(
                output.status.success(),
                accepted,
                "native transition: {output:?}"
            );
            if !accepted {
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains("archive transition rejected"),
                    "{output:?}"
                );
            }
            verify_release_transition(self.native_guard(), accepted, release_diagnostic);
        }
    }

    fn verify_release_transition(mut command: Command, accepted: bool, diagnostic: &str) {
        let output = command.output().unwrap();
        assert_eq!(
            output.status.success(),
            accepted,
            "release transition: {output:?}"
        );
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !accepted {
            assert!(
                stderr.starts_with("release transition rejected:"),
                "{output:?}"
            );
        }
        assert!(stderr.contains(diagnostic), "{output:?}");
    }

    #[test]
    fn release_plan_resolution_transition_accepts_exact_migrated_finish() {
        let fixture = Fixture::new();
        fixture.verify_local(true, "");
    }

    #[test]
    fn release_plan_resolution_transition_rejects_tampered_finish_with_updated_manifest() {
        let mut fixture = Fixture::new();
        fixture.set_archived("events", "events.jsonl", b"{\"type\":\"forged\"}\n");
        fixture.head = commit(fixture.root(), "modify isolated archived events");
        fixture.verify_local(
            false,
            "archive-stage events.jsonl bytes are not the exact normalized finish-stage artifact",
        );
    }

    #[test]
    fn release_plan_resolution_transition_rejects_partially_or_wholly_missing_finish_records() {
        for missing in [&FINISH_FILES[2..3], &FINISH_FILES[2..]] {
            let mut fixture = Fixture::new();
            git(
                fixture.root(),
                &["checkout", "-q", "--detach", &fixture.source],
            );
            for suffix in missing {
                fs::remove_file(fixture.root().join(Fixture::active(suffix))).unwrap();
            }
            commit(fixture.root(), "omit finish records in isolated source");
            fixture.restore_archive_on_new_finish();
            fixture.head = commit(fixture.root(), "archive incomplete isolated source");
            fixture.verify_local(false, "changed paths outside its exact approved set");
        }
    }

    #[test]
    fn release_plan_resolution_transition_rejects_product_and_policy_drift() {
        for path in ["product.txt", ".ai/cockpit.toml"] {
            let mut fixture = Fixture::new();
            write(fixture.root(), path, b"unexpected content\n");
            fixture.head = commit(fixture.root(), "drift outside archive paths");
            fixture.verify_local(false, "");
        }
    }

    #[test]
    fn release_plan_resolution_transition_rejects_unbound_archive_bytes() {
        let mut fixture = Fixture::new();
        write(
            fixture.root(),
            &Fixture::archived("outcome.json"),
            b"{\"forged\":true}\n",
        );
        fixture.head = commit(fixture.root(), "alter outcome without its manifest");
        fixture.verify_local(false, "");
    }

    #[test]
    fn release_plan_resolution_transition_rejects_reversed_ancestry_and_merge_finish() {
        let mut reversed = Fixture::new();
        std::mem::swap(&mut reversed.source, &mut reversed.head);
        reversed.verify_local(false, "");
        let mut merged = Fixture::new();
        let tree = git(
            merged.root(),
            &["rev-parse", &format!("{}^{{tree}}", merged.source)],
        );
        let parent = git(
            merged.root(),
            &["rev-parse", &format!("{}^", merged.source)],
        );
        merged.source = git(
            merged.root(),
            &[
                "commit-tree",
                &tree,
                "-p",
                &merged.source,
                "-p",
                &parent,
                "-m",
                "isolated merge finish",
            ],
        );
        merged.verify_local(false, "lifecycle revision must have exactly one parent");
    }

    #[test]
    fn release_plan_resolution_transition_rejects_foreign_contract_even_if_archive_matches() {
        let mut fixture = Fixture::new();
        git(
            fixture.root(),
            &["checkout", "-q", "--detach", &fixture.source],
        );
        let bytes = serde_json::to_vec(&json!({
            "workItemId":WORK_ITEM,"repositoryId":"foreign","state":"implementation_active"
        }))
        .unwrap();
        write(fixture.root(), &Fixture::active("contract.json"), &bytes);
        commit(fixture.root(), "isolated foreign Contract");
        fixture.restore_archive_on_new_finish();
        fixture.set_archived("contract", "contract.json", &bytes);
        fixture.head = commit(fixture.root(), "archive foreign Contract");
        fixture.verify_local(false, "");
    }

    #[test]
    fn release_plan_resolution_transition_rejects_removing_predecessor_projection_policy() {
        let mut fixture = Fixture::new();
        git(
            fixture.root(),
            &[
                "checkout",
                "-q",
                "--detach",
                &format!("{}^", fixture.source),
            ],
        );
        write(
            fixture.root(),
            &Fixture::active("summary.json"),
            br#"{"taskOutcomeProjectionPolicy":{"schemaVersion":1}}"#,
        );
        commit(fixture.root(), "isolated predecessor policy");
        git(
            fixture.root(),
            &["checkout", &fixture.source, "--", ".ai/work-items/active"],
        );
        commit(fixture.root(), "remove projection policy at finish");
        fixture.restore_archive_on_new_finish();
        fixture.head = commit(fixture.root(), "archive finish lacking predecessor policy");
        verify_release_transition(
            fixture.native_guard(),
            false,
            "pre-finish projection policy is invalid",
        );
    }

    #[test]
    fn release_plan_resolution_transition_selector_preserves_source_contract_identity() {
        let fixture = Fixture::new();
        let path = fixture.root().join("selection.json");
        let invocation = || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            command
                .arg("__resolve-work-item")
                .arg("--repo")
                .arg(fixture.root())
                .args([
                    "--event",
                    "workflow_dispatch",
                    "--head",
                    &fixture.head,
                    "--to-tag",
                    "v1.1.0",
                    "--publish-candidate",
                    "true",
                    "--work-item-id",
                    WORK_ITEM,
                    "--source-work-item-id",
                    WORK_ITEM,
                    "--release-source-revision",
                    &fixture.source,
                    "--output",
                ])
                .arg(&path)
                .env("GIT_ALLOW_PROTOCOL", "file");
            command
        };
        for obsolete_override in ["--transition-verifier-bin", "--transition-verifier-sha256"] {
            let output = invocation()
                .args([obsolete_override, "unused"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(64), "{output:?}");
            assert!(!path.exists(), "invalid override wrote a selection");
        }
        let output = invocation().output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let result: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(result["releaseSourceRevision"], fixture.source);
        assert_eq!(result["sourceWorkItemId"], WORK_ITEM);
        assert_eq!(result["contractDigest"], result["sourceContractDigest"]);
    }

    #[test]
    fn release_plan_resolution_transition_checks_all_offline_provider_bindings() {
        for work_item_id in [WORK_ITEM, "WI-TEST.release"] {
            for (repository, pr_has_archive, default_has_merge, accepted, diagnostic) in [
                ("example/repo", true, true, true, ""),
                (
                    "foreign/repo",
                    true,
                    true,
                    false,
                    "provider identity mismatch",
                ),
                ("example/repo", false, true, false, ""),
                ("example/repo", true, false, false, ""),
            ] {
                let mut fixture = Fixture::new_for(work_item_id);
                let pr_head = if pr_has_archive {
                    fixture.head.clone()
                } else {
                    fixture.source.clone()
                };
                git(
                    fixture.root(),
                    &["commit", "--allow-empty", "-qm", "isolated provider merge"],
                );
                fixture.head = git(fixture.root(), &["rev-parse", "HEAD"]);
                let provider = json!({"number":1,"html_url":"https://github.com/example/repo/pull/1",
                "state":"closed","merged":true,"merge_commit_sha":fixture.head,
                "base":{"ref":"main","repo":{"full_name":repository}},
                "head":{"ref":"release-test","sha":pr_head,"repo":{"full_name":repository}}});
                let path = fixture.root().join("fixture-provider.json");
                fs::write(&path, serde_json::to_vec(&provider).unwrap()).unwrap();
                let default = if default_has_merge {
                    &fixture.head
                } else {
                    &fixture.source
                };
                let mut command = fixture.native_guard();
                command
                    .args([
                        "--provider-repository",
                        "example/repo",
                        "--provider-pr-json",
                    ])
                    .arg(&path)
                    .args(["--provider-default-head", default]);
                verify_release_transition(command, accepted, diagnostic);
            }
        }
    }

    #[test]
    fn archived_release_provider_stdin_preserves_registered_file_acceptance_and_refusal() {
        use std::{io::Write, process::Stdio};

        let mut fixture = Fixture::new();
        let review = fixture.head.clone();
        git(
            fixture.root(),
            &["commit", "--allow-empty", "-qm", "isolated provider merge"],
        );
        fixture.head = git(fixture.root(), &["rev-parse", "HEAD"]);
        let receipt = fixture.root().join("fixture-provider.json");
        for accepted in [true, false] {
            let repository = if accepted {
                "example/repo"
            } else {
                "foreign/repo"
            };
            let provider = json!({"number":1,"html_url":"https://github.com/example/repo/pull/1",
            "state":"closed","merged":true,"merge_commit_sha":fixture.head,
            "base":{"ref":"main","repo":{"full_name":repository}},
            "head":{"ref":"release-test","sha":review,"repo":{"full_name":repository}}});
            let body = serde_json::to_vec(&provider).unwrap();
            fs::write(&receipt, &body).unwrap();
            let command = |path| {
                let mut command = fixture.native_guard();
                command
                    .args([
                        "--provider-repository",
                        "example/repo",
                        "--provider-pr-json",
                    ])
                    .arg(path)
                    .args(["--provider-default-head", &fixture.head]);
                command
            };
            let from_file = command(receipt.as_path()).output().unwrap();
            let mut child = command(std::path::Path::new("-"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(&body).unwrap();
            let from_pipe = child.wait_with_output().unwrap();
            assert_eq!(from_file.status.success(), accepted, "{from_file:?}");
            assert_eq!(
                from_pipe.status.code(),
                from_file.status.code(),
                "{from_pipe:?}"
            );
            assert_eq!(from_pipe.stdout, from_file.stdout);
            assert_eq!(from_pipe.stderr, from_file.stderr);
            if !accepted {
                assert!(
                    String::from_utf8_lossy(&from_pipe.stderr)
                        .contains("provider identity mismatch")
                );
            }
            assert_eq!(fs::read(&receipt).unwrap(), body);
            assert!(
                !fixture
                    .root()
                    .join("target/release-provider-pr.json")
                    .exists()
            );
            assert!(!fixture.root().join(".git/FETCH_HEAD").exists());
        }
    }

    #[test]
    fn release_plan_resolution_transition_rejects_partial_provider_binding() {
        let fixture = Fixture::new();
        let mut command = fixture.native_guard();
        command.args(["--provider-repository", "example/repo"]);
        verify_release_transition(
            command,
            false,
            "provider repository, PR response and default branch head must be supplied together",
        );
    }

    enum RetryDefect {
        None,
        MissingPending,
        WrongState,
        MissingDecision,
        WrongDigest,
        SuccessorDecision,
        ForeignWorkItem,
        Unconsumed,
        ForeignPath,
    }

    fn retry_fixture(defect: RetryDefect) -> Fixture {
        let mut fixture = Fixture::new();
        let root = fixture.root();
        let source = fixture.source.clone();
        let summary_path = Fixture::active("summary.json");
        git(root, &["checkout", "-q", "--detach", &format!("{source}^")]);
        let decision_path = if matches!(defect, RetryDefect::ForeignPath) {
            ".ai/decisions/WI-OTHER.recovery.json".to_owned()
        } else {
            format!(".ai/decisions/{WORK_ITEM}.recovery.json")
        };
        let decision = json!({
            "decisionId":"work-item-recovery",
            "decision":if matches!(defect, RetryDefect::SuccessorDecision) {"successor"} else {"retry"},
            "workItemId":if matches!(defect, RetryDefect::ForeignWorkItem) {"WI-OTHER"} else {WORK_ITEM},
            "predecessorWorkItemId":WORK_ITEM,
        });
        let decision_bytes = serde_json::to_vec(&decision).unwrap();
        let digest = if matches!(defect, RetryDefect::WrongDigest) {
            format!("sha256:{}", "f".repeat(64))
        } else {
            Digest::sha256_bytes(&decision_bytes).to_string()
        };
        let mut parent = json!({
            "state":if matches!(defect, RetryDefect::WrongState) {"finish_ready"} else {"checkpointed"},
            "recoveryRetryDecisionPath":decision_path,"recoveryRetryDecisionDigest":digest,
            "lifecycleFacts":{"taskOutcomeProjectionFinishBinding":{"earlier":"finish"}},
            "taskOutcomeProjectionPolicy":{"earlier":"policy"}
        });
        if !matches!(defect, RetryDefect::MissingPending) {
            parent["recoveryRetryPending"] = json!(true);
        }
        write(root, &summary_path, &serde_json::to_vec(&parent).unwrap());
        if !matches!(defect, RetryDefect::MissingDecision) {
            write(root, &decision_path, &decision_bytes);
        }
        commit(root, "isolated retry predecessor");

        git(root, &["checkout", &source, "--", ".ai/work-items/active"]);
        let report = fs::read(root.join(Fixture::active("task-report.json"))).unwrap();
        let markdown = fs::read(root.join(Fixture::active("task-report.md"))).unwrap();
        let policy = json!({
            "schemaVersion":1,"repositoryId":format!("sha256:{}", "a".repeat(64)),
            "workItemId":WORK_ITEM,"contractDigest":format!("sha256:{}", "1".repeat(64)),
            "sourceSnapshotDigest":format!("sha256:{}", "2".repeat(64)),
            "producerRuntimeVersion":"1.1.1","producerRuntimeDigest":format!("sha256:{}", "3".repeat(64)),
            "jsonFormat":"ai-cockpit.task-outcome","jsonSchemaVersion":1,
            "markdownRenderer":"ai-cockpit.task-outcome-markdown","markdownRendererVersion":2,
        });
        let ordered_policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
            serde_json::from_value(policy.clone()).expect("fixture projection policy");
        let mut summary = json!({
            "taskOutcomeProjectionPolicy":policy,
            "lifecycleFacts":{"taskOutcomeProjectionFinishBinding":{
                "schemaVersion":1,
                "projectionPolicyDigest":Digest::sha256_bytes(&serde_json::to_vec(&ordered_policy).unwrap()),
                "taskReportJsonDigest":Digest::sha256_bytes(&report),
                "taskReportMarkdownDigest":Digest::sha256_bytes(&markdown),
            }}
        });
        if !matches!(defect, RetryDefect::Unconsumed) {
            summary["recoveryRetryConsumed"] =
                json!({"decisionPath":decision_path,"decisionDigest":digest});
        }
        let summary = serde_json::to_vec(&summary).unwrap();
        let mut outcome = json!({"state":"verified","taskOutcomeReport":serde_json::from_slice::<Value>(&report).unwrap()});
        write(root, &summary_path, &summary);
        write(
            root,
            &Fixture::active("outcome.json"),
            &serde_json::to_vec(&outcome).unwrap(),
        );
        commit(root, "finish after isolated retry");
        fixture.restore_archive_on_new_finish();
        outcome["taskReportDigest"] = json!(Digest::sha256_bytes(&report));
        outcome["taskReportMarkdownDigest"] = json!(Digest::sha256_bytes(&markdown));
        fixture.set_archived("summary", "summary.json", &summary);
        fixture.set_archived(
            "outcome",
            "outcome.json",
            &serde_json::to_vec_pretty(&outcome).unwrap(),
        );
        fixture.head = commit(fixture.root(), "archive isolated retry");
        fixture
    }

    #[test]
    fn release_plan_resolution_transition_accepts_decision_bound_retry() {
        verify_release_transition(retry_fixture(RetryDefect::None).native_guard(), true, "");
    }

    #[test]
    fn release_plan_resolution_transition_rejects_each_unbound_retry_variant() {
        for defect in [
            RetryDefect::MissingPending,
            RetryDefect::WrongState,
            RetryDefect::MissingDecision,
            RetryDefect::WrongDigest,
            RetryDefect::SuccessorDecision,
            RetryDefect::ForeignWorkItem,
            RetryDefect::Unconsumed,
            RetryDefect::ForeignPath,
        ] {
            let diagnostic = if matches!(defect, RetryDefect::MissingDecision) {
                "archive transition requires a regular committed record"
            } else {
                "pre-finish projection policy is invalid"
            };
            verify_release_transition(retry_fixture(defect).native_guard(), false, diagnostic);
        }
    }
}

#[test]
fn native_helper_stages_only_the_compiled_lane_binary() {
    let (lane, wrong) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "x86_64") => ("macos-x86_64", "macos-arm64"),
        ("macos", "aarch64") => ("macos-arm64", "macos-x86_64"),
        ("linux", "x86_64") => ("ubuntu-x86_64", "ubuntu-arm64"),
        ("linux", "aarch64") => ("ubuntu-arm64", "ubuntu-x86_64"),
        ("windows", "x86_64") => ("windows-x86_64", "ubuntu-x86_64"),
        _ => return,
    };
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let basename = format!("cockpit-release{}", std::env::consts::EXE_SUFFIX);
    let build = root.join("target/release-helper-build/release-helper");
    fs::create_dir_all(&build).unwrap();
    let compiled = build.join(&basename);
    crate::isolated_executable_copy::copy(
        env!("CARGO_BIN_EXE_cockpit-release"),
        &compiled,
        std::time::Duration::from_secs(120),
    )
    .unwrap();
    let run = |executable: &std::path::Path, lane| {
        Command::new(executable)
            .current_dir(root)
            .args(["seal-platform-helper", "--lane", lane])
            .output()
            .unwrap()
    };
    assert!(!run(&compiled, wrong).status.success());
    assert!(!root.join("tools").exists());
    assert!(
        !run(
            std::path::Path::new(env!("CARGO_BIN_EXE_cockpit-release")),
            lane
        )
        .status
        .success()
    );
    assert!(!root.join("tools").exists());
    let result = run(&compiled, lane);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let tools = root.join("tools");
    let digest = cockpit_release::manifest::sha256_file(&compiled).unwrap();
    assert_eq!(
        cockpit_release::manifest::sha256_file(&tools.join(&basename)).unwrap(),
        digest
    );
    assert_eq!(
        fs::read_to_string(tools.join("cockpit-release.sha256")).unwrap(),
        format!("{digest}  {basename}\n")
    );
    assert!(!build.join("cockpit-release.sha256").exists());
}
