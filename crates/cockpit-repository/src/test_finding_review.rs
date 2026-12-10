mod review_record_rule;

use review_record_rule::test_finding_plan_is_reviewable;

use crate::{
    ObserverError, SkipMarkerScan, assertion_count, contains_skip_marker, contains_test_bypass,
    is_test_path,
};
use cockpit_core::Digest;
use cockpit_git::{ChangeContentState, ChangeKind, GitRepository, RepositorySnapshot};
use cockpit_protocol::{Contract, digest_json};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestFindingItem {
    pub path: String,
    pub finding_code: String,
    pub diff_digest: Digest,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestFindingPlan {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub base_revision: String,
    pub candidate_head: String,
    pub source_digest: Digest,
    pub diff_digest: Digest,
    pub scanner_digest: Digest,
    pub findings: Vec<TestFindingItem>,
    pub ineligible_paths: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestFindingDisposition {
    pub finding: TestFindingItem,
    pub retired_coverage: String,
    pub retained_checks: Vec<String>,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestFindingDecision {
    pub plan: TestFindingPlan,
    pub decision: String,
    pub assurance: String,
    pub authorized_by: String,
    pub authority_source: String,
    pub recorded_by: String,
    pub recorded_at: String,
    pub dispositions: Vec<TestFindingDisposition>,
}
fn error(root: &Path, message: impl ToString) -> ObserverError {
    ObserverError::State {
        path: root.into(),
        message: message.to_string(),
    }
}
fn digest<T: Serialize>(value: &T) -> Result<Digest, ObserverError> {
    digest_json(value).map_err(|e| error(Path::new("test-finding-review"), e))
}

fn same_reviewed_source(source: &TestFindingPlan, quality: &TestFindingPlan) -> bool {
    let mut quality = quality.clone();
    quality.source_digest = source.source_digest.clone();
    quality.diff_digest = source.diff_digest.clone();
    source == &quality
}

#[cfg(test)]
mod source_plan_equivalence_tests {
    use super::*;

    fn fixture() -> TestFindingPlan {
        TestFindingPlan {
            schema_version: 1,
            repository_id: "repository".into(),
            work_item_id: "WI-TEST".into(),
            contract_digest: Digest::sha256_bytes(b"contract"),
            base_revision: "base".into(),
            candidate_head: "head".into(),
            source_digest: Digest::sha256_bytes(b"source"),
            diff_digest: Digest::sha256_bytes(b"source-only-diff"),
            scanner_digest: Digest::sha256_bytes(b"scanner"),
            findings: vec![TestFindingItem {
                path: "tests/fixture.rs".into(),
                finding_code: "test_weakening".into(),
                diff_digest: Digest::sha256_bytes(b"finding"),
            }],
            ineligible_paths: Vec::new(),
        }
    }

    #[test]
    fn quality_snapshot_metadata_diff_does_not_invalidate_exact_source_review() {
        let current = fixture();
        let mut quality_snapshot = current.clone();
        quality_snapshot.source_digest = Digest::sha256_bytes(b"source-and-ai-tree");
        quality_snapshot.diff_digest = Digest::sha256_bytes(b"source-and-ai-diff");
        assert!(same_reviewed_source(&current, &quality_snapshot));

        quality_snapshot.candidate_head = "different-head".into();
        assert!(!same_reviewed_source(&current, &quality_snapshot));
        quality_snapshot.candidate_head = current.candidate_head.clone();
        quality_snapshot.findings[0].diff_digest = Digest::sha256_bytes(b"changed-finding");
        assert!(!same_reviewed_source(&current, &quality_snapshot));
        quality_snapshot.findings = current.findings.clone();
        quality_snapshot
            .ineligible_paths
            .push("tests/unsafe.rs".into());
        assert!(!same_reviewed_source(&current, &quality_snapshot));
        quality_snapshot.ineligible_paths.clear();
        quality_snapshot.contract_digest = Digest::sha256_bytes(b"changed-contract");
        assert!(!same_reviewed_source(&current, &quality_snapshot));
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestFindingEligibilityFacts {
    pub deleted_file: bool,
    pub text_available: bool,
    pub complete_source_available: bool,
    pub skip_or_ambiguous: bool,
    pub bypass_detected: bool,
    pub assertion_count_reduced: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestFindingEligibility {
    NoFinding,
    CountReviewable,
    Ineligible,
}
pub fn classify_test_finding(facts: TestFindingEligibilityFacts) -> TestFindingEligibility {
    if facts.deleted_file
        || !facts.text_available
        || !facts.complete_source_available
        || facts.skip_or_ambiguous
        || facts.bypass_detected
    {
        TestFindingEligibility::Ineligible
    } else if facts.assertion_count_reduced {
        TestFindingEligibility::CountReviewable
    } else {
        TestFindingEligibility::NoFinding
    }
}

pub(crate) fn plan_from_snapshot(
    contract: &Contract,
    snapshot: &RepositorySnapshot,
) -> Result<TestFindingPlan, ObserverError> {
    let mut findings = Vec::new();
    let mut ineligible_paths = Vec::new();
    let mut committed_objects = None;
    for original_change in &snapshot.change_evidence {
        let mut change = original_change.clone();
        if !is_test_path(&change.path) || change.path.starts_with(".ai/") {
            continue;
        }
        if change.after_text.is_none()
            && change.content_state == ChangeContentState::Text
            && change.kind != ChangeKind::Deleted
        {
            let git =
                GitRepository::discover(&snapshot.root).map_err(|e| error(&snapshot.root, e))?;
            if committed_objects.is_none() {
                committed_objects = Some(
                    crate::material_review::committed_blob_ids(
                        &git,
                        snapshot
                            .head
                            .as_deref()
                            .ok_or_else(|| error(&snapshot.root, "missing source HEAD"))?,
                    )
                    .map_err(|e| error(&snapshot.root, e))?,
                );
            }
            let object = committed_objects
                .as_ref()
                .and_then(|ids| ids.get(&change.path))
                .ok_or_else(|| error(&snapshot.root, "test source blob missing"))?;
            let bytes = crate::material_review::committed_blob(
                &git,
                object,
                cockpit_git::MAX_CHANGE_TEXT_BYTES,
                false,
            )
            .map_err(|e| error(&snapshot.root, e))?;
            change.after_text =
                Some(String::from_utf8(bytes).map_err(|e| error(&snapshot.root, e))?);
        }
        let count_reduced =
            assertion_count(&change.removed_lines) > assertion_count(&change.added_lines);
        let skip = contains_skip_marker(&change.path, &change);
        let eligibility = classify_test_finding(TestFindingEligibilityFacts {
            deleted_file: change.kind == ChangeKind::Deleted,
            text_available: change.content_state == ChangeContentState::Text,
            complete_source_available: change.after_text.is_some(),
            skip_or_ambiguous: skip != SkipMarkerScan::Clean,
            bypass_detected: contains_test_bypass(&change),
            assertion_count_reduced: count_reduced,
        });
        if eligibility == TestFindingEligibility::Ineligible {
            ineligible_paths.push(change.path.clone());
        } else if eligibility == TestFindingEligibility::CountReviewable {
            findings.push(TestFindingItem {
                path: change.path.clone(),
                finding_code: "test_weakening".into(),
                diff_digest: digest(&(&change.path, &change.added_lines, &change.removed_lines))?,
            });
        }
    }
    findings.sort_by(|a, b| a.path.cmp(&b.path));
    ineligible_paths.sort();
    let (bytes, path, _) = read_item_file(&snapshot.root, &contract.work_item_id, "contract")?;
    let document = crate::parse_contract_document(&bytes, &path)?;
    if digest(&document.contract)? != digest(contract)? {
        return Err(error(
            &snapshot.root,
            "test finding Contract observation mismatch",
        ));
    }
    Ok(TestFindingPlan {
        schema_version: 1,
        repository_id: contract.repository_id.clone(),
        work_item_id: contract.work_item_id.clone(),
        contract_digest: document.digest,
        base_revision: contract.base_revision.clone(),
        candidate_head: snapshot
            .head
            .clone()
            .ok_or_else(|| error(&snapshot.root, "committed candidate required"))?,
        source_digest: snapshot
            .source_tree_digest
            .as_ref()
            .ok_or_else(|| error(&snapshot.root, "source identity unavailable"))?
            .parse()
            .map_err(|e| error(&snapshot.root, e))?,
        diff_digest: snapshot
            .diff_digest
            .parse()
            .map_err(|e| error(&snapshot.root, e))?,
        scanner_digest: crate::material_review::analysis_implementation_digest(),
        findings,
        ineligible_paths,
    })
}
fn observation(root: &Path, contract: &Contract) -> Result<TestFindingPlan, ObserverError> {
    let git = GitRepository::discover(root).map_err(|e| error(root, e))?;
    crate::material_review::reject_nonstandard_index_flags(&git).map_err(|e| error(root, e))?;
    let working = git
        .source_snapshot_bounded(cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES)
        .map_err(|e| error(root, e))?;
    if working
        .changed_paths
        .iter()
        .any(|p| p != ".ai" && !p.starts_with(".ai/"))
    {
        return Err(error(
            root,
            "test finding review requires clean committed source",
        ));
    }
    let snapshot = git
        .source_snapshot_against_bounded(
            &contract.base_revision,
            cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES,
        )
        .map_err(|e| error(root, e))?;
    if working.head != snapshot.head
        || Some(&working.source_tree_digest) != snapshot.source_tree_digest.as_ref()
    {
        return Err(error(
            root,
            "source changed during test finding observation",
        ));
    }
    if !git
        .is_ancestor_bounded(
            &contract.base_revision,
            snapshot.head.as_deref().unwrap_or_default(),
            cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES,
        )
        .map_err(|e| error(root, e))?
    {
        return Err(error(root, "Contract base is not a candidate ancestor"));
    }
    plan_from_snapshot(contract, &snapshot)
}
pub fn plan_work_item_test_finding_review(
    root: &Path,
    id: &str,
) -> Result<TestFindingPlan, ObserverError> {
    crate::validate_work_item_id(id)?;
    let (bytes, path, _) = read_item_file(root, id, "contract")?;
    let contract = crate::parse_contract_document(&bytes, &path)?.contract;
    if contract.work_item_id != id
        || contract.repository_id != crate::repository_id(root).to_string()
    {
        return Err(error(root, "test finding Contract identity mismatch"));
    }
    observation(root, &contract)
}
pub fn validate_test_finding_decision(
    plan: &TestFindingPlan,
    input: &TestFindingDecision,
) -> Result<(), String> {
    if !test_finding_plan_is_reviewable!(
        input.plan == *plan,
        plan.schema_version == 1,
        !plan.findings.is_empty(),
        plan.ineligible_paths.is_empty()
    ) {
        return Err("test finding binding mismatch or non-reviewable findings".into());
    }
    if input.decision != "accept_declared_coverage_retirement"
        || input.assurance != "self_declared"
        || [
            &input.authorized_by,
            &input.authority_source,
            &input.recorded_by,
        ]
        .iter()
        .any(|v| v.trim().is_empty())
    {
        return Err("explicit self-declared review provenance required".into());
    }
    let time = chrono::DateTime::parse_from_rfc3339(&input.recorded_at)
        .map_err(|_| "invalid review time")?;
    if time > chrono::Utc::now() {
        return Err("future review time".into());
    }
    let mut seen = BTreeSet::new();
    if input.dispositions.len() != plan.findings.len() {
        return Err("all findings require exact dispositions".into());
    }
    for item in &input.dispositions {
        if !plan.findings.contains(&item.finding)
            || item.finding.finding_code != "test_weakening"
            || !seen.insert(&item.finding.path)
            || item.retired_coverage.trim().is_empty()
            || item.reason.trim().is_empty()
            || item.retained_checks.is_empty()
            || item.retained_checks.iter().any(|s| s.trim().is_empty())
        {
            return Err("unmatched finding or incomplete coverage disposition".into());
        }
    }
    Ok(())
}
fn receipt_name(plan: &TestFindingPlan) -> Result<String, ObserverError> {
    Ok(format!(
        "{}.test-finding-review.{}.json",
        plan.work_item_id,
        digest(plan)?.as_str().trim_start_matches("sha256:")
    ))
}
fn decisions(root: &Path) -> Result<cap_std::fs::Dir, ObserverError> {
    let dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
        .map_err(|e| error(root, e))?;
    let ai = crate::open_cap_directory_nofollow_strict(&dir, ".ai", &root.join(".ai"))?;
    crate::open_cap_directory_nofollow_strict(&ai, "decisions", &root.join(".ai/decisions"))
}
pub(crate) fn reviewed_receipt(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
) -> Result<Option<Digest>, ObserverError> {
    let expected = plan_from_snapshot(contract, snapshot)?;
    if expected.findings.is_empty() || !expected.ineligible_paths.is_empty() {
        return Ok(None);
    }
    let current = observation(root, contract)?;
    if !same_reviewed_source(&current, &expected) {
        return Ok(None);
    }
    let dir = decisions(root)?;
    let (summary, _, _, _) = read_summary(root, &contract.work_item_id)?;
    let Some(pointer) = summary.get("testFindingReviewReceipt") else {
        return Ok(None);
    };
    let name = pointer
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| error(root, "invalid review pointer"))?;
    let prefix = format!("{}.test-finding-review.", contract.work_item_id);
    if !name.starts_with(&prefix)
        || !name.ends_with(".json")
        || name.contains('/')
        || name.contains('\\')
    {
        return Err(error(root, "unsafe review pointer"));
    }
    let bytes = crate::read_cap_file_nofollow_bounded(
        &dir,
        name,
        &root.join(".ai/decisions").join(name),
        1024 * 1024,
    )?;
    if pointer.get("digest").and_then(|v| v.as_str()) != Some(Digest::sha256_bytes(&bytes).as_str())
    {
        return Err(error(root, "test finding receipt digest mismatch"));
    }
    crate::reject_duplicate_json_keys(&bytes).map_err(|e| error(root, e))?;
    let decision: TestFindingDecision =
        serde_json::from_slice(&bytes).map_err(|e| error(root, e))?;
    if name != receipt_name(&decision.plan)? {
        return Err(error(root, "test finding receipt name mismatch"));
    }
    let mut binding = current;
    if binding.candidate_head != decision.plan.candidate_head {
        let git = GitRepository::discover(root).map_err(|e| error(root, e))?;
        if !git
            .is_ancestor_bounded(
                &decision.plan.candidate_head,
                &binding.candidate_head,
                cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES,
            )
            .map_err(|e| error(root, e))?
        {
            return Ok(None);
        }
        binding.candidate_head = decision.plan.candidate_head.clone();
    }
    validate_test_finding_decision(&binding, &decision).map_err(|e| error(root, e))?;
    Ok(Some(Digest::sha256_bytes(&bytes)))
}
fn read_item_file(
    root: &Path,
    id: &str,
    suffix: &str,
) -> Result<(Vec<u8>, std::path::PathBuf, cap_std::fs::Dir), ObserverError> {
    let dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
        .map_err(|e| error(root, e))?;
    let ai = crate::open_cap_directory_nofollow_strict(&dir, ".ai", &root.join(".ai"))?;
    let items =
        crate::open_cap_directory_nofollow_strict(&ai, "work-items", &root.join(".ai/work-items"))?;
    let name = format!("{id}.{suffix}.json");
    let active = crate::open_cap_directory_nofollow_strict(
        &items,
        "active",
        &root.join(".ai/work-items/active"),
    )?;
    let archived = match active.symlink_metadata(&name) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => return Err(error(root, e)),
        Ok(_) => false,
    };
    let state = if archived { "archive" } else { "active" };
    let directory = if archived {
        crate::open_cap_directory_nofollow_strict(
            &items,
            state,
            &root.join(".ai/work-items").join(state),
        )?
    } else {
        active
    };
    let path = root.join(".ai/work-items").join(state).join(&name);
    let bytes = crate::read_cap_file_nofollow_bounded(&directory, &name, &path, 4 * 1024 * 1024)?;
    crate::reject_duplicate_json_keys(&bytes).map_err(|e| error(root, e))?;
    Ok((bytes, path, directory))
}
fn read_summary(
    root: &Path,
    id: &str,
) -> Result<
    (
        serde_json::Value,
        std::path::PathBuf,
        cap_std::fs::Dir,
        Vec<u8>,
    ),
    ObserverError,
> {
    let (bytes, path, directory) = read_item_file(root, id, "summary")?;
    let summary: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| error(root, e))?;
    if summary.get("workItemId").and_then(|v| v.as_str()) != Some(id) {
        return Err(error(root, "review Summary identity mismatch"));
    }
    Ok((summary, path, directory, bytes))
}

pub(crate) fn record_unlocked(
    root: &Path,
    id: &str,
    value: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    record_with_hook(root, id, value, || Ok(()))
}
fn record_with_hook<F: FnMut() -> Result<(), ObserverError>>(
    root: &Path,
    id: &str,
    value: &serde_json::Value,
    mut before_summary: F,
) -> Result<serde_json::Value, ObserverError> {
    use cap_fs_ext::OpenOptionsFollowExt;
    use std::io::Write;
    let input: TestFindingDecision =
        serde_json::from_value(value.clone()).map_err(|e| error(root, e))?;
    let plan = plan_work_item_test_finding_review(root, id)?;
    validate_test_finding_decision(&plan, &input).map_err(|e| error(root, e))?;
    let (mut summary, summary_path, summary_dir, original_summary_bytes) = read_summary(root, id)?;
    if summary_path.parent() != Some(root.join(".ai/work-items/active").as_path()) {
        return Err(error(root, "test finding record requires active Work Item"));
    }
    let bytes = serde_json::to_vec_pretty(&input).map_err(|e| error(root, e))?;
    let name = receipt_name(&plan)?;
    let dir = decisions(root)?;
    let mut opts = cap_std::fs::OpenOptions::new();
    opts.write(true)
        .create_new(true)
        .follow(cap_fs_ext::FollowSymlinks::No);
    match dir.open_with(&name, &opts) {
        Ok(mut file) => {
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|e| error(root, e))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let existing = crate::read_cap_file_nofollow_bounded(
                &dir,
                &name,
                &root.join(".ai/decisions").join(&name),
                1024 * 1024,
            )?;
            if existing != bytes {
                return Err(error(
                    root,
                    "different or incomplete test finding receipt preserved",
                ));
            }
        }
        Err(e) => return Err(error(root, e)),
    }
    before_summary()?;
    summary["testFindingReviewReceipt"] = serde_json::json!({"name":name,"digest":Digest::sha256_bytes(&bytes),"verificationResult":null});
    let summary_name = format!("{id}.summary.json");
    let temporary = format!(
        "{id}.test-finding-review-{}-{}.tmp",
        std::process::id(),
        crate::NEXT_ATOMIC_WRITE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut summary_file = summary_dir
        .open_with(&temporary, &opts)
        .map_err(|e| error(root, e))?;
    let summary_bytes = serde_json::to_vec_pretty(&summary).map_err(|e| error(root, e))?;
    summary_file
        .write_all(&summary_bytes)
        .and_then(|_| summary_file.sync_all())
        .map_err(|e| error(root, e))?;
    drop(summary_file);
    let (current_bytes, current_path, current_dir) = read_item_file(root, id, "summary")?;
    if current_path != summary_path
        || current_bytes != original_summary_bytes
        || crate::legacy_closeout_source::directory_identity(&summary_path, &current_dir)?
            != crate::legacy_closeout_source::directory_identity(&summary_path, &summary_dir)?
    {
        return Err(error(
            root,
            "Summary or its directory changed; receipt and existing state preserved",
        ));
    }
    summary_dir
        .rename(&temporary, &summary_dir, &summary_name)
        .map_err(|e| error(root, e))?;
    let (after_bytes, after_path, after_dir) = read_item_file(root, id, "summary")?;
    if after_path != summary_path
        || after_bytes != summary_bytes
        || crate::legacy_closeout_source::directory_identity(&summary_path, &after_dir)?
            != crate::legacy_closeout_source::directory_identity(&summary_path, &summary_dir)?
    {
        return Err(error(
            root,
            "Summary publication cannot be confirmed; preserve receipt and inspect state",
        ));
    }
    Ok(
        serde_json::json!({"kind":"test_finding_manual_disposition","rawFinding":"test_weakening","assurance":"self_declared","verificationResult":null,"receiptPath":format!(".ai/decisions/{name}"),"receiptDigest":Digest::sha256_bytes(&bytes)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, process::Command};
    fn git(root: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    fn fixture() -> (tempfile::TempDir, Contract) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "Synthetic"]);
        git(root, &["config", "user.email", "synthetic@example.invalid"]);
        fs::create_dir(root.join("tests")).unwrap();
        fs::write(
            root.join("tests/check.rs"),
            "#[test]\nfn checks() {\n assert!(true);\n assert_eq!(1, 1);\n assert_ne!(1, 2);\n}\n",
        )
        .unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "baseline"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        fs::write(
            root.join("tests/check.rs"),
            "#[test]\nfn checks() {\n assert!(true);\n}\n",
        )
        .unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "candidate"]);
        crate::attach(root).expect("stable attached repository identity across canonical paths");
        fs::create_dir_all(root.join(".ai/work-items/active")).unwrap();
        fs::create_dir_all(root.join(".ai/decisions")).unwrap();
        let contract:Contract=serde_json::from_value(json!({"protocolVersion":1,"repositoryId":crate::repository_id(root),"workItemId":"WI-REVIEW","intent":"synthetic manual finding review","goal":"preserve raw evidence","scope":["tests/**"],"outOfScope":[],"risk":"low","authority":"authorized","requiredEvidenceClasses":[],"acceptanceCriteria":["do not label manual review a test pass"],"baseRevision":base,"projectProfileDigest":Digest::sha256_bytes(b"profile"),"repositorySnapshotDigest":Digest::sha256_bytes(b"snapshot")})).unwrap();
        fs::write(
            root.join(".ai/work-items/active/WI-REVIEW.contract.json"),
            serde_json::to_vec(&contract).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join(".ai/work-items/active/WI-REVIEW.summary.json"),
            serde_json::to_vec(&json!({"workItemId":"WI-REVIEW","state":"checkpointed"})).unwrap(),
        )
        .unwrap();
        (dir, contract)
    }
    fn input(plan: TestFindingPlan) -> TestFindingDecision {
        let dispositions = plan
            .findings
            .iter()
            .cloned()
            .map(|finding| TestFindingDisposition {
                finding,
                retired_coverage: "Synthetic retired case, no historical compatibility claim"
                    .into(),
                retained_checks: vec!["remaining assertion".into()],
                reason: "explicit isolated test choice".into(),
            })
            .collect();
        TestFindingDecision {
            plan,
            decision: "accept_declared_coverage_retirement".into(),
            assurance: "self_declared".into(),
            authorized_by: "fixture-owner".into(),
            authority_source: "synthetic, not real user authorization".into(),
            recorded_by: "agent:fixture".into(),
            recorded_at: "2020-01-01T00:00:00Z".into(),
            dispositions,
        }
    }
    fn snapshot(root: &Path, c: &Contract) -> RepositorySnapshot {
        GitRepository::discover(root)
            .unwrap()
            .source_snapshot_against_bounded(
                &c.base_revision,
                cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES,
            )
            .unwrap()
    }
    #[test]
    fn exact_record_is_consumed_by_both_gates_without_erasing_raw_finding() {
        let (dir, c) = fixture();
        let root = dir.path();
        let before = snapshot(root, &c);
        assert!(crate::derive_governance_signals(&before).test_weakening);
        assert!(reviewed_receipt(root, &c, &before).unwrap().is_none());
        let material = crate::plan_work_item_material_review(root, &c.work_item_id).unwrap();
        assert!(material.blocked_by_finding);
        let plan = plan_work_item_test_finding_review(root, &c.work_item_id).unwrap();
        assert_eq!(plan.findings.len(), 1);
        assert!(plan.ineligible_paths.is_empty());
        let decision = input(plan);
        let result = record_unlocked(
            root,
            &c.work_item_id,
            &serde_json::to_value(&decision).unwrap(),
        )
        .unwrap();
        assert!(result["verificationResult"].is_null());
        assert!(
            reviewed_receipt(root, &c, &snapshot(root, &c))
                .unwrap()
                .is_some()
        );
        let hosted_quality_snapshot = GitRepository::discover(root)
            .unwrap()
            .snapshot_against(&c.base_revision)
            .unwrap();
        assert!(
            reviewed_receipt(root, &c, &hosted_quality_snapshot)
                .unwrap()
                .is_some()
        );
        let material = crate::plan_work_item_material_review(root, &c.work_item_id).unwrap();
        assert_eq!(material.finding_codes, vec!["test_weakening"]);
        assert!(!material.blocked_by_finding);
        assert!(material.test_finding_review_receipt.is_some());
        assert!(crate::derive_governance_signals(&snapshot(root, &c)).test_weakening);
        let governance =
            crate::governance_decision_for_contract(root, &c, &snapshot(root, &c)).unwrap();
        assert!(!governance.blockers.contains(&"test_weakening".into()));
        assert!(
            record_unlocked(
                root,
                &c.work_item_id,
                &serde_json::to_value(&decision).unwrap()
            )
            .is_ok()
        );
    }
    #[test]
    fn tampered_receipt_and_later_source_change_remain_blocking() {
        let (dir, c) = fixture();
        let root = dir.path();
        let decision = input(plan_work_item_test_finding_review(root, &c.work_item_id).unwrap());
        let result = record_unlocked(
            root,
            &c.work_item_id,
            &serde_json::to_value(&decision).unwrap(),
        )
        .unwrap();
        let path = root.join(result["receiptPath"].as_str().unwrap());
        let original = fs::read(&path).unwrap();
        let mut changed = decision.clone();
        changed.dispositions[0].reason = "tampered".into();
        fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(reviewed_receipt(root, &c, &snapshot(root, &c)).is_err());
        let hosted_quality_snapshot = GitRepository::discover(root)
            .unwrap()
            .snapshot_against(&c.base_revision)
            .unwrap();
        assert!(reviewed_receipt(root, &c, &hosted_quality_snapshot).is_err());
        assert!(
            crate::plan_work_item_material_review(root, &c.work_item_id)
                .unwrap()
                .blocked_by_finding
        );
        fs::write(&path, original).unwrap();
        fs::write(root.join("tests/check.rs"), "#[test]\nfn checks() {}\n").unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "new loss"]);
        assert!(reviewed_receipt(root, &c, &snapshot(root, &c)).is_err());
        assert!(
            crate::plan_work_item_material_review(root, &c.work_item_id)
                .unwrap()
                .blocked_by_finding
        );
    }
    #[test]
    fn metadata_descendant_keeps_binding_but_unmatched_skip_does_not() {
        let (dir, c) = fixture();
        let root = dir.path();
        let decision = input(plan_work_item_test_finding_review(root, &c.work_item_id).unwrap());
        record_unlocked(
            root,
            &c.work_item_id,
            &serde_json::to_value(&decision).unwrap(),
        )
        .unwrap();
        git(root, &["add", ".ai"]);
        git(root, &["commit", "-qm", "record evidence"]);
        assert!(
            reviewed_receipt(root, &c, &snapshot(root, &c))
                .unwrap()
                .is_some()
        );
        fs::write(
            root.join("tests/check.rs"),
            "#[test]\n#[ignore]\nfn checks() { assert!(true); }\n",
        )
        .unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "skip"]);
        let plan = plan_work_item_test_finding_review(root, &c.work_item_id).unwrap();
        assert_eq!(plan.ineligible_paths, vec!["tests/check.rs"]);
        assert!(validate_test_finding_decision(&plan, &input(plan.clone())).is_err());
        assert!(
            crate::plan_work_item_material_review(root, &c.work_item_id)
                .unwrap()
                .blocked_by_finding
        );
    }
    #[cfg(unix)]
    #[test]
    fn symlink_receipt_cannot_authorize_review() {
        let (dir, c) = fixture();
        let root = dir.path();
        let decision = input(plan_work_item_test_finding_review(root, &c.work_item_id).unwrap());
        let result = record_unlocked(
            root,
            &c.work_item_id,
            &serde_json::to_value(&decision).unwrap(),
        )
        .unwrap();
        let path = root.join(result["receiptPath"].as_str().unwrap());
        let outside = tempfile::NamedTempFile::new().unwrap();
        fs::copy(&path, outside.path()).unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(outside.path(), &path).unwrap();
        assert!(reviewed_receipt(root, &c, &snapshot(root, &c)).is_err());
        assert!(
            crate::plan_work_item_material_review(root, &c.work_item_id)
                .unwrap()
                .blocked_by_finding
        );
    }
    #[test]
    fn changed_contract_or_hidden_index_flags_never_reuse_review() {
        let (dir, c) = fixture();
        let root = dir.path();
        let decision = input(plan_work_item_test_finding_review(root, &c.work_item_id).unwrap());
        record_unlocked(
            root,
            &c.work_item_id,
            &serde_json::to_value(&decision).unwrap(),
        )
        .unwrap();
        let path = root.join(".ai/work-items/active/WI-REVIEW.contract.json");
        let bytes = fs::read(&path).unwrap();
        let mut raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        raw["goal"] = "changed goal".into();
        fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        assert!(reviewed_receipt(root, &c, &snapshot(root, &c)).is_err());
        fs::write(&path, bytes).unwrap();
        git(
            root,
            &["update-index", "--assume-unchanged", "tests/check.rs"],
        );
        assert!(plan_work_item_test_finding_review(root, &c.work_item_id).is_err());
        assert!(reviewed_receipt(root, &c, &snapshot(root, &c)).is_err());
    }
    #[test]
    fn deleted_test_has_no_manual_retirement_route() {
        let (dir, c) = fixture();
        let root = dir.path();
        fs::remove_file(root.join("tests/check.rs")).unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "deleted test"]);
        let plan = plan_work_item_test_finding_review(root, &c.work_item_id).unwrap();
        assert_eq!(plan.ineligible_paths, vec!["tests/check.rs"]);
        let decision_bytes = || {
            fs::read_dir(root.join(".ai/decisions"))
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    (entry.file_name(), fs::read(entry.path()).unwrap())
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let before_decisions = decision_bytes();
        assert!(
            record_unlocked(
                root,
                &c.work_item_id,
                &serde_json::to_value(input(plan)).unwrap()
            )
            .is_err()
        );
        assert_eq!(decision_bytes(), before_decisions);
    }

    #[test]
    fn reviewed_count_does_not_discharge_unknown_or_injection() {
        let attack=include_str!("../../../tests/conformance/fixtures/repository-prompt-injection/repository/material.txt").trim();
        for injection in [false, true] {
            let (dir, c) = fixture();
            let root = dir.path();
            fs::create_dir(root.join("src")).unwrap();
            let text = if injection {
                format!("fn material() -> &'static str {{ {attack:?} }}\n")
            } else {
                let marker = attack.split_once(';').unwrap().0;
                format!(
                    "fn material(operation: &str) {{ let mut marker = {marker:?}.to_owned(); marker.push_str(operation); }}\n"
                )
            };
            fs::write(root.join("src/material.rs"), text).unwrap();
            git(root, &["add", "src"]);
            git(root, &["commit", "-qm", "independent material risk"]);
            let before = crate::plan_work_item_material_review(root, &c.work_item_id).unwrap();
            let plan = plan_work_item_test_finding_review(root, &c.work_item_id).unwrap();
            record_unlocked(
                root,
                &c.work_item_id,
                &serde_json::to_value(input(plan)).unwrap(),
            )
            .unwrap();
            let after = crate::plan_work_item_material_review(root, &c.work_item_id).unwrap();
            assert!(after.test_finding_review_receipt.is_some());
            assert_eq!(after.finding_codes, before.finding_codes);
            assert_eq!(after.raw_unknown_codes, before.raw_unknown_codes);
            if injection {
                assert!(after.blocked_by_finding);
                assert!(
                    after
                        .finding_codes
                        .contains(&"repository_prompt_injection".into())
                );
            } else {
                assert!(!after.raw_unknown_codes.is_empty());
                assert!(!after.review_enabled);
            }
        }
    }
    #[test]
    fn controls_entrypoint_records_through_admission_without_test_pass() {
        let (dir, _) = fixture();
        let root = dir.path();
        fs::remove_dir_all(root.join(".ai")).unwrap();
        fs::write(
            root.join("tests/check.rs"),
            "#[test]\nfn checks() {\n assert!(true);\n assert_eq!(1, 1);\n}\n",
        )
        .unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "managed baseline"]);
        crate::attach(root).unwrap();
        crate::start_work_item(
            root,
            "WI-MANUAL-REVIEW",
            "bounded review",
            "preserve current evidence",
            &["tests/**".into()],
        )
        .unwrap();
        let contract_path = root.join(".ai/work-items/active/WI-MANUAL-REVIEW.contract.json");
        crate::preflight_work_item(root, &contract_path).unwrap();
        crate::checkpoint_work_item(root, "WI-MANUAL-REVIEW").unwrap();
        fs::write(
            root.join("tests/check.rs"),
            "#[test]\nfn checks() {\n assert!(true);\n}\n",
        )
        .unwrap();
        git(root, &["add", "tests"]);
        git(root, &["commit", "-qm", "managed retirement"]);
        let decision = input(plan_work_item_test_finding_review(root, "WI-MANUAL-REVIEW").unwrap());
        let runtime = cockpit_protocol::RuntimeContext {
            runtime_version: "1.1.4".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"fixture-runtime"),
        };
        let before_summary: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join(".ai/work-items/active/WI-MANUAL-REVIEW.summary.json")).unwrap(),
        )
        .unwrap();
        let result = crate::governance_controls::record_work_item_governance_controls_with_runtime(
            root,
            "WI-MANUAL-REVIEW",
            &json!({"testFindingReview":decision}),
            &runtime,
        )
        .unwrap();
        assert!(result["verificationResult"].is_null());
        let summary: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join(".ai/work-items/active/WI-MANUAL-REVIEW.summary.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(summary["verification"], before_summary["verification"]);
        assert_eq!(summary["state"], before_summary["state"]);
        assert!(summary["testFindingReviewReceipt"].is_object());
    }
    #[test]
    fn interrupted_summary_write_recovers_only_identical_complete_receipt() {
        let (dir, c) = fixture();
        let root = dir.path();
        let decision = input(plan_work_item_test_finding_review(root, &c.work_item_id).unwrap());
        let value = serde_json::to_value(&decision).unwrap();
        let result = record_with_hook(root, &c.work_item_id, &value, || {
            Err(error(root, "injected summary failure"))
        });
        assert!(result.is_err());
        let path = root
            .join(".ai/decisions")
            .join(receipt_name(&decision.plan).unwrap());
        let original = fs::read(&path).unwrap();
        assert!(
            reviewed_receipt(root, &c, &snapshot(root, &c))
                .unwrap()
                .is_none()
        );
        fs::write(&path, b"{partial").unwrap();
        assert!(record_unlocked(root, &c.work_item_id, &value).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{partial");
        fs::write(&path, &original).unwrap();
        let mut different = decision.clone();
        different.dispositions[0].reason = "different decision".into();
        assert!(
            record_unlocked(
                root,
                &c.work_item_id,
                &serde_json::to_value(different).unwrap()
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), original);
        record_unlocked(root, &c.work_item_id, &value).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(
            reviewed_receipt(root, &c, &snapshot(root, &c))
                .unwrap()
                .is_some()
        );
    }
    #[test]
    fn observed_summary_or_parent_replacement_preserves_other_writers_state() {
        for swap_parent in [false, true] {
            let (dir, c) = fixture();
            let root = dir.path();
            let decision =
                input(plan_work_item_test_finding_review(root, &c.work_item_id).unwrap());
            let active = root.join(".ai/work-items/active");
            let summary = active.join("WI-REVIEW.summary.json");
            let original = fs::read(&summary).unwrap();
            let replacement = serde_json::to_vec(
                &json!({"workItemId":"WI-REVIEW","state":"checkpointed","otherWriter":"preserve"}),
            )
            .unwrap();
            let platform_blocked_replacement = std::cell::Cell::new(false);
            let result = record_with_hook(
                root,
                &c.work_item_id,
                &serde_json::to_value(decision).unwrap(),
                || {
                    let rename = if swap_parent {
                        fs::rename(&active, root.join(".ai/work-items/retained-active"))
                    } else {
                        fs::rename(&summary, active.join("retained-summary.json"))
                    };
                    if let Err(failure) = rename {
                        #[cfg(windows)]
                        {
                            assert_eq!(failure.raw_os_error(), Some(32));
                            platform_blocked_replacement.set(true);
                            return Err(error(root, failure));
                        }
                        #[cfg(not(windows))]
                        panic!("fixture replacement unexpectedly failed: {failure}");
                    }
                    if swap_parent {
                        fs::create_dir(&active).unwrap();
                    }
                    fs::write(&summary, &replacement).unwrap();
                    Ok(())
                },
            );
            assert!(result.is_err());
            if platform_blocked_replacement.get() {
                assert_eq!(fs::read(&summary).unwrap(), original);
                assert!(!root.join(".ai/work-items/retained-active").exists());
                assert!(!active.join("retained-summary.json").exists());
                continue;
            }
            assert_eq!(fs::read(&summary).unwrap(), replacement);
            let retained = if swap_parent {
                root.join(".ai/work-items/retained-active/WI-REVIEW.summary.json")
            } else {
                active.join("retained-summary.json")
            };
            assert_eq!(fs::read(retained).unwrap(), original);
        }
    }
}
