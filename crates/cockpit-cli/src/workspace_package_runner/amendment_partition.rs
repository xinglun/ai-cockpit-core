use super::target_plan::TestGroup;
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

const TARGET: &str = "cockpit-cli/test/contract_amendment_processes";
const ADAPTER: &str = "adapter_and_governance_boundaries::";
const LEGACY: &str = "adapter_and_governance_boundaries::legacy_";

#[derive(Clone, Copy)]
enum Partition {
    Legacy,
    AdapterOther,
    Remaining,
}

impl Partition {
    const ALL: [Self; 3] = [Self::Legacy, Self::AdapterOther, Self::Remaining];

    fn id(self) -> String {
        let suffix = match self {
            Self::Legacy => "adapter-legacy",
            Self::AdapterOther => "adapter-other",
            Self::Remaining => "remaining",
        };
        format!("{TARGET}/{suffix}")
    }

    fn harness(self) -> &'static [&'static str] {
        match self {
            Self::Legacy => &[LEGACY],
            Self::AdapterOther => &[ADAPTER, "--skip", LEGACY],
            Self::Remaining => &["--skip", ADAPTER],
        }
    }

    fn contains(self, name: &str) -> bool {
        match self {
            Self::Legacy => name.contains(LEGACY),
            Self::AdapterOther => name.contains(ADAPTER) && !name.contains(LEGACY),
            Self::Remaining => !name.contains(ADAPTER),
        }
    }
}

fn partition_id(id: &str) -> Option<Partition> {
    Partition::ALL.into_iter().find(|part| part.id() == id)
}

pub(super) fn is_partition(id: &str) -> bool {
    partition_id(id).is_some()
}

#[cfg(target_os = "linux")]
pub(crate) fn diagnostic_partitions(id: &str) -> Option<Vec<(String, Vec<String>)>> {
    if id != TARGET {
        return None;
    }
    let mut parts = TARGET.split('/');
    let package = parts.next()?.to_owned();
    let kind = parts.next()?.to_owned();
    let name = parts.next()?.to_owned();
    let original = TestGroup {
        id: id.to_owned(),
        package,
        kind,
        args: vec!["--test".to_owned(), name.clone()],
        name,
    };
    Some(
        groups(original)
            .into_iter()
            .map(|g| (g.id, g.args))
            .collect(),
    )
}

pub(super) fn groups(group: TestGroup) -> Vec<TestGroup> {
    if group.id != TARGET
        || group.package != "cockpit-cli"
        || group.kind != "test"
        || group.name != "contract_amendment_processes"
        || group.args != ["--test", "contract_amendment_processes"]
    {
        return vec![group];
    }
    Partition::ALL
        .into_iter()
        .map(|part| {
            let mut group = group.clone();
            group.id = part.id();
            group.args.push("--".into());
            group
                .args
                .extend(part.harness().iter().map(|arg| (*arg).into()));
            group
        })
        .collect()
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PartitionEvidence {
    passed: usize,
    ignored: usize,
    filtered: usize,
}

pub(super) fn validate_stdout(id: &str, stdout: &str) -> Result<Option<PartitionEvidence>> {
    let Some(partition) = partition_id(id) else {
        return Ok(None);
    };
    let headers = stdout
        .lines()
        .filter_map(|line| {
            let (number, label) = line.strip_prefix("running ")?.split_once(' ')?;
            let count = number.parse::<usize>().ok()?;
            (label == if count == 1 { "test" } else { "tests" }).then_some(count)
        })
        .collect::<Vec<_>>();
    let mut names = BTreeSet::new();
    let mut passed = 0usize;
    let mut ignored = 0usize;
    for line in stdout.lines().filter_map(|line| line.strip_prefix("test ")) {
        let Some((name, verdict)) = line.split_once(" ... ") else {
            continue;
        };
        ensure!(
            partition.contains(name) && names.insert(name),
            "amendment partition contains a foreign or duplicate test: {name}"
        );
        match verdict {
            "ok" => passed += 1,
            ignored_reason
                if ignored_reason == "ignored" || ignored_reason.starts_with("ignored, ") =>
            {
                ignored += 1
            }
            _ => anyhow::bail!(
                "amendment partition lacks a terminal successful test verdict: {name}"
            ),
        }
    }
    let summaries = stdout
        .lines()
        .filter(|line| line.starts_with("test result: "))
        .collect::<Vec<_>>();
    let expected_summary =
        format!("test result: ok. {passed} passed; 0 failed; {ignored} ignored; 0 measured; ");
    ensure!(
        passed > 0
            && headers == [passed + ignored]
            && summaries.len() == 1
            && summaries[0].starts_with(&expected_summary),
        "amendment partition did not confirm nonempty complete native test execution: {id}"
    );
    let filtered = summaries[0]
        .strip_prefix(&expected_summary)
        .and_then(|suffix| suffix.split_once(" filtered out; "))
        .and_then(|(count, _)| count.parse::<usize>().ok())
        .ok_or_else(|| anyhow::anyhow!("amendment partition filtered count missing: {id}"))?;
    Ok(Some(PartitionEvidence {
        passed,
        ignored,
        filtered,
    }))
}

pub(super) fn validate_reports(reports: &[serde_json::Value]) -> Result<()> {
    let partition_rows = reports
        .iter()
        .filter(|row| row["id"].as_str().is_some_and(is_partition))
        .collect::<Vec<_>>();
    if partition_rows.is_empty() {
        return Ok(());
    }
    ensure!(
        partition_rows.len() == Partition::ALL.len(),
        "amendment partition report incomplete"
    );
    let mut selected = 0usize;
    let mut total = None;
    let mut ids = BTreeSet::new();
    for row in partition_rows {
        ensure!(
            ids.insert(row["id"].as_str().unwrap()) && row["state"] == "passed",
            "amendment partition report duplicated or failed"
        );
        let evidence: PartitionEvidence =
            serde_json::from_value(row["partitionTestEvidence"].clone())?;
        let count = evidence
            .passed
            .checked_add(evidence.ignored)
            .ok_or_else(|| anyhow::anyhow!("amendment partition count overflow"))?;
        let full = count
            .checked_add(evidence.filtered)
            .ok_or_else(|| anyhow::anyhow!("amendment partition inventory overflow"))?;
        ensure!(
            evidence.passed > 0 && total.is_none_or(|previous| previous == full),
            "amendment partitions disagree on full native test count"
        );
        total = Some(full);
        selected = selected
            .checked_add(count)
            .ok_or_else(|| anyhow::anyhow!("amendment partition sum overflow"))?;
    }
    ensure!(
        total == Some(selected),
        "amendment partitions omit or duplicate tests"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amendment_partition_rejects_zero_duplicate_foreign_and_incomplete_native_results() {
        use serde_json::json;
        let legacy = Partition::Legacy.id();
        let adapter = Partition::AdapterOther.id();
        let remaining = Partition::Remaining.id();
        let report = |name: &str, filtered: usize| {
            format!(
                "running 1 test\ntest {name} ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; {filtered} filtered out; finished in 0.01s\n"
            )
        };
        let good = report("adapter_and_governance_boundaries::legacy_activation", 2);
        let evidence = validate_stdout(&legacy, &good).unwrap().unwrap();
        assert!(validate_stdout(&adapter, &good).is_err());
        assert!(validate_stdout(&remaining, &good).is_err());
        assert!(
            validate_stdout(&legacy, &good.replace("running 1 test", "running 0 tests")).is_err()
        );
        assert!(
            validate_stdout(
                &legacy,
                &good.replace(
                    "test result:",
                    "test adapter_and_governance_boundaries::legacy_activation ... ok\ntest result:"
                )
            )
            .is_err()
        );
        assert!(validate_stdout(&legacy, &good.replace("1 passed", "0 passed")).is_err());
        assert!(
            validate_stdout(
                &legacy,
                &good.replace("2 filtered out", "missing filtered out")
            )
            .is_err()
        );
        let adapter_evidence = validate_stdout(
            &adapter,
            &report("adapter_and_governance_boundaries::other", 2),
        )
        .unwrap()
        .unwrap();
        let remaining_evidence = validate_stdout(&remaining, &report("retained_history", 2))
            .unwrap()
            .unwrap();
        let rows = vec![
            json!({"id":legacy,"state":"passed","partitionTestEvidence":evidence}),
            json!({"id":adapter,"state":"passed","partitionTestEvidence":adapter_evidence}),
            json!({"id":remaining,"state":"passed","partitionTestEvidence":remaining_evidence}),
        ];
        assert!(validate_reports(&rows).is_ok());
        assert!(validate_reports(&rows[..2]).is_err());
        let mut duplicate = rows.clone();
        duplicate[2] = duplicate[0].clone();
        assert!(validate_reports(&duplicate).is_err());
        let mut corrupt = rows.clone();
        corrupt[1]["partitionTestEvidence"]["filtered"] = json!(3);
        assert!(validate_reports(&corrupt).is_err());
        let mut omitted = rows.clone();
        for row in &mut omitted {
            row["partitionTestEvidence"]["filtered"] = json!(3);
        }
        assert!(validate_reports(&omitted).is_err());
        let mut unconfirmed = rows.clone();
        unconfirmed[0]["partitionTestEvidence"] = serde_json::Value::Null;
        assert!(validate_reports(&unconfirmed).is_err());
    }

    #[test]
    fn amendment_partition_preserves_an_exhaustive_disjoint_native_target() {
        let group = TestGroup {
            id: "cockpit-cli/test/contract_amendment_processes".into(),
            package: "cockpit-cli".into(),
            kind: "test".into(),
            name: "contract_amendment_processes".into(),
            args: vec!["--test".into(), "contract_amendment_processes".into()],
        };
        let expanded = groups(group.clone());
        assert_eq!(expanded.len(), 3);
        assert_eq!(
            expanded[0].args,
            [
                "--test",
                "contract_amendment_processes",
                "--",
                "adapter_and_governance_boundaries::legacy_"
            ]
        );
        assert_eq!(
            expanded[1].args,
            [
                "--test",
                "contract_amendment_processes",
                "--",
                "adapter_and_governance_boundaries::",
                "--skip",
                "adapter_and_governance_boundaries::legacy_"
            ]
        );
        assert_eq!(
            expanded[2].args,
            [
                "--test",
                "contract_amendment_processes",
                "--",
                "--skip",
                "adapter_and_governance_boundaries::"
            ]
        );
        assert!(expanded.iter().all(|part| part.name == group.name
            && part.package == group.package
            && part.kind == group.kind));
        let unique = expanded
            .iter()
            .map(|part| &part.id)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), 3);
        let unrelated = TestGroup {
            id: "fixture/test/contract_amendment_processes".into(),
            package: "fixture".into(),
            ..group
        };
        let unchanged = groups(unrelated.clone());
        assert_eq!(unchanged.len(), 1);
        assert_eq!(unchanged[0].id, unrelated.id);
        assert_eq!(unchanged[0].args, unrelated.args);
        use super::super::{ExecutionContext, TestGroupSchedule, execution_commands};
        for host in [
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "x86_64-apple-darwin",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ] {
            let context = ExecutionContext {
                cargo: std::path::Path::new("cargo"),
                repository: std::path::Path::new("."),
                host,
                cargo_runner_config: "fixture",
                groups: &expanded,
                workers: 3,
                test_threads: 4,
                timeout_seconds: 900,
            };
            for schedule in [
                TestGroupSchedule::Independent,
                TestGroupSchedule::FixedBatches,
            ] {
                let commands = execution_commands(&context, &BTreeSet::new(), schedule).unwrap();
                assert_eq!(commands.len(), 3);
                for (command, group) in commands.iter().zip(&expanded) {
                    assert_eq!(command.id, group.id);
                    assert_eq!(command.timeout_seconds(), 900);
                    assert_eq!(command.resource_weight(), 3);
                    assert_eq!(command.args.iter().filter(|arg| *arg == "--").count(), 1);
                    let mut expected = group.args.clone();
                    expected.push("--test-threads=1".into());
                    assert!(command.args.ends_with(&expected));
                }
            }
        }
    }
}
