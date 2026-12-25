use super::{Job, SourceReleaseEvidence, object_id};
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::Read,
    num::NonZeroU64,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

#[path = "../../../../../tests/ci/gate-plan-artifact/src/platform_impact.rs"]
mod policy;
use policy::{PlatformSelection, select_platform_suites};

const POLICY_PATH: &str = "tests/ci/gate-plan-artifact/src/platform_impact.rs";
const MANIFEST_PATH: &str = "tests/ci/repository_gate_manifest.json";
const PR: &str = "pull_request";

pub(super) struct VerifiedSkippedJobs {
    pub(super) run_id: NonZeroU64,
    pub(super) run_attempt: NonZeroU64,
    pub(super) reviewed_revision: String,
    pub(super) tested_revision: String,
    pub(super) names: BTreeSet<&'static str>,
}

impl VerifiedSkippedJobs {
    pub(super) fn admits(&self, job: &Job) -> bool {
        let provider = &job.provider;
        self.names.contains(job.name.as_str())
            && job.conclusion.as_deref() == Some("skipped")
            && provider.id.is_some()
            && provider.run_id == Some(self.run_id)
            && provider
                .run_attempt
                .is_none_or(|attempt| attempt == self.run_attempt)
            && provider
                .head_sha
                .as_deref()
                .is_some_and(|head| head == self.reviewed_revision || head == self.tested_revision)
            && provider.steps.as_ref().is_some_and(Vec::is_empty)
    }
}

pub(super) fn verify_omissions(
    root: &Path,
    repository: &str,
    attempt: NonZeroU64,
    evidence: &SourceReleaseEvidence,
) -> Result<VerifiedSkippedJobs> {
    let impact = read_artifact(
        root,
        repository,
        evidence.required_ci_run,
        "ci-tested-impact",
        "ci-tested-impact.json",
        4 * 1024 * 1024,
    )?;
    let selection = read_artifact(
        root,
        repository,
        evidence.required_ci_run,
        "ci-platform-selection",
        "ci-platform-selection.json",
        16 * 1024,
    )?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let read = |args: &[&str]| {
        cockpit_git::with_observation_deadline(deadline, || {
            let mut command = cockpit_git::observation_command();
            command
                .args(["--no-replace-objects", "--no-optional-locks"])
                .current_dir(root)
                .args(args);
            let result = cockpit_git::observation_output(command)?;
            ensure!(result.success, "Git could not inspect the exact PR source");
            Ok(result.stdout)
        })
    };
    let source = &evidence.target.source_revision;
    let base = &evidence.base_revision;
    let blob = |rev: &str, path: &str| read(&["cat-file", "blob", &format!("{rev}:{path}")]);
    for file in [super::CI_PATH, POLICY_PATH] {
        let current = blob(source, file)?;
        ensure!(
            !current.is_empty()
                && current == blob(base, file)?
                && current == blob(&evidence.reviewed_revision, file)?,
            "a different CI workflow or platform policy cannot authorize omissions"
        );
        if file == POLICY_PATH {
            ensure!(
                current
                    == include_bytes!(
                        "../../../../../tests/ci/gate-plan-artifact/src/platform_impact.rs"
                    ),
                "embedded platform policy differs from the exact reviewed source"
            );
        }
    }
    let manifest = Digest::sha256_bytes(&blob(source, MANIFEST_PATH)?);
    let diff = read(&[
        "diff",
        "--raw",
        "--no-abbrev",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        base,
        source,
        "--",
    ])?;
    let paths = reviewed_paths(&diff)?;
    verify_bound_plan(
        repository,
        attempt,
        evidence,
        manifest.as_str(),
        &paths,
        &impact,
        &selection,
    )
}

fn reviewed_paths(diff: &[u8]) -> Result<Vec<&str>> {
    ensure!(diff.len() <= 4 * 1024 * 1024, "PR diff exceeds budget");
    let mut parts = std::str::from_utf8(diff)?
        .strip_suffix('\0')
        .context("empty or incomplete PR diff")?
        .split('\0');
    let mut paths = Vec::new();
    let mut seen = BTreeSet::new();
    while let Some(header) = parts.next() {
        let fields = header.split_ascii_whitespace().collect::<Vec<_>>();
        let [":100644", "100644", old, new, "M"] = fields.as_slice() else {
            anyhow::bail!("PR omission requires a reviewed regular-file content change");
        };
        object_id(old)?;
        object_id(new)?;
        ensure!(old != new, "unconfirmed content change");
        let path = parts.next().context("PR diff is missing a path")?;
        ensure!(seen.insert(path), "duplicate PR change");
        paths.push(path);
    }
    Ok(paths)
}

fn verify_bound_plan(
    repository: &str,
    attempt: NonZeroU64,
    evidence: &SourceReleaseEvidence,
    manifest: &str,
    paths: &[&str],
    impact: &Value,
    reported: &Value,
) -> Result<VerifiedSkippedJobs> {
    let run = evidence.required_ci_run.to_string();
    let attempt_text = attempt.to_string();
    let workflow_revision = reported["workflowRevision"]
        .as_str()
        .context("missing workflow revision")?;
    ensure!(
        [
            evidence.tested_revision.as_str(),
            evidence.reviewed_revision.as_str(),
            evidence.base_revision.as_str(),
            evidence.target.source_revision.as_str(),
        ]
        .contains(&workflow_revision),
        "platform plan has an unrelated workflow revision"
    );
    let binding_matches = |value: &Value| {
        value["schemaVersion"] == 1
            && value["repository"] == repository
            && value["eventName"] == PR
            && value["workflowRevision"] == workflow_revision
            && value["runId"] == run
            && value["runAttempt"] == attempt_text
            && value["sourceHeadRevision"] == evidence.reviewed_revision
            && value["testedRevision"] == evidence.tested_revision
            && value["testedTree"] == evidence.target.source_tree
            && value["testedManifestDigest"] == manifest
    };
    ensure!(
        reported["kind"] == "ci_platform_selection"
            && reported["lane"] == "ordinary"
            && reported.get("profile").is_none()
            && reported["fallbackReason"].is_null()
            && impact["kind"] == "ci_tested_impact"
            && binding_matches(reported)
            && binding_matches(impact),
        "platform plan and tested impact must bind the exact ordinary PR attempt"
    );
    let mut unsigned = impact.clone();
    let receipt_digest = unsigned
        .as_object_mut()
        .and_then(|object| object.remove("receiptDigest"))
        .context("tested-impact receipt has no digest")?;
    let calculated = Digest::sha256_bytes(&serde_json::to_vec(&unsigned)?);
    ensure!(
        receipt_digest == calculated.as_str() && reported["testedImpactDigest"] == receipt_digest,
        "platform plan does not bind the exact tested-impact receipt"
    );
    let changes: Vec<_> = paths.iter().map(|path| ("modified", *path)).collect();
    let expected_changes: Vec<_> = paths
        .iter()
        .map(|path| json!({"kind": "modified", "path": path}))
        .collect();
    ensure!(
        impact["observation"]
            == json!({"state":"confirmed","baseRevision":evidence.base_revision,"changes":expected_changes}),
        "reported impact disagrees with independently observed Git changes"
    );
    let selected = select_platform_suites(PR, Some(&changes));
    ensure!(
        !selected.full && reported["selection"] == selection_value(selected),
        "platform omission is not confirmed by shared impact policy"
    );
    let names = [
        ("Linux SBOM smoke gate", selected.linux_sbom_smoke),
        (
            "windows-runtime",
            selected.windows_boundaries || selected.windows_repository_library,
        ),
        ("macos-workspace", selected.mac_workspace),
        ("v1-behavioral-oracle", selected.v1_behavioral_oracle),
    ]
    .into_iter()
    .filter_map(|(job, should_run)| (!should_run).then_some(job))
    .collect();
    Ok(VerifiedSkippedJobs {
        run_id: evidence.required_ci_run,
        run_attempt: attempt,
        reviewed_revision: evidence.reviewed_revision.clone(),
        tested_revision: evidence.tested_revision.clone(),
        names,
    })
}

fn selection_value(selected: PlatformSelection) -> Value {
    json!({
        "windowsBoundaries": selected.windows_boundaries,
        "windowsRepositoryLibrary": selected.windows_repository_library,
        "macWorkspace": selected.mac_workspace,
        "linuxSbomSmoke": selected.linux_sbom_smoke,
        "v1BehavioralOracle": selected.v1_behavioral_oracle,
        "full": selected.full,
    })
}

fn read_artifact(
    root: &Path,
    repository: &str,
    run: NonZeroU64,
    artifact: &str,
    filename: &str,
    limit: u64,
) -> Result<Value> {
    let directory = tempfile::tempdir()?;
    let mut command = Command::new("gh");
    command
        .current_dir(root)
        .args(["run", "download"])
        .arg(run.to_string())
        .arg("--repo")
        .arg(format!("github.com/{repository}"))
        .args(["--name", artifact, "--dir"])
        .arg(directory.path());
    let status = cockpit_cli::release_observation::ReleaseObservation::new().status(command)?;
    ensure!(
        status.success(),
        "required PR impact artifact is unavailable: {artifact}"
    );
    let mut entries = std::fs::read_dir(directory.path())?;
    let entry = entries
        .next()
        .transpose()?
        .context("missing PR impact artifact file")?;
    ensure!(
        entry.file_name() == filename && entry.file_type()?.is_file() && entries.next().is_none(),
        "invalid PR impact artifact members"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(entry.path())?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "PR impact artifact exceeds budget"
    );
    serde_json::from_slice(&bytes).context("read exact PR impact artifact")
}

#[cfg(test)]
mod tests {
    use super::super::{tests::proof, verify_provider_source};
    use super::*;

    #[test]
    fn authentic_plan_must_match_independent_source_impact() {
        let (target, run, observed) = proof();
        let attempt = observed.run.run_attempt;
        let evidence = verify_provider_source(&target, run, observed).unwrap();
        let manifest = Digest::sha256_bytes(b"manifest fixture");
        let mut impact = json!({
            "schemaVersion": 1,
            "kind": "ci_tested_impact",
            "repository": "owner/repo",
            "workflowRevision": evidence.tested_revision,
            "eventName": PR,
            "runId": run.to_string(),
            "runAttempt": attempt.to_string(),
            "sourceHeadRevision": evidence.reviewed_revision,
            "testedRevision": evidence.tested_revision,
            "testedTree": evidence.target.source_tree,
            "testedManifestDigest": manifest.as_str(),
        });
        let mut plan = impact.clone();
        impact["observation"] = json!({
            "state": "confirmed",
            "baseRevision": evidence.base_revision,
            "changes": [{"kind": "modified", "path": "README.md"}],
        });
        impact["receiptDigest"] = Digest::sha256_bytes(&serde_json::to_vec(&impact).unwrap())
            .as_str()
            .into();
        plan["kind"] = "ci_platform_selection".into();
        plan["lane"] = "ordinary".into();
        plan["testedImpactDigest"] = impact["receiptDigest"].clone();
        plan["selection"] = selection_value(select_platform_suites(
            PR,
            Some(&[("modified", "README.md")]),
        ));
        let authorize = |impact: &Value, plan: &Value, paths: &[&str]| {
            verify_bound_plan(
                "owner/repo",
                attempt,
                &evidence,
                manifest.as_str(),
                paths,
                impact,
                plan,
            )
        };
        assert_eq!(
            authorize(&impact, &plan, &["README.md"]).unwrap().names,
            [
                "Linux SBOM smoke gate",
                "windows-runtime",
                "macos-workspace",
                "v1-behavioral-oracle"
            ]
            .into_iter()
            .collect()
        );
        assert!(authorize(&impact, &plan, &["Cargo.lock"]).is_err());
        for (field, substitution) in [
            ("runAttempt", json!("99")),
            ("profile", json!("strict")),
            ("lane", json!("active")),
            ("testedTree", json!("wrong")),
            ("workflowRevision", json!("f".repeat(40))),
            ("testedImpactDigest", json!("unbound")),
            ("selection", json!({"full": false})),
        ] {
            let mut other = plan.clone();
            other[field] = substitution;
            assert!(
                authorize(&impact, &other, &["README.md"]).is_err(),
                "{field}"
            );
        }
        let mut changed_impact = impact.clone();
        changed_impact["observation"]["state"] = "unknown".into();
        assert!(authorize(&changed_impact, &plan, &["README.md"]).is_err());
    }

    #[test]
    fn raw_diff_must_be_exact_ordinary_content_changes() {
        let old = "a".repeat(40);
        let new = "b".repeat(40);
        assert_eq!(
            reviewed_paths(format!(":100644 100644 {old} {new} M\0README.md\0").as_bytes())
                .unwrap(),
            ["README.md"]
        );
        for (mode, change, path) in [
            ("100755", "M", "README.md\0"),
            ("120000", "T", "README.md\0"),
            ("000000", "D", "README.md\0"),
            ("100644", "M", "README.md"),
            ("100644", "R100", "README.md\0renamed.md\0"),
        ] {
            assert!(
                reviewed_paths(format!(":100644 {mode} {old} {new} {change}\0{path}").as_bytes())
                    .is_err()
            );
        }
    }
}
