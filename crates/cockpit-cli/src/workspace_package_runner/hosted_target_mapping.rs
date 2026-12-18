use super::target_plan::TargetPlan;
use anyhow::{Context, Result, bail, ensure};
use cockpit_repository::ResolvedDeclaredVerificationCommand;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct HostedTargetMapping {
    pub(super) coverage_required: Vec<String>,
    pub(super) hosted_runtime_executed: Vec<String>,
    pub(super) hosted_target_groups: Vec<Value>,
    pub(super) hosted_target_inventory: Vec<Value>,
    pub(super) metadata_digest: String,
}

pub(super) fn map(
    formal: &Value,
    stdout: &Value,
    declarations: &[ResolvedDeclaredVerificationCommand],
    inventory: &TargetPlan,
) -> Result<HostedTargetMapping> {
    let receipt = formal["receipt"]
        .as_object()
        .context("formal native receipt is missing")?;
    ensure!(
        stdout
            .get("workItemId")
            .is_none_or(|id| id == &formal["workItemId"]),
        "captured Runtime stdout has a foreign Work Item"
    );
    for (key, value) in receipt {
        let projected = if key == "workItemId" {
            &stdout["planReceipt"]["workItemId"]
        } else {
            &stdout[key]
        };
        ensure!(
            projected == value,
            "captured Runtime stdout differs from formal receipt: {key}"
        );
    }
    let nodes = index_nodes(&stdout["plannedNodes"])?;
    let results = index_nodes(&formal["receipt"]["results"])?;
    let records = index_nodes(&formal["receipt"]["executionRecords"])?;
    let plan = &formal["receipt"]["planReceipt"];
    let executed = node_set(&plan["executedNodes"])?;
    let reused = node_set(&plan["reusedNodes"])?;
    ensure!(
        nodes.len() == declarations.len()
            && nodes.keys().eq(results.keys())
            && records.keys().copied().eq(executed.iter().copied())
            && executed.is_disjoint(&reused)
            && nodes.keys().copied().eq(executed.union(&reused).copied()),
        "captured plan, results and execution records are not one-to-one"
    );

    let mut matched = BTreeMap::<&str, Vec<String>>::new();
    let mut seen = BTreeSet::new();
    let mut ordinary_target = false;
    for (index, declaration) in declarations.iter().enumerate() {
        let id = declaration
            .node_id
            .clone()
            .unwrap_or_else(|| format!("project-command-{index}"));
        ensure!(seen.insert(id.clone()), "duplicate declared node {id}");
        let node = nodes
            .get(id.as_str())
            .with_context(|| format!("missing declared node {id}"))?;
        ensure!(
            node["program"] == declaration.program && node["args"] == json!(declaration.args),
            "captured program or arguments differ from current Contract for {id}"
        );
        let binding = &node["identityBinding"];
        for key in ["runtimeDigest", "repositoryId", "repositorySnapshotDigest"] {
            ensure!(
                formal[key].is_string() && binding[key] == formal[key],
                "captured planned node has foreign {key} binding for {id}"
            );
        }
        let targets = cargo_targets(declaration, inventory)?;
        ordinary_target |= matches!(targets, CargoTargets::Ordinary(_));
        let result = results[id.as_str()];
        ensure!(
            result["passed"] == true,
            "captured result did not pass for {id}"
        );
        if reused.contains(id.as_str()) {
            ensure!(
                !matches!(targets, CargoTargets::Filtered)
                    && result["reused"] == true
                    && result["action"] == "reuse"
                    && result["satisfiedBy"] == "reused_receipt",
                "captured reused node is inconsistent for {id}"
            );
            continue;
        }
        let record = records[id.as_str()];
        let digest = record["commandDigest"]
            .as_str()
            .and_then(|value| value.strip_prefix("sha256:"));
        let timeout = record["timeoutSeconds"].as_u64();
        ensure!(
            digest.is_some_and(|value| value.len() == 64 && value.bytes().all(lower_hex))
                && binding["commandDigest"] == record["commandDigest"]
                && record["spawned"] == true
                && record["passed"] == true
                && record["exitCode"].as_i64() == Some(0)
                && record["timedOut"] == false
                && record["terminationSignal"].is_null()
                && record["cleanupUncertainty"].is_null()
                && result["reused"] == false
                && result["action"] == "execute"
                && result["satisfiedBy"] == "execution"
                && result["timedOut"] == false
                && timeout.is_some_and(|seconds| (1
                    ..=cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS)
                    .contains(&seconds))
                && node["timeoutSeconds"].as_u64() == timeout,
            "captured execution record or deadline is inconsistent for {id}"
        );
        let CargoTargets::Ordinary(selection) = targets else {
            continue;
        };
        if !selection.locked || selection.all_features {
            continue;
        }
        let stdout_complete = diagnostic(record, "stdout", "stdoutTruncated")?;
        let stderr_complete = diagnostic(record, "stderr", "stderrTruncated")?;
        if stdout_complete && stderr_complete && inventory.complete {
            for group in &inventory.groups {
                if group.package == selection.package
                    && (selection.all_targets
                        || (group.kind == "lib" && selection.lib)
                        || selection
                            .explicit
                            .contains(&(group.kind.as_str(), group.name.as_str())))
                {
                    matched.entry(&group.id).or_default().push(id.clone());
                }
            }
        }
    }
    ensure!(
        ordinary_target,
        "unmanifested Runtime plan has no ordinary targeted test"
    );
    let (hosted_runtime_executed, coverage_required): (Vec<_>, Vec<_>) =
        inventory.packages.iter().cloned().partition(|package| {
            let mut groups = inventory
                .groups
                .iter()
                .filter(|group| &group.package == package)
                .peekable();
            groups.peek().is_some() && groups.all(|group| matched.contains_key(group.id.as_str()))
        });
    let hosted_target_groups = inventory.groups.iter()
        .filter(|group| hosted_runtime_executed.contains(&group.package))
        .map(|group| json!({
            "id": group.id, "package": group.package, "kind": group.kind, "name": group.name, "args": group.args,
            "nodeIds": matched[group.id.as_str()], "source": "hosted_runtime",
        }))
        .collect();
    let hosted_target_inventory = inventory
        .inventory
        .iter()
        .filter(|item| {
            item["package"]
                .as_str()
                .is_some_and(|package| hosted_runtime_executed.iter().any(|name| name == package))
        })
        .cloned()
        .collect();
    Ok(HostedTargetMapping {
        coverage_required,
        hosted_runtime_executed,
        hosted_target_groups,
        hosted_target_inventory,
        metadata_digest: inventory.metadata_digest.clone(),
    })
}

fn index_nodes(value: &Value) -> Result<BTreeMap<&str, &Value>> {
    let mut nodes = BTreeMap::new();
    for node in value
        .as_array()
        .context("capture has no native node array")?
    {
        let id = node["nodeId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("invalid native node ID")?;
        ensure!(
            nodes.insert(id, node).is_none(),
            "duplicate native node ID {id}"
        );
    }
    Ok(nodes)
}

fn node_set(value: &Value) -> Result<BTreeSet<&str>> {
    let mut nodes = BTreeSet::new();
    for id in value
        .as_array()
        .context("capture has no native node ID array")?
    {
        let id = id
            .as_str()
            .filter(|id| !id.is_empty())
            .context("invalid native node ID")?;
        ensure!(nodes.insert(id), "duplicate native node ID {id}");
    }
    Ok(nodes)
}

enum CargoTargets<'a> {
    Other,
    Filtered,
    Ordinary(Selection<'a>),
}

#[derive(Default)]
struct Selection<'a> {
    package: &'a str,
    explicit: BTreeSet<(&'a str, &'a str)>,
    locked: bool,
    all_targets: bool,
    all_features: bool,
    lib: bool,
}

fn cargo_targets<'a>(
    declaration: &'a ResolvedDeclaredVerificationCommand,
    inventory: &TargetPlan,
) -> Result<CargoTargets<'a>> {
    let arguments = &declaration.args;
    if declaration.program != "cargo" || arguments.first().is_none_or(|arg| arg != "test") {
        if declaration.program == "env"
            && arguments
                .windows(2)
                .any(|args| args[0] == "cargo" && args[1] == "test")
        {
            bail!("unmanifested Runtime plan has an env-wrapped Cargo test");
        }
        return Ok(CargoTargets::Other);
    }
    let separator = arguments
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(arguments.len());
    let base = &arguments[1..separator];
    let harness = arguments.get(separator + 1..).unwrap_or_default();
    let serial = matches!(harness, [flag] if flag == "--test-threads=1")
        || matches!(harness, [flag, count] if flag == "--test-threads" && count == "1");
    if (separator == arguments.len() || serial)
        && let Some(selection) = selection(base, inventory)
    {
        return Ok(CargoTargets::Ordinary(selection));
    }
    if separator < arguments.len() {
        if let [name] = harness
            && valid_name(name, true)
            && selection(base, inventory).is_some()
        {
            return Ok(CargoTargets::Filtered);
        }
    } else if let Some((name, rest)) = base.split_last()
        && valid_name(name, true)
        && selection(rest, inventory).is_some()
    {
        return Ok(CargoTargets::Filtered);
    }
    bail!("unmanifested Runtime plan has an unsupported Cargo test")
}

fn selection<'a>(arguments: &'a [String], inventory: &TargetPlan) -> Option<Selection<'a>> {
    let mut selection = Selection::default();
    let mut args = arguments.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--locked" if !selection.locked => selection.locked = true,
            "--all-features" if !selection.all_features => selection.all_features = true,
            "--all-targets" if !selection.all_targets => selection.all_targets = true,
            "--lib" if !selection.lib => selection.lib = true,
            "-p" | "--package" if selection.package.is_empty() => {
                selection.package = args.next()?
            }
            "--test" | "--bin" => {
                let name = args.next()?;
                if !valid_name(name, false) || !selection.explicit.insert((&arg[2..], name)) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    if !inventory
        .packages
        .iter()
        .any(|name| name == selection.package)
        || (selection.all_targets && (selection.lib || !selection.explicit.is_empty()))
    {
        return None;
    }
    Some(selection)
}

fn valid_name(name: &str, filter: bool) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && bytes.all(|byte| {
            byte.is_ascii_alphanumeric() || b"_.-".contains(&byte) || (filter && byte == b':')
        })
}

fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn diagnostic(record: &Value, stream: &str, truncated: &str) -> Result<bool> {
    let raw = &record[stream];
    if raw.is_null() {
        return Ok(false);
    }
    let raw = raw
        .as_str()
        .context("captured diagnostic hex is not a string")?;
    ensure!(
        raw.len() % 2 == 0 && raw.bytes().all(lower_hex),
        "captured diagnostic hex is invalid"
    );
    let truncated = &record[truncated];
    ensure!(
        truncated.is_null() || truncated.is_boolean(),
        "captured diagnostic flag is invalid"
    );
    super::check_hosted_diagnostic(Some(raw), truncated.as_bool())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::workspace_package_runner::target_plan::TestGroup;

    #[cfg(unix)]
    #[test]
    fn requires_coverage_for_every_current_group() {
        let mut inventory = TargetPlan {
            packages: vec!["alpha".into(), "beta".into()],
            groups: ["lib", "test"]
                .into_iter()
                .map(|kind| TestGroup {
                    id: format!("alpha-{kind}"),
                    package: "alpha".into(),
                    kind: kind.into(),
                    name: kind.into(),
                    args: Vec::new(),
                })
                .collect(),
            inventory: vec![json!({"package":"alpha"}), json!({"package":"beta"})],
            metadata_digest: "inventory".into(),
            complete: true,
        };
        inventory.groups.push(TestGroup {
            id: "beta-lib".into(),
            package: "beta".into(),
            kind: "lib".into(),
            name: "beta".into(),
            args: vec!["--lib".into()],
        });
        for (selector, covered) in [("--all-targets", true), ("--lib", false)] {
            let declaration = ResolvedDeclaredVerificationCommand {
                node_id: None,
                program: "cargo".into(),
                args: ["test", "--locked", "-p", "alpha", selector]
                    .map(str::to_owned)
                    .to_vec(),
            };
            let id = "project-command-0";
            let digest = format!("sha256:{}", "a".repeat(64));
            let receipt = json!({
                "workItemId": "fixture",
                "planReceipt":{"workItemId":"fixture", "executedNodes":[id],"reusedNodes":[]},
                "results":[{"nodeId":id,"passed":true,"reused":false,"action":"execute","satisfiedBy":"execution","timedOut":false}],
                "executionRecords":[{"nodeId":id,"commandDigest":digest,"spawned":true,"passed":true,
                    "exitCode":0,"timedOut":false,"timeoutSeconds":8,"stdout":"","stderr":"",
                    "stdoutTruncated":false,"stderrTruncated":false}]
            });
            let formal = json!({"workItemId":"fixture","runtimeDigest":"runtime","repositoryId":"repo",
                "repositorySnapshotDigest":"snapshot","receipt":receipt});
            let mut stdout = receipt.clone();
            stdout["plannedNodes"] = json!([{"nodeId":id,"program":"cargo","args":declaration.args,
                "timeoutSeconds":8,"identityBinding":{"commandDigest":digest,"runtimeDigest":"runtime",
                "repositoryId":"repo","repositorySnapshotDigest":"snapshot"}}]);
            let mapped = map(
                &formal,
                &stdout,
                std::slice::from_ref(&declaration),
                &inventory,
            )
            .unwrap();
            assert_eq!(
                mapped.hosted_runtime_executed.contains(&"alpha".into()),
                covered
            );
            assert_eq!(mapped.coverage_required.contains(&"alpha".into()), !covered);
            assert!(mapped.coverage_required.contains(&"beta".into()));
            assert_eq!(mapped.metadata_digest, "inventory");
            assert_eq!(
                mapped.hosted_target_groups.len(),
                if covered { 2 } else { 0 }
            );
            assert_eq!(mapped.hosted_target_inventory.len(), usize::from(covered));
            let covered_ids = mapped
                .hosted_target_groups
                .iter()
                .map(|group| group["id"].as_str().unwrap())
                .collect::<BTreeSet<_>>();
            let context = super::super::ExecutionContext {
                cargo: std::path::Path::new("/bin/echo"),
                repository: std::path::Path::new("."),
                host: "x86_64-unknown-linux-gnu",
                release_source: None,
                #[cfg(target_os = "linux")]
                bin_observer_invocation: None,
                cargo_runner_config: "target.x86_64-unknown-linux-gnu.runner=[]",
                groups: &inventory.groups,
                workers: 2,
                test_threads: 1,
                timeout_seconds: 15,
            };
            let commands = super::super::execution_commands(
                &context,
                &covered_ids,
                super::super::TestGroupSchedule::FixedBatches,
            );
            let executed = cockpit_verification::execute_bounded(commands, 2).unwrap();
            assert!(executed.passed);
            assert_eq!(executed.nodes_reused, 0);
            assert_eq!(executed.processes_spawned, if covered { 1 } else { 3 });
            assert!(
                executed
                    .execution_records
                    .iter()
                    .any(|record| record.node_id == "beta-lib")
            );

            stdout["plannedNodes"][0]["identityBinding"]["repositoryId"] = json!("different");
            assert!(map(&formal, &stdout, &[declaration], &inventory).is_err());
        }
    }

    #[test]
    fn checks_diagnostic_encoding_and_preserves_truncation() {
        assert!(
            !diagnostic(
                &json!({"stdout":"e2","truncated":true}),
                "stdout",
                "truncated"
            )
            .unwrap()
        );
        assert!(
            diagnostic(
                &json!({"stdout":"e2","truncated":false}),
                "stdout",
                "truncated"
            )
            .is_err()
        );
        assert!(diagnostic(&json!({"stdout":"", "truncated":0}), "stdout", "truncated").is_err());
    }
}
