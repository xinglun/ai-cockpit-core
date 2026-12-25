#[cfg(any(test, target_os = "linux"))]
use cockpit_verification::{
    gate_plan::{GateDefinition, GateManifest, GatePlan},
    incremental_impact::{ChangedPath, SelectionMode, select_manifest_development_gates},
};
use serde_json::{Value, json};
#[cfg(any(test, target_os = "linux"))]
use sha2::{Digest, Sha256};
#[cfg(any(test, target_os = "linux"))]
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

#[cfg(any(test, target_os = "linux"))]
pub(super) fn can_record_unchanged(
    dependencies: &[String],
    previous: &std::collections::BTreeMap<String, Value>,
    witness: &Value,
) -> bool {
    witness["state"] == "confirmed_unaffected"
        && dependencies.iter().all(|id| {
            previous.get(id).is_some_and(|terminal| {
                terminal["state"] == "not_applicable"
                    && terminal["notApplicableReason"] == "confirmed_unaffected_by_tested_source"
                    && terminal["coverageClaimed"] == false
                    && terminal["testedImpact"] == *witness
            })
        })
}

pub(super) fn dispatch(
    status: Option<Value>,
    result: &mut Value,
    launch: impl FnOnce(&mut Value) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let unaffected = status
        .as_ref()
        .is_some_and(|value| value["state"] == "confirmed_unaffected");
    if let Some(status) = status {
        result["testedImpact"] = status;
    }
    if unaffected {
        result["state"] = json!("not_applicable");
        result["notApplicableReason"] = json!("confirmed_unaffected_by_tested_source");
        result["coverageClaimed"] = json!(false);
        return Ok(());
    }
    launch(result)
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn workspace_matches(repository: &Path, workspace: &Path) -> bool {
    repository
        .canonicalize()
        .ok()
        .is_some_and(|repo| repo.is_dir() && workspace.canonicalize().ok().as_ref() == Some(&repo))
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn route_matches(route: &GatePlan, receipt: &Value) -> bool {
    serde_json::to_value(route)
        .and_then(|route| serde_json::to_vec(&route))
        .ok()
        .is_some_and(|bytes| {
            receipt["routeDigest"] == format!("sha256:{:x}", Sha256::digest(bytes))
        })
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn copy_verified_image(
    verifier: &Path,
    expected: &str,
    destination: &mut impl Write,
) -> std::io::Result<bool> {
    const LIMIT: u64 = 128 * 1024 * 1024;
    if expected.len() != 64
        || !expected.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !fs::symlink_metadata(verifier)?.is_file()
    {
        return Ok(false);
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = options.open(verifier)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > LIMIT {
        return Ok(false);
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut copied = 0u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        copied += count as u64;
        if copied > metadata.len() || copied > LIMIT {
            return Ok(false);
        }
        let chunk = &buffer[..count];
        destination.write_all(chunk)?;
        hasher.update(chunk);
    }
    Ok(copied == metadata.len() && format!("{:x}", hasher.finalize()) == expected)
}

#[cfg(test)]
fn verifier_bytes_match(verifier: &Path, expected: &str) -> bool {
    copy_verified_image(verifier, expected, &mut std::io::sink()).unwrap_or(false)
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn optional_cognitive_gate(manifest: &GateManifest, gate: &GateDefinition) -> bool {
    crate::historical_applicability::registered_arguments(&gate.id, &gate.command).is_some()
        && !gate.impact_always
        && gate
            .impact_inputs
            .as_ref()
            .is_some_and(|inputs| !inputs.is_empty())
        && manifest
            .gates
            .iter()
            .all(|other| !other.depends_on.contains(&gate.id))
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn confirmed_unaffected_cognitive(
    manifest: &GateManifest,
    gate: &GateDefinition,
    route: &GatePlan,
    receipt: &Value,
) -> bool {
    let eligible = optional_cognitive_gate(manifest, gate)
        && route.stage == "pull_request"
        && route.contract_path.is_none()
        && route.contract_digest.is_none()
        && !matches!(route.risk.as_str(), "high" | "critical" | "destructive")
        && receipt["schemaVersion"] == 1
        && receipt["kind"] == "ci_tested_impact"
        && receipt["eventName"] == "pull_request"
        && receipt["sourceHeadRevision"] == route.head_revision
        && receipt["testedManifestDigest"] == route.manifest_digest
        && receipt["observation"]["state"] == "confirmed";
    if !eligible {
        return false;
    }
    let Ok(facts) =
        serde_json::from_value::<Vec<ChangedPath>>(receipt["observation"]["changes"].clone())
    else {
        return false;
    };
    if facts.is_empty() {
        return true;
    }
    if !facts.iter().all(|fact| {
        fact.path.starts_with("docs/")
            && fact.path.ends_with(".md")
            && !fact.path.starts_with("docs/work-items/")
    }) {
        return false;
    }
    let selection =
        select_manifest_development_gates(manifest, &route.required_gate_ids, &facts, false);
    selection.mode == SelectionMode::Incremental && !selection.gate_ids.contains(&gate.id)
}
#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{GatePlanInput, plan_gate_route};
    use serde_json::json;
    use sha2::{Digest, Sha256};

    #[test]
    fn only_the_same_verified_unchanged_receipt_allows_a_dependent_no_launch() {
        let witness = json!({"state":"confirmed_unaffected","receiptDigest":"sha256:bound"});
        let dependency = "ci_dependency_direction".to_owned();
        let dependencies = [dependency.clone()];
        let observed = json!({
            "state":"not_applicable",
            "notApplicableReason":"confirmed_unaffected_by_tested_source",
            "coverageClaimed":false,
            "testedImpact":witness
        });
        let mut previous = [(dependency.clone(), observed.clone())].into();
        assert!(can_record_unchanged(&dependencies, &previous, &witness));

        for (field, value) in [
            ("state", json!("failed")),
            (
                "notApplicableReason",
                json!("deferred_until_synchronized_main"),
            ),
            ("coverageClaimed", json!(true)),
            (
                "testedImpact",
                json!({"state":"confirmed_unaffected","receiptDigest":"sha256:other"}),
            ),
        ] {
            let mut invalid = observed.clone();
            invalid[field] = value;
            previous.insert(dependency.clone(), invalid);
            assert!(
                !can_record_unchanged(&dependencies, &previous, &witness),
                "{field}"
            );
        }
        previous.clear();
        assert!(!can_record_unchanged(&dependencies, &previous, &witness));
    }

    #[test]
    fn verified_executable_copy_retains_only_exact_bounded_regular_bytes() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("binder");
        let original = b"bounded verifier fixture";
        fs::write(&source, original).unwrap();
        let hash = format!("{:x}", Sha256::digest(original));
        let mut sealed_candidate = Vec::new();
        assert!(copy_verified_image(&source, &hash, &mut sealed_candidate).unwrap());
        assert_eq!(sealed_candidate, original);
        fs::write(&source, b"different fixture bytes").unwrap();
        assert!(!verifier_bytes_match(&source, &hash));
        assert_eq!(sealed_candidate, original);
        fs::File::create(&source)
            .unwrap()
            .set_len(128 * 1024 * 1024 + 1)
            .unwrap();
        let mut rejected = Vec::new();
        assert!(!copy_verified_image(&source, &hash, &mut rejected).unwrap());
        assert!(rejected.is_empty());
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(source, &alias).unwrap();
            assert!(!copy_verified_image(&alias, &hash, &mut rejected).unwrap());
        }
    }

    #[test]
    fn registered_optional_gate_dispatches_only_without_matching_unaffected_proof() {
        const CHILD: &str = "COCKPIT_TEST_OPTIONAL_GATE_CHILD";
        let manifest = crate::repository_gate_inventory::parse_manifest(include_bytes!(
            "../../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "evaluation_cognitive_benefit")
            .unwrap();
        let arguments =
            crate::historical_applicability::registered_arguments(&gate.id, &gate.command).unwrap();
        if let Some(repo) = std::env::var_os(CHILD) {
            let code = crate::historical_applicability::run_cognitive(
                arguments
                    .into_iter()
                    .skip(1)
                    .map(std::ffi::OsString::from)
                    .chain([std::ffi::OsString::from("--repo"), repo]),
            );
            std::process::exit(code);
        }
        let root = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let git = |repo: &Path, args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(repo)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_ALLOW_PROTOCOL", "file")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            output.stdout
        };
        git(root.path(), &["init", "-q"]);
        git(
            root.path(),
            &[
                "-c",
                "user.name=Synthetic Gate",
                "-c",
                "user.email=gate@invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "synthetic-tested-tree",
            ],
        );
        git(
            elsewhere.path(),
            &[
                "clone",
                "--quiet",
                "--local",
                root.path().to_str().unwrap(),
                ".",
            ],
        );
        assert_eq!(
            git(root.path(), &["rev-parse", "HEAD^{tree}"]),
            git(elsewhere.path(), &["rev-parse", "HEAD^{tree}"])
        );
        assert_eq!(
            git(root.path(), &["rev-parse", "HEAD"]),
            git(elsewhere.path(), &["rev-parse", "HEAD"])
        );
        let binder = root.path().join("test-verifier");
        fs::write(&binder, b"verified test bytes").unwrap();
        let hash = format!("{:x}", Sha256::digest(b"verified test bytes"));
        let mut route = plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: "a".repeat(40),
                head_revision: "b".repeat(40),
                stage: "pull_request".into(),
                risk: "normal".into(),
                requested_profile: None,
                changed_paths: vec!["docs/tutorial.md".into()],
                manifest_digest: format!("sha256:{}", "e".repeat(64)),
                contract_path: None,
                contract_digest: None,
                contract_risk: None,
            },
        )
        .unwrap();
        let route_digest = format!(
            "sha256:{:x}",
            Sha256::digest(serde_json::to_vec(&serde_json::to_value(&route).unwrap()).unwrap())
        );
        let receipt = json!({"routeDigest":route_digest});
        let classify = |workspace: &Path, route: &GatePlan, hash: &str| {
            if workspace_matches(root.path(), workspace)
                && route_matches(route, &receipt)
                && verifier_bytes_match(&binder, hash)
            {
                Some(json!({"state":"confirmed_unaffected", "receiptDigest":"sha256:example"}))
            } else {
                Some(json!({"state":"full_fallback", "reason":"tested_impact_unavailable"}))
            }
        };
        let matching = classify(root.path(), &route, &hash);
        let wrong_checkout = classify(elsewhere.path(), &route, &hash);
        let wrong_bytes = classify(root.path(), &route, &"0".repeat(64));
        route.reasons.push("changed live prepared route".into());
        let wrong_route = classify(root.path(), &route, &hash);
        let mut launches = 0;
        for (status, launched) in [
            (matching, false),
            (None, true),
            (wrong_checkout, true),
            (wrong_bytes, true),
            (wrong_route, true),
            (Some(json!({"state":"confirmed_run"})), true),
        ] {
            let mut result = json!({});
            let before = launches;
            dispatch(status.clone(), &mut result, |result| {
                let output = std::process::Command::new(std::env::current_exe()?)
                    .args(["--exact", "local_repository_gates::hosted_optional_impact::tests::registered_optional_gate_dispatches_only_without_matching_unaffected_proof"])
                    .arg("--nocapture")
                    .env(CHILD, root.path())
                    .output()?;
                assert_eq!(output.status.code(), Some(3), "{output:?}");
                assert!(
                    String::from_utf8_lossy(&output.stdout).contains("optional_historical_corpus_not_configured"),
                    "{output:?}"
                );
                result["state"] = json!("executed");
                launches += 1;
                Ok(())
            }).unwrap();
            assert_eq!(launches - before, usize::from(launched));
            let expected_state = if launched {
                "executed"
            } else {
                "not_applicable"
            };
            assert_eq!(result["state"], expected_state);
            if !launched {
                assert_eq!(result["coverageClaimed"], false);
            }
            assert_eq!(result.get("testedImpact").cloned(), status);
        }
    }

    #[test]
    fn verified_hosted_docs_only_never_prunes_a_mandatory_gate_or_a_release_check() {
        let manifest_bytes = include_bytes!("../../../../tests/ci/repository_gate_manifest.json");
        let manifest = crate::repository_gate_inventory::parse_manifest(manifest_bytes).unwrap();
        let optional = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "evaluation_cognitive_benefit")
            .unwrap();
        let mandatory = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_hci_archived_verification_derivative")
            .unwrap();
        let mut route = plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: "a".repeat(40),
                head_revision: "b".repeat(40),
                stage: "pull_request".into(),
                risk: "normal".into(),
                requested_profile: None,
                changed_paths: vec!["docs/tutorial.md".into()],
                manifest_digest: format!("sha256:{:x}", Sha256::digest(manifest_bytes)),
                contract_path: None,
                contract_digest: None,
                contract_risk: None,
            },
        )
        .unwrap();
        let mut receipt = json!({
            "schemaVersion":1, "kind":"ci_tested_impact", "eventName":"pull_request",
            "sourceHeadRevision":route.head_revision, "testedRevision":"c".repeat(40),
            "testedTree":"d".repeat(40), "testedManifestDigest":route.manifest_digest,
            "observation":{"state":"confirmed","baseRevision":"a".repeat(40),
                "changes":[{"path":"docs/tutorial.md","kind":"modified"}]},
        });
        assert!(confirmed_unaffected_cognitive(
            &manifest, optional, &route, &receipt
        ));
        assert!(!confirmed_unaffected_cognitive(
            &manifest, mandatory, &route, &receipt
        ));
        receipt["observation"]["changes"][0]["path"] = "docs/work-items/current.md".into();
        assert!(!confirmed_unaffected_cognitive(
            &manifest, optional, &route, &receipt
        ));
        receipt["observation"]["changes"][0]["path"] = "crates/cockpit-core/src/lib.rs".into();
        assert!(!confirmed_unaffected_cognitive(
            &manifest, optional, &route, &receipt
        ));
        receipt["observation"] =
            json!({"state":"unknown","reason":"unconfirmed_pull_request_lineage"});
        assert!(!confirmed_unaffected_cognitive(
            &manifest, optional, &route, &receipt
        ));
        receipt["observation"] =
            json!({"state":"confirmed","baseRevision":"a".repeat(40),"changes":[]});
        assert!(confirmed_unaffected_cognitive(
            &manifest, optional, &route, &receipt
        ));
        route.stage = "release".into();
        assert!(!confirmed_unaffected_cognitive(
            &manifest, optional, &route, &receipt
        ));
    }
}
