use super::*;
use phase_report::Progress;
use proof_phase_diagnostic::EvidenceSink;
use std::cell::RefCell;
use std::time::Duration;

pub(super) const GUARDRAIL_ARGUMENTS: [&str; 7] = [
    "run",
    "--quiet",
    "--locked",
    "-p",
    "cockpit-verification",
    "--bin",
    "cockpit-guardrail",
];

pub(super) fn require_verifier_host(os: &str, arch: &str) -> Result<()> {
    ensure!(
        os == LINUX.os && arch == "x86_64",
        "hosted proof requires its existing Ubuntu x86_64 job"
    );
    Ok(())
}

pub(super) fn validate_bound_proof_registration(
    source: &Path,
    revision: &str,
    files: &BTreeMap<String, String>,
    manifest: &Value,
    deadline: Deadline,
) -> Result<()> {
    let roots = committed_proof_roots_until(source, revision, deadline)?;
    validate_bound_proof_registration_with_roots(source, files, manifest, &roots)
}

pub(super) fn validate_bound_proof_registration_with_roots(
    source: &Path,
    files: &BTreeMap<String, String>,
    manifest: &Value,
    roots: &BTreeSet<String>,
) -> Result<()> {
    validate_registration_inventory(manifest, roots, GATES, PROOF_IMPACT, BOUND_FILES)?;
    let findings = PROOF_IMPACT
        .iter()
        .filter_map(|(_, proof, inputs)| {
            super::negative_coverage::validate_bound_root(source, files, proof, inputs)
                .err()
                .map(|error| format!("{}: {error:#}", proof.path))
        })
        .collect::<Vec<_>>();
    ensure!(
        findings.is_empty(),
        "formal negative coverage:\n{}",
        findings.join("\n")
    );
    Ok(())
}

pub(super) fn proof_review_inventory() -> Value {
    Value::Array(
        PROOF_IMPACT
            .iter()
            .map(|(key, proof, inputs)| {
                json!({
                    "key": key,
                    "root": proof.path,
                    "positive": proof.positive,
                    "negative": proof.negative,
                    "assertion": proof.assertion,
                    "inputs": inputs,
                    "phases": proof_schedule::required_phases(proof).map(|phase| json!({
                        "name": phase.name,
                        "cfg": phase.cfg,
                        "positive": phase.proof.positive,
                        "negative": phase.proof.negative,
                        "assertion": phase.proof.assertion,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

#[cfg(test)]
#[test]
fn review_inventory_exports_the_canonical_proof_and_producer_registrations() {
    let inventory = proof_review_inventory();
    let families = inventory.as_array().unwrap();
    assert_eq!(families.len(), PROOF_IMPACT.len());
    for ((key, proof, inputs), family) in PROOF_IMPACT.iter().zip(families) {
        assert_eq!(family["key"], *key);
        assert_eq!(family["root"], proof.path);
        assert_eq!(family["positive"], proof.positive);
        assert_eq!(family["negative"], proof.negative);
        assert_eq!(family["assertion"], proof.assertion);
        assert_eq!(family["inputs"], json!(inputs));
        let phases = family["phases"].as_array().unwrap();
        let exact_phases = proof_schedule::required_phases(proof).collect::<Vec<_>>();
        assert_eq!(phases.len(), exact_phases.len());
        for (observed, expected) in phases.iter().zip(exact_phases) {
            assert_eq!(observed["name"], expected.name);
            assert_eq!(observed["cfg"], json!(expected.cfg));
            assert_eq!(observed["positive"], expected.proof.positive);
            assert_eq!(observed["negative"], expected.proof.negative);
            assert_eq!(observed["assertion"], expected.proof.assertion);
        }
    }
}

pub(super) fn run() -> Result<()> {
    let (execution_seconds, _) = hci_formal_budget::formal_proof_budget();
    let step_deadline = Deadline::after(Duration::from_secs(execution_seconds));
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [source, revision, mode] = args.as_slice() else {
        bail!("expected source directory, tested revision, and route");
    };
    let source = Path::new(source)
        .canonicalize()
        .context("source directory")?;
    let revision = revision.to_str().context("tested revision is not UTF-8")?;
    let mode = mode.to_str().context("gate route is not UTF-8")?;
    let route = match mode {
        "quality" => Route::Quality,
        "release" => Route::Release,
        _ => bail!("unknown HCI governance gate route: {mode}"),
    };
    ensure!(
        is_commit_id(revision),
        "tested revision must be a full Git commit"
    );
    let target = source.join("target");
    ensure!(
        target.canonicalize()? == target,
        "unexpected target location"
    );
    let runner_temp = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP is required")?)
        .canonicalize()?;
    let admission_sha256 =
        review_admission::require(&source, revision, mode, &runner_temp, step_deadline)?;
    let raw_path = runner_temp.join("cockpit-hci-proof-evidence");
    let raw = EvidenceSink::open_hosted(&raw_path, &source)?;
    let run = env::var("GITHUB_RUN_ID").context("hosted proof run ID")?;
    let attempt = env::var("GITHUB_RUN_ATTEMPT").context("hosted proof run attempt")?;
    let workflow = env::var("GITHUB_WORKFLOW_SHA").context("hosted proof workflow revision")?;
    ensure!(
        run.parse::<u64>().is_ok_and(|n| n > 0)
            && attempt.parse::<u64>().is_ok_and(|n| n > 0)
            && is_commit_id(&workflow),
        "invalid hosted proof run identity"
    );
    let pending = json!({"schemaVersion":1,"kind":"hosted_proof_raw_binding","bindingState":"pending","testedRevision":revision,"workflowRevision":workflow,"run":run,"attempt":attempt,"route":mode,"proofReviewAdmissionSha256":admission_sha256});
    raw.json(&pending)?;
    let mut progress = Progress::start(
        &target,
        json!({
            "schemaVersion":1,"kind":"hci_governance_proof","route":mode,
            "testedRevision":revision,"bindingState":"pending"
        }),
        step_deadline,
    )?;
    let route_path = match route {
        Route::Quality => "target/quality-route.json",
        Route::Release => "target/release-quality-route.json",
    };
    let (files, plan, receipt, quality, manifest) =
        progress.phase("initial_source_binding", revision, |deadline| {
            let files = bind_source_until(&source, revision, deadline)?;
            let plan = read_json(&source, route_path)?;
            let receipt = read_json(&source, "target/repository-gates.json")?;
            let quality = match route {
                Route::Quality => Some(read_json(&source, "target/ci-revision-binding.json")?),
                Route::Release => None,
            };
            check_gate_binding(
                route,
                revision,
                &files[MANIFEST],
                &plan,
                &receipt,
                quality.as_ref(),
            )?;
            let manifest_bytes = exact_source_file(&source, MANIFEST)?;
            ensure!(
                format!("sha256:{:x}", Sha256::digest(&manifest_bytes)) == files[MANIFEST],
                "native HCI gate manifest differs from the tested commit"
            );
            let manifest: Value =
                serde_json::from_slice(&manifest_bytes).context("parse bound HCI manifest")?;
            Ok((files, plan, receipt, quality, manifest))
        })?;
    progress.bind_verified_source(json!(files), plan["receiptDigest"].clone());
    let mut binding = pending;
    binding["bindingState"] = json!("verified");
    binding["sourceFiles"] = json!(files);
    binding["routeReceiptDigest"] = plan["receiptDigest"].clone();
    binding["verifierAssetSha256"] = json!(LINUX.archive_sha);
    let raw_binding = raw.json(&binding)?;
    progress.phase("registration", MANIFEST, |deadline| {
        validate_bound_proof_registration(&source, revision, &files, &manifest, deadline)
    })?;
    // Changed sources and gates must match the accepted change decisions.
    progress.phase("guardrail", revision, |deadline| {
        let mut judge = Command::new("cargo");
        judge
            .current_dir(&source)
            .args(GUARDRAIL_ARGUMENTS)
            .arg("--")
            .arg(&source)
            .arg(revision);
        check_output_until(&mut judge, "guardrail", deadline).map(|_| ())
    })?;
    let native_impact = match (route, quality.as_ref()) {
        (Route::Quality, Some(quality)) => {
            progress.phase("native_impact_binding", revision, |deadline| {
                independently_verified_native_impact_until(
                    &source, revision, &plan, &manifest, quality, deadline,
                )
            })?
        }
        _ => None,
    };
    let mut inventories = BTreeMap::new();
    let mut native_statuses = serde_json::Map::new();
    for (id, tests) in GATES {
        let found = progress.phase("native_inventory", id, |deadline| {
            let Some(command) = observed_native_gate(
                &receipt,
                &manifest,
                id,
                native_impact.as_ref(),
                matches!(route, Route::Quality),
            )?
            else {
                return Ok(None);
            };
            let list = |ignored| -> Result<String> {
                let mut list = Command::new(&command[0]);
                list.current_dir(&source)
                    .args(required_native_gate_inventory_arguments(
                        id, &command, ignored,
                    ));
                let operation = if ignored {
                    "list ignored tests"
                } else {
                    "list native tests"
                };
                Ok(String::from_utf8(
                    check_output_until(&mut list, operation, deadline)?.stdout,
                )?)
            };
            Ok(Some(check_inventory(
                id,
                tests,
                &list(false)?,
                &list(true)?,
            )?))
        })?;
        if let Some(found) = found {
            inventories.insert(*id, found);
            native_statuses.insert((*id).into(), json!({"state":"passed"}));
            progress.native_complete(id);
        } else {
            native_statuses.insert(
                (*id).into(),
                json!({"state":"untested","reason":"unchanged"}),
            );
        }
    }

    let impact = if let Some(quality) = quality.as_ref() {
        progress.phase("formal_impact_binding", revision, |deadline| {
            let event = (quality["eventName"] == "push")
                .then(|| tested_impact::trusted_push_event(revision))
                .flatten();
            proof_impact_until(&source, revision, &plan, quality, event.as_ref(), deadline)
        })?
    } else {
        None
    };
    let selected = selected_proofs(route, impact.as_ref().map(|impact| impact.paths.as_slice()));
    let mut proofs = json!({"positive": null, "negative": null});
    let mut proof_statuses = serde_json::Map::new();
    for (key, _, _) in PROOF_IMPACT {
        proof_statuses.insert(
            (*key).into(),
            json!({"state": "untested", "reason": "unchanged"}),
        );
        if *key != "preparedStart" {
            proofs[*key] = Value::Null;
        }
    }
    if !selected.is_empty() {
        let (private, executable) = progress.phase("verifier_provision", "verus", |deadline| {
            require_verifier_host(env::consts::OS, env::consts::ARCH)?;
            let private = tempfile::tempdir_in(&runner_temp).context("isolated Verus directory")?;
            let executable = provision(private.path(), &LINUX, deadline)?;
            Ok((private, executable))
        })?;
        for (key, proof) in &selected {
            let result = progress.phase("formal_proof", key, |deadline| {
                let capture_error = RefCell::new(None);
                let verdict = verify_proof(
                    &source,
                    &executable,
                    private.path(),
                    &LINUX,
                    proof,
                    deadline,
                    |phase, event| {
                        let capture_available = capture_error.borrow().is_none();
                        if capture_available
                            && let Err(error) = raw.hosted_phase(
                                proof.path,
                                phase,
                                &raw_binding,
                                &files[proof.path],
                                &event,
                            )
                        {
                            *capture_error.borrow_mut() = Some(error);
                        }
                        proof_phase_diagnostic::write(key, phase, event);
                    },
                );
                if let Some(error) = capture_error.into_inner() {
                    return Err(error.context("persist raw hosted proof phase evidence"));
                }
                verdict
            })?;
            if *key == "preparedStart" {
                store_prepared_start_proof(&mut proofs, &result)?;
            } else {
                proofs[*key] = result;
            }
            proof_statuses.insert((*key).into(), json!({"state": "passed"}));
            progress.proof_complete(key);
        }
    }
    progress.phase("final_source_binding", revision, |deadline| {
        ensure!(
            review_admission::require(&source, revision, mode, &runner_temp, deadline)?
                == admission_sha256,
            "proof review admission changed during verification"
        );
        ensure!(
            bind_source_until(&source, revision, deadline)? == files,
            "source changed during verification"
        );
        if let Some(quality) = &quality
            && native_impact.is_some()
        {
            ensure!(
                independently_verified_native_impact_until(
                    &source, revision, &plan, &manifest, quality, deadline
                )? == native_impact,
                "native HCI tested impact changed during verification"
            );
        }
        ensure!(
            read_json(&source, "target/repository-gates.json")? == receipt
                && read_json(&source, route_path)? == plan
                && (quality.is_none()
                    || read_json(&source, "target/ci-revision-binding.json")?
                        == quality.as_ref().cloned().unwrap_or_default()),
            "gate evidence changed during verification"
        );
        Ok(())
    })?;
    let report = json!({
        "schemaVersion": 1,
        "kind": "hci_governance_proof",
        "state": proof_execution_state(selected.len()),
        "complete": true,
        "route": mode,
        "testedRevision": revision,
        "routeReceiptDigest": plan["receiptDigest"],
        "proofReviewAdmissionSha256": admission_sha256,
        "sourceFiles": files,
        "verifierAssetSha256": LINUX.archive_sha,
        "proofs": proofs,
        "proofStatuses": proof_statuses,
        "proofImpactBaseRevision": impact.map(|impact| impact.base),
        "verifierExecuted": !selected.is_empty(),
        "nativeGateTestInventory": inventories,
        "nativeGateStatuses": native_statuses,
    });
    raw.json(&json!({"schemaVersion":1,"kind":"hosted_proof_raw_terminal","sourceBindingSha256":raw_binding,"state":"complete","selectedProofs":selected.len()}))?;
    progress.persist(&report)?;
    println!(
        "HCI governance gate passed for {revision}; {} proofs ran",
        selected.len()
    );
    Ok(())
}
