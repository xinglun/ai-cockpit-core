#![cfg(unix)]

#[path = "support/adopter_workflow.rs"]
mod adopter_workflow;
#[path = "support/native_fixture.rs"]
mod native_fixture;

use serde_json::{Value, json};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn upgrade_prepares_staged_public_and_resumed_assets_with_the_shared_rust_services() {
    use cockpit_release::archive::{ArchiveTarget, PackageInput, package_archive};

    const TARGET: &str = "x86_64-unknown-linux-gnu";
    const FOCAL_TAG: &str = "v9.8.7";
    let fixture = tempfile::tempdir().expect("upgrade preparation fixture");
    let source = fixture.path().join("source");
    let commit = init_upgrade_source(&source);
    let tools = fixture.path().join("bin");
    let rustup_home = fixture.path().join("rustup-home");
    fs::create_dir(&tools).unwrap();
    fs::create_dir(&rustup_home).unwrap();
    native_fixture::compile(
        &tools,
        "rustup",
        r#"
        fn main() {
            if std::env::args().skip(1).collect::<Vec<_>>() != ["show", "active-toolchain"] {
                std::process::exit(96);
            }
            println!("fixture-toolchain");
        }
    "#,
    );
    native_fixture::compile(
        &tools,
        "curl",
        r#"
        use std::{env, fs::{self, OpenOptions}, io::{self, Write}, path::PathBuf, process};
        fn main() -> io::Result<()> {
            let url = env::args().skip(1).last().unwrap_or_default();
            let root = PathBuf::from(env::var_os("FIXTURE_ASSETS").unwrap());
            let path = if let Some(tag) = url.strip_prefix("https://api.github.com/repos/fixture/project/releases/tags/") {
                io::copy(&mut io::stdin().lock(), &mut io::sink())?;
                root.join(tag).join("release.json")
            } else if let Some((tag, asset)) = url.strip_prefix("https://github.com/fixture/project/releases/download/")
                .and_then(|suffix| suffix.rsplit_once('/')) {
                writeln!(OpenOptions::new().create(true).append(true).open(env::var_os("ASSET_DOWNLOADS").unwrap())?, "{url}")?;
                root.join(tag).join(asset)
            } else {
                process::exit(96);
            };
            io::copy(&mut fs::File::open(path)?, &mut io::stdout().lock())?;
            Ok(())
        }
    "#,
    );
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(tools).chain(std::env::split_paths(&inherited)))
            .unwrap();
    let document = fixture.path().join("fixture-document");
    fs::write(&document, "ordinary fixture\n").unwrap();

    for (case, origin, failure) in [
        ("matching", "staged", None),
        (
            "wrong-source",
            "staged",
            Some("release manifest commit does not match source checkout HEAD"),
        ),
        ("historical-public", "public", None),
        ("historical-resume", "resume", None),
        (
            "resume-checksum-mismatch",
            "resume",
            Some("from archive SHA256SUMS mismatch"),
        ),
        (
            "public-version-mismatch",
            "public",
            Some("from binary version mismatch"),
        ),
    ] {
        let staged = origin == "staged";
        let resume = origin == "resume";
        let pin_rejected = case == "public-version-mismatch";
        let label = if staged { "to" } else { "from" };
        let (from, to) = if staged {
            ("v9.8.6", FOCAL_TAG)
        } else {
            (FOCAL_TAG, "v9.8.8")
        };
        let run = fixture.path().join(case);
        let output = run.join("output");
        let tmp = run.join("tmp");
        let cache = output.join(".resume-cache");
        let probe = run.join("probe");
        let downloads = run.join("downloads");
        let copies = run.join("candidate-copies");
        for directory in [&output, &tmp] {
            fs::create_dir_all(directory).unwrap();
        }
        if resume {
            fs::create_dir(&cache).unwrap();
            for name in ["phase-identity.json", "phase-receipts.json"] {
                fs::write(output.join(name), b"{}\n").unwrap();
            }
        }
        let mut focal_digest = String::new();
        for (asset_label, tag) in [("from", from), ("to", to)] {
            let directory = run.join(tag);
            fs::create_dir(&directory).unwrap();
            let version = tag.strip_prefix('v').unwrap();
            let name = if staged && tag == FOCAL_TAG {
                "ai-cockpit"
            } else {
                "historical-runtime"
            };
            let pin_version = if pin_rejected && tag == FOCAL_TAG {
                "9.8.6"
            } else {
                version
            };
            let executable = native_fixture::compile(
                &directory,
                "fixture-runtime",
                &format!(
                    r#"
                use std::{{env, fs::OpenOptions, io::Write, process}};
                fn main() {{
                    let mut args = env::args().skip(1);
                    match args.next().as_deref() {{
                        Some("--version") => {{
                            writeln!(OpenOptions::new().create(true).append(true)
                                .open(env::var_os("RUNTIME_PROBE").unwrap()).unwrap(), "{{}}", {tag:?}).unwrap();
                            println!("{{}} {{}}", {name:?}, {pin_version:?});
                        }}
                        Some("isolation-manifest") if args.next().as_deref() == Some("--help") =>
                            println!("--source-checkout-output"),
                        Some("isolation-manifest") => process::exit(73),
                        _ => process::exit(96),
                    }}
                }}
            "#
                ),
            );
            let archive = package_archive(
                &PackageInput {
                    executable,
                    license: document.clone(),
                    readme: document.clone(),
                    target: ArchiveTarget::from_rust_target(TARGET).unwrap(),
                },
                &directory.join(format!("ai-cockpit-{tag}-{TARGET}.tar.gz")),
            )
            .expect("canonical fixture archive");
            let assets = [
                archive.filename.as_str(),
                "release-manifest.json",
                "SHA256SUMS",
            ];
            let public_assets: Vec<_> = assets
                .iter()
                .map(|name| json!({
                    "name": name,
                    "browser_download_url": format!("https://github.com/fixture/project/releases/download/{tag}/{name}")
                }))
                .collect();
            fs::write(
                directory.join("release.json"),
                json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": public_assets}).to_string(),
            )
            .unwrap();
            let mut manifest = json!({
                "tag": tag, "version": version,
                "artifacts": [{"target": TARGET, "archive": {"sha256": archive.sha256}}]
            });
            if asset_label == "to" {
                manifest["commit"] = if case == "wrong-source" {
                    json!("2222222222222222222222222222222222222222")
                } else {
                    json!(commit)
                };
            }
            if staged && tag == FOCAL_TAG {
                manifest["artifacts"][0]["archive"]["filename"] = json!(archive.filename);
            }
            fs::write(
                directory.join("release-manifest.json"),
                manifest.to_string(),
            )
            .unwrap();
            let checksum = if case == "resume-checksum-mismatch" && tag == FOCAL_TAG {
                "0".repeat(64)
            } else {
                archive.sha256.clone()
            };
            fs::write(
                directory.join("SHA256SUMS"),
                format!("{checksum}  {}\n", archive.filename),
            )
            .unwrap();
            if resume {
                for asset in assets {
                    fs::copy(
                        directory.join(asset),
                        cache.join(format!("{asset_label}-{asset}")),
                    )
                    .unwrap();
                }
            }
            if tag == FOCAL_TAG {
                focal_digest = archive.sha256;
            }
        }

        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .args([
                "adopter-upgrade-acceptance",
                "--repository",
                "fixture/project",
                "--from-tag",
                from,
                "--to-tag",
                to,
                "--target",
                TARGET,
                "--source-repo",
            ])
            .arg(&source)
            .arg("--output")
            .arg(&output)
            .env("PATH", &path)
            .env("TMPDIR", &tmp)
            .env("RUSTUP_HOME", &rustup_home)
            .env("FIXTURE_ASSETS", &run)
            .env("RUNTIME_PROBE", &probe)
            .env("ASSET_DOWNLOADS", &downloads)
            .env("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER", &copies)
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN");
        if staged {
            command.arg("--to-candidate-dir").arg(run.join(to));
        }
        if resume {
            command.arg("--resume");
        }
        let result = command.output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(if failure.is_some() { 1 } else { 73 }),
            "{case}: {result:?}"
        );
        if staged {
            assert_eq!(
                fs::read_to_string(copies).unwrap(),
                "to-candidate-artifact-copy\n"
            );
        } else {
            assert!(!copies.exists());
        }
        if resume {
            assert!(!downloads.exists());
        }
        let fetched = fs::read_to_string(downloads).unwrap_or_default();
        let focal_urls: Vec<_> = fetched
            .lines()
            .filter(|url| url.contains("/releases/download/v9.8.7/"))
            .collect();
        assert_eq!(focal_urls.len(), if origin == "public" { 3 } else { 0 });
        let probes = fs::read_to_string(probe).unwrap_or_default();
        let focal_probes = probes.lines().filter(|tag| *tag == FOCAL_TAG).count();
        assert_eq!(focal_probes, usize::from(failure.is_none() || pin_rejected));

        let acceptance = read_json(&output, "acceptance.json");
        let steps = acceptance["steps"].as_array().unwrap();
        let pin_name = format!("{label}-release-pin");
        let pin_steps: Vec<_> = steps
            .iter()
            .filter(|step| step["name"] == pin_name)
            .collect();
        let runtime_report = output.join(format!("{label}-runtime.json"));
        if let Some(failure) = failure {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(failure),
                "{case}: {result:?}"
            );
            assert_eq!(
                output
                    .join(format!("{label}-release-manifest.json"))
                    .exists(),
                pin_rejected,
                "verification evidence is retained when only the pin fails"
            );
            assert!(!runtime_report.exists());
            assert!(pin_steps.is_empty());
        } else {
            let report = read_json(&output, &format!("{label}-runtime.json"));
            assert_eq!(report["archiveDigest"], format!("sha256:{focal_digest}"));
            assert_eq!(report["version"], "9.8.7");
            assert_eq!(report["stagedCandidate"], staged);
            assert_eq!(report["releasePublished"], !staged);
            let archive_name = format!("ai-cockpit-{FOCAL_TAG}-{TARGET}.tar.gz");
            let expected_source = match origin {
                "staged" => format!("workflow-artifact:ai-cockpit-candidate/{archive_name}"),
                "resume" => format!("resume-cache:{archive_name}"),
                _ => format!(
                    "https://github.com/fixture/project/releases/download/{FOCAL_TAG}/{archive_name}"
                ),
            };
            assert_eq!(report["downloadSource"], expected_source);
            assert_eq!(
                pin_steps,
                vec![&json!({"name": pin_name, "state": "passed"})]
            );
            assert_eq!(
                acceptance["failureReason"],
                "command exited with status 73: source verification"
            );
        }
        check_checksums(&output);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn init_upgrade_source(source: &Path) -> String {
    fs::create_dir(source).unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "isolated test",
        ],
    ] {
        let result = Command::new("git")
            .args(args)
            .current_dir(source)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    fs::create_dir(source.join(".ai")).unwrap();
    fs::write(
        source.join(".ai/project.json"),
        json!({"repositoryId": format!("sha256:{}", "1".repeat(64))}).to_string(),
    )
    .unwrap();
    let head = Command::new("git")
        .args(["rev-parse", "HEAD^{commit}"])
        .current_dir(source)
        .output()
        .unwrap();
    assert!(head.status.success(), "{head:?}");
    String::from_utf8(head.stdout).unwrap().trim_end().into()
}

fn assert_order(source: &str, expected: &[&str]) {
    let mut remaining = source;
    for token in expected {
        remaining = remaining
            .split_once(token)
            .unwrap_or_else(|| panic!("missing or out of order: {token}"))
            .1;
    }
}

#[test]
fn upgrade_source_contract_and_order() {
    let root = root();
    let entry = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry.rs");
    let assets = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/assets.rs");
    let finish = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/finish.rs");
    let progress = include_str!("../src/bin/cockpit-release/adopter_phase_progress.rs");
    let download = include_str!("../src/bin/cockpit-release/adopter_download.rs");
    let resume = include_str!("../src/bin/cockpit-release/adopter_install_entry.rs");
    let lifecycle =
        include_str!("../src/bin/cockpit-release/adopter_runtime_command/n_minus_one_upgrade.rs");
    let commands = include_str!("../src/bin/cockpit-release/adopter_runtime_command.rs");
    let install = include_str!("../src/bin/cockpit-release/adopter_runtime_command/install.rs");
    let cleanup = include_str!("../src/bin/cockpit-release/adopter_cleanup.rs");
    let ordinary = lifecycle.split_once("    fn runtime<S:").unwrap().1;
    assert!(ordinary.contains("self.commands.run_with(runtime, name, arguments)"));
    assert!(ordinary.contains("options.iter()"));
    assert!(ordinary.contains("format!(\"{name} failed\")"));
    assert!(!ordinary.contains(".env_clear()"));
    assert!(!ordinary.contains("render_step("));
    let refusal = lifecycle
        .split_once("    fn verify_migration_refusal")
        .unwrap()
        .1
        .split_once("    fn successor")
        .unwrap()
        .0;
    assert!(refusal.contains(".env_clear()"));
    assert!(refusal.contains(".env(\"HOME\", root.join(\"home\"))"));
    assert!(refusal.contains("Some(\"expected-fail\")"));
    assert!(lifecycle.contains("adopter_source_integrity::run"));
    assert!(lifecycle.contains("self.verify_isolation(&control)?;"));
    assert!(lifecycle.contains("self.mark(\"isolation\")"));
    let workflow = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    adopter_workflow::assert_release_source_routes(&workflow);
    assert!(!workflow.contains("tests/release/adopter_upgrade_acceptance.sh"));
    let predecessor = include_str!(
        "../src/bin/cockpit-release/adopter_runtime_command/n_minus_one_predecessor.rs"
    );
    let verification = include_str!(
        "../src/bin/cockpit-release/adopter_runtime_command/n_minus_one_verification.rs"
    );
    assert_order(
        entry,
        &[
            "assets::prepare(self, &root, state)?",
            "phase::source_verification_with(",
            "phase::phase_should_run(&phase::read_plan(&plan)?, acceptance)?",
            "predecessor::run(predecessor::Inputs",
            "run_root: root.clone()",
            "rustup_home: home.clone()",
            "from_digest: state.from.digest.clone()",
            "to_digest: state.to.digest.clone()",
            "upgrade::run(upgrade::Inputs",
        ],
    );
    let prepare = predecessor
        .find("prepare_n_minus_one_fixture(PrepareNMinusOneFixtureInputs")
        .unwrap();
    let start = predecessor
        .find(r#"commands.run("old-start.json""#)
        .unwrap();
    assert!(prepare < start);
    assert!(predecessor[prepare..start].contains("isolation_bin: root.join(\"to\")"));
    assert!(predecessor[prepare..start].contains("\"--verification\","));
    assert!(predecessor[prepare..start].contains("\"cargo test --locked --package adopter\""));
    let migrate = lifecycle
        .split_once("    fn migrate(")
        .unwrap()
        .1
        .split_once("    fn verify_migration_refusal")
        .unwrap()
        .0;
    assert_order(
        migrate,
        &[
            "new-compatibility.json",
            "migration-plan.json",
            "validate_migration_plan",
            "verify_migration_refusal",
            "migration-apply-approved.json",
            "adopter_migration_receipt::validate",
            r#""state": "migrated""#,
        ],
    );
    assert_order(
        predecessor,
        &[
            "from-profile.json",
            r#""profile", "confirm""#,
            "test,--locked,--package,adopter",
        ],
    );
    for (source, required) in [
        (
            entry,
            &[
                "from_tag: String",
                "to_tag: String",
                "to_candidate_dir: Option<PathBuf>",
                "publish_handoff: Option<PathBuf>",
                "resume: bool",
                "resume phase {label} is missing or symlinked",
                "ReleasePhase::CandidateAcceptance",
                "ReleasePhase::PublicAcceptance",
                "install::validate_persisted_acceptance(",
                "state.close_ready = true",
            ][..],
        ),
        (
            assets,
            &[
                "upgrade_publish_handoff::prepare(",
                "SHA256SUMS",
                "archive_digest: format!",
                "release_published: !staged",
                "staged_candidate: staged",
            ][..],
        ),
        (
            download,
            &[
                "https://api.github.com/repos/{}/releases/tags/{}",
                r#"["GH_TOKEN", "GITHUB_TOKEN"]"#,
                "Authorization: Bearer ",
            ][..],
        ),
        (
            progress,
            &[
                "refresh(RefreshInputs",
                "RetryStrategy::RetryCleanupOnly",
                "write_unbound_failure_receipt(",
                "acceptance_phase_failed_before_identity",
                "record_failure_with_diagnostic(",
                "target release manifest commit does not match source checkout HEAD",
            ][..],
        ),
        (
            finish,
            &[
                r#"entry.inputs.output.join("phase-failure.json")"#,
                "phase::record_failure_with_diagnostic(",
                "adopter_acceptance: if status == 0",
                "close_decision_validated:",
                "from_runtime_digest:",
                "to_runtime_digest:",
                "exit_code: status",
                "close_ready: state.close_ready && status == 0",
            ][..],
        ),
    ] {
        for &token in required {
            assert!(source.contains(token), "missing {token}");
        }
    }
    adopter_workflow::assert_public_helper_probe(
        &workflow,
        &[
            r#""upgrade-publish-handoff","#,
            r#"["adopter-upgrade-acceptance", "--help"]"#,
            r#"["run-n-minus-one-predecessor", "--help"]"#,
            r#"["run-n-minus-one-upgrade", "--help"]"#,
        ],
    );
    for fixture_scope in ["src/**", ".ai/**", "Cargo.lock"] {
        assert!(predecessor.contains(&format!("\"{fixture_scope}\"")));
        assert!(lifecycle.contains(&format!("\"{fixture_scope}\"")));
    }
    assert!(entry.contains(r#"install::fail_if_injected("AFTER", "after", phase, 97)"#));
    assert!(verification.contains("historical Runtime predates verify identity fields"));
    assert!(migrate.contains("MIGRATION_REQUIRED"));
    assert!(migrate.contains(r#"&["migrate", "plan"]"#));
    assert!(migrate.contains(r#"&["migrate", "apply"]"#));
    let same_schema = migrate.split_once(r#"("2", "2") =>"#).unwrap().1;
    assert_order(
        same_schema,
        &[
            "adopter_same_schema_compatibility::record",
            "compatibility: compatibility_path",
            "output: migration_state",
        ],
    );
    assert!(!migrate.contains("not_required"));
    assert!(!migrate.contains("chainLength"));
    assert_order(
        lifecycle.split_once("    fn execute").unwrap().1,
        &[
            "self.close_archive(",
            "old-lifecycle-closed",
            "Operation::Capture",
            "self.migrate(",
            "Operation::Verify",
            "self.successor(",
        ],
    );
    assert_order(
        finish,
        &[
            "report::initialize(",
            "remove_current(state, cleanup)",
            "report::seal(",
        ],
    );
    assert!(finish.contains("cleanup::cleanup_upgrade"));
    assert!(finish.contains("target_identity:"));
    assert!(
        include_str!("../src/bin/cockpit-release/adopter_upgrade_report_finish.rs")
            .contains("adopter_cleanup_evidence::persist")
    );
    assert!(entry.contains("finish::recover_prior(self, &mut state.recovery)"));
    assert!(entry.contains(r#"rustup("active-toolchain")"#));
    assert!(commands.contains(r#".env("RUSTUP_TOOLCHAIN", rustup_toolchain)"#));
    assert_order(
        resume
            .split_once("pub(super) fn require_native_resume")
            .unwrap()
            .1,
        &[
            "valid_device_inode(identity)",
            "resume with the original Git Bash upgrade harness from the version that created this receipt",
            "is_windows_identity(identity)",
        ],
    );
    assert_order(
        entry,
        &[
            "require_native_resume(",
            r#"create_dir_all(inputs.output.join("work-items"))"#,
            "finish::recover_prior(self, &mut state.recovery)",
        ],
    );
    for token in [
        "\"--actor\"",
        "\"human:release-acceptance\"",
        "\"--authority-source\"",
        "release-adopter-upgrade-acceptance",
        "\"--evidence-ref\"",
        "\"--policy-ref\"",
        "\"--decided-at\"",
        "\"--resume-condition\"",
        "install::record_close_decision",
        "finalize-plan",
        "-finalize.json",
        "-finalize-verify.json",
        "worktree\", \"prune",
        "branch\", \"-D",
        "remove_upgrade_worktree",
        "release-adopter-old-control",
        "release-adopter-new-control",
        "user.name",
        "user.email",
    ] {
        assert!(lifecycle.contains(token), "missing {token}");
    }
    for token in [
        "close.binding.json",
        "adopter repository identity is missing or malformed",
        r#"decision["decisionState"] == "confirmed""#,
        "evidenceRefs",
        "policyRefs",
    ] {
        assert!(install.contains(token), "missing {token}");
    }
    assert!(cleanup.contains("directory_identity(worktree)? == expected_identity"));
    assert!(lifecycle.contains(r#""result":{"disposition":"deleted""#));
    assert!(!lifecycle.contains(r#""result":{"disposition":"retained""#));
    assert_order(
        entry.split_once("let status = upgrade::run(").unwrap().1,
        &[
            "finish::load_close_binding(state)?",
            r#"check_child_reason(status, "upgrade lifecycle""#,
            r#"state.close_binding["workItemId"] == "n-minus-one-post-migration""#,
            "record(",
        ],
    );
    let source_integrity = include_str!("../src/bin/cockpit-release/adopter_source_integrity.rs");
    for token in [
        "schema_version: 2",
        "allowed_prefixes",
        "<CARGO_HOME>/**",
        "isolation-manifest",
    ] {
        assert!(source_integrity.contains(token), "missing {token}");
    }
    assert!(commands.contains(r#"cargo_target_dir: self.root.join("cargo/target")"#));
    assert!(commands.contains("CARGO_TARGET_DIR"));
    assert!(!lifecycle.contains(r#""--scope", "**""#));
    assert!(predecessor.contains("progress.base_revision = contract_base(&contract)?"));
    assert!(lifecycle.contains("base_revision: &prior.base_revision"));
    assert!(lifecycle.contains("base_revision: &base_revision"));
    assert!(lifecycle.contains(r#""baseRevision":archive.base_revision"#));
    assert!(!lifecycle.contains(r#""baseRevision":head"#));
    assert!(!verification.contains("old-preflight-after-verify.json"));
    assert!(!entry.contains("target/debug/ai-cockpit"));
    assert!(!entry.contains("--command"));
    let successor = lifecycle
        .split_once("    fn successor(")
        .unwrap()
        .1
        .split_once("    fn close_archive(")
        .unwrap()
        .0;
    assert_order(
        successor,
        &[
            "new-start.json",
            "contract_base",
            "new-finalize-plan.json",
            "new-preflight.json",
            "new-checkpoint.json",
            "new-agent-doctor.json",
            "new-verify.json",
            "new verification evidence lacks Runtime identity",
            "new-finish.json",
            "new-archive.json",
            "archived_digest",
            "self.close_archive(",
        ],
    );
    let close = lifecycle
        .split_once("    fn close_archive(")
        .unwrap()
        .1
        .split_once("    fn verify_isolation(")
        .unwrap()
        .0;
    assert_order(
        close,
        &[
            "archived_digest",
            "clone.args",
            "user.name",
            "user.email",
            "remove_upgrade_worktree",
            r#""worktree", "prune""#,
            r#""branch", "-D""#,
            ".finalize-receipt.json",
            "-finalize.json",
            "-finalize-verify.json",
            "-close.json",
            "install::record_close_decision",
        ],
    );
    let verify = predecessor
        .find("n_minus_one_verification::verify_and_archive(")
        .unwrap();
    let archived = predecessor
        .find("progress.archived_contract_digest =")
        .unwrap();
    assert!(start < verify && verify < archived);
    assert!(predecessor[verify..archived].contains("finish_and_archive: true"));
    assert!(
        predecessor[verify..archived]
            .contains("repository_id: Some(progress.repository_id.clone())")
    );
    assert!(
        verification
            .find("n_minus_one_finish_status::validate(")
            .unwrap()
            < verification.find(r#"("old-archive", "archive")"#).unwrap()
    );
    assert!(predecessor[archived..].contains("commit N-1 adopter lifecycle archive"));
    assert!(lifecycle.contains("contract_digest: &prior.archived_contract_digest"));
}

#[test]
fn predecessor_verification_and_archive_keep_order_evidence_and_exit_mapping() {
    const ITEM: &str = "n-minus-one-lifecycle";
    const DIGEST: &str = "sha256:predecessor-fixture";
    let repository = format!("sha256:{}", "1".repeat(64));
    let directory = tempfile::tempdir().unwrap();
    let predecessor_fixture = native_fixture::compile(
        directory.path(),
        "predecessor",
        r##"
        use std::{env, fs::{self, OpenOptions}, io::{self, Write}, path::PathBuf, process};
        fn main() -> io::Result<()> {
            let home = PathBuf::from(env::var_os("HOME").unwrap());
            let root = home.parent().unwrap();
            let repository = root.join("adopter");
            let repo = repository.to_str().unwrap();
            let item = "n-minus-one-lifecycle";
            if env::var_os("N1_PARENT_MARKER").is_some()
                || env::var("GIT_CONFIG_NOSYSTEM").as_deref() != Ok("1")
                || env::var("GIT_CONFIG_GLOBAL").as_deref() != Ok("/dev/null") {
                process::exit(1);
            }
            let args: Vec<_> = env::args().skip(1).collect();
            let command = args.first().map(String::as_str).unwrap_or_default();
            writeln!(OpenOptions::new().create(true).append(true).open(root.join("commands"))?, "{command}")?;
            let contract = repository.join(".ai/work-items/active").join(format!("{item}.contract.json"));
            let expected: Vec<&str> = match command {
                "preflight" => vec!["preflight", "--repo", repo, "--contract", contract.to_str().unwrap()],
                "checkpoint" | "finish" | "archive" => vec![command, "--repo", repo, "--id", item],
                "verify" => vec!["verify", "--repo", repo, "--work-item", item, "--workers", "1"],
                "work-item" => vec!["work-item", "status", "--repo", repo, "--id", item, "--json"],
                _ => process::exit(98),
            };
            if args != expected {
                process::exit(1);
            }
            match command {
                "verify" if root.join("timeout").is_file() => {
                    eprintln!("fixture verification timed out");
                    process::exit(124);
                }
                "verify" => io::stdout().write_all(&fs::read(root.join("verification.json"))?)?,
                "work-item" => io::stdout().write_all(&fs::read(root.join("status.json"))?)?,
                "finish" if root.join("finish-refused").is_file() => {
                    eprintln!("fixture finish refused");
                    process::exit(9);
                }
                "archive" if root.join("archive-failed").is_file() => {
                    eprintln!("fixture archive failed");
                    process::exit(23);
                }
                "finish" => println!("{}", r#"{"state":"finished"}"#),
                "archive" => println!("{}", r#"{"state":"archived"}"#),
                _ => {}
            }
            Ok(())
        }
    "##,
    );
    for (case, version, identity, exit, expected_reason) in [
        ("matching", "1.1.4", true, 0, ""),
        ("evidence-only", "1.1.4", true, 0, ""),
        ("legacy-0.1", "0.1.9", false, 0, ""),
        ("legacy-0.2.0", "0.2.0", false, 0, ""),
        (
            "missing-identity",
            "1.1.4",
            false,
            1,
            "old verification output lacks old Runtime identity",
        ),
        ("timeout", "1.1.4", false, 124, "old-verify.json failed"),
        (
            "finish-blocked",
            "1.1.4",
            true,
            1,
            "old Runtime status is not a fresh, identity-bound finish admission",
        ),
        ("finish-refused", "1.1.4", true, 9, "old-finish.json failed"),
        (
            "archive-failed",
            "1.1.4",
            true,
            23,
            "old-archive.json failed",
        ),
    ] {
        let run = directory
            .path()
            .join(format!("ai-cockpit-n-minus-one.{case}"));
        let output = directory.path().join(format!("output-{case}"));
        for path in ["adopter", "from", "home", "xdg", "tmp", "cargo"] {
            fs::create_dir_all(run.join(path)).unwrap();
        }
        fs::create_dir(&output).unwrap();
        fs::write(run.join("steps.jsonl"), "").unwrap();
        fs::write(
            run.join("verification.json"),
            if identity {
                json!({"runtimeVersion":version,"runtimeDigest":DIGEST})
            } else {
                json!({"passed":true})
            }
            .to_string(),
        )
        .unwrap();
        if exit == 124 {
            fs::write(run.join("timeout"), "").unwrap();
        }
        let finish_and_archive = case != "evidence-only";
        let mut status = finish_status_fixture(ITEM, &repository);
        if case == "finish-blocked" {
            status["humanDecisionRequired"] = json!(true);
        }
        fs::write(run.join("status.json"), status.to_string()).unwrap();
        if matches!(case, "finish-refused" | "archive-failed") {
            fs::write(run.join(case), "").unwrap();
        }
        let predecessor = run.join("from/ai-cockpit");
        fs::copy(&predecessor_fixture, &predecessor).unwrap();
        fs::set_permissions(&predecessor, fs::Permissions::from_mode(0o700)).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .args(["run-n-minus-one-verification", "--run-root"])
            .arg(&run)
            .arg("--output")
            .arg(&output)
            .args(["--work-item", ITEM, "--rustup-home"])
            .arg(&run)
            .args([
                "--rustup-toolchain",
                "fixture",
                "--from-version",
                version,
                "--from-digest",
                DIGEST,
                "--path",
            ])
            .arg(std::env::var_os("PATH").unwrap())
            .env("N1_PARENT_MARKER", "fixture");
        if finish_and_archive {
            command.args(["--finish-and-archive", "--repository-id", &repository]);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(exit), "{case}: {result:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            expected_reason,
            "{case}"
        );
        let commands = fs::read_to_string(run.join("commands")).unwrap();
        let steps = fs::read_to_string(run.join("steps.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(steps[0]["name"], "old-preflight.json");
        assert_eq!(steps[1]["name"], "old-checkpoint.json");
        assert_eq!(steps[2]["name"], "old-verify.json");
        if matches!(case, "missing-identity" | "timeout") {
            assert_eq!(commands, "preflight\ncheckpoint\nverify\n");
            assert_eq!(steps.len(), 3, "{case}");
            assert!(!output.join("old-status-after-verify.json").exists());
            if exit == 124 {
                assert_eq!(steps[2]["reason"], "exit 124");
                assert_eq!(
                    fs::read_to_string(output.join("old-verify.stderr")).unwrap(),
                    "fixture verification timed out\n"
                );
            }
        } else {
            assert_eq!(steps[3]["name"], "old-verify-runtime-identity");
            assert_eq!(
                steps[3]["state"],
                if identity { "passed" } else { "not_applicable" }
            );
            assert_eq!(steps[4]["name"], "old-status-after-verify.json");
            assert_eq!(
                read_json(&output, "old-status-after-verify.json")["workItemId"],
                ITEM
            );
            let finish_ran = finish_and_archive && case != "finish-blocked";
            let archive_ran = finish_ran && case != "finish-refused";
            let mut expected_commands = "preflight\ncheckpoint\nverify\nwork-item\n".to_owned();
            assert_eq!(
                steps.len(),
                5 + usize::from(finish_ran) + usize::from(archive_ran),
                "{case}"
            );
            assert_eq!(
                output.join("old-finish.json").is_file(),
                finish_ran,
                "{case}"
            );
            assert_eq!(
                output.join("old-archive.json").is_file(),
                archive_ran,
                "{case}"
            );
            if finish_ran {
                expected_commands.push_str("finish\n");
                assert_eq!(steps[5]["name"], "old-finish.json");
            }
            if archive_ran {
                expected_commands.push_str("archive\n");
                assert_eq!(steps[6]["name"], "old-archive.json");
            }
            assert_eq!(commands, expected_commands, "{case}");
            if case == "finish-refused" {
                assert_eq!(steps[5]["reason"], "exit 9");
                assert_eq!(
                    fs::read_to_string(output.join("old-finish.stderr")).unwrap(),
                    "fixture finish refused\n"
                );
            } else if case == "archive-failed" {
                assert_eq!(steps[6]["reason"], "exit 23");
            }
        }
    }
}

fn finish_status_fixture(id: &str, repository: &str) -> Value {
    json!({
        "workItemId":id,"repositoryId":repository,"verification":"verified",
        "evidenceFreshness":{"state":"fresh"},"blockers":[],"safeActions":["finish"],
        "actionExplanation":{"admissionState":"allowed","recommendedAction":"finish",
            "humanDecisionRequired":false},"humanDecisionRequired":false,
        "unknowns":["user_visible_benefit_not_declared"]
    })
}

#[test]
fn offline_status_validator_rejects_bad_bindings_and_state() {
    let temp = tempfile::tempdir().unwrap();
    let status_file = temp.path().join("status.json");
    let id = "WI-N1-STATUS-TEST";
    let repository = format!("sha256:{}", "1".repeat(64));
    let good = finish_status_fixture(id, &repository);
    let invoke = || {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["validate-n-minus-one-finish-status", "--"])
            .arg(&status_file)
            .args([id, &repository])
            .output()
            .unwrap()
    };
    assert!(!invoke().status.success(), "missing status accepted");
    fs::write(&status_file, "{broken json\n").unwrap();
    assert!(!invoke().status.success(), "malformed status accepted");
    fs::write(&status_file, serde_json::to_vec(&good).unwrap()).unwrap();
    let accepted = invoke();
    assert!(accepted.status.success(), "{accepted:?}");
    for (pointer, bad) in [
        ("/workItemId", json!("other-work-item")),
        ("/repositoryId", json!(format!("sha256:{}", "2".repeat(64)))),
        ("/verification", json!("not_ready")),
        ("/evidenceFreshness/state", json!("stale_or_invalid")),
        ("/blockers", json!(["verification_required"])),
        ("/safeActions", json!([])),
        ("/actionExplanation/admissionState", json!("blocked")),
        (
            "/actionExplanation/recommendedAction",
            json!("run_preflight"),
        ),
        ("/actionExplanation/humanDecisionRequired", json!(true)),
        ("/humanDecisionRequired", json!(true)),
    ] {
        let mut fixture = good.clone();
        *fixture.pointer_mut(pointer).unwrap() = bad;
        fs::write(&status_file, serde_json::to_vec(&fixture).unwrap()).unwrap();
        assert!(
            !invoke().status.success(),
            "{pointer}: unsafe fixture accepted"
        );
    }
}

#[test]
fn predecessor_history_compares_sorted_evidence_before_recording_preservation() {
    let temp = tempfile::tempdir().unwrap();
    let run_root = temp.path().join("ai-cockpit-n-minus-one.history");
    let evidence = run_root.join("old-control/.ai/evidence");
    let output = temp.path().join("output");
    fs::create_dir_all(evidence.join("a")).unwrap();
    fs::create_dir(&output).unwrap();
    fs::write(evidence.join("a/receipt.json"), b"first receipt").unwrap();
    fs::write(evidence.join("a-b.json"), b"second receipt").unwrap();
    std::os::unix::fs::symlink("a", evidence.join("not-a-directory")).unwrap();
    std::os::unix::fs::symlink("a-b.json", evidence.join("not-a-file")).unwrap();

    let invoke = |operation| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["adopter-n-minus-one-history", operation, "--run-root"])
            .arg(&run_root)
            .arg("--output")
            .arg(&output)
            .output()
            .unwrap()
    };
    let result = invoke("capture");
    assert!(result.status.success(), "{result:?}");
    let expected = format!(
        "{}  .ai/evidence/a-b.json\n{}  .ai/evidence/a/receipt.json\n",
        hex::encode(Sha256::digest(b"second receipt")),
        hex::encode(Sha256::digest(b"first receipt"))
    );
    assert_eq!(
        fs::read(output.join("evidence-before.sha256")).unwrap(),
        expected.as_bytes()
    );
    fs::write(evidence.join("a/receipt.json"), b"updated receipt").unwrap();
    let changed = invoke("verify");
    assert_eq!(changed.status.code(), Some(1));
    assert_eq!(
        changed.stdout,
        b"historical evidence changed during migration\n"
    );
    assert!(!output.join("history-digest.json").exists());
    let steps = run_root.join("steps.jsonl");
    let captured = r#"{"name":"historical-evidence-captured","state":"passed"}"#;
    assert_eq!(fs::read_to_string(&steps).unwrap(), format!("{captured}\n"));

    fs::write(evidence.join("a/receipt.json"), b"first receipt").unwrap();
    let unchanged = invoke("verify");
    assert!(unchanged.status.success(), "{unchanged:?}");
    assert_eq!(
        fs::read(run_root.join("evidence-after")).unwrap(),
        expected.as_bytes()
    );
    let digest = format!(
        "sha256:{}",
        hex::encode(Sha256::digest(expected.as_bytes()))
    );
    assert_eq!(
        read_json(&output, "history-digest.json"),
        json!({
            "schemaVersion": 1,
            "oldEvidenceDigest": digest,
            "newEvidenceDigest": digest,
            "result": "byte-identical",
        })
    );
    let preserved = r#"{"name":"historical-evidence-preserved","state":"passed"}"#;
    assert_eq!(
        fs::read_to_string(&steps).unwrap(),
        format!("{captured}\n{preserved}\n")
    );
}

#[test]
fn isolated_git_identity_survives_clone() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    fs::create_dir(&home).unwrap();
    let origin = temp.path().join("origin");
    let clone = temp.path().join("clone");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let git = |directory: &Path, args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(directory)
            .env_clear()
            .env("PATH", &path)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", temp.path().join("xdg"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
    };
    fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q"]);
    for (repository, name) in [(&origin, "initial"), (&clone, "cloned")] {
        if name == "cloned" {
            git(temp.path(), &["clone", "-q", "origin", "clone"]);
        }
        git(
            repository,
            &[
                "config",
                "--local",
                "user.name",
                "AI Cockpit N-1 Acceptance",
            ],
        );
        git(
            repository,
            &[
                "config",
                "--local",
                "user.email",
                "ai-cockpit-n-minus-one@example.invalid",
            ],
        );
        fs::write(repository.join(name), b"").unwrap();
        git(repository, &["add", "."]);
        git(repository, &["commit", "-qm", name]);
    }
}

fn read_json(root: &Path, file: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(file)).unwrap()).unwrap()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn check_checksums(root: &Path) {
    let sums = fs::read_to_string(root.join("SHA256SUMS")).unwrap();
    assert!(!sums.trim().is_empty());
    for line in sums.lines() {
        let (expected, name) = line.split_once("  ").unwrap();
        assert!(
            Path::new(name)
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
        );
        assert_eq!(
            hex::encode(Sha256::digest(fs::read(root.join(name)).unwrap())),
            expected,
            "digest mismatch: {name}"
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn offline_upgrade_rejections_preserve_cleanup_reports() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = temp.path().join("source");
    init_upgrade_source(&fixture);
    let rustup = temp.path().join("invalid-rustup-home");
    fs::write(&rustup, "not a rustup directory\n").unwrap();
    let offline = temp.path().join("offline");
    let predecessor = temp.path().join("predecessor-bin");
    let predecessor_rustup_home = temp.path().join("predecessor-rustup-home");
    for dir in [&offline, &predecessor, &predecessor_rustup_home] {
        fs::create_dir(dir).unwrap();
    }
    native_fixture::compile(&offline, "curl", "fn main() { std::process::exit(97); }");
    native_fixture::compile(
        &predecessor,
        "rustup",
        r#"
        fn main() {
            if std::env::args().skip(1).collect::<Vec<_>>() != ["show", "active-toolchain"] {
                std::process::exit(96);
            }
            println!("fixture-toolchain");
        }
    "#,
    );
    native_fixture::compile(
        &predecessor,
        "curl",
        r##"
        use std::{env, fs, io::{self, Write}, path::PathBuf, process};
        fn main() -> io::Result<()> {
            let mut destination = None;
            let mut url = String::new();
            let mut headers = false;
            let mut args = env::args().skip(1);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "-o" => destination = args.next().filter(|path| !path.is_empty()).map(PathBuf::from),
                    "@-" => headers = true,
                    _ if arg.starts_with("https://") => url = arg,
                    _ => {}
                }
            }
            let response = if url.ends_with("/releases/tags/v0.2.5") {
                if headers {
                    io::copy(&mut io::stdin().lock(), &mut io::sink())?;
                }
                r#"{"tag_name":"v0.2.5","draft":false,"prerelease":false,"assets":[{"name":"ai-cockpit-v0.2.5-x86_64-apple-darwin.tar.gz","browser_download_url":"https://github.com/fixture/offline-adopter/releases/download/v0.2.5/ai-cockpit-v0.2.5-x86_64-apple-darwin.tar.gz"},{"name":"release-manifest.json","browser_download_url":"https://github.com/fixture/offline-adopter/releases/download/v0.2.5/release-manifest.json"},{"name":"SHA256SUMS","browser_download_url":"https://github.com/fixture/offline-adopter/releases/download/v0.2.5/SHA256SUMS"}]}"#
            } else if url.ends_with("/releases/download/v0.2.5/release-manifest.json") {
                r#"{"tag":"v0.2.5","version":"0.2.5","artifacts":[{"target":"aarch64-apple-darwin","archive":{"sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}}]}"#
            } else if url.ends_with("/releases/download/v0.2.5/ai-cockpit-v0.2.5-x86_64-apple-darwin.tar.gz")
                || url.ends_with("/releases/download/v0.2.5/SHA256SUMS") {
                "fixture bytes, never extracted"
            } else {
                process::exit(96);
            };
            match destination {
                Some(path) => writeln!(fs::File::create(path)?, "{response}"),
                None => writeln!(io::stdout().lock(), "{response}"),
            }
        }
    "##,
    );
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    for (name, from, to, target) in [
        ("same-tag", "v0.1.1", "v0.1.1", "aarch64-apple-darwin"),
        ("toolchain", "v0.2.22", "v0.2.23", "aarch64-apple-darwin"),
        ("download", "v0.2.5", "v0.2.6", "x86_64-unknown-linux-gnu"),
        (
            "old-intel-manifest",
            "v0.2.5",
            "v0.2.6",
            "x86_64-apple-darwin",
        ),
    ] {
        let tmp = temp.path().join(format!("{name}-tmp"));
        let output = temp.path().join(format!("{name}-output"));
        fs::create_dir(&tmp).unwrap();
        fs::create_dir(&output).unwrap();
        let mut paths = vec![offline.clone()];
        if name == "old-intel-manifest" {
            paths.insert(0, predecessor.clone());
        }
        paths.extend(std::env::split_paths(&inherited));
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .arg("adopter-upgrade-acceptance")
            .args([
                "--repository",
                "fixture/offline-adopter",
                "--from-tag",
                from,
                "--to-tag",
                to,
                "--target",
                target,
                "--output",
            ])
            .arg(&output)
            .arg("--source-repo")
            .arg(&fixture)
            .env("TMPDIR", &tmp)
            .env("PATH", std::env::join_paths(paths).unwrap());
        if name == "toolchain" {
            command.env("RUSTUP_HOME", &rustup);
        }
        if name == "old-intel-manifest" {
            command
                .env("RUSTUP_HOME", &predecessor_rustup_home)
                .env_remove("GH_TOKEN")
                .env_remove("GITHUB_TOKEN");
        }
        let result = command.output().unwrap();
        if name == "same-tag" {
            assert!(!result.status.success(), "{result:?}");
            continue;
        }
        assert_eq!(result.status.code(), Some(1), "{name}: {result:?}");
        assert!(
            output.join("acceptance.json").is_file(),
            "{name}: {result:?}"
        );
        let acceptance = read_json(&output, "acceptance.json");
        let cleanup = read_json(&output, "cleanup.json");
        if name == "old-intel-manifest" {
            assert_eq!(
                acceptance["failureReason"],
                "from Release v0.2.5 manifest has no archive for target x86_64-apple-darwin"
            );
        }
        assert_eq!(acceptance["adopterAcceptance"], "failed");
        assert_eq!(acceptance["cleanupState"], "passed");
        if name != "toolchain" {
            assert_eq!(acceptance["releasePublished"], false);
            assert!(acceptance["cleanupError"].is_null());
        }
        assert_eq!(cleanup["state"], "passed");
        assert_eq!(cleanup["removed"], true);
        assert_eq!(cleanup["validated"], true);
        let retained = fs::read_dir(&tmp).unwrap().any(|entry| {
            let entry = entry.unwrap();
            entry.file_type().unwrap().is_dir()
                && entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b"ai-cockpit-n-minus-one.")
        });
        assert!(!retained, "{name}");
        check_checksums(&output);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn native_upgrade_rejects_unbound_resume_and_a_changed_prior_cleanup_identity() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = root.join("source");
    fs::create_dir_all(source.join(".ai")).unwrap();
    let init = Command::new("git")
        .args(["init", "-q"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    fs::write(
        source.join(".ai/project.json"),
        json!({"repositoryId": format!("sha256:{}", "1".repeat(64))}).to_string(),
    )
    .unwrap();
    let parent = root.join("temporary");
    fs::create_dir(&parent).unwrap();
    let parent = parent.canonicalize().unwrap();
    let previous = parent.join("ai-cockpit-n-minus-one.previous");
    fs::create_dir(&previous).unwrap();
    fs::write(previous.join("retained"), b"fixture evidence").unwrap();
    let run = |output: &Path| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args([
                "adopter-upgrade-acceptance",
                "--repository",
                "fixture/upgrade",
                "--from-tag",
                "v1.0.1",
                "--to-tag",
                "v1.1.4",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--resume",
                "--source-repo",
            ])
            .arg(&source)
            .arg("--output")
            .arg(output)
            .env("TMPDIR", &parent)
            .env("RUSTUP_HOME", root.join("unused-rustup"))
            .env_remove("ACCEPTANCE_ATTEMPT")
            .output()
            .unwrap()
    };
    let unbound = root.join("unbound");
    let rejected = run(&unbound);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let failure = read_json(&unbound, "phase-failure.json");
    assert_eq!(failure["failureCode"], "resume_identity_missing");
    assert_eq!(failure["persistedPhaseReceipt"], false);
    assert!(!unbound.join(".resume-cache").exists());
    assert_eq!(read_json(&unbound, "cleanup.json")["state"], "passed");
    check_checksums(&unbound);

    let bound = root.join("bound");
    fs::create_dir(&bound).unwrap();
    for name in ["phase-identity.json", "phase-receipts.json"] {
        fs::write(bound.join(name), b"{}\n").unwrap();
    }
    fs::write(bound.join("cleanup.json"), json!({
        "state": "failed",
        "target": {"path": previous, "parent": parent, "basename": "ai-cockpit-n-minus-one.previous",
            "deviceInode": "0\t0"}
    }).to_string()).unwrap();
    let blocked = run(&bound);
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    let failure = read_json(&bound, "phase-failure.json");
    assert_eq!(failure["failureCode"], "cleanup_target_unrecoverable");
    assert_eq!(failure["failureKind"], "cleanup");
    assert_eq!(read_json(&bound, "cleanup.json")["state"], "failed");
    assert_eq!(
        fs::read(previous.join("retained")).unwrap(),
        b"fixture evidence"
    );
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
    assert!(!bound.join(".resume-cache").exists());
    check_checksums(&bound);
}
