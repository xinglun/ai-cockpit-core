use super::{
    check_governance_findings, check_governance_warnings, check_report_lifecycle_state,
    commit_fixture_changes, find_governance_inventory_item, fixture, read_json_value,
    remove_projection_if_present, run_fixture_git, run_registered_attached_governance_gate,
    sha256_digest, sha256_json_digest, work_item_document_path, write_json_value,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const RELEASE_ITEM: &str = "WI-900-release-v9-9-9";
const ACTIVE_SUCCESSOR: &str = "WI-901-successor";
const DIGEST_SUCCESSOR: &str = "WI-901-digest-bound-successor";
const ARCHIVED_PREDECESSOR: &str = "WI-902-recovered-predecessor";
const ACTIVE: &str = ".ai/work-items/active";
const ARCHIVE: &str = ".ai/work-items/archive";
const DECISIONS: &str = ".ai/decisions";
const EVIDENCE: &str = ".ai/evidence";

struct Locale {
    suffix: &'static str,
    implemented: &'static str,
    pending: &'static str,
    recovered: &'static str,
    conditional: &'static str,
    separator: &'static str,
    pending_explanation: &'static str,
}

const LOCALES: [Locale; 3] = [
    Locale {
        suffix: "",
        implemented: "Implemented",
        pending: "In progress",
        recovered: "Recovered",
        conditional: "In progress → Implemented after verified close",
        separator: "; ",
        pending_explanation: "Explanation: In progress and Recovered appear only as narrative.",
    },
    Locale {
        suffix: ".zh-CN",
        implemented: "已实现",
        pending: "进行中",
        recovered: "已恢复",
        conditional: "进行中 → 验证关闭后已实现",
        separator: "；",
        pending_explanation: "说明：进行中和已恢复只出现在说明中。 In progress / Recovered.",
    },
    Locale {
        suffix: ".ja",
        implemented: "Implemented",
        pending: "In progress",
        recovered: "Recovered",
        conditional: "進行中 → 検証済みクローズ後に実装済み",
        separator: "；",
        pending_explanation: "説明: 進行中と復旧済みは説明文にのみ記載。 In progress / Recovered.",
    },
];

struct RecoveryFixtures<'a> {
    specs: PathBuf,
    workspace: &'a Path,
}

impl RecoveryFixtures<'_> {
    fn build(&self, name: &str, spec: &str) -> Result<PathBuf, String> {
        self.build_from(name, &self.specs.join(format!("{spec}.json")))
    }

    fn build_from(&self, name: &str, spec: &Path) -> Result<PathBuf, String> {
        let repository = self.workspace.join(name);
        fixture::build_fixture(spec, &self.specs.join("parity_layout.json"), &repository)?;
        let registry = repository.join("docs/reference/pending-parity-registry.json");
        if !fs::symlink_metadata(&registry)
            .map_err(|error| format!("inspect synthetic recovery registry: {error}"))?
            .is_file()
            || read_json_value(&registry, "read recovery fixture registry")?
                != json!({"entries": [], "schemaVersion": 1})
        {
            return Err(format!(
                "{name}: expected empty regular pending parity registry"
            ));
        }
        Ok(repository)
    }
}

pub(super) fn run() -> Result<(), String> {
    with_recovery_fixtures(|cases| {
        runtime_pending_lineage()?;
        runtime_trial_history(cases)?;
        check_rejected_recovery_matrix(cases)?;
        short_id_alias(cases)?;
        println!("native governance recovery report regression passed");
        Ok(())
    })
}

pub(super) fn runtime_trial_history_regression() -> Result<(), String> {
    with_recovery_fixtures(runtime_trial_history)
}

fn runtime_trial_history(cases: &RecoveryFixtures<'_>) -> Result<(), String> {
    runtime_retry_history()?;
    runtime_rejects_unverifiable_legacy_recovery(cases)
}

fn with_recovery_fixtures(
    check: impl FnOnce(&RecoveryFixtures<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workspace = tempfile::Builder::new()
        .prefix("governance-recovery-report.")
        .tempdir()
        .map_err(|error| format!("create governance recovery workspace: {error}"))?;
    fs::write(
        workspace.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark governance recovery workspace: {error}"))?;
    let cases = RecoveryFixtures {
        specs: source.join("tests/ci/fixtures/governance-integrity"),
        workspace: workspace.path(),
    };
    check(&cases)
}

fn read_record(repository: &Path, path: &str) -> Result<Value, String> {
    read_json_value(&repository.join(path), path)
}

fn write_record(repository: &Path, path: &str, value: &Value) -> Result<(), String> {
    write_json_value(&repository.join(path), value, path)
}

fn repository_id(repository: &Path) -> Result<Value, String> {
    let project = read_record(repository, ".ai/project.json")?;
    project
        .get("repositoryId")
        .cloned()
        .ok_or_else(|| "recovery fixture has no repository ID".into())
}

fn recovery_receipt(
    repository: &Path,
    predecessor: &str,
    decision: &str,
    successor: Option<&str>,
    reason: &str,
) -> Result<Value, String> {
    Ok(json!({
        "schemaVersion": 1,
        "workItemId": predecessor,
        "predecessorWorkItemId": predecessor,
        "successorWorkItemId": successor,
        "repositoryId": repository_id(repository)?,
        "decision": decision,
        "reason": reason,
        "evidenceRefs": [format!("{EVIDENCE}/{predecessor}.verification.json")],
    }))
}

fn update_json(
    repository: &Path,
    path: &str,
    change: impl FnOnce(&mut Value),
) -> Result<(), String> {
    let mut value = read_record(repository, path)?;
    change(&mut value);
    write_record(repository, path, &value)
}

fn update_ledgers(
    repository: &Path,
    update: impl Fn(&str, &Locale) -> Result<String, String>,
) -> Result<(), String> {
    for locale in &LOCALES {
        let path = repository.join(format!(
            "docs/reference/reference-parity{}.md",
            locale.suffix
        ));
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("read recovery parity ledger {}: {error}", path.display()))?;
        fs::write(&path, update(&text, locale)?)
            .map_err(|error| format!("write recovery parity ledger {}: {error}", path.display()))?;
    }
    Ok(())
}

fn update_release_row(
    text: &str,
    update: impl FnOnce(&str) -> Result<String, String>,
) -> Result<String, String> {
    let mut rows: Vec<_> = text.lines().map(str::to_owned).collect();
    let row = rows
        .iter_mut()
        .find(|row| row.starts_with("| WI-900 ") || row.starts_with(&format!("| {RELEASE_ITEM} ")))
        .ok_or("missing release predecessor parity row")?;
    *row = update(row)?;
    Ok(format!("{}\n", rows.join("\n")))
}

fn replace_decision_links(repository: &Path, old: &str, new: &str) -> Result<(), String> {
    update_ledgers(repository, |text, _| {
        Ok(text.replace(&format!("`{old}`"), &format!("`{new}`")))
    })
}

fn write_pending_ledgers(
    repository: &Path,
    successor: &str,
    decision_path: &str,
    predecessor_state: PredecessorRow,
) -> Result<(), String> {
    for locale in &LOCALES {
        let path = work_item_document_path(repository, successor, locale.suffix);
        fs::write(
            &path,
            format!("---\nworkItemId: {successor}\n---\n\n# {successor}\n"),
        )
        .map_err(|error| {
            format!(
                "write synthetic successor document {}: {error}",
                path.display()
            )
        })?;
    }
    update_ledgers(repository, |text, locale| {
        let status = match predecessor_state {
            PredecessorRow::Pending => locale.pending,
            PredecessorRow::Recovered => locale.recovered,
        };
        let mut text = update_release_row(text, |row| {
            Ok(row
                .replacen("| WI-900 —", &format!("| {RELEASE_ITEM} —"), 1)
                .replacen(
                    &format!("| {} |", locale.implemented),
                    &format!("| {status} |"),
                    1,
                )
                .replace(
                    &format!("`{DECISIONS}/{RELEASE_ITEM}.close.json`"),
                    &format!("`{decision_path}`"),
                ))
        })?;
        let references = [
            format!("`{ARCHIVE}/{successor}.contract.json`"),
            format!("`{EVIDENCE}/{successor}.verification.json`"),
            format!("`{DECISIONS}/{successor}.finalize.json`"),
            format!("`{DECISIONS}/{successor}.close.json`"),
        ];
        let separator = match predecessor_state {
            PredecessorRow::Pending => "; ",
            PredecessorRow::Recovered if locale.suffix.is_empty() => locale.separator,
            PredecessorRow::Recovered => "； ",
        };
        text.push_str(&format!(
            "| {successor} | {} | prearchive registration; {} |\n",
            locale.conditional,
            references.join(separator)
        ));
        Ok(text)
    })
}

#[derive(Clone, Copy)]
enum PredecessorRow {
    Pending,
    Recovered,
}

fn assert_decision(
    report: &Value,
    work_item: &str,
    expected: &str,
    case: &str,
) -> Result<(), String> {
    let item = find_governance_inventory_item(report, work_item)?;
    if item["decisionPath"] != expected {
        return Err(format!(
            "{case}: {work_item} must select {expected}, got {item}"
        ));
    }
    Ok(())
}

fn assert_finding(
    report: &Value,
    work_item: &str,
    code: &str,
    expected: bool,
    case: &str,
) -> Result<(), String> {
    let findings = report["findings"]
        .as_array()
        .ok_or_else(|| format!("{case}: no findings array"))?;
    let found = findings
        .iter()
        .any(|finding| finding["workItemId"] == work_item && finding["code"] == code);
    if found != expected {
        return Err(format!(
            "{case}: expected {work_item} finding {code} present={expected}, got {findings:?}"
        ));
    }
    Ok(())
}

fn check_pending_selection(report: &Value, successor: &str, case: &str) -> Result<(), String> {
    check_governance_findings(report, None, case)?;
    check_report_lifecycle_state(report, RELEASE_ITEM, "awaiting_successor_close", case)?;
    check_report_lifecycle_state(report, successor, "prearchive_parity_registered", case)
}

pub(super) fn runtime_pending_lineage() -> Result<(), String> {
    let workspace = tempfile::tempdir().map_err(|error| error.to_string())?;
    let repository = workspace.path().join("pending-recovery-lineage");
    let other = workspace.path().join("other-repository");
    let decision = format!("{DECISIONS}/{RELEASE_ITEM}.recovery.json");
    for root in [&repository, &other] {
        build_runtime_lineage(root, false)?;
    }

    let report =
        run_registered_attached_governance_gate(&repository, "pending-recovery-lineage", 0)?;
    check_pending_selection(&report, ACTIVE_SUCCESSOR, "pending-recovery-lineage")?;
    assert_decision(&report, RELEASE_ITEM, &decision, "pending-recovery-lineage")?;

    let valid = read_record(&repository, &decision)?;
    let unrelated = read_record(&other, &decision)?;
    if valid["repositoryId"] == unrelated["repositoryId"] {
        return Err(
            "independently initialized recovery fixtures share a repository identity".into(),
        );
    }
    fs::copy(other.join(&decision), repository.join(&decision))
        .map_err(|error| format!("supply the unrelated fixture's recovery receipt: {error}"))?;
    commit_fixture_changes(&repository, "record the independent identity mismatch case")?;
    let report =
        run_registered_attached_governance_gate(&repository, "recovery-identity-mismatch", 1)?;
    assert_finding(
        &report,
        RELEASE_ITEM,
        "recovery_identity_mismatch",
        true,
        "recovery identity mismatch",
    )?;
    check_report_lifecycle_state(
        &report,
        RELEASE_ITEM,
        "closure_invalid",
        "recovery identity mismatch",
    )?;
    let case = "foreign-recovery-successor";
    let repository = workspace.path().join(case);
    build_runtime_lineage(&repository, false)?;
    update_json(
        &repository,
        &format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.contract.json"),
        |contract| {
            contract["predecessorWorkItemId"] = json!("WI-999-foreign-predecessor");
        },
    )?;
    commit_fixture_changes(&repository, "record the successor association mismatch")?;
    let report = run_registered_attached_governance_gate(&repository, case, 1)?;
    assert_finding(
        &report,
        RELEASE_ITEM,
        "invalid_recovery_successor_binding",
        true,
        case,
    )?;

    for (case, status) in [
        (
            "recovered-pending-without-proof",
            InvalidPendingStatus::Recovered,
        ),
        (
            "implemented-pending-successor",
            InvalidPendingStatus::Implemented,
        ),
    ] {
        let repository = workspace.path().join(case);
        build_runtime_lineage(&repository, false)?;
        update_ledgers(&repository, |text, locale| {
            let invalid = match status {
                InvalidPendingStatus::Recovered => locale.recovered,
                InvalidPendingStatus::Implemented => locale.implemented,
            };
            update_release_row(text, |row| {
                Ok(row.replacen(
                    &format!("| {} |", locale.pending),
                    &format!("| {invalid} |"),
                    1,
                ))
            })
        })?;
        commit_fixture_changes(&repository, "record the inconsistent ledger status")?;
        let report = run_registered_attached_governance_gate(&repository, case, 1)?;
        assert_finding(&report, RELEASE_ITEM, "stale_parity_status", true, case)?;
    }
    let case = "pending-recovery-invalid-close";
    let repository = workspace.path().join(case);
    build_runtime_lineage(&repository, false)?;
    write_record(
        &repository,
        &format!("{DECISIONS}/{RELEASE_ITEM}.close.json"),
        &json!({"workItemId": RELEASE_ITEM, "state": "closed"}),
    )?;
    commit_fixture_changes(&repository, "record the incomplete close metadata")?;
    let report = run_registered_attached_governance_gate(&repository, case, 0)?;
    check_pending_selection(&report, ACTIVE_SUCCESSOR, case)?;
    assert_decision(&report, RELEASE_ITEM, &decision, case)?;

    println!("Runtime-generated pending recovery and foreign receipt rejection passed");
    Ok(())
}

pub(super) fn runtime_late_parity_recovery() -> Result<(), String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let repository = directory.path().join("late-recovery");
    build_runtime_lineage(&repository, true)?;
    let report = run_registered_attached_governance_gate(&repository, "late-recovery", 0).map_err(
        |error| {
            format!(
                "{error}; successor paths {:?}",
                read_record(
                    &repository,
                    &format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.summary.json")
                )
                .ok()
                .and_then(|record| record.get("changedPaths").cloned())
            )
        },
    )?;
    check_pending_selection(&report, ACTIVE_SUCCESSOR, "late-recovery")?;
    check_governance_warnings(
        &report,
        RELEASE_ITEM,
        "recovered_postarchive_parity_registration",
        &cockpit_verification::parity_inputs::PARITY_PAGES,
        "late-recovery",
    )?;
    let contract = format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.contract.json");
    let original_contract = read_record(&repository, &contract)?;
    let mut wrong_contract = original_contract.clone();
    wrong_contract["predecessorWorkItemId"] = json!("WI-999-other-predecessor");
    let pages = cockpit_verification::parity_inputs::PARITY_PAGES;
    let mut partial_scope = original_contract.clone();
    partial_scope["scope"] = json!(&pages[..2]);

    for (label, path, change, original, finding_code) in [
        (
            "misbound-late-successor",
            &contract,
            wrong_contract,
            &original_contract,
            "invalid_recovery_successor_binding",
        ),
        (
            "partial-takeover-scope",
            &contract,
            partial_scope,
            &original_contract,
            "stale_prearchive_parity_registration",
        ),
    ] {
        write_record(&repository, path, &change)?;
        commit_fixture_changes(&repository, label)?;
        let rejected = run_registered_attached_governance_gate(&repository, label, 1)?;
        assert_finding(&rejected, RELEASE_ITEM, finding_code, true, label)?;
        if rejected["legacyWarnings"]
            .as_array()
            .is_some_and(|warnings| {
                warnings
                    .iter()
                    .any(|warning| warning["code"] == "recovered_postarchive_parity_registration")
            })
        {
            return Err(format!(
                "{label}: incomplete recovery must not receive a takeover warning"
            ));
        }
        write_record(&repository, path, original)?;
        commit_fixture_changes(&repository, "restore Runtime-generated evidence")?;
    }
    let japanese_path = repository.join(pages[2]);
    let japanese = fs::read_to_string(&japanese_path).map_err(|error| error.to_string())?;
    let mismatched = japanese.replacen(LOCALES[2].conditional, LOCALES[2].pending, 1);
    if mismatched == japanese {
        return Err("late recovery fixture has no Japanese predecessor registration".into());
    }
    fs::write(&japanese_path, mismatched).map_err(|error| error.to_string())?;
    commit_fixture_changes(&repository, "record mismatched Japanese registration")?;
    let rejected = run_registered_attached_governance_gate(
        &repository,
        "mismatched-takeover-registration",
        1,
    )?;
    assert_finding(
        &rejected,
        RELEASE_ITEM,
        "stale_prearchive_parity_registration",
        true,
        "mismatched-takeover-registration",
    )?;
    fs::write(&japanese_path, japanese).map_err(|error| error.to_string())?;
    commit_fixture_changes(&repository, "restore the Japanese registration")?;

    remove_projection_if_present(
        &repository.join(format!("{EVIDENCE}/{ACTIVE_SUCCESSOR}.verification.json")),
    )?;
    commit_fixture_changes(&repository, "omit successor takeover evidence")?;
    let missing =
        run_registered_attached_governance_gate(&repository, "missing-takeover-evidence", 1)?;
    assert_finding(
        &missing,
        RELEASE_ITEM,
        "stale_prearchive_parity_registration",
        true,
        "missing-takeover-evidence",
    )?;
    println!("registered late parity recovery and evidence rejection passed");
    Ok(())
}

fn initialize_runtime_recovery(
    repository: &Path,
) -> Result<(String, cockpit_protocol::RuntimeContext), String> {
    fs::create_dir(repository).map_err(|error| error.to_string())?;
    run_fixture_git(repository, &["init", "-q", "-b", "main"])?;
    run_fixture_git(repository, &["config", "user.name", "Recovery Fixture"])?;
    run_fixture_git(
        repository,
        &["config", "user.email", "recovery@example.invalid"],
    )?;
    fs::write(
        repository.join("README.md"),
        "# Isolated recovery fixture\n",
    )
    .map_err(|error| error.to_string())?;
    commit_fixture_changes(repository, "initialize the isolated fixture")?;

    let profile = cockpit_repository::attach(repository).map_err(|error| error.to_string())?;
    commit_fixture_changes(repository, "attach the isolated fixture")?;
    run_fixture_git(repository, &["checkout", "-qb", "fixture/recovery"])?;
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(
            &fs::read(binary).map_err(|error| error.to_string())?,
        ),
    };
    Ok((profile.repository_id, runtime))
}

fn build_runtime_lineage(repository: &Path, late_parity: bool) -> Result<(), String> {
    use cockpit_repository::{
        WorkItemStartOptions, archive_work_item_with_runtime, checkpoint_work_item,
        finish_work_item_with_runtime, preflight_work_item, record_recovery_decision,
        start_work_item_with_options,
    };
    let (repository_id, runtime) = initialize_runtime_recovery(repository)?;
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let start = |id, scope: &[String]| {
        start_work_item_with_options(
            repository,
            id,
            "Verify recovery lineage in a temporary repository",
            "Preserve independently bound Work Item evidence",
            scope,
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["Recovery is bound to the selected successor".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .map_err(|error| error.to_string())
    };
    let ordinary_scope = [".ai/**".into(), "src/**".into()];
    start(RELEASE_ITEM, &ordinary_scope)?;
    preflight_work_item(
        repository,
        &repository.join(format!("{ACTIVE}/{RELEASE_ITEM}.contract.json")),
    )
    .map_err(|error| error.to_string())?;
    checkpoint_work_item(repository, RELEASE_ITEM).map_err(|error| error.to_string())?;
    let output = std::process::Command::new(binary)
        .args(["verify", "--repo"])
        .arg(repository)
        .args(["--work-item", RELEASE_ITEM, "--command", "true", "--fresh"])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("verify isolated predecessor: {output:?}"));
    }
    finish_work_item_with_runtime(repository, RELEASE_ITEM, &runtime)
        .map_err(|error| error.to_string())?;
    archive_work_item_with_runtime(repository, RELEASE_ITEM, &runtime)
        .map_err(|error| error.to_string())?;

    if late_parity {
        commit_fixture_changes(
            repository,
            "publish verification before parity registration",
        )?;
    }
    record_recovery_decision(
        repository,
        RELEASE_ITEM,
        &json!({
            "schemaVersion": 1,
            "decisionId": "work-item-recovery",
            "decision": "successor",
            "workItemId": RELEASE_ITEM,
            "predecessorWorkItemId": RELEASE_ITEM,
            "repositoryId": repository_id,
            "predecessorContractDigest": archived_json_digest(repository, "contract")?,
            "predecessorSummaryDigest": archived_json_digest(repository, "summary")?,
            "predecessorOutcomeDigest": archived_json_digest(repository, "outcome")?,
            "predecessorEventsDigest": archived_bytes_digest(repository, "events.jsonl")?,
            "successorWorkItemId": ACTIVE_SUCCESSOR,
            "runtimeVersion": runtime.runtime_version,
            "runtimeDigest": runtime.runtime_digest,
            "actor": "human:fixture",
            "authoritySource": "synthetic-recovery-test",
            "reason": "Continue through the selected successor",
            "evidenceRefs": [format!("{ARCHIVE}/{RELEASE_ITEM}.outcome.json")],
            "policyRefs": ["README.md"],
            "decidedAt": "2026-12-02T00:00:00Z",
            "resumeCondition": "The successor reaches its own terminal boundary"
        }),
        &runtime,
    )
    .map_err(|error| error.to_string())?;
    if !late_parity {
        start(ACTIVE_SUCCESSOR, &ordinary_scope)?;
    }

    write_runtime_recovery_docs(repository, &repository_id)?;
    if late_parity {
        commit_fixture_changes(
            repository,
            "publish fixture scaffolding before successor start",
        )?;
        let mut scope = cockpit_verification::parity_inputs::PARITY_PAGES
            .map(str::to_owned)
            .to_vec();
        scope.extend([".ai/**".into(), "docs/work-items/**".into()]);
        start(ACTIVE_SUCCESSOR, &scope)?;
        preflight_work_item(
            repository,
            &repository.join(format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.contract.json")),
        )
        .map_err(|error| error.to_string())?;
        checkpoint_work_item(repository, ACTIVE_SUCCESSOR).map_err(|error| error.to_string())?;
    }
    write_pending_ledgers(
        repository,
        ACTIVE_SUCCESSOR,
        &format!("{DECISIONS}/{RELEASE_ITEM}.recovery.json"),
        PredecessorRow::Pending,
    )?;
    if late_parity {
        update_ledgers(repository, |text, locale| {
            update_release_row(text, |row| {
                Ok(row.replace(&format!("| {} |", locale.pending), &format!("| {} |", locale.conditional))
                    .replace(&format!("`{EVIDENCE}/{RELEASE_ITEM}.verification.json`"), &format!("`{ARCHIVE}/{RELEASE_ITEM}.contract.json` `{EVIDENCE}/{RELEASE_ITEM}.verification.json` `{DECISIONS}/{RELEASE_ITEM}.finalize.json` `{DECISIONS}/{RELEASE_ITEM}.close.json`")))
            })
        })?;
        for locale in &LOCALES {
            let document = work_item_document_path(repository, ACTIVE_SUCCESSOR, locale.suffix);
            fs::write(document, format!("---\nworkItemId: {ACTIVE_SUCCESSOR}\nlastVerifiedBy: {ACTIVE_SUCCESSOR}\nstatus: in_progress\n---\n\n# {ACTIVE_SUCCESSOR}\n"))
                .map_err(|error| error.to_string())?;
        }
        commit_fixture_changes(repository, "record the successor's three ledger changes")?;
        preflight_work_item(
            repository,
            &repository.join(format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.contract.json")),
        )
        .map_err(|error| error.to_string())?;
        let contract = read_record(
            repository,
            &format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.contract.json"),
        )?;
        let base = contract["baseRevision"]
            .as_str()
            .ok_or("successor has no Git baseline")?;
        let receipt = cockpit_repository::run_repository_verification(
            repository,
            &cockpit_repository::RepositoryVerificationRequest {
                node_id: "takeover-verification".into(),
                program: "true".into(),
                args: vec![],
                scope: serde_json::from_value(contract["scope"].clone())
                    .map_err(|error| error.to_string())?,
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: Some(base.into()),
                workers: 1,
                work_item_id: Some(ACTIVE_SUCCESSOR.into()),
                timeout_seconds: None,
                policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .map_err(|error| error.to_string())?;
        cockpit_repository::record_verification_with_runtime(
            repository,
            ACTIVE_SUCCESSOR,
            &serde_json::to_value(&receipt.receipt).map_err(|error| error.to_string())?,
            &runtime,
            &receipt.final_snapshot,
        )
        .map_err(|error| error.to_string())?;
    }
    commit_fixture_changes(repository, "record the Runtime-generated recovery lineage")
}

#[derive(Clone, Copy)]
enum InvalidPendingStatus {
    Recovered,
    Implemented,
}

fn write_runtime_recovery_docs(repository: &Path, repository_id: &str) -> Result<(), String> {
    let capabilities = repository.join(".ai/project/capabilities.json");
    fs::create_dir_all(capabilities.parent().ok_or("missing capability parent")?)
        .map_err(|error| error.to_string())?;
    write_record(
        repository,
        ".ai/project/documentation-policy.json",
        &json!({
            "schemaVersion": 1,
            "repositoryId": repository_id,
            "defaultProjection": "required",
            "requiredModes": [],
            "requiredOperations": [],
            "preserveExistingRegistrations": true
        }),
    )?;
    if !capabilities.exists() {
        write_record(
            repository,
            ".ai/project/capabilities.json",
            &json!({
                "repositoryId": repository_id,
                "operationMappings": {"documentation.modify": ["docs"]}
            }),
        )?;
    }
    write_record(
        repository,
        "cargo-metadata.json",
        &json!({"packages":[{"version":"9.9.9"}]}),
    )?;
    for directory in ["docs/reference", "docs/work-items"] {
        fs::create_dir_all(repository.join(directory)).map_err(|error| error.to_string())?;
    }
    for locale in &LOCALES {
        let document = work_item_document_path(repository, RELEASE_ITEM, locale.suffix);
        fs::write(
            document,
            format!("---\nworkItemId: {RELEASE_ITEM}\n---\n\n# {RELEASE_ITEM}\n"),
        )
        .map_err(|error| error.to_string())?;
        let page = repository.join(format!(
            "docs/reference/reference-parity{}.md",
            locale.suffix
        ));
        fs::write(page, format!("| {RELEASE_ITEM} | {} | `{EVIDENCE}/{RELEASE_ITEM}.verification.json` `{DECISIONS}/{RELEASE_ITEM}.close.json` |\n", locale.implemented))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn build_runtime_retry(
    repository: &Path,
    reviewed: bool,
    change_source_before_reverification: bool,
) -> Result<(PathBuf, cockpit_protocol::RuntimeContext), String> {
    use cockpit_repository::{
        WorkItemStartOptions, archive_work_item_with_runtime, checkpoint_work_item,
        finish_work_item_with_runtime, preflight_work_item, record_recovery_decision,
        start_work_item_with_options,
    };
    let (repository_id, runtime) = initialize_runtime_recovery(repository)?;
    start_work_item_with_options(
        repository,
        RELEASE_ITEM,
        "Retry a failed verification in a temporary repository",
        "Preserve the retry receipt through a fresh verification and archive",
        &[".ai/**".into(), "src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["Fresh verification binds to the archived Outcome".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .map_err(|error| error.to_string())?;
    let context = if reviewed {
        let context = cockpit_protocol::ResourceFinalizationContext {
            branch: "fixture/recovery".into(),
            worktree: repository.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repository/pull/9".into(),
        };
        cockpit_repository::plan_resource_finalization_with_runtime(
            repository,
            RELEASE_ITEM,
            &context,
            &runtime,
        )
        .map_err(|error| error.to_string())?;
        Some(context)
    } else {
        None
    };
    let relative = |suffix: &str| format!("{ACTIVE}/{RELEASE_ITEM}.{suffix}");
    let contract_path = repository.join(relative("contract.json"));
    preflight_work_item(repository, &contract_path).map_err(|error| error.to_string())?;
    checkpoint_work_item(repository, RELEASE_ITEM).map_err(|error| error.to_string())?;
    let verify = |program: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["verify", "--repo"])
            .arg(repository)
            .args(["--work-item", RELEASE_ITEM, "--command", program, "--fresh"])
            .output()
            .map_err(|error| error.to_string())
    };
    let failed = verify("false")?;
    if failed.status.success()
        || !String::from_utf8_lossy(&failed.stderr).contains("verification command failed")
    {
        return Err(format!(
            "fixture verification command did not fail as expected: {failed:?}"
        ));
    }
    let verification = format!("{EVIDENCE}/{RELEASE_ITEM}.verification.json");
    let blocked = finish_work_item_with_runtime(repository, RELEASE_ITEM, &runtime)
        .expect_err("failed verification must block finish");
    let summary = read_record(repository, &relative("summary.json"))?;
    let events =
        fs::read(repository.join(relative("events.jsonl"))).map_err(|error| error.to_string())?;
    let outcome_path = relative("outcome.json");
    let mut decision = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "retry",
        "workItemId": RELEASE_ITEM,
        "predecessorWorkItemId": RELEASE_ITEM,
        "repositoryId": repository_id,
        "predecessorContractDigest": sha256_json_digest(&read_record(repository, &relative("contract.json"))?)?,
        "predecessorSummaryDigest": sha256_json_digest(&summary)?,
        "predecessorEventsDigest": sha256_digest(&events),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:fixture",
        "authoritySource": "synthetic-recovery-test",
        "reason": "Retry the failed verification in the isolated fixture",
        "evidenceRefs": [],
        "policyRefs": ["README.md"],
        "decidedAt": chrono::Utc::now().to_rfc3339(),
        "resumeCondition": "Run current preflight and a fresh verification before finish"
    });
    if repository.join(&outcome_path).is_file() {
        decision["predecessorOutcomeDigest"] = json!(sha256_json_digest(&read_record(
            repository,
            &outcome_path
        )?)?);
    }
    record_recovery_decision(repository, RELEASE_ITEM, &decision, &runtime)
        .map_err(|error| format!("record Runtime retry ({blocked:?}): {error}"))?;
    let retry = read_record(repository, &relative("summary.json"))?;
    let receipt = retry["recoveryRetryDecisionPath"]
        .as_str()
        .filter(|_| retry["recoveryRetryPending"] == true)
        .ok_or_else(|| format!("Runtime did not bind pending retry: {retry}"))?;
    let receipt = PathBuf::from(receipt);
    let original = fs::read(repository.join(&receipt)).map_err(|error| error.to_string())?;
    if change_source_before_reverification {
        fs::create_dir(repository.join("src")).map_err(|error| error.to_string())?;
        fs::write(
            repository.join("src/retry.txt"),
            "replacement fixture input\n",
        )
        .map_err(|error| error.to_string())?;
        run_fixture_git(repository, &["add", "--", "src/retry.txt"])?;
        run_fixture_git(
            repository,
            &[
                "commit",
                "-qm",
                "advance fixture source before reverification",
            ],
        )?;
    }
    preflight_work_item(repository, &contract_path).map_err(|error| error.to_string())?;
    let passed = verify("true")?;
    if !passed.status.success() || read_record(repository, &verification)?["passed"] != true {
        return Err(format!("replacement verification did not pass: {passed:?}"));
    }
    finish_work_item_with_runtime(repository, RELEASE_ITEM, &runtime)
        .map_err(|error| error.to_string())?;
    archive_work_item_with_runtime(repository, RELEASE_ITEM, &runtime)
        .map_err(|error| error.to_string())?;
    if fs::read(repository.join(&receipt)).map_err(|error| error.to_string())? != original {
        return Err("Runtime changed the original retry receipt while archiving".into());
    }
    write_runtime_recovery_docs(repository, &repository_id)?;
    if let Some(context) = context {
        record_runtime_retry_review(repository, &repository_id, &runtime, &context)?;
    }
    Ok((receipt, runtime))
}

fn record_runtime_retry_review(
    repository: &Path,
    repository_id: &str,
    runtime: &cockpit_protocol::RuntimeContext,
    context: &cockpit_protocol::ResourceFinalizationContext,
) -> Result<(), String> {
    use super::run_fixture_git_output;

    let contract = format!("{ARCHIVE}/{RELEASE_ITEM}.contract.json");
    let contract_bytes = fs::read(repository.join(&contract)).map_err(|error| error.to_string())?;
    let contract_value: Value =
        serde_json::from_slice(&contract_bytes).map_err(|error| error.to_string())?;
    let base = contract_value["baseRevision"]
        .as_str()
        .ok_or("missing fixture base revision")?;
    run_fixture_git(
        repository,
        &["update-ref", "refs/remotes/origin/main", base],
    )?;
    run_fixture_git(
        repository,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )?;
    let finalize = format!("{DECISIONS}/{RELEASE_ITEM}.finalize.json");
    update_ledgers(repository, |text, _| {
        Ok(text.replace(
            &format!("`{DECISIONS}/{RELEASE_ITEM}.close.json`"),
            &format!("`{finalize}`"),
        ))
    })?;
    commit_fixture_changes(
        repository,
        "commit the archive reviewed by the isolated fixture",
    )?;
    let head = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    let state = json!({"pullRequest": "unmerged", "branch": "present", "worktree": "clean"});
    let receipt = json!({
        "schemaVersion": 1,
        "receiptId": "retry-fixture-review",
        "operationId": "retry-fixture-finalization",
        "repositoryId": repository_id,
        "workItemId": RELEASE_ITEM,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "provider": context.provider,
        "pullRequest": {
            "number": 9, "url": context.pull_request, "headRevision": head,
            "baseBranch": context.base_branch, "baseRemote": context.base_remote, "baseRevision": base
        },
        "branch": {"name": context.branch, "remote": context.base_remote, "headRevision": head},
        "worktree": {"worktreeId": RELEASE_ITEM, "path": context.worktree, "branch": context.branch, "headRevision": head},
        "before": state,
        "after": state,
        "result": {"disposition": "blocked", "failureCodes": ["unmerged_pull_request"], "unknownCodes": []},
        "actor": "human:fixture",
        "authoritySource": "synthetic-recovery-test",
        "reason": "The isolated fixture is awaiting merge",
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "contractDigest": sha256_digest(&contract_bytes),
        "resourceContext": context
    });
    let input = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    write_json_value(
        input.path(),
        &receipt,
        "write the isolated unmerged provider observation",
    )?;
    cockpit_repository::record_resource_finalization(
        repository,
        RELEASE_ITEM,
        input.path(),
        runtime,
    )
    .map_err(|error| error.to_string())?;
    commit_fixture_changes(repository, "record the Runtime finalization receipt")
}

struct RuntimeSupersession {
    retry: PathBuf,
    retry_bytes: Vec<u8>,
    runtime: cockpit_protocol::RuntimeContext,
    initial: String,
    selected: String,
}

fn build_runtime_suffixed_recovery(
    repository: &Path,
    successor_id: &str,
) -> Result<RuntimeSupersession, String> {
    let (retry, runtime) = build_runtime_retry(repository, false, false)?;
    commit_fixture_changes(
        repository,
        "commit the existing archive and ledger fixtures",
    )?;
    let before = fs::read(repository.join(&retry)).map_err(|error| error.to_string())?;
    let mut successor: Value =
        serde_json::from_slice(&before).map_err(|error| error.to_string())?;
    successor["decision"] = json!("successor");
    successor["successorWorkItemId"] = json!(successor_id);
    successor["predecessorContractDigest"] = json!(archived_json_digest(repository, "contract")?);
    successor["predecessorSummaryDigest"] = json!(archived_json_digest(repository, "summary")?);
    successor["predecessorOutcomeDigest"] = json!(archived_json_digest(repository, "outcome")?);
    successor["predecessorEventsDigest"] =
        json!(archived_bytes_digest(repository, "events.jsonl")?);
    successor["evidenceRefs"] = json!([format!("{ARCHIVE}/{RELEASE_ITEM}.outcome.json")]);
    successor["decidedAt"] = json!(chrono::Utc::now().to_rfc3339());
    successor["reason"] = json!("Continue the archived work through a selected successor");
    let record_named = |decision: &Value| -> Result<String, String> {
        let recorded = cockpit_repository::record_recovery_decision(
            repository,
            RELEASE_ITEM,
            decision,
            &runtime,
        )
        .map_err(|error| error.to_string())?;
        let digest = sha256_json_digest(&recorded)?;
        let hex = digest
            .strip_prefix("sha256:")
            .ok_or("unexpected recovery digest")?;
        let path = format!("{DECISIONS}/{RELEASE_ITEM}.recovery.{hex}.json");
        if read_record(repository, &path)? != recorded {
            return Err("Runtime did not persist the exact digest-named recovery receipt".into());
        }
        Ok(path)
    };
    let initial = record_named(&successor)?;
    cockpit_repository::start_work_item_with_options(
        repository,
        successor_id,
        "Continue the archived retry via its selected successor",
        "Verify the digest-named decision survives native reporting",
        &[".ai/**".into(), "src/**".into(), "docs/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["Use the selected recovery receipt".into()],
            ..Default::default()
        },
    )
    .map_err(|error| error.to_string())?;
    successor["decision"] = json!("supersede");
    successor["reason"] = json!("Select the same bound successor by the superseding decision");
    successor["decidedAt"] = json!(chrono::Utc::now().to_rfc3339());
    successor["evidenceRefs"] = json!([
        format!("{ARCHIVE}/{RELEASE_ITEM}.outcome.json"),
        initial,
        format!("{ACTIVE}/{successor_id}.contract.json"),
        format!("{ACTIVE}/{successor_id}.summary.json"),
    ]);
    let path = record_named(&successor)?;
    if initial == path {
        return Err("Runtime did not preserve the first decision as a separate receipt".into());
    }
    write_pending_ledgers(repository, successor_id, &path, PredecessorRow::Pending)?;
    commit_fixture_changes(repository, "record the Runtime successor binding")?;
    Ok(RuntimeSupersession {
        retry,
        retry_bytes: before,
        runtime,
        initial,
        selected: path,
    })
}

fn check_runtime_suffixed_recovery(repository: &Path) -> Result<(), String> {
    let RuntimeSupersession {
        retry,
        retry_bytes,
        runtime,
        selected: path,
        ..
    } = build_runtime_suffixed_recovery(repository, ACTIVE_SUCCESSOR)?;
    let case = "recovery-suffixed";
    let report = run_registered_attached_governance_gate(repository, case, 0)?;
    check_governance_findings(&report, None, case)?;
    check_report_lifecycle_state(&report, RELEASE_ITEM, "awaiting_successor_close", case)?;
    assert_decision(&report, RELEASE_ITEM, &path, case)?;
    if fs::read(repository.join(&retry)).map_err(|error| error.to_string())? != retry_bytes {
        return Err(format!("{case}: original Runtime retry receipt changed"));
    }
    check_runtime_pending_supersession(repository, &runtime, &path)?;
    check_runtime_terminal_supersession(repository, &runtime, &path)?;
    Ok(())
}

fn finish_runtime_item(
    repository: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    id: &str,
) -> Result<(), String> {
    use cockpit_repository::{
        checkpoint_work_item, finish_work_item_with_runtime, preflight_work_item,
    };
    for locale in &LOCALES {
        fs::write(
            work_item_document_path(repository, id, locale.suffix),
            format!(
                "---\nworkItemId: {id}\nlastVerifiedBy: {id}\nstatus: in_progress\n---\n\n# {id}\n"
            ),
        )
        .map_err(|error| error.to_string())?;
    }
    commit_fixture_changes(repository, "record current successor documentation")?;
    let active_contract = repository.join(format!("{ACTIVE}/{id}.contract.json"));
    let preflight =
        preflight_work_item(repository, &active_contract).map_err(|error| error.to_string())?;
    checkpoint_work_item(repository, id)
        .map_err(|error| format!("{error}; successor preflight {preflight:?}"))?;
    let passed = std::process::Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["verify", "--repo"])
        .arg(repository)
        .args(["--work-item", id, "--command", "true", "--fresh"])
        .output()
        .map_err(|error| error.to_string())?;
    if !passed.status.success() {
        return Err(format!("verify the isolated successor: {passed:?}"));
    }
    finish_work_item_with_runtime(repository, id, runtime)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn close_runtime_recovery_fixture(
    repository: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    id: &str,
    disposition: &str,
    evidence_refs: Vec<String>,
) -> Result<(), String> {
    cockpit_repository::close_work_item_with_structured_decision_and_runtime(
        repository,
        id,
        &cockpit_protocol::HumanDecision {
            decision: disposition.into(),
            actor: "human:fixture".into(),
            authority_source: "synthetic-recovery-test".into(),
            reason: "Verify the isolated lifecycle closure".into(),
            evidence_refs,
            policy_refs: vec!["README.md".into()],
            decided_at: chrono::Utc::now().to_rfc3339(),
            resume_condition: None,
        },
        runtime,
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn record_runtime_pending_supersession(
    repository: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    recovery: &str,
) -> Result<(), String> {
    close_runtime_recovery_fixture(
        repository,
        runtime,
        RELEASE_ITEM,
        "superseded",
        vec![recovery.into()],
    )?;
    update_ledgers(repository, |text, locale| {
        update_release_row(text, |row| {
            Ok(row.replacen(
                &format!("| {} |", locale.pending),
                &format!("| {} |", locale.recovered),
                1,
            ))
        })
    })?;
    commit_fixture_changes(repository, "record the pending supersession projection")
}

fn check_runtime_pending_supersession(
    repository: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    recovery: &str,
) -> Result<(), String> {
    let predecessor_close = format!("{DECISIONS}/{RELEASE_ITEM}.close.json");
    let verification = format!("{EVIDENCE}/{ACTIVE_SUCCESSOR}.verification.json");
    let successor_archive = format!("{ARCHIVE}/{ACTIVE_SUCCESSOR}.archive.json");
    let successor_close = format!("{DECISIONS}/{ACTIVE_SUCCESSOR}.close.json");
    let successor_summary = format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.summary.json");
    record_runtime_pending_supersession(repository, runtime, recovery)?;
    let case = "digest-bound-supersede-pending-successor";
    let check_pending = |case| -> Result<(), String> {
        let report = run_registered_attached_governance_gate(repository, case, 0)?;
        check_pending_selection(&report, ACTIVE_SUCCESSOR, case)?;
        check_projection(&report, true, case)?;
        assert_decision(&report, RELEASE_ITEM, recovery, case)
    };
    check_pending(case)?;
    for suffix in ["contract", "summary"] {
        let relative = format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.{suffix}.json");
        if !repository.join(&relative).is_file() {
            return Err(format!(
                "{case}: missing active successor record {relative}"
            ));
        }
    }
    assert_no_successor_records(
        repository,
        &[&verification, &successor_archive, &successor_close],
        case,
    )?;

    update_ledgers(repository, |text, locale| {
        update_release_row(text, |row| {
            let row = row.replacen(
                &format!("| {} |", locale.recovered),
                &format!("| {} |", locale.implemented),
                1,
            );
            Ok(format!(
                "{} {} |",
                row.trim_end_matches('|').trim_end(),
                locale.pending_explanation
            ))
        })
    })?;
    commit_fixture_changes(
        repository,
        "record the incorrect parity cell for the isolated check",
    )?;
    let case = "recovered-implemented-status-cell";
    let report = run_registered_attached_governance_gate(repository, case, 1)?;
    assert_finding(&report, RELEASE_ITEM, "stale_parity_status", true, case)?;
    check_projection(&report, true, case)?;
    run_fixture_git(
        repository,
        &["restore", "--source=HEAD^", "--", "docs/reference"],
    )?;
    commit_fixture_changes(repository, "restore the verified pending parity rows")?;

    finish_runtime_item(repository, runtime, ACTIVE_SUCCESSOR)?;
    commit_fixture_changes(
        repository,
        "record successor verification without archiving",
    )?;
    let case = "appended-supersede-pending-successor";
    check_pending(case)?;
    if read_record(repository, &verification)?["passed"] != true
        || read_record(repository, &successor_summary)?["state"] != "finish_ready"
    {
        return Err(format!(
            "{case}: expected passed verification and finish_ready summary"
        ));
    }
    assert_no_successor_records(repository, &[&successor_archive, &successor_close], case)?;
    remove_projection_if_present(&repository.join(&predecessor_close))?;
    commit_fixture_changes(
        repository,
        "allow the terminal fixture to record its later close",
    )?;
    Ok(())
}

fn check_runtime_terminal_supersession(
    repository: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    recovery: &str,
) -> Result<(), String> {
    use cockpit_repository::archive_work_item_with_runtime;
    let id = ACTIVE_SUCCESSOR;
    archive_work_item_with_runtime(repository, id, runtime).map_err(|error| error.to_string())?;
    commit_fixture_changes(repository, "commit the exact archived successor")?;
    let verification = format!("{EVIDENCE}/{id}.verification.json");
    let successor_close = format!("{DECISIONS}/{id}.close.json");
    close_runtime_recovery_fixture(
        repository,
        runtime,
        id,
        "approved",
        vec![verification.clone()],
    )?;
    update_ledgers(repository, |text, locale| {
        let text = update_release_row(text, |row| {
            Ok(row.replacen(
                &format!("| {} |", locale.pending),
                &format!("| {} |", locale.recovered),
                1,
            ))
        })?;
        Ok(text
            .lines()
            .map(|line| {
                if line.starts_with(&format!("| {id} ")) {
                    format!(
                        "| {id} | {} | `{verification}` `{successor_close}` |",
                        locale.implemented
                    )
                } else {
                    line.into()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n")
    })?;
    commit_fixture_changes(repository, "record verified successor closure")?;
    let check = |case| -> Result<Value, String> {
        let report = run_registered_attached_governance_gate(repository, case, 0)?;
        check_governance_findings(&report, None, case)?;
        check_report_lifecycle_state(&report, RELEASE_ITEM, "recovered", case)?;
        assert_decision(&report, RELEASE_ITEM, recovery, case)?;
        Ok(report)
    };
    let case = "superseded-recovery";
    let report = check(case)?;
    assert_finding(&report, RELEASE_ITEM, "invalid_outcome", false, case)?;

    let predecessor_close = format!("{DECISIONS}/{RELEASE_ITEM}.close.json");
    write_record(
        repository,
        &predecessor_close,
        &json!({
            "workItemId": RELEASE_ITEM,
            "repositoryId": repository_id(repository)?,
            "state": "closed",
            "decisionState": "confirmed",
            "humanDecision": "historical descriptive close"
        }),
    )?;
    commit_fixture_changes(repository, "retain the historical predecessor close note")?;
    let case = "recovered-with-invalid-close";
    let report = check(case)?;
    assert_finding(
        &report,
        RELEASE_ITEM,
        "invalid_terminal_decision",
        false,
        case,
    )?;
    remove_projection_if_present(&repository.join(&predecessor_close))?;
    commit_fixture_changes(repository, "remove the optional old fixture note")?;
    close_runtime_recovery_fixture(
        repository,
        runtime,
        RELEASE_ITEM,
        "superseded",
        vec![recovery.into(), successor_close.clone()],
    )?;
    commit_fixture_changes(repository, "record the verified predecessor close")?;
    check("superseded-structured-close")?;
    Ok(())
}

pub(super) fn runtime_retry_history() -> Result<(), String> {
    let workspace = tempfile::tempdir().map_err(|error| error.to_string())?;
    let repository = workspace.path().join("retry");
    let (retry, _) = build_runtime_retry(&repository, false, false)?;
    let original = fs::read(repository.join(&retry)).map_err(|error| error.to_string())?;
    commit_fixture_changes(&repository, "archive the reverified retry")?;
    let case = "orphaned-retry";
    let report = run_registered_attached_governance_gate(&repository, case, 1)?;
    assert_finding(
        &report,
        RELEASE_ITEM,
        "missing_terminal_decision",
        true,
        case,
    )?;
    assert_finding(
        &report,
        RELEASE_ITEM,
        "invalid_terminal_decision",
        false,
        case,
    )?;
    check_report_lifecycle_state(&report, RELEASE_ITEM, "closure_missing", case)?;

    super::append_fixture_close_decision(&repository, RELEASE_ITEM)?;
    commit_fixture_changes(&repository, "record the isolated close evidence")?;
    let case = "successful-retry-closed-history";
    let report = run_registered_attached_governance_gate(&repository, case, 0)?;
    check_governance_findings(&report, None, case)?;
    check_report_lifecycle_state(&report, RELEASE_ITEM, "closed", case)?;
    if fs::read(repository.join(&retry)).map_err(|error| error.to_string())? != original {
        return Err(format!("{case}: original Runtime retry receipt changed"));
    }
    for (case, changed_source) in [
        ("successful-retry-history", false),
        ("stale-retry-after-fresh-verify", true),
    ] {
        let reviewed = workspace.path().join(case);
        let (retry, _) = build_runtime_retry(&reviewed, true, changed_source)?;
        let original = fs::read(reviewed.join(&retry)).map_err(|error| error.to_string())?;
        let report = run_registered_attached_governance_gate(&reviewed, case, 0)?;
        check_governance_findings(&report, None, case)?;
        check_report_lifecycle_state(&report, RELEASE_ITEM, "awaiting_merge_close", case)?;
        assert_decision(
            &report,
            RELEASE_ITEM,
            &format!("{DECISIONS}/{RELEASE_ITEM}.finalize.json"),
            case,
        )?;
        if fs::read(reviewed.join(&retry)).map_err(|error| error.to_string())? != original {
            return Err(format!("{case}: original Runtime retry receipt changed"));
        }
    }

    check_runtime_suffixed_recovery(&workspace.path().join("suffixed"))?;
    println!("Runtime-generated retry, unmerged finalization and digest-named recovery passed");
    Ok(())
}

fn sample_digest(digit: char) -> String {
    format!("sha256:{}", digit.to_string().repeat(64))
}

fn full_recovery_receipt(
    repository: &Path,
    decision: &str,
    successor: Option<&str>,
) -> Result<Value, String> {
    let mut value = recovery_receipt(
        repository,
        RELEASE_ITEM,
        decision,
        successor,
        "Continue the bounded work through a selected successor.",
    )?;
    value["decisionId"] = json!("work-item-recovery");
    value["runtimeVersion"] = json!("1.0.1");
    value["runtimeDigest"] = json!(sample_digest('a'));
    value["actor"] = json!("human:fixture");
    value["authoritySource"] = json!("fixture-policy");
    value["policyRefs"] = json!(["fixture-policy"]);
    value["decidedAt"] = json!("2026-03-02T00:00:00Z");
    value["resumeCondition"] = json!("Continue with the active successor.");
    Ok(value)
}

fn supersede_release_close(repository: &Path) -> Result<(), String> {
    update_json(
        repository,
        &format!("{DECISIONS}/{RELEASE_ITEM}.close.json"),
        |close| {
            close["humanDecision"] = json!("superseded");
            close["structuredDecision"]["decision"] = json!("superseded");
        },
    )
}

fn initialize_rejection_fixture_history(repository: &Path) -> Result<(), String> {
    run_fixture_git(repository, &["init", "-q", "-b", "main"])?;
    run_fixture_git(repository, &["config", "user.name", "Recovery Fixture"])?;
    run_fixture_git(
        repository,
        &["config", "user.email", "recovery@example.invalid"],
    )?;
    commit_fixture_changes(repository, "record the independent old recovery fixture")?;
    Ok(())
}

fn runtime_rejects_unverifiable_legacy_recovery(
    cases: &RecoveryFixtures<'_>,
) -> Result<(), String> {
    for (case, fixture) in [
        ("retry-recovery", "superseded-recovery"),
        ("invalid-recovery", "invalid-recovery"),
    ] {
        let repository = cases.build(case, fixture)?;
        initialize_rejection_fixture_history(&repository)?;
        let selection = format!("{DECISIONS}/{ARCHIVED_PREDECESSOR}.recovery.json");
        if case == "retry-recovery" {
            update_json(&repository, &selection, |receipt| {
                receipt["decision"] = json!("retry");
                if let Some(fields) = receipt.as_object_mut() {
                    fields.remove("successorWorkItemId");
                }
            })?;
            commit_fixture_changes(&repository, "record the original unverifiable retry shape")?;
        } else {
            run_fixture_git(
                &repository,
                &[
                    "commit",
                    "--allow-empty",
                    "-qm",
                    "establish the local fixture route",
                ],
            )?;
        }
        let report = run_registered_attached_governance_gate(&repository, case, 1)?;
        assert_finding(
            &report,
            ARCHIVED_PREDECESSOR,
            "invalid_terminal_decision",
            true,
            case,
        )?;
        check_report_lifecycle_state(&report, ARCHIVED_PREDECESSOR, "closure_invalid", case)?;
    }
    println!("Native governance rejects the two unverifiable legacy recovery fixtures");
    Ok(())
}

fn register_closed_runtime_fixture_item(
    repository: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    id: &str,
) -> Result<(), String> {
    let verification = format!("{EVIDENCE}/{id}.verification.json");
    let close = format!("{DECISIONS}/{id}.close.json");
    update_ledgers(repository, |text, locale| {
        let row = format!(
            "| {id} | {} | `{verification}` `{close}` |",
            locale.implemented
        );
        let mut wrote = false;
        let mut lines = text
            .lines()
            .map(|line| {
                if line.starts_with(&format!("| {id} ")) {
                    wrote = true;
                    row.as_str()
                } else {
                    line
                }
            })
            .collect::<Vec<_>>();
        if !wrote {
            lines.push(&row);
        }
        Ok(format!("{}\n", lines.join("\n")))
    })?;
    finish_runtime_item(repository, runtime, id)?;
    cockpit_repository::archive_work_item_with_runtime(repository, id, runtime)
        .map_err(|error| error.to_string())?;
    commit_fixture_changes(repository, "record archived fixture verification")?;
    close_runtime_recovery_fixture(repository, runtime, id, "approved", vec![verification])?;
    commit_fixture_changes(repository, "record independently verified fixture closure")
}

fn start_independent_runtime_fixture_item(repository: &Path, id: &str) -> Result<(), String> {
    cockpit_repository::start_work_item_with_options(
        repository,
        id,
        "Record ordinary documentation in the isolated archive fixture",
        "Preserve the independent Work Item identity",
        &[".ai/**".into(), "docs/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["Keep the recorded Work Item identity".into()],
            ..Default::default()
        },
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn short_id_alias(cases: &RecoveryFixtures<'_>) -> Result<(), String> {
    const CURRENT: &str = "WI-910-release-v10-0-0";
    for (case, member, bound) in [
        ("short-id-recovery-alias", "WI-900-recovery-successor", true),
        ("short-id-unrelated", "WI-900-unrelated", false),
    ] {
        let repository = cases.workspace.join(case);
        let runtime = if bound {
            let evidence = build_runtime_suffixed_recovery(&repository, member)?;
            register_closed_runtime_fixture_item(&repository, &evidence.runtime, member)?;
            close_runtime_recovery_fixture(
                &repository,
                &evidence.runtime,
                RELEASE_ITEM,
                "superseded",
                vec![
                    evidence.selected,
                    format!("{DECISIONS}/{member}.close.json"),
                ],
            )?;
            commit_fixture_changes(&repository, "record the selected predecessor closure")?;
            evidence.runtime
        } else {
            let (repository_id, runtime) = initialize_runtime_recovery(&repository)?;
            write_runtime_recovery_docs(&repository, &repository_id)?;
            commit_fixture_changes(&repository, "prepare the isolated governance policy")?;
            for id in [RELEASE_ITEM, member] {
                start_independent_runtime_fixture_item(&repository, id)?;
                register_closed_runtime_fixture_item(&repository, &runtime, id)?;
            }
            runtime
        };
        write_record(
            &repository,
            "cargo-metadata.json",
            &json!({"packages": [{"version": "10.0.0"}]}),
        )?;
        commit_fixture_changes(
            &repository,
            "select the next release in the isolated workspace",
        )?;
        std::thread::sleep(std::time::Duration::from_secs(1));
        start_independent_runtime_fixture_item(&repository, CURRENT)?;
        register_closed_runtime_fixture_item(&repository, &runtime, CURRENT)?;
        update_ledgers(&repository, |text, _| {
            let lines = text
                .lines()
                .filter_map(|line| {
                    if line.starts_with(&format!("| {member} ")) {
                        None
                    } else {
                        Some(line.replacen(&format!("| {RELEASE_ITEM} |"), "| WI-900 |", 1))
                    }
                })
                .collect::<Vec<_>>();
            Ok(format!("{}\n", lines.join("\n")))
        })?;
        commit_fixture_changes(&repository, "publish one historical short-ID row")?;
        let report = run_registered_attached_governance_gate(&repository, case, 0)?;
        check_governance_findings(&report, None, case)?;
        let paths: &[&str] = if bound { &[] } else { &["docs/reference"] };
        for id in [RELEASE_ITEM, member] {
            check_governance_warnings(&report, id, "ambiguous_short_id", paths, case)?;
        }
    }
    Ok(())
}

const DIGEST_CONTRACT: &str = ".ai/work-items/active/WI-901-digest-bound-successor.contract.json";
const DIGEST_SUMMARY: &str = ".ai/work-items/active/WI-901-digest-bound-successor.summary.json";

fn archived_json_digest(repository: &Path, suffix: &str) -> Result<String, String> {
    let data = read_record(
        repository,
        &format!("{ARCHIVE}/{RELEASE_ITEM}.{suffix}.json"),
    )?;
    sha256_json_digest(&data)
}

fn archived_bytes_digest(repository: &Path, suffix: &str) -> Result<String, String> {
    let path = repository.join(format!("{ARCHIVE}/{RELEASE_ITEM}.{suffix}"));
    let bytes = fs::read(&path)
        .map_err(|error| format!("read synthetic archived bytes {}: {error}", path.display()))?;
    Ok(sha256_digest(&bytes))
}

fn write_digest_receipt(repository: &Path, receipt: &Value) -> Result<String, String> {
    let digest = sha256_json_digest(receipt)?;
    let hex = digest
        .strip_prefix("sha256:")
        .ok_or("recovery receipt digest has no SHA-256 prefix")?;
    let path = format!("{DECISIONS}/{RELEASE_ITEM}.recovery.{hex}.json");
    write_record(repository, &path, receipt)?;
    Ok(path)
}

fn configure_digest_bound_supersede(repository: &Path) -> Result<String, String> {
    supersede_release_close(repository)?;
    let mut receipt = full_recovery_receipt(repository, "supersede", Some(DIGEST_SUCCESSOR))?;
    let contract_digest = archived_json_digest(repository, "contract")?;
    receipt["predecessorContractDigest"] = json!(contract_digest);
    receipt["predecessorSummaryDigest"] = json!(archived_json_digest(repository, "summary")?);
    receipt["predecessorOutcomeDigest"] = json!(archived_json_digest(repository, "outcome")?);
    let path = write_digest_receipt(repository, &receipt)?;

    fs::create_dir_all(repository.join(ACTIVE))
        .map_err(|error| format!("create synthetic digest-bound successor directory: {error}"))?;
    let mut binding = json!({
        "workItemId": DIGEST_SUCCESSOR,
        "repositoryId": repository_id(repository)?,
        "predecessorWorkItemId": RELEASE_ITEM,
        "predecessorContractDigest": contract_digest,
        "recoveryDecisionPath": path,
    });
    binding["baseRevision"] = json!("3".repeat(40));
    write_record(repository, DIGEST_CONTRACT, &binding)?;
    binding
        .as_object_mut()
        .ok_or("successor binding must be an object")?
        .remove("baseRevision");
    binding["verification"] = json!("not_ready");
    write_record(repository, DIGEST_SUMMARY, &binding)?;
    write_pending_ledgers(
        repository,
        DIGEST_SUCCESSOR,
        &path,
        PredecessorRow::Recovered,
    )?;
    Ok(path)
}

fn check_projection(report: &Value, expected: bool, case: &str) -> Result<(), String> {
    let item = find_governance_inventory_item(report, RELEASE_ITEM)?;
    if (item["recoveredPredecessorProjection"] == true) != expected {
        return Err(format!(
            "{case}: expected recovered predecessor projection present={expected}, got {item}"
        ));
    }
    Ok(())
}

fn assert_no_successor_records(
    repository: &Path,
    paths: &[&str],
    case: &str,
) -> Result<(), String> {
    for relative in paths {
        if repository.join(relative).exists() {
            return Err(format!("{case}: unexpected successor record {relative}"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum RecoveryBoundary {
    Chain(ChainFault),
    Digest(DigestFault),
}

fn check_rejected_recovery_matrix(cases: &RecoveryFixtures<'_>) -> Result<(), String> {
    let boundaries = [
        ChainFault::UnreferencedInitial,
        ChainFault::MismatchedInitialSource,
    ]
    .into_iter()
    .map(RecoveryBoundary::Chain)
    .chain(DigestFault::ALL.into_iter().map(RecoveryBoundary::Digest));
    for boundary in boundaries {
        let case = match boundary {
            RecoveryBoundary::Chain(fault) => fault.case(),
            RecoveryBoundary::Digest(fault) => fault.case(),
        };
        let repository = match boundary {
            RecoveryBoundary::Digest(
                fault @ (DigestFault::BadDigest
                | DigestFault::WrongRepository
                | DigestFault::WrongPredecessor),
            ) => {
                let repository = cases.build(case, "valid")?;
                let original = configure_digest_bound_supersede(&repository)?;
                apply_single_receipt_fault(&repository, &original, fault)?;
                initialize_rejection_fixture_history(&repository)?;
                run_fixture_git(
                    &repository,
                    &[
                        "commit",
                        "--allow-empty",
                        "-qm",
                        "establish the local fixture route",
                    ],
                )?;
                repository
            }
            boundary => {
                let repository = cases.workspace.join(case);
                let evidence = build_runtime_suffixed_recovery(&repository, ACTIVE_SUCCESSOR)?;
                record_runtime_pending_supersession(
                    &repository,
                    &evidence.runtime,
                    &evidence.selected,
                )?;
                match boundary {
                    RecoveryBoundary::Chain(fault) => {
                        finish_runtime_item(&repository, &evidence.runtime, ACTIVE_SUCCESSOR)?;
                        commit_fixture_changes(
                            &repository,
                            "record the independent successor verification",
                        )?;
                        break_appended_binding(&repository, &evidence, fault)?;
                    }
                    RecoveryBoundary::Digest(fault) => {
                        apply_runtime_projection_fault(&repository, &evidence, fault)?;
                    }
                }
                commit_fixture_changes(&repository, "record the invalid recovery projection")?;
                repository
            }
        };
        let report = run_registered_attached_governance_gate(&repository, case, 1)?;
        assert_finding(&report, RELEASE_ITEM, "stale_parity_status", true, case)?;
        check_projection(&report, false, case)?;
    }
    Ok(())
}

fn apply_runtime_projection_fault(
    repository: &Path,
    evidence: &RuntimeSupersession,
    fault: DigestFault,
) -> Result<(), String> {
    let close = format!("{DECISIONS}/{RELEASE_ITEM}.close.json");
    let contract = format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.contract.json");
    let summary = format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.summary.json");
    let missing_link = format!(
        "{DECISIONS}/{RELEASE_ITEM}.recovery.{}.json",
        "f".repeat(64)
    );
    match fault {
        DigestFault::MissingClose => remove_projection_if_present(&repository.join(close)),
        DigestFault::InvalidClose => update_json(repository, &close, |record| {
            record["decisionState"] = json!("rejected");
        }),
        DigestFault::SummaryClaimsClosed => update_json(repository, &summary, |record| {
            record["state"] = json!("closed");
        }),
        DigestFault::WrongSummaryRepository => update_json(repository, &summary, |record| {
            record["repositoryId"] = json!(sample_digest('f'));
        }),
        DigestFault::SuccessorArchivePresent => write_record(
            repository,
            &format!("{ARCHIVE}/{ACTIVE_SUCCESSOR}.archive.json"),
            &json!({"workItemId": ACTIVE_SUCCESSOR, "state": "archived"}),
        ),
        DigestFault::WrongContractPath => update_json(repository, &contract, |record| {
            record["recoveryDecisionPath"] = json!(missing_link);
        }),
        DigestFault::WrongSummaryPath => update_json(repository, &summary, |record| {
            record["recoveryDecisionPath"] = json!(missing_link);
        }),
        DigestFault::WrongSuccessor | DigestFault::WrongPredecessorDigest => {
            let mut receipt = read_record(repository, &evidence.selected)?;
            if matches!(fault, DigestFault::WrongSuccessor) {
                receipt["successorWorkItemId"] = json!("WI-999-unrelated-successor");
            } else {
                let digest = json!(sample_digest('f'));
                receipt["predecessorContractDigest"] = digest.clone();
                for path in [&contract, &summary] {
                    update_json(repository, path, |record| {
                        record["predecessorContractDigest"] = digest.clone();
                    })?;
                }
            }
            let changed = write_digest_receipt(repository, &receipt)?;
            remove_projection_if_present(&repository.join(&evidence.selected))?;
            replace_decision_links(repository, &evidence.selected, &changed)
        }
        _ => unreachable!("the Runtime fixture uses current projection faults"),
    }
}

#[derive(Clone, Copy)]
enum ChainFault {
    UnreferencedInitial,
    MismatchedInitialSource,
}

impl ChainFault {
    fn case(self) -> &'static str {
        match self {
            Self::UnreferencedInitial => "appended-supersede-unreferenced-initial-path",
            Self::MismatchedInitialSource => "appended-supersede-mismatched-initial-source",
        }
    }
}

fn break_appended_binding(
    repository: &Path,
    chain: &RuntimeSupersession,
    fault: ChainFault,
) -> Result<(), String> {
    let new_initial = match fault {
        ChainFault::UnreferencedInitial => format!(
            "{DECISIONS}/{RELEASE_ITEM}.recovery.{}.json",
            "f".repeat(64)
        ),
        ChainFault::MismatchedInitialSource => {
            let mut initial = read_record(repository, &chain.initial)?;
            initial["predecessorSummaryDigest"] = json!(sample_digest('f'));
            let new_initial = write_digest_receipt(repository, &initial)?;
            remove_projection_if_present(&repository.join(&chain.initial))?;
            let mut supersede = read_record(repository, &chain.selected)?;
            let links = supersede["evidenceRefs"]
                .as_array_mut()
                .ok_or("append-only supersede has no evidence links")?;
            let initial_link = links
                .iter_mut()
                .find(|reference| reference.as_str() == Some(chain.initial.as_str()))
                .ok_or("append-only supersede lacks its original successor link")?;
            *initial_link = json!(new_initial);
            let new_supersede = write_digest_receipt(repository, &supersede)?;
            remove_projection_if_present(&repository.join(&chain.selected))?;
            replace_decision_links(repository, &chain.selected, &new_supersede)?;
            new_initial
        }
    };
    for suffix in ["contract", "summary"] {
        let path = format!("{ACTIVE}/{ACTIVE_SUCCESSOR}.{suffix}.json");
        update_json(repository, &path, |record| {
            record["recoveryDecisionPath"] = json!(new_initial);
        })?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum DigestFault {
    BadDigest,
    WrongRepository,
    WrongSuccessor,
    WrongPredecessor,
    WrongPredecessorDigest,
    WrongContractPath,
    WrongSummaryPath,
    WrongSummaryRepository,
    SummaryClaimsClosed,
    SuccessorArchivePresent,
    MissingClose,
    InvalidClose,
}

impl DigestFault {
    const ALL: [Self; 12] = [
        Self::BadDigest,
        Self::WrongRepository,
        Self::WrongSuccessor,
        Self::WrongPredecessor,
        Self::WrongPredecessorDigest,
        Self::WrongContractPath,
        Self::WrongSummaryPath,
        Self::WrongSummaryRepository,
        Self::SummaryClaimsClosed,
        Self::SuccessorArchivePresent,
        Self::MissingClose,
        Self::InvalidClose,
    ];

    fn case(self) -> &'static str {
        match self {
            Self::BadDigest => "digest-bound-bad-digest",
            Self::WrongRepository => "digest-bound-wrong-repository",
            Self::WrongSuccessor => "digest-bound-wrong-successor",
            Self::WrongPredecessor => "digest-bound-wrong-predecessor",
            Self::WrongPredecessorDigest => "digest-bound-wrong-predecessor-digest",
            Self::WrongContractPath => "digest-bound-wrong-contract-path",
            Self::WrongSummaryPath => "digest-bound-wrong-summary-path",
            Self::WrongSummaryRepository => "digest-bound-wrong-summary-repository",
            Self::SummaryClaimsClosed => "digest-bound-summary-claims-closed",
            Self::SuccessorArchivePresent => "digest-bound-successor-archive-present",
            Self::MissingClose => "digest-bound-missing-close",
            Self::InvalidClose => "digest-bound-invalid-close",
        }
    }
}

fn apply_single_receipt_fault(
    repository: &Path,
    decision_path: &str,
    fault: DigestFault,
) -> Result<(), String> {
    let mut recovery = read_record(repository, decision_path)?;
    match fault {
        DigestFault::BadDigest => {
            recovery["reason"] = json!("This reason no longer matches the digest-named receipt.");
            return write_record(repository, decision_path, &recovery);
        }
        DigestFault::WrongRepository => recovery["repositoryId"] = json!(sample_digest('f')),
        DigestFault::WrongPredecessor => {
            recovery["predecessorWorkItemId"] = json!("WI-999-foreign-predecessor");
        }
        _ => unreachable!("the single-receipt fixture uses identity and digest faults"),
    }
    let replacement = write_digest_receipt(repository, &recovery)?;
    remove_projection_if_present(&repository.join(decision_path))?;
    if matches!(fault, DigestFault::WrongRepository) {
        for path in [DIGEST_CONTRACT, DIGEST_SUMMARY] {
            update_json(repository, path, |record| {
                record["recoveryDecisionPath"] = json!(replacement);
            })?;
        }
    }
    replace_decision_links(repository, decision_path, &replacement)
}
