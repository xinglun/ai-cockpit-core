#[path = "../src/local_repository_gates/hosted/linux_fanout_rule.rs"]
#[macro_use]
mod linux_fanout_rule;

#[test]
fn typed_linux_lane_rule_preserves_nonce_digest_and_exact_native_terminal() {
    let same = |left: &str, right: &str| left == right;
    let main_digest = "a".repeat(64);
    let workspace_digest = "b".repeat(64);
    for (schema, nonce, digest, expected) in [
        (1, "main", main_digest.as_str(), true),
        (2, "main", main_digest.as_str(), false),
        (1, "workspace", main_digest.as_str(), false),
        (1, "main", workspace_digest.as_str(), false),
    ] {
        assert_eq!(
            linux_fanout_lane_matches!(schema, nonce, "main", digest, main_digest.as_str(), same),
            expected
        );
    }
    for (node, digest, spawned, passed, timed_out, exit, signal, uncertainty, complete, expected) in [
        (
            "workspace",
            workspace_digest.as_str(),
            true,
            true,
            false,
            Some(0),
            None,
            None,
            true,
            true,
        ),
        (
            "main",
            workspace_digest.as_str(),
            true,
            true,
            false,
            Some(0),
            None,
            None,
            true,
            false,
        ),
        (
            "workspace",
            main_digest.as_str(),
            true,
            true,
            false,
            Some(0),
            None,
            None,
            true,
            false,
        ),
        (
            "workspace",
            workspace_digest.as_str(),
            true,
            true,
            false,
            Some(1),
            None,
            None,
            true,
            false,
        ),
        (
            "workspace",
            workspace_digest.as_str(),
            true,
            true,
            false,
            Some(0),
            Some(9),
            None,
            true,
            false,
        ),
        (
            "workspace",
            workspace_digest.as_str(),
            true,
            true,
            false,
            Some(0),
            None,
            Some("uncertain"),
            true,
            false,
        ),
        (
            "workspace",
            workspace_digest.as_str(),
            true,
            true,
            false,
            Some(0),
            None,
            None,
            false,
            false,
        ),
    ] {
        assert_eq!(
            linux_fanout_execution_matches!(
                node,
                "workspace",
                digest,
                workspace_digest.as_str(),
                spawned,
                passed,
                timed_out,
                exit,
                signal,
                uncertainty,
                complete,
                same
            ),
            expected
        );
    }
}

use std::{fs, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn adapter() -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let executable = temp
        .path()
        .join(format!("workflow-tools{}", std::env::consts::EXE_SUFFIX));
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(compiler)
        .current_dir(root())
        .args([
            "--edition=2024",
            "-D",
            "warnings",
            "tests/ci/workflow-tools.rs",
            "-o",
        ])
        .arg(&executable)
        .output()
        .expect("launch installed workflow toolchain");
    assert!(output.status.success(), "workflow adapter did not compile");
    (temp, executable)
}

#[test]
fn actual_summary_paths_preserve_red_unknown_and_unstarted_phases() {
    let (temp, executable) = adapter();
    let sha = "a".repeat(40);
    let unconfirmed_sha = "b".repeat(40);
    let workflow_candidate = format!("Workflow candidate: `{sha}`; tested revision not confirmed.");
    let withheld = "fixture raw diagnostic not for publication";
    for (index, (mode, statuses, expected, excluded)) in [
        (
            "quality-summary",
            vec![
                ("QUALITY_BINDING_OUTCOME", "success"),
                ("QUALITY_TESTED_REVISION", sha.as_str()),
                ("QUALITY_GATES_OUTCOME", "failure"),
                ("QUALITY_PROOF_OUTCOME", "skipped"),
            ],
            vec![
                "Bound tested candidate",
                "first confirmed failed tracked phase: repository gates",
                "did not execute (skipped)",
            ],
            vec!["All tracked phases succeeded"],
        ),
        (
            "quality-summary",
            vec![
                ("QUALITY_TOOLS_OUTCOME", "failure"),
                ("QUALITY_GATES_OUTCOME", withheld),
            ],
            vec!["environment prerequisite", "unobserved; execution unknown"],
            vec![withheld, "Bound tested candidate"],
        ),
        (
            "quality-summary",
            vec![
                ("QUALITY_TOOLS_OUTCOME", "success"),
                ("QUALITY_BINDING_OUTCOME", "skipped"),
                ("QUALITY_TESTED_REVISION", unconfirmed_sha.as_str()),
            ],
            vec![
                workflow_candidate.as_str(),
                "No confirmed failure in the tracked phases; completion is not established.",
                "repository gates: unobserved; execution unknown",
            ],
            vec![
                unconfirmed_sha.as_str(),
                "Bound tested candidate",
                "All tracked phases succeeded",
                "RED:",
            ],
        ),
        (
            "mac-quality-summary",
            vec![
                ("MAC_SUMMARY_BINDING", "success"),
                ("MAC_SUMMARY_RUN", "failure"),
            ],
            vec![
                "macOS quality phase evidence",
                "Bound tested candidate",
                "exact Mac workspace shards",
            ],
            vec!["All tracked phases succeeded"],
        ),
        (
            "windows-quality-summary",
            vec![
                ("WINDOWS_SUMMARY_SUITES", "cancelled"),
                ("WINDOWS_SUMMARY_RECEIPTS", "skipped"),
            ],
            vec![
                "Windows quality phase evidence",
                "cancelled; completion unconfirmed",
                "did not execute (skipped)",
            ],
            vec!["RED:", "All tracked phases succeeded"],
        ),
        (
            "quality-summary",
            vec![
                ("QUALITY_TOOLS_OUTCOME", "success"),
                ("QUALITY_BINDING_OUTCOME", "success"),
                ("QUALITY_GATES_OUTCOME", "success"),
                ("QUALITY_PROOF_OUTCOME", "success"),
                ("QUALITY_COVERAGE_OUTCOME", "success"),
            ],
            vec![
                "All tracked phases succeeded",
                "not a verdict for other jobs or phases",
            ],
            vec!["RED:"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let summary = temp.path().join(format!("summary-{index}.md"));
        fs::write(&summary, "previous report\n").unwrap();
        let output = Command::new(&executable)
            .arg(mode)
            .env_clear()
            .env("GITHUB_SHA", &sha)
            .env("GITHUB_STEP_SUMMARY", &summary)
            .envs(statuses)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
        let text = fs::read_to_string(summary).unwrap();
        assert!(text.starts_with("previous report\n"));
        for item in expected {
            assert!(text.contains(item), "{mode}: {item}");
        }
        for item in excluded {
            assert!(!text.contains(item), "{mode}: {item}");
        }
    }

    let unavailable = Command::new(executable)
        .arg("quality-summary")
        .env_clear()
        .output()
        .unwrap();
    assert!(unavailable.status.success());
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("Quality summary unavailable"));
}

#[test]
fn ordinary_workflow_binds_the_report_to_observed_phase_outcomes_only() {
    let workflow = fs::read_to_string(root().join(".github/workflows/ci.yml")).unwrap();
    for (job, operation, required) in [
        (
            "quality",
            "quality-summary",
            &[
                "QUALITY_GATES_OUTCOME: ${{ steps.quality_repository_gates.outcome }}",
                "QUALITY_PROOF_OUTCOME: ${{ steps.quality_hci_proof.outcome }}",
                "QUALITY_TESTED_REVISION: ${{ steps.quality_route.outputs.tested_revision }}",
            ][..],
        ),
        (
            "macos-workspace",
            "mac-quality-summary",
            &[
                "MAC_SUMMARY_BINDING: ${{ steps.mac_revision_binding.outcome }}",
                "MAC_SUMMARY_RUN: ${{ steps.mac_summary_run.outcome }}",
            ][..],
        ),
        (
            "windows-runtime",
            "windows-quality-summary",
            &[
                "WINDOWS_SUMMARY_SUITES: ${{ needs.windows-runtime-suites.result }}",
                "WINDOWS_SUMMARY_RECEIPTS: ${{ steps.windows_suite_receipts.outcome }}",
            ][..],
        ),
    ] {
        let header = format!("  {job}:\n");
        let body = workflow.split_once(&header).unwrap().1;
        let body = body
            .lines()
            .take_while(|line| line.trim().is_empty() || line.starts_with("    "))
            .collect::<Vec<_>>()
            .join("\n");
        let summary_start = body
            .find("      - name: Summarize observed ")
            .expect("summary step");
        let summary = &body[summary_start..];
        assert!(summary.contains(&format!("ci-workflow-tools\" {operation}'")));
        assert!(summary.contains("if: always()"));
        for observation in required {
            assert!(summary.contains(observation), "{job}: {observation}");
        }
    }
    let release = fs::read_to_string(root().join(".github/workflows/release.yml")).unwrap();
    assert!(!release.contains("quality-summary"));
}

#[test]
fn mac_local_shard_plan_runs_every_role_and_retains_the_first_red() {
    let temp = tempfile::tempdir().unwrap();
    let executable = temp
        .path()
        .join(format!("local-role-tests{}", std::env::consts::EXE_SUFFIX));
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let build = Command::new(compiler)
        .current_dir(root())
        .args([
            "--edition=2024",
            "-D",
            "warnings",
            "--test",
            "tests/ci/workflow-tools.rs",
            "-o",
        ])
        .arg(&executable)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let output = Command::new(executable)
        .args([
            "local_role_batch::tests::",
            "mac_parallel::tests::mac_roles_inherit_",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let result = String::from_utf8(output.stdout).unwrap();
    let expected = if cfg!(unix) { "5 passed" } else { "4 passed" };
    assert!(result.contains(expected), "{result}");
}
