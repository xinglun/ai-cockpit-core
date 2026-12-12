use super::{WORKSPACE_PACKAGE_GATE_COMMAND, WorkspaceFallbackPartition};
use crate::local_repository_gates::GateExecution;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{collections::BTreeSet, path::PathBuf, time::Instant};

pub(super) struct SourceBinding<'a> {
    pub(super) revision: &'a str,
    pub(super) tree_digest: &'a str,
    pub(super) manifest_digest: &'a str,
    pub(super) route_receipt_digest: &'a str,
}

#[derive(Clone, Copy)]
struct ExpectedGroup<'a> {
    id: &'a str,
    package: &'a str,
    kind: &'a str,
    name: &'a str,
    args: &'a [&'a str],
}

struct ExpectedFullCoverage<'a> {
    metadata_digest: &'a str,
    packages: &'a [&'a str],
    groups: &'a [ExpectedGroup<'a>],
    inventory: &'a [Value],
}

struct LiveWorkspaceJoin<'a> {
    plan: &'a WorkspaceFallbackPartition<'a>,
    tree_digest: &'a str,
    deadline: Instant,
    coverage: ExpectedFullCoverage<'a>,
    output: tempfile::TempDir,
}

#[derive(Debug, Eq, PartialEq)]
struct JoinedWorkspace {
    coverage_digest: String,
}

fn clean_terminal(execution: &GateExecution) -> bool {
    execution.exit_code == Some(0)
        && !execution.interrupted
        && !execution.timed_out
        && !execution.cleanup_uncertain
}

fn matches_source(
    plan: &WorkspaceFallbackPartition<'_>,
    tree_digest: &str,
    source: &SourceBinding<'_>,
) -> bool {
    source.revision == plan.tested_revision
        && source.tree_digest == tree_digest
        && source.manifest_digest == plan.manifest_digest
        && source.route_receipt_digest == plan.route_receipt_digest
}

impl<'a> LiveWorkspaceJoin<'a> {
    fn admit(
        plan: &'a WorkspaceFallbackPartition<'a>,
        source: &SourceBinding<'a>,
        argv: &[&str],
        prerequisites: &[(&str, &GateExecution)],
        deadline: Instant,
        coverage: ExpectedFullCoverage<'a>,
    ) -> Result<Self> {
        ensure!(
            Instant::now() < deadline
                && argv == WORKSPACE_PACKAGE_GATE_COMMAND
                && matches_source(plan, source.tree_digest, source)
                && !source.tree_digest.is_empty()
                && prerequisites.len() == plan.prerequisite_order.len()
                && prerequisites
                    .iter()
                    .zip(&plan.prerequisite_order)
                    .all(|((actual, execution), expected)| actual == expected
                        && clean_terminal(execution)),
            "workspace launch lacks current identity or successful live prerequisites"
        );
        coverage.validate_inventory()?;
        Ok(Self {
            plan,
            tree_digest: source.tree_digest,
            deadline,
            coverage,
            output: tempfile::tempdir().context("create private one-run workspace output")?,
        })
    }

    fn output_path(&self) -> PathBuf {
        self.output.path().join("workspace-package-coverage.json")
    }

    fn join(
        self,
        source_after: &SourceBinding<'_>,
        terminal: &GateExecution,
    ) -> Result<JoinedWorkspace> {
        ensure!(
            Instant::now() < self.deadline
                && matches_source(self.plan, self.tree_digest, source_after)
                && clean_terminal(terminal),
            "workspace join did not retain its deadline, exact source, or clean terminal result"
        );
        let bytes = crate::read_bounded_regular(self.output.path(), &self.output_path())?;
        self.coverage.validate_report(&bytes)?;
        ensure!(
            Instant::now() < self.deadline,
            "workspace join exceeded its deadline"
        );
        Ok(JoinedWorkspace {
            coverage_digest: cockpit_core::Digest::sha256_bytes(&bytes).to_string(),
        })
    }
}

impl ExpectedFullCoverage<'_> {
    fn validate_inventory(&self) -> Result<()> {
        let packages = self.packages.iter().copied().collect::<BTreeSet<_>>();
        let group_packages = self
            .groups
            .iter()
            .map(|g| g.package)
            .collect::<BTreeSet<_>>();
        let group_ids = self.groups.iter().map(|g| g.id).collect::<BTreeSet<_>>();
        ensure!(
            !packages.is_empty()
                && packages.len() == self.packages.len()
                && packages == group_packages
                && self.groups.len() == group_ids.len()
                && !self.metadata_digest.is_empty()
                && !self.inventory.is_empty()
                && self
                    .groups
                    .iter()
                    .all(|g| !g.id.is_empty() && !g.name.is_empty()),
            "workspace join requires unique complete workspace inventory"
        );
        Ok(())
    }

    fn validate_report(&self, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= 8 * 1024 * 1024,
            "workspace coverage exceeds bounded input"
        );
        let report: Value = serde_json::from_slice(bytes).context("invalid workspace coverage")?;
        let groups = report["groups"]
            .as_array()
            .context("workspace coverage groups missing")?;
        let packages = serde_json::json!(self.packages);
        ensure!(
            report["schemaVersion"] == 1
                && report["state"] == "passed"
                && report["complete"] == true
                && report["coverage"] == "workspace_complete"
                && report["planned"] == packages
                && report["executed"] == packages
                && report["executedByCoverageRunner"] == packages
                && report["executedByHostedRuntime"] == serde_json::json!([])
                && report["omitted"] == serde_json::json!([])
                && report["verificationReceiptState"] == "not_provided"
                && report["metadataDigest"] == self.metadata_digest
                && report["groupMetadataDigest"] == self.metadata_digest
                && report["targetInventory"] == serde_json::json!(self.inventory)
                && report["processesSpawned"].as_u64() == Some(self.groups.len() as u64)
                && groups.len() == self.groups.len()
                && groups.iter().zip(self.groups).all(|(actual, expected)| {
                    actual["id"] == expected.id
                        && actual["package"] == expected.package
                        && actual["kind"] == expected.kind
                        && actual["name"] == expected.name
                        && actual["args"] == serde_json::json!(expected.args)
                        && actual["state"] == "passed"
                        && actual["exitCode"] == 0
                        && actual["timedOut"] == false
                }),
            "workspace coverage is partial, reused, stale, or does not match live inventory"
        );
        Ok(())
    }
}

#[test]
fn exact_live_join_refuses_wrong_prerequisites_command_identity_or_coverage() {
    use serde_json::json;
    use std::time::Duration;

    let plan = WorkspaceFallbackPartition {
        tested_revision: "real-cut",
        manifest_digest: "manifest",
        route_receipt_digest: "route",
        prerequisite_order: vec!["fmt", "clippy"],
        stage: "pull_request",
        canonical_order: vec!["fmt", "clippy", "workspace_package_tests"],
        workspace_gate: "workspace_package_tests",
        remaining_order: vec![],
    };
    let exact = SourceBinding {
        revision: "real-cut",
        tree_digest: "tree",
        manifest_digest: "manifest",
        route_receipt_digest: "route",
    };
    let positive = GateExecution {
        exit_code: Some(0),
        timed_out: false,
        cleanup_uncertain: false,
        interrupted: false,
        stdout: String::new(),
        stderr: String::new(),
    };
    let bad = GateExecution {
        timed_out: true,
        ..GateExecution {
            exit_code: Some(0),
            timed_out: false,
            cleanup_uncertain: false,
            interrupted: false,
            stdout: String::new(),
            stderr: String::new(),
        }
    };
    let prerequisites = [("fmt", &positive), ("clippy", &positive)];
    let deadline = Instant::now() + Duration::from_secs(10);
    let expected_inventory = [json!({"name":"test-a"})];
    let expected_groups = [ExpectedGroup {
        id: "alpha/test/a",
        package: "alpha",
        kind: "test",
        name: "a",
        args: &["--test", "a"],
    }];
    let expected = || ExpectedFullCoverage {
        metadata_digest: "workspace-metadata",
        packages: &["alpha"],
        groups: &expected_groups,
        inventory: &expected_inventory,
    };
    let report = json!({
        "schemaVersion":1, "state":"passed", "complete":true, "coverage":"workspace_complete",
        "planned":["alpha"], "executed":["alpha"], "executedByCoverageRunner":["alpha"],
        "executedByHostedRuntime":[], "omitted":[], "verificationReceiptState":"not_provided",
        "metadataDigest":"workspace-metadata", "groupMetadataDigest":"workspace-metadata",
        "targetInventory":expected_inventory, "processesSpawned":1, "groups":[
            {"id":"alpha/test/a","package":"alpha","kind":"test","name":"a","args":["--test","a"],
             "state":"passed","exitCode":0,"timedOut":false}
        ]
    });
    let encoded = |report: &Value| serde_json::to_vec(report).unwrap();
    let admit = || {
        LiveWorkspaceJoin::admit(
            &plan,
            &exact,
            &WORKSPACE_PACKAGE_GATE_COMMAND,
            &prerequisites,
            deadline,
            expected(),
        )
        .unwrap()
    };
    let bytes = encoded(&report);
    let join = |source: &SourceBinding<'_>, result: &GateExecution, bytes: &[u8]| {
        let run = admit();
        let path = run.output_path();
        assert!(!path.exists());
        std::fs::write(&path, bytes).unwrap();
        run.join(source, result)
    };
    assert!(admit().join(&exact, &positive).is_err());
    assert_eq!(
        join(&exact, &positive, &bytes).unwrap().coverage_digest,
        cockpit_core::Digest::sha256_bytes(&bytes).to_string()
    );
    assert!(
        LiveWorkspaceJoin::admit(
            &plan,
            &exact,
            &["not-canonical"],
            &prerequisites,
            deadline,
            expected()
        )
        .is_err()
    );
    assert!(
        LiveWorkspaceJoin::admit(
            &plan,
            &exact,
            &WORKSPACE_PACKAGE_GATE_COMMAND,
            &prerequisites[..1],
            deadline,
            expected()
        )
        .is_err()
    );
    assert!(
        LiveWorkspaceJoin::admit(
            &plan,
            &exact,
            &WORKSPACE_PACKAGE_GATE_COMMAND,
            &[("fmt", &bad), ("clippy", &positive)],
            deadline,
            expected()
        )
        .is_err()
    );
    assert!(
        LiveWorkspaceJoin::admit(
            &plan,
            &exact,
            &WORKSPACE_PACKAGE_GATE_COMMAND,
            &prerequisites,
            Instant::now(),
            expected()
        )
        .is_err()
    );
    let stale = SourceBinding {
        route_receipt_digest: "old-route",
        ..exact
    };
    assert!(join(&stale, &positive, &bytes).is_err());
    assert!(join(&exact, &bad, &bytes).is_err());
    for (field, value) in [
        ("complete", json!(false)),
        ("groups", json!([])),
        ("processesSpawned", json!(0)),
        ("executedByHostedRuntime", json!(["alpha"])),
        ("coverage", json!("development_partial")),
        ("metadataDigest", json!("old")),
        ("targetInventory", json!([])),
    ] {
        let mut invalid = report.clone();
        invalid[field] = value;
        assert!(
            join(&exact, &positive, &encoded(&invalid)).is_err(),
            "{field}"
        );
    }
    let mut wrong_args = report;
    wrong_args["groups"][0]["args"] = json!(["--test", "b"]);
    assert!(join(&exact, &positive, &encoded(&wrong_args)).is_err());
}
