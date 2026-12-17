use super::{LocalNativeRequest, NativeReleaseTestLane, run_local_native};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Producer {
    MacWorkspacePrecompile,
    LinuxOwnedWorkspace,
    RegisteredNativeGate,
}

#[derive(Deserialize)]
struct PlannedGate {
    id: String,
    producer: Producer,
}

const OWNED_SUITE: &str = "local_existing_native_suite_observation";

fn strictly_local(value: &Value) -> bool {
    ["providerVerified", "complete", "formalAcceptance"]
        .into_iter()
        .all(|key| value[key] == false)
}

fn check_terminal(value: &Value, index: &Value, ids: &Value, gate: Option<&str>) -> Result<()> {
    ensure!(
        value["kind"] == "release_tests_native_diagnostic_component"
            && value["identityClass"] == "local_observed_child"
            && strictly_local(value)
            && ["base", "head", "tree", "target", "lockDigest"]
                .into_iter()
                .all(|key| value[key] == index[key])
            && value["requiredNativeGateIds"] == *ids
            && value["gate"] == json!(gate),
        "native terminal does not match its exact local Release Gate route"
    );
    Ok(())
}

pub(super) fn run(mut request: LocalNativeRequest) -> Result<Value> {
    let lane =
        NativeReleaseTestLane::parse(&request.target).context("unknown Release test lane")?;
    let expires = request
        .native_owner_deadline_unix
        .context("native Release lane requires its parent cutoff")?;
    let remaining = Duration::from_secs(expires)
        .checked_sub(SystemTime::now().duration_since(UNIX_EPOCH)?)
        .filter(|duration| !duration.is_zero())
        .context("native Release lane parent cutoff exhausted")?;
    let deadline = Instant::now()
        .checked_add(remaining)
        .context("native Release owner cutoff not representable")?;
    request.native_all = false;
    request.native_index = true;
    let index = run_local_native(&request, Some(deadline))?;
    ensure!(
        index["kind"] == "release_tests_native_index"
            && strictly_local(&index)
            && index["gatePlanDigest"]
                .as_str()
                .is_some_and(|digest| !digest.is_empty()),
        "missing canonical native Gate index"
    );
    let rows: Vec<PlannedGate> = serde_json::from_value(index["registeredRows"].clone())?;
    let mut unique = BTreeSet::new();
    ensure!(
        !rows.is_empty()
            && rows
                .iter()
                .all(|row| !row.id.is_empty() && unique.insert(&row.id)),
        "native Gate index contains missing or repeated IDs"
    );
    let expected_ids = json!(rows.iter().map(|row| &row.id).collect::<Vec<_>>());
    request.native_index = false;
    let suite = if matches!(lane.os(), "macos" | "windows") {
        request.native_suite = true;
        let suite = run_local_native(&request, Some(deadline))?;
        check_terminal(&suite, &index, &expected_ids, None)?;
        ensure!(
            suite["terminal"]["class"] == OWNED_SUITE,
            "native platform suite lacks its existing terminal"
        );
        Some(suite)
    } else {
        None
    };
    request.native_suite = false;
    let mut observations = Vec::with_capacity(rows.len());
    for row in &rows {
        if matches!(row.producer, Producer::MacWorkspacePrecompile) {
            let observed = suite
                .as_ref()
                .filter(|suite| {
                    lane.os() == "macos" && suite["terminal"]["registeredPrecompileGate"] == row.id
                })
                .context("Mac precompile lacks the registered native Gate terminal")?;
            observations.push(json!({
                "id":row.id, "owner":"mac_workspace_precompile",
                "terminalDigest":observed["terminal"]["terminalDigest"],
            }));
            continue;
        }
        request.gate = Some(row.id.clone());
        let started = Instant::now();
        let observed = run_local_native(&request, Some(deadline))
            .and_then(|observed| {
                check_terminal(&observed, &index, &expected_ids, Some(&row.id))?;
                Ok(observed)
            })
            .with_context(|| {
                format!(
                    "Release native Gate failed gate={} target={} elapsed_ms={}",
                    super::super::native_failure_gate_label(&row.id),
                    lane.target(),
                    started.elapsed().as_millis()
                )
            })?;
        let terminal = &observed["terminal"];
        let class = terminal["class"].as_str();
        ensure!(
            terminal["fullReleaseRouteDigest"] == index["gatePlanDigest"]
                && match row.producer {
                    Producer::LinuxOwnedWorkspace =>
                        lane.os() == "linux"
                            && class == Some("local_linux_owned_workspace_observation"),
                    Producer::RegisteredNativeGate =>
                        matches!(
                            class,
                            Some(
                                "local_registered_native_clippy_observation"
                                    | "local_registered_native_cargo_observation"
                            )
                        ) && terminal["gateId"] == row.id,
                    Producer::MacWorkspacePrecompile => false,
                },
            "native Gate terminal lacks its exact registered owner and Release route"
        );
        observations.push(json!({"id":row.id,"observation":observed}));
    }
    request.gate = None;
    request.native_index = true;
    ensure!(
        run_local_native(&request, Some(deadline))? == index,
        "exact native Gate route changed during the suite"
    );
    let custody_unproved = suite
        .as_ref()
        .is_some_and(|report| report["terminal"]["unmanagedDescendantsUnproved"] == true)
        || observations
            .iter()
            .any(|row| row["observation"]["terminal"]["unmanagedDescendantsUnproved"] == true);
    Ok(json!({
        "schemaVersion":1,
        "kind":"release_tests_native_lane_component",
        "identityClass":"local_observed_children",
        "providerVerified":false,
        "complete":false,
        "formalAcceptance":false,
        "requiredNativeTestsObserved":true,
        "unmanagedDescendantsUnproved":custody_unproved,
        "base":index["base"], "head":index["head"], "tree":index["tree"],
        "target":index["target"], "manifestDigest":index["manifestDigest"], "lockDigest":index["lockDigest"],
        "gatePlanDigest":index["gatePlanDigest"],
        "requiredNativeGateIds":expected_ids,
        "observedNativeGates":observations,
        "nativeSuite":suite,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_owner_deadline_is_not_reset_per_native_phase() {
        let now = Instant::now();
        let owner = now + Duration::from_secs(3);
        assert_eq!(
            super::super::phase_deadline(Duration::from_secs(900), Some(owner)).unwrap(),
            owner
        );
        assert!(super::super::phase_deadline(Duration::from_secs(900), Some(now)).is_err());
    }

    #[test]
    fn native_lane_terminal_rejects_other_routes_ids_and_formal_claims() {
        let index = json!({"base":"base","head":"head","tree":"tree","target":"native","lockDigest":"lock"});
        let ids = json!(["registered"]);
        let good = json!({
            "kind":"release_tests_native_diagnostic_component", "identityClass":"local_observed_child",
            "providerVerified":false, "complete":false, "formalAcceptance":false,
            "base":"base","head":"head","tree":"tree","target":"native","lockDigest":"lock",
            "requiredNativeGateIds":ids,"gate":"registered",
        });
        assert!(check_terminal(&good, &index, &ids, Some("registered")).is_ok());
        assert!(check_terminal(&good, &index, &ids, None).is_err());
        for (key, wrong) in [
            ("head", json!("other")),
            ("target", json!("other")),
            ("base", json!("other")),
            ("requiredNativeGateIds", json!(["registered", "duplicate"])),
            ("providerVerified", json!(true)),
            ("complete", json!(true)),
            ("formalAcceptance", json!(true)),
        ] {
            let mut altered = good.clone();
            altered[key] = wrong;
            assert!(
                check_terminal(&altered, &index, &ids, Some("registered")).is_err(),
                "{key}"
            );
        }
    }
}
