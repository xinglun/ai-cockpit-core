use crate::release_native_applicability::{
    ReleaseHost, ReleaseNativeApplicability, plan as applicability,
};
use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::{
    GateDefinition, GatePlan, load_manifest, read_bounded_gate_evidence,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}
fn digest_valid(value: &Value) -> bool {
    value
        .as_str()
        .and_then(|v| v.strip_prefix("sha256:"))
        .is_some_and(|hex| cockpit_core::lower_hex::has_width(hex, &[64]))
}
fn read_artifact(root: &Path, path: &Path) -> Result<(Value, String)> {
    let path =
        crate::local_repository_gates::resolve_repo_file(root, path, "release native evidence")?;
    let bytes = read_bounded_gate_evidence(fs::File::open(path)?)?;
    Ok((serde_json::from_slice(&bytes)?, sha256(&bytes)))
}
pub(crate) fn join(
    repository: &Path,
    route: &GatePlan,
    input_dir: &Path,
    common_identity: &Value,
) -> Result<Value> {
    let repository = repository.canonicalize()?;
    let path = crate::local_repository_gates::resolve_repo_file(
        &repository,
        Path::new("tests/ci/repository_gate_manifest.json"),
        "release manifest",
    )?;
    let manifest = load_manifest(&fs::read(path)?)?;
    cockpit_verification::gate_plan::validate_full_release_inventory(&manifest, route)?;
    let registry = manifest
        .gates
        .iter()
        .map(|g| (g.id.as_str(), g))
        .collect::<BTreeMap<_, _>>();
    let ordered = route
        .execution_order
        .iter()
        .map(|id| {
            registry
                .get(id.as_str())
                .copied()
                .context("release gate missing")
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        fs::symlink_metadata(input_dir)?.file_type().is_dir(),
        "release evidence root must be a real directory"
    );
    let input_dir = input_dir.canonicalize()?;
    let expected_names = ReleaseHost::ALL
        .into_iter()
        .map(|h| h.as_target().to_owned())
        .collect::<BTreeSet<_>>();
    let actual_names = fs::read_dir(&input_dir)?
        .map(|entry| -> Result<String> {
            let entry = entry?;
            ensure!(
                entry.file_type()?.is_dir(),
                "unexpected non-directory in native evidence root"
            );
            entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("non-Unicode native artifact directory"))
        })
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        actual_names == expected_names,
        "release needs exactly the five native targets"
    );
    let expected_inventory =
        crate::workspace_package_runner::release_expected_inventory(&repository)?;
    let mut reports = BTreeMap::<ReleaseHost, Value>::new();
    let mut targets = Vec::new();
    for host in ReleaseHost::ALL {
        let directory = input_dir.join(host.as_target());
        let (report, report_digest) =
            read_artifact(&input_dir, &directory.join("release-native-gates.json"))?;
        let (workspace, workspace_digest) = read_artifact(
            &input_dir,
            &directory.join("workspace-package-coverage.json"),
        )?;
        let mut identity = common_identity.clone();
        identity["target"] = json!(host.as_target());
        validate_host_report(&repository, host, &identity, &ordered, &report)
            .with_context(|| format!("native report {}", host.as_target()))?;
        validate_workspace(&workspace, &expected_inventory)
            .with_context(|| format!("native workspace {}", host.as_target()))?;
        let rows = report["gates"].as_array().context("native Gates missing")?;
        let workspace_gate = rows
            .iter()
            .find(|row| row["id"] == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID)
            .context("workspace Gate missing")?;
        ensure!(
            workspace_gate["workspaceCoverageDigest"] == workspace_digest,
            "workspace artifact digest mismatch for {}",
            host.as_target()
        );
        targets.push(json!({
            "target": host.as_target(), "executorDigest": report["identity"]["executorDigest"],
            "nativeReportDigest": report_digest, "workspaceCoverageDigest": workspace_digest,
            "gateCount": rows.len(),
            "passedGateCount": rows.iter().filter(|r| r["state"]=="passed").count(),
            "hostWitnessRequiredCount": rows.iter().filter(|r| r["state"]=="host_witness_required").count(),
            "notApplicableCount": rows.iter().filter(|r| r["state"]=="not_applicable").count()
        }));
        reports.insert(host, report);
    }
    validate_sibling_witnesses(&ordered, &reports)?;
    Ok(
        json!({"schemaVersion":1,"kind":"independent_release_native_join","state":"passed","complete":true,"identity":common_identity,"executionOrder":route.execution_order,"targets":targets}),
    )
}

fn validate_host_report(
    repository: &Path,
    host: ReleaseHost,
    identity: &Value,
    ordered: &[&GateDefinition],
    report: &Value,
) -> Result<()> {
    ensure!(
        report["schemaVersion"] == 1
            && report["kind"] == "independent_release_native_gates"
            && report["state"] == "host_complete"
            && report["executionOrder"] == json!(ordered.iter().map(|g| &g.id).collect::<Vec<_>>())
            && digest_valid(&report["identity"]["executorDigest"]),
        "invalid or incomplete native host report"
    );
    let mut actual = report["identity"].clone();
    actual
        .as_object_mut()
        .context("invalid native identity")?
        .remove("executorDigest");
    ensure!(&actual == identity, "native host identity mismatch");
    let rows = report["gates"]
        .as_array()
        .context("native Gate rows missing")?;
    ensure!(
        rows.len() == ordered.len(),
        "native report omitted or duplicated Gate rows"
    );
    let mut previous = BTreeMap::new();
    for (gate, row) in ordered.iter().zip(rows) {
        if identity["contractGateReportDigest"].is_string() {
            ensure!(
                row["notApplicableReason"] != "unattached_source_no_terminal_records",
                "managed release cannot claim unattached source exemption"
            );
        }
        validate_row(repository, host, gate, row).with_context(|| format!("Gate {}", gate.id))?;
        for dependency in &gate.depends_on {
            let prior: &&Value = previous
                .get(dependency.as_str())
                .context("native dependency missing or out of order")?;
            ensure!(
                prior["state"] == "passed"
                    || (gate.id == "ci_workspace_coverage_native_regression"
                        && dependency == "ci_workspace_coverage_regression"
                        && prior["state"] == "host_witness_required")
                    || (gate.id == "docs_acceptance"
                        && dependency == "docs_closed_work_item_promotion"
                        && prior["state"] == "not_applicable"
                        && prior["notApplicableReason"] == "unattached_source_no_terminal_records"),
                "native Gate dependency did not establish coverage"
            );
        }
        ensure!(
            previous.insert(gate.id.as_str(), row).is_none(),
            "duplicate Gate row"
        );
    }
    Ok(())
}

fn validate_row(
    repository: &Path,
    host: ReleaseHost,
    gate: &GateDefinition,
    row: &Value,
) -> Result<()> {
    let disposition = applicability(host, gate).map_err(anyhow::Error::msg)?;
    ensure!(
        row["id"] == gate.id
            && row["category"] == gate.category
            && row["command"] == json!(gate.command)
            && row["covers"] == json!(gate.covers)
            && (if gate.depends_on.is_empty() {
                row["dependsOn"].is_null()
            } else {
                row["dependsOn"] == json!(gate.depends_on)
            }),
        "native row differs from registered Gate"
    );
    let encoded: ReleaseNativeApplicability = serde_json::from_value(row["applicability"].clone())?;
    ensure!(encoded == disposition, "native applicability mismatch");
    ensure!(
        row["elapsedMs"].as_u64().is_some()
            && row["timedOut"] != true
            && row["cleanupUncertain"] != true
            && row["blockedBy"].is_null()
            && row["error"].is_null()
            && row["failureCode"].is_null(),
        "native Gate contains failed/incomplete execution"
    );
    if disposition.actual_command.is_none() {
        ensure!(
            row["state"] == "host_witness_required"
                && row["coverageClaimed"] == false
                && row["exitCode"].is_null()
                && row["stdoutDigest"].is_null()
                && row["observedPassingTests"].is_null()
                && row["workspaceCoverageDigest"].is_null(),
            "native host exemption falsely claims execution"
        );
        return Ok(());
    }
    if row["state"] == "not_applicable" {
        return validate_conditional(repository, gate, row);
    }
    ensure!(
        row["state"] == "passed"
            && row["coverageClaimed"] == true
            && row["exitCode"] == 0
            && row["notApplicableReason"].is_null()
            && row["historicalEvaluation"].is_null(),
        "applicable native Gate did not pass"
    );
    if gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID {
        ensure!(
            digest_valid(&row["workspaceCoverageDigest"]),
            "workspace receipt digest missing"
        );
        return Ok(());
    }
    ensure!(
        digest_valid(&row["stdoutDigest"]) && row["workspaceCoverageDigest"].is_null(),
        "native execution capture digest missing"
    );
    validate_test_execution(
        gate,
        disposition
            .actual_command
            .as_ref()
            .context("native actual command missing")?,
        row,
        !disposition.excluded_selectors.is_empty(),
    )
}
fn validate_conditional(repository: &Path, gate: &GateDefinition, row: &Value) -> Result<()> {
    ensure!(
        row["coverageClaimed"] == false && row["workspaceCoverageDigest"].is_null(),
        "conditional Gate falsely claimed coverage"
    );
    match gate.id.as_str() {
        "docs_closed_work_item_promotion" | "docs_work_item_status_consistency" => ensure!(
            row["notApplicableReason"]=="unattached_source_no_terminal_records" && row["exitCode"].is_null()
                && row["stdoutDigest"].is_null() && row["observedPassingTests"].is_null() && row["historicalEvaluation"].is_null()
                && cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(repository),
            "conditional documentation Gate lacks source-only absence"),
        "conformance_reference_file_inventory" | "evaluation_cognitive_benefit" => {
            ensure!(row["exitCode"]==3 && digest_valid(&row["stdoutDigest"]) && row["notApplicableReason"]=="optional_historical_corpus_not_configured",
                "conditional historical Gate lacks optional-corpus evidence");
            let accepted=crate::local_repository_gates::verify_historical_unavailable(repository,gate,3,&serde_json::to_string(&row["historicalEvaluation"])?, "")
                .context("conditional historical Gate receipt is not exact")?;
            ensure!(accepted["historicalEvaluation"]==row["historicalEvaluation"], "conditional historical observation differs");
        },
        _=>anyhow::bail!("unexpected not-applicable native Gate"),
    }
    Ok(())
}
fn passing_names(row: &Value) -> Result<Vec<&str>> {
    row["observedPassingTests"]
        .as_array()
        .context("native passing names not reported")?
        .iter()
        .map(|name| {
            name.as_str()
                .filter(|name| !name.is_empty())
                .context("invalid passing test name")
        })
        .collect()
}
fn exact(command: &[String]) -> bool {
    command
        .iter()
        .position(|a| a == "--")
        .is_some_and(|index| command[index + 1..].iter().any(|a| a == "--exact"))
}
fn selector_observed(names: &[&str], selector: &str, exact: bool) -> bool {
    if exact {
        names.iter().filter(|n| **n == selector).count() == 1
    } else {
        names.iter().any(|n| n.contains(selector))
    }
}
fn validate_test_execution(
    gate: &GateDefinition,
    command: &[String],
    row: &Value,
    subset: bool,
) -> Result<()> {
    if !command
        .iter()
        .take(2)
        .map(String::as_str)
        .eq(["cargo", "test"])
    {
        return Ok(());
    }
    let harness = command
        .iter()
        .position(|a| a == "--")
        .map_or(&[][..], |index| &command[index + 1..]);
    if command
        .windows(2)
        .any(|a| a == ["--test", "governance_integrity_fixture_tool"])
    {
        ensure!(
            harness.len() == 1 && row["nativeFixtureMode"] == harness[0],
            "native governance custom fixture mode did not execute"
        );
        return Ok(());
    }
    let names = passing_names(row)?;
    let count = row["observedPassingTestCount"]
        .as_u64()
        .context("native passing count missing")?;
    ensure!(
        count > 0 && count >= names.len() as u64,
        "native Cargo Gate executed zero tests or counts differ"
    );
    if let Some(selectors) =
        crate::no_warnings::exact_harness_selectors(harness).map_err(anyhow::Error::msg)?
    {
        ensure!(
            selectors.iter().all(|s| selector_observed(&names, s, true)),
            "native Cargo Gate omitted exact selector"
        );
    } else if subset {
        ensure!(
            harness
                .iter()
                .filter(|arg| !arg.starts_with('-'))
                .all(|s| selector_observed(&names, s, false)),
            "native Cargo subset omitted applicable filter"
        );
    }
    if let Some(cases) = crate::cargo_test_evidence::required_rule_publication_cases(&gate.id) {
        let disposition: ReleaseNativeApplicability =
            serde_json::from_value(row["applicability"].clone())?;
        for case in cases {
            if disposition
                .excluded_selectors
                .iter()
                .any(|s| s.selector == *case)
            {
                continue;
            }
            ensure!(
                selector_observed(&names, case, true),
                "signed rule publication witness missing"
            );
        }
    }
    Ok(())
}
fn validate_sibling_witnesses(
    ordered: &[&GateDefinition],
    reports: &BTreeMap<ReleaseHost, Value>,
) -> Result<()> {
    for host in ReleaseHost::ALL {
        let rows = reports.get(&host).context("missing native report")?["gates"]
            .as_array()
            .context("missing host Gates")?;
        ensure!(rows.len() == ordered.len(), "incomplete host row count");
        for (index, gate) in ordered.iter().enumerate() {
            let disposition = applicability(host, gate).map_err(anyhow::Error::msg)?;
            for exclusion in disposition.excluded_selectors {
                ensure!(
                    !exclusion.eligible_witness_hosts.is_empty(),
                    "eligible native witness missing"
                );
                for sibling in exclusion.eligible_witness_hosts {
                    let row = reports
                        .get(&sibling)
                        .context("missing eligible sibling report")?["gates"]
                        .get(index)
                        .context("missing sibling Gate")?;
                    ensure!(
                        row["id"] == gate.id
                            && row["state"] == "passed"
                            && row["coverageClaimed"] == true
                            && row["exitCode"] == 0
                            && digest_valid(&row["stdoutDigest"]),
                        "eligible sibling Gate did not pass: {} {}",
                        sibling.as_target(),
                        gate.id
                    );
                    let native = applicability(sibling, gate).map_err(anyhow::Error::msg)?;
                    ensure!(
                        native.actual_command.is_some()
                            && !native
                                .excluded_selectors
                                .iter()
                                .any(|s| s.selector == exclusion.selector),
                        "eligible sibling did not execute required selector"
                    );
                    if exclusion.selector != "*" {
                        let names = passing_names(row)?;
                        let required_exact = exact(&gate.command)
                            || (gate.id == "ci_workflow_convergence"
                                && crate::release_native_applicability::WORKFLOW_UNIX_NATIVE_CASES
                                    .contains(&exclusion.selector.as_str()))
                            || crate::cargo_test_evidence::required_rule_publication_cases(
                                &gate.id,
                            )
                            .is_some_and(|cases| cases.contains(&exclusion.selector.as_str()));
                        ensure!(
                            selector_observed(&names, &exclusion.selector, required_exact),
                            "missing sibling witness: {} {} {}",
                            sibling.as_target(),
                            gate.id,
                            exclusion.selector
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
fn validate_workspace(report: &Value, expected: &Value) -> Result<()> {
    let packages = expected["packages"]
        .as_array()
        .context("expected workspace packages missing")?;
    let groups = expected["groups"]
        .as_array()
        .context("expected workspace groups missing")?;
    let inventory = expected["inventory"]
        .as_array()
        .context("expected workspace inventory missing")?;
    let results = report["groups"]
        .as_array()
        .context("native workspace groups missing")?;
    ensure!(
        !packages.is_empty() && !groups.is_empty() && !inventory.is_empty(),
        "empty expected workspace inventory"
    );
    ensure!(
        report["schemaVersion"] == 1
            && report["state"] == "passed"
            && report["complete"] == true
            && report["coverage"] == "workspace_complete"
            && report["planned"] == expected["packages"]
            && report["executed"] == expected["packages"]
            && report["executedByCoverageRunner"] == expected["packages"]
            && report["executedByHostedRuntime"] == json!([])
            && report["omitted"] == json!([])
            && report["verificationReceiptState"] == "not_provided"
            && report["hostedTargetGroups"].is_null()
            && report["hostedTargetInventory"].is_null()
            && report["hostedMetadataDigest"].is_null()
            && digest_valid(&report["metadataDigest"])
            && report["metadataDigest"] == report["groupMetadataDigest"]
            && report["targetInventory"] == expected["inventory"]
            && report["processesSpawned"].as_u64() == Some(groups.len() as u64)
            && results.len() == groups.len(),
        "native workspace inventory incomplete, altered or reused"
    );
    crate::workspace_package_runner::validate_release_amendment_partitions(results)?;
    let mut seen = BTreeSet::new();
    for (result, group) in results.iter().zip(groups) {
        ensure!(
            result["id"].as_str().is_some_and(|id| seen.insert(id))
                && ["id", "package", "kind", "name", "args"]
                    .iter()
                    .all(|key| result[*key] == group[*key])
                && result["state"] == "passed"
                && result["exitCode"] == 0
                && result["processExitCode"] == 0
                && result["timedOut"] == false
                && result["terminationSignal"].is_null()
                && result["failureReason"].is_null()
                && result["diagnostic"].is_null(),
            "native workspace group did not actually pass"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;

    fn gate(id: &str) -> GateDefinition {
        load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)
            .unwrap()
            .gates
            .into_iter()
            .find(|gate| gate.id == id)
            .unwrap()
    }
    fn passed_row(gate: &GateDefinition, host: ReleaseHost, names: &[&str]) -> Value {
        let disposition = applicability(host, gate).unwrap();
        let mut row = json!({"id":gate.id,"category":gate.category,"command":gate.command,"covers":gate.covers,
           "dependsOn":if gate.depends_on.is_empty(){Value::Null}else{json!(gate.depends_on)},
           "applicability":disposition,"elapsedMs":1,"coverageClaimed":disposition.actual_command.is_some()});
        if disposition.actual_command.is_some() {
            row["state"] = json!("passed");
            row["exitCode"] = json!(0);
            row["stdoutDigest"] = json!(sha256(b"capture"));
            row["observedPassingTests"] = json!(names);
            row["observedPassingTestCount"] = json!(names.len());
        } else {
            row["state"] = json!("host_witness_required");
        }
        row
    }

    #[test]
    fn native_join_rejects_identity_and_gate_mutations_and_zero_tests() {
        let host = ReleaseHost::LinuxX64;
        let mut gate = gate("ci_core_release_file_size_green");
        gate.depends_on.clear();
        let passing = "first_party_script_policy::tests::committed_candidate_budget_flags_an_unchanged_large_core_file";
        let identity = json!({"repositoryId":"12","releasePlanDigest":sha256(b"plan"),"routeDigest":sha256(b"route"),
            "sourceRevision":"head","sourceTree":"tree","manifestDigest":sha256(b"manifest"),"runId":42,"runAttempt":1,"target":host.as_target()});
        let mut report_identity = identity.clone();
        report_identity["executorDigest"] = json!(sha256(b"executor"));
        let report = json!({"schemaVersion":1,"kind":"independent_release_native_gates","state":"host_complete",
            "identity":report_identity,"executionOrder":[gate.id],"gates":[passed_row(&gate,host,&[passing])]});
        let check = |r: &Value| validate_host_report(Path::new("."), host, &identity, &[&gate], r);
        check(&report).unwrap();
        for key in [
            "releasePlanDigest",
            "routeDigest",
            "manifestDigest",
            "sourceRevision",
            "sourceTree",
            "runId",
            "runAttempt",
            "repositoryId",
            "target",
            "executorDigest",
        ] {
            let mut changed = report.clone();
            changed["identity"][key] = json!("different");
            assert!(check(&changed).is_err(), "{key}");
        }
        let mut omitted = report.clone();
        omitted["gates"] = json!([]);
        assert!(check(&omitted).is_err());
        let mut zero = report.clone();
        zero["gates"][0]["observedPassingTestCount"] = json!(0);
        zero["gates"][0]["observedPassingTests"] = json!([]);
        assert!(check(&zero).is_err());
        let mut fake = report.clone();
        fake["gates"][0]["observedPassingTests"] = json!(["wrong_test"]);
        assert!(check(&fake).is_err());
        let mut missing = report.clone();
        missing["gates"][0]["stdoutDigest"] = Value::Null;
        assert!(check(&missing).is_err());
    }

    #[test]
    fn native_join_requires_every_eligible_sibling_actual_named_witness() {
        let gate = gate("ci_hci_governance_rule_publication");
        let signed = crate::cargo_test_evidence::RULE_PUBLICATION_NATIVE[0];
        let mut reports = ReleaseHost::ALL
            .into_iter()
            .map(|host| {
                let names = if host == ReleaseHost::WindowsX64 {
                    vec!["windows_case"]
                } else {
                    vec![signed]
                };
                (host, json!({"gates":[passed_row(&gate,host,&names)]}))
            })
            .collect::<BTreeMap<_, _>>();
        validate_sibling_witnesses(&[&gate], &reports).unwrap();
        reports.get_mut(&ReleaseHost::MacX64).unwrap()["gates"][0]["observedPassingTests"] =
            json!(["other_case"]);
        assert!(validate_sibling_witnesses(&[&gate], &reports).is_err());
        reports.get_mut(&ReleaseHost::MacX64).unwrap()["gates"][0]["observedPassingTests"] =
            json!([signed]);
        reports.get_mut(&ReleaseHost::LinuxArm64).unwrap()["gates"][0]["state"] =
            json!("host_witness_required");
        assert!(validate_sibling_witnesses(&[&gate], &reports).is_err());
    }

    #[test]
    fn native_join_requires_exact_workflow_unix_witnesses() {
        let gate = gate("ci_workflow_convergence");
        let cases = crate::release_native_applicability::WORKFLOW_UNIX_NATIVE_CASES;
        let mut reports = ReleaseHost::ALL
            .into_iter()
            .map(|host| {
                let names = if host == ReleaseHost::WindowsX64 {
                    &["windows_case"][..]
                } else {
                    cases
                };
                (host, json!({"gates":[passed_row(&gate,host,names)]}))
            })
            .collect::<BTreeMap<_, _>>();
        validate_sibling_witnesses(&[&gate], &reports).unwrap();
        let mut incorrect = cases
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>();
        incorrect[0].push_str("_not_the_registered_case");
        reports.get_mut(&ReleaseHost::MacArm64).unwrap()["gates"][0]["observedPassingTests"] =
            json!(incorrect);
        assert!(validate_sibling_witnesses(&[&gate], &reports).is_err());
        let mut duplicate = cases.to_vec();
        duplicate[0] = cases[1];
        reports.get_mut(&ReleaseHost::MacArm64).unwrap()["gates"][0]["observedPassingTests"] =
            json!(duplicate);
        assert!(validate_sibling_witnesses(&[&gate], &reports).is_err());
    }

    #[test]
    fn native_join_workspace_rejects_altered_omitted_reused_and_zero_groups() {
        let g =
            json!({"id":"pkg/lib/pkg","package":"pkg","kind":"lib","name":"pkg","args":["--lib"]});
        let i = json!({"package":"pkg","kind":"lib","name":"pkg","test":true,"selected":true,"reason":"explicit_all_targets_selection"});
        let expected = json!({"packages":["pkg"],"inventory":[i],"groups":[g]});
        let mut group = g;
        group["state"] = json!("passed");
        group["exitCode"] = json!(0);
        group["processExitCode"] = json!(0);
        group["timedOut"] = json!(false);
        let report = json!({"schemaVersion":1,"state":"passed","complete":true,"coverage":"workspace_complete",
            "planned":["pkg"],"executed":["pkg"],"executedByCoverageRunner":["pkg"],"executedByHostedRuntime":[],
            "omitted":[],"verificationReceiptState":"not_provided","metadataDigest":sha256(b"metadata"),
            "groupMetadataDigest":sha256(b"metadata"),"targetInventory":[i],"processesSpawned":1,"groups":[group]});
        validate_workspace(&report, &expected).unwrap();
        for (key, value) in [
            ("groups", json!([])),
            ("processesSpawned", json!(0)),
            ("executedByHostedRuntime", json!(["pkg"])),
            ("targetInventory", json!([])),
            ("groupMetadataDigest", json!(sha256(b"other"))),
        ] {
            let mut changed = report.clone();
            changed[key] = value;
            assert!(validate_workspace(&changed, &expected).is_err(), "{key}");
        }
        let mut failed = report.clone();
        failed["groups"][0]["processExitCode"] = Value::Null;
        assert!(validate_workspace(&failed, &expected).is_err());
    }
}
