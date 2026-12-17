use super::*;
use phase_report::Progress;
use std::time::Duration;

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
    validate_registration_inventory(
        manifest,
        roots,
        GATES,
        PROOF_IMPACT,
        BOUND_FILES,
    )?;
    let findings = PROOF_IMPACT
        .iter()
        .filter_map(|(_, proof, _)| {
            super::negative_coverage::validate_bound_root(source, files, proof)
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

pub(super) fn run() -> Result<()> {
    let step_deadline = Deadline::after(Duration::from_secs(600));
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
    progress.phase("registration", MANIFEST, |deadline| {
        validate_bound_proof_registration(&source, revision, &files, &manifest, deadline)
    })?;
    let native_impact = match (route, quality.as_ref()) {
        (Route::Quality, Some(quality)) =>
            progress.phase("native_impact_binding", revision, |deadline| {
                independently_verified_native_impact_until(&source, revision, &plan, &manifest, quality, deadline)
            })?,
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
                    .args(required_native_gate_inventory_arguments(id, &command, ignored));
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
                .then(|| tested_impact::trusted_push_event(revision)).flatten();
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
            let runner_temp =
                PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP is required")?);
            let private = tempfile::tempdir_in(runner_temp).context("isolated Verus directory")?;
            let executable = provision(private.path(), &LINUX, deadline)?;
            Ok((private, executable))
        })?;
        for (key, proof) in &selected {
            let result = progress.phase("formal_proof", key, |deadline| {
                verify_proof(
                    &source,
                    &executable,
                    private.path(),
                    &LINUX,
                    proof,
                    deadline,
                )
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
            bind_source_until(&source, revision, deadline)? == files,
            "source changed during verification"
        );
        if let Some(quality) = &quality
            && native_impact.is_some()
        {
            ensure!(
                independently_verified_native_impact_until(&source, revision, &plan, &manifest, quality, deadline)?
                    == native_impact,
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
        "sourceFiles": files,
        "verifierAssetSha256": LINUX.archive_sha,
        "proofs": proofs,
        "proofStatuses": proof_statuses,
        "proofImpactBaseRevision": impact.map(|impact| impact.base),
        "verifierExecuted": !selected.is_empty(),
        "nativeGateTestInventory": inventories,
        "nativeGateStatuses": native_statuses,
    });
    progress.persist(&report)?;
    println!(
        "HCI governance gate passed for {revision}; {} proofs ran",
        selected.len()
    );
    Ok(())
}
