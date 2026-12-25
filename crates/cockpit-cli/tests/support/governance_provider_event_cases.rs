use super::*;
use std::path::PathBuf;

const CORRECTIVE_ITEM: &str = "WI-901-corrective-after-baseline";
const RELEASE_ITEM: &str = "WI-901-release-v9-9-9";
const INVALID_FINALIZE: &str = "invalid_premerge_finalize";
const MISSING_TERMINAL: &str = "missing_terminal_decision";

pub(super) fn check_provider_event_cases(
    source: &Path,
    fixtures: &Path,
    workspace: &Path,
) -> Result<(), String> {
    check_provider_finalize_fixtures(fixtures, workspace)?;
    check_provider_default_branch_transition(source, fixtures, workspace)?;
    check_registered_provider_finalization(source, fixtures, workspace)?;
    Ok(())
}

fn check_provider_finalize_fixtures(fixtures: &Path, workspace: &Path) -> Result<(), String> {
    let cases = [
        ("awaiting-merge-close", CORRECTIVE_ITEM, None),
        ("runtime-audit-reason", CORRECTIVE_ITEM, None),
        (
            "empty-audit-reason",
            CORRECTIVE_ITEM,
            Some(INVALID_FINALIZE),
        ),
        (
            "whitespace-audit-reason",
            CORRECTIVE_ITEM,
            Some(INVALID_FINALIZE),
        ),
        (
            "merged-finalize-not-terminal",
            CORRECTIVE_ITEM,
            Some(MISSING_TERMINAL),
        ),
        (
            "invalid-premerge-finalize",
            CORRECTIVE_ITEM,
            Some(INVALID_FINALIZE),
        ),
        (
            "retained-premerge-finalize",
            CORRECTIVE_ITEM,
            Some(INVALID_FINALIZE),
        ),
        (
            "foreign-premerge-finalize",
            CORRECTIVE_ITEM,
            Some(INVALID_FINALIZE),
        ),
    ];
    for (case, work_item, finding) in cases {
        let repository = build_provider_fixture(fixtures, workspace, case, case)?;
        check_provider_fixture_registry(&repository, case)?;
        let relative = "target/native-local-finalization.json";
        check_provider_report(
            &mut native_archived_governance_command(&repository, relative),
            &repository.join(relative),
            case,
            work_item,
            finding.or(Some(INVALID_FINALIZE)),
        )?;
    }
    Ok(())
}

fn check_provider_default_branch_transition(
    source: &Path,
    fixtures: &Path,
    workspace: &Path,
) -> Result<(), String> {
    let case = "provider-post-merge-transition";
    let repository = build_provider_fixture(fixtures, workspace, case, "awaiting-merge-close")?;
    run_fixture_git(&repository, &["checkout", "-q", "main"])?;
    for id in ["WI-900-release-v9-9-9", CORRECTIVE_ITEM] {
        bind_provider_fixture_archive(&repository, id)?;
    }
    commit_fixture_changes(&repository, "bind fixture archive artifacts before hosting")?;
    let (first_parent, head) = merge_fixture_provider_archive(&repository)?;
    let report_path = repository.join("target/provider-default-push.json");
    let mut command =
        native_provider_push_command(source, &repository, &report_path, &first_parent, &head)?;
    let report = check_provider_report(&mut command, &report_path, case, CORRECTIVE_ITEM, None)?;
    check_report_lifecycle_state(&report, CORRECTIVE_ITEM, "awaiting_merge_close", case)?;

    fs::write(repository.join("post-merge-follow-up.txt"), "follow-up\n")
        .map_err(|error| format!("write provider archive follow-up: {error}"))?;
    commit_fixture_changes(&repository, "fixture follow-up commit")?;
    let case = "provider-post-merge-follow-up";
    let follow_up = run_fixture_git_output(&repository, &["rev-parse", "HEAD^{commit}"])?;
    let mut command =
        native_provider_push_command(source, &repository, &report_path, &head, &follow_up)?;
    let report = check_provider_report(
        &mut command,
        &report_path,
        case,
        CORRECTIVE_ITEM,
        Some(MISSING_TERMINAL),
    )?;
    check_report_lifecycle_state(&report, CORRECTIVE_ITEM, "closure_missing", case)
}

fn check_registered_provider_finalization(
    source: &Path,
    fixtures: &Path,
    workspace: &Path,
) -> Result<(), String> {
    let case = "stale-merged-awaiting-close";
    let repo = build_provider_fixture(fixtures, workspace, case, "awaiting-merge-close")?;
    bind_current_local_provider_finalization(&repo, CORRECTIVE_ITEM)?;
    run_fixture_git(&repo, &["checkout", "-q", "main"])?;
    let base = run_fixture_git_output(&repo, &["rev-parse", "HEAD^{commit}"])?;
    run_fixture_git(
        &repo,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "merge verified fixture",
            "codex/fixture",
        ],
    )?;
    let head = run_fixture_git_output(&repo, &["rev-parse", "HEAD^{commit}"])?;
    let report = repo.join("target/stale-finalization.json");
    let output = check_provider_report(
        &mut native_provider_push_command(source, &repo, &report, &base, &head)?,
        &report,
        case,
        CORRECTIVE_ITEM,
        Some("stale_awaiting_merge_close"),
    )?;
    check_report_lifecycle_state(&output, CORRECTIVE_ITEM, "stale_awaiting_merge_close", case)?;

    let case = "provider-baseline-mismatch";
    let repo = build_provider_fixture(fixtures, workspace, case, "awaiting-merge-close")?;
    check_provider_fixture_registry(&repo, case)?;
    let manifest = repo.join("tests/ci/repository_gate_manifest.json");
    fs::create_dir_all(manifest.parent().unwrap()).map_err(|error| error.to_string())?;
    let production = read_json_value(
        &source.join("tests/ci/repository_gate_manifest.json"),
        "read registered gate",
    )?;
    let mut gate = production["gates"]
        .as_array()
        .ok_or("missing fixture gate registrations")?
        .iter()
        .find(|gate| gate["id"] == "docs_governance_integrity")
        .cloned()
        .ok_or("missing registered governance gate")?;
    gate["dependsOn"] = json!([]);
    let registration = json!({"schemaVersion": production["schemaVersion"], "gates": [gate]});
    write_json_value(&manifest, &registration, "write registered fixture gate")?;
    commit_fixture_changes(&repo, "register the fixture repository gate")?;
    bind_current_local_provider_finalization(&repo, CORRECTIVE_ITEM)?;
    let receipt_path = repo.join(format!(".ai/decisions/{CORRECTIVE_ITEM}.finalize.json"));
    let mut receipt = read_json_value(&receipt_path, "read fixture provider evidence")?;
    receipt["pullRequest"]["baseBranch"] = json!("not-main");
    write_json_value(
        &receipt_path,
        &receipt,
        "record the differing fixture base branch",
    )?;
    commit_fixture_changes(&repo, "record the base branch mismatch")?;
    run_fixture_git(&repo, &["checkout", "-q", "main"])?;
    let base = run_fixture_git_output(&repo, &["rev-parse", "HEAD^{commit}"])?;
    run_fixture_git(
        &repo,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "merge fixture source",
            "codex/fixture",
        ],
    )?;
    let head = run_fixture_git_output(&repo, &["rev-parse", "HEAD^{commit}"])?;
    let report = repo.join("target/governance-integrity-report.json");
    let native = native_provider_push_command(source, &repo, &report, &base, &head)?;
    let route = repo.join("target/provider-route.json");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let planner = Command::new(binary)
        .args(["gate-plan", "--repo"])
        .arg(&repo)
        .arg("--manifest")
        .arg(&manifest)
        .args([
            "--base",
            &base,
            "--head",
            &head,
            "--stage",
            "merge",
            "--receipt",
        ])
        .arg(&route)
        .output()
        .map_err(|error| error.to_string())?;
    if !planner.status.success() {
        return Err(format!(
            "{case}: unable to plan registered governance: {planner:?}"
        ));
    }
    let gate_report = repo.join("target/provider-gate-report.json");
    let mut command = Command::new(binary);
    command
        .args(["__repository-gate-execute", "--hosted-session", "--repo"])
        .arg(&repo)
        .arg("--manifest")
        .arg(&manifest)
        .arg("--route-receipt")
        .arg(&route)
        .arg("--report")
        .arg(&gate_report);
    for (key, value) in native.get_envs() {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    if cfg!(windows) {
        let refusal = command.output().map_err(|error| error.to_string())?;
        let refusal_receipt = read_governance_report(&gate_report)?;
        if refusal.status.code() != Some(1)
            || !String::from_utf8_lossy(&refusal.stderr)
                .contains("Windows hosted gates require the manifest registered with this Runtime")
            || report.exists()
            || refusal_receipt["state"] != "failed"
            || refusal_receipt["failurePhase"] != "preflight"
            || refusal_receipt["failureRoots"][0]["code"] != "gate_runner_preflight_failed"
            || refusal_receipt["launchedGateIds"] != json!([])
            || refusal_receipt["gates"] != json!([])
        {
            return Err(format!(
                "{case}: altered registration was not refused before Gate execution: {refusal:?}"
            ));
        }
        let mut registered_native =
            native_provider_push_command(source, &repo, &report, &base, &head)?;
        let output = check_provider_report(
            &mut registered_native,
            &report,
            case,
            CORRECTIVE_ITEM,
            Some(INVALID_FINALIZE),
        )?;
        return check_report_lifecycle_state(&output, CORRECTIVE_ITEM, "closure_missing", case);
    }
    let output = check_provider_report(
        &mut command,
        &report,
        case,
        CORRECTIVE_ITEM,
        Some(INVALID_FINALIZE),
    )?;
    check_report_lifecycle_state(&output, CORRECTIVE_ITEM, "closure_missing", case)?;
    let execution = read_governance_report(&gate_report)?;
    if execution["launchedGateIds"] != json!(["docs_governance_integrity"])
        || execution["gates"][0]["exitCode"] != 1
    {
        return Err(format!(
            "{case}: registered gate did not report the rejection: {execution}"
        ));
    }
    Ok(())
}

pub(super) fn native_provider_push_command(
    source: &Path,
    repository: &Path,
    report: &Path,
    base: &str,
    tested: &str,
) -> Result<Command, String> {
    let mut command =
        native_provider_event_command(source, repository, report, base, tested, tested, "merge")?;
    let target = repository.join("target");
    let event = target.join("provider-event.json");
    write_json_value(
        &event,
        &json!({
            "repository": {"full_name": "example/fixture", "default_branch": "main"},
            "before": base, "after": tested, "ref": "refs/heads/main",
            "created": false, "deleted": false, "forced": false
        }),
        "write provider push facts",
    )?;
    command
        .env("GITHUB_EVENT_NAME", "push")
        .env("GITHUB_REPOSITORY", "example/fixture")
        .env("GITHUB_REF", "refs/heads/main")
        .env("GITHUB_SHA", tested)
        .env("GITHUB_EVENT_PATH", event);
    Ok(command)
}

pub(super) fn native_provider_event_command(
    source: &Path,
    repository: &Path,
    report: &Path,
    base: &str,
    head: &str,
    tested: &str,
    stage: &str,
) -> Result<Command, String> {
    use cockpit_verification::gate_plan::{GatePlanInput, load_manifest, plan_gate_route};

    let target = repository.join("target");
    fs::create_dir_all(&target)
        .map_err(|error| format!("create provider fixture output: {error}"))?;
    let manifest = fs::read(source.join("tests/ci/repository_gate_manifest.json"))
        .map_err(|error| format!("read registered manifest: {error}"))?;
    let changes = run_fixture_git_output(repository, &["diff", "--name-only", base, head, "--"])?;
    let route = plan_gate_route(
        &load_manifest(&manifest).map_err(|error| format!("{error:?}"))?,
        &GatePlanInput {
            base_revision: base.into(),
            head_revision: head.into(),
            stage: stage.into(),
            risk: "normal".into(),
            changed_paths: changes.lines().map(str::to_owned).collect(),
            manifest_digest: cockpit_core::Digest::sha256_bytes(&manifest).to_string(),
            ..GatePlanInput::default()
        },
    )
    .map_err(|error| format!("plan provider fixture event: {error:?}"))?;
    let route_path = target.join("provider-route.json");
    write_json_value(&route_path, &json!(route), "write provider push route")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_event_context(&mut command);
    command
        .args([
            "__governance-integrity-source-only",
            "--scope",
            "hosted-ordinary",
            "--repo",
        ])
        .arg(repository)
        .arg("--report")
        .arg(
            report
                .strip_prefix(repository)
                .map_err(|error| error.to_string())?,
        )
        .arg("--route-receipt")
        .arg(route_path)
        .env(
            "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
            &route.receipt_digest,
        )
        .env("AI_COCKPIT_GOVERNANCE_TESTED_REVISION", tested)
        .env("GITHUB_ACTIONS", "true");
    Ok(command)
}

pub(super) fn bind_provider_fixture_archive(repository: &Path, id: &str) -> Result<(), String> {
    let archive = format!(".ai/work-items/archive/{id}");
    let manifest = repository.join(format!("{archive}.archive.json"));
    let mut value = read_json_value(&manifest, "read provider archive manifest")?;
    let mut files = serde_json::Map::new();
    for kind in ["contract", "summary", "outcome"] {
        let relative = format!("{archive}.{kind}.json");
        let bytes = fs::read(repository.join(&relative)).map_err(|error| error.to_string())?;
        files.insert(format!("{kind}Path"), json!(relative));
        files.insert(format!("{kind}Digest"), json!(sha256_digest(&bytes)));
    }
    value["files"] = json!(files);
    write_json_value(&manifest, &value, "bind provider archive manifest")
}

fn merge_fixture_provider_archive(repository: &Path) -> Result<(String, String), String> {
    run_fixture_git(repository, &["checkout", "-q", "main"])?;
    let archived_head = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    let archive_paths = [
        format!(".ai/work-items/archive/{CORRECTIVE_ITEM}.archive.json"),
        format!(".ai/work-items/archive/{CORRECTIVE_ITEM}.contract.json"),
        format!(".ai/work-items/archive/{CORRECTIVE_ITEM}.outcome.json"),
        format!(".ai/work-items/archive/{CORRECTIVE_ITEM}.summary.json"),
        format!(".ai/evidence/{CORRECTIVE_ITEM}.verification.json"),
        format!("docs/work-items/{CORRECTIVE_ITEM}.md"),
        format!("docs/work-items/{CORRECTIVE_ITEM}.zh-CN.md"),
        format!("docs/work-items/{CORRECTIVE_ITEM}.ja.md"),
    ];
    for relative in &archive_paths {
        remove_projection_if_present(&repository.join(relative))?;
    }
    remove_projection_if_present(
        &repository.join(format!(".ai/decisions/{CORRECTIVE_ITEM}.finalize.json")),
    )?;
    remove_parity_projection_rows(repository, "WI-901")?;
    commit_fixture_changes(repository, "fixture base without pending Work Item")?;
    let first_parent = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    run_fixture_git(repository, &["checkout", "-q", "-B", "codex/fixture"])?;

    let mut restore = vec!["checkout".to_owned(), archived_head, "--".to_owned()];
    restore.extend(archive_paths);
    restore.extend(
        [
            "docs/reference/reference-parity.md",
            "docs/reference/reference-parity.zh-CN.md",
            "docs/reference/reference-parity.ja.md",
        ]
        .map(str::to_owned),
    );
    run_fixture_git_owned(repository, &restore)?;
    commit_fixture_changes(repository, "fixture archived provider Work Item")?;
    run_fixture_git(repository, &["checkout", "-q", "main"])?;
    run_fixture_git(
        repository,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "reviewed fixture merge",
            "codex/fixture",
        ],
    )?;
    let line = run_fixture_git_output(repository, &["rev-list", "--parents", "-n1", "HEAD"])?;
    let parents = line.split_whitespace().collect::<Vec<_>>();
    if let [head, base, _] = parents.as_slice()
        && *base == first_parent
    {
        return Ok((first_parent, (*head).to_owned()));
    }
    Err(format!(
        "expected provider fixture merge with first parent {first_parent}, got {line}"
    ))
}

pub(super) fn bind_current_local_provider_finalization(
    repository: &Path,
    id: &str,
) -> Result<(), String> {
    let contract_path = repository.join(format!(".ai/work-items/archive/{id}.contract.json"));
    let receipt_path = repository.join(format!(".ai/decisions/{id}.finalize.json"));
    let mut contract = read_json_value(&contract_path, "read provider fixture Contract")?;
    let mut receipt = read_json_value(&receipt_path, "read synthetic provider observation")?;
    let base = run_fixture_git_output(
        repository,
        &["rev-parse", "refs/remotes/origin/main^{commit}"],
    )?;
    contract["baseRevision"] = json!(base);
    let identity = cockpit_core::Digest::sha256_bytes(
        &fs::read(repository.join(".ai/project.json")).map_err(|error| error.to_string())?,
    );
    for (key, value) in [
        ("protocolVersion", json!(1)),
        ("intent", json!("Verify the synthetic archived work")),
        ("goal", json!("Bind the fixture to observed review history")),
        ("scope", json!(["docs/**"])),
        ("outOfScope", json!([])),
        ("risk", json!("normal")),
        ("authority", json!("authorized")),
        (
            "acceptanceCriteria",
            json!(["Use the selected fixture Git tree"]),
        ),
        ("requiredEvidenceClasses", json!([])),
        ("projectProfileDigest", json!(identity)),
        ("repositorySnapshotDigest", json!(identity)),
    ] {
        contract[key] = value;
    }
    let typed: cockpit_protocol::Contract =
        serde_json::from_value(contract.clone()).map_err(|error| error.to_string())?;
    typed.validate().map_err(|errors| errors.join("; "))?;
    write_json_value(
        &contract_path,
        &contract,
        "bind fixture Contract to its actual Git baseline",
    )?;
    fs::remove_file(&receipt_path).map_err(|error| error.to_string())?;
    let baseline = "WI-900-release-v9-9-9";
    if repository
        .join(format!(".ai/work-items/archive/{baseline}.archive.json"))
        .is_file()
    {
        bind_provider_fixture_archive(repository, baseline)?;
    }
    bind_provider_fixture_archive(repository, id)?;
    commit_fixture_changes(
        repository,
        "bind provider fixture archive before finalization",
    )?;
    let reviewed = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    for key in ["pullRequest", "branch", "worktree"] {
        receipt[key]["headRevision"] = json!(reviewed);
    }
    receipt["schemaVersion"] = json!(1);
    receipt["receiptId"] = json!("synthetic-unmerged-receipt");
    receipt["operationId"] = json!("synthetic-unmerged-operation");
    receipt["actor"] = json!("fixture-reviewer");
    receipt["authoritySource"] = json!("synthetic-fixture");
    receipt["timestamp"] = json!("2026-03-01T00:02:00Z");
    receipt["before"] = receipt["after"].clone();
    receipt["pullRequest"]["baseRevision"] = json!(base);
    receipt["contractDigest"] = json!(sha256_digest(
        &fs::read(&contract_path).map_err(|error| error.to_string())?,
    ));
    serde_json::from_value::<cockpit_protocol::ResourceFinalizationReceipt>(receipt.clone())
        .map_err(|error| format!("decode current provider fixture receipt: {error}"))?;
    write_json_value(
        &receipt_path,
        &receipt,
        "write synthetic provider receipt in the current wire format",
    )?;
    commit_fixture_changes(repository, "record provider finalization observation")
}

pub(super) fn check_selected_release_finalization(
    source: &Path,
    fixtures: &Path,
    workspace: &Path,
) -> Result<(), String> {
    use cockpit_protocol::{ReleasePlan, ReleasePlanEnvelope, ReleaseRequest};
    use cockpit_repository::{PromotionRead, hosted_ordinary_archived_governance_inventory};
    use cockpit_verification::gate_plan::{GatePlanInput, load_manifest, plan_gate_route};

    let manifest_bytes = fs::read(source.join("tests/ci/repository_gate_manifest.json"))
        .map_err(|error| error.to_string())?;
    let manifest = load_manifest(&manifest_bytes).map_err(|error| format!("{error:?}"))?;
    for (case, annotated, omit_evidence, nonancestor) in [
        ("bound-release-tag-awaiting-close", true, false, false),
        ("lightweight-release-tag", false, false, false),
        ("bound-release-without-verification", true, true, false),
        ("release-tag-non-ancestor", true, false, true),
    ] {
        let repo = build_provider_fixture(fixtures, workspace, case, "release-tag-awaiting-close")?;
        run_fixture_git(&repo, &["checkout", "-q", "codex/fixture"])?;
        bind_current_local_provider_finalization(&repo, RELEASE_ITEM)?;
        if omit_evidence {
            remove_projection_if_present(
                &repo.join(format!(".ai/evidence/{RELEASE_ITEM}.verification.json")),
            )?;
            commit_fixture_changes(&repo, "omit verification from the synthetic release source")?;
        }
        if nonancestor {
            let tree = run_fixture_git_output(&repo, &["rev-parse", "HEAD^{tree}"])?;
            let base =
                run_fixture_git_output(&repo, &["rev-parse", "refs/remotes/origin/main^{commit}"])?;
            let sibling = run_fixture_git_output(
                &repo,
                &[
                    "commit-tree",
                    &tree,
                    "-p",
                    &base,
                    "-m",
                    "different synthetic PR source",
                ],
            )?;
            let ancestry = Command::new("git")
                .current_dir(&repo)
                .args(["merge-base", "--is-ancestor", &sibling, "HEAD"])
                .output()
                .map_err(|error| error.to_string())?;
            if ancestry.status.code() != Some(1) {
                return Err(format!(
                    "{case}: expected a non-ancestor fixture commit: {ancestry:?}"
                ));
            }
            let receipt_path = repo.join(format!(".ai/decisions/{RELEASE_ITEM}.finalize.json"));
            let mut receipt =
                read_json_value(&receipt_path, "read bound release provider evidence")?;
            for key in ["pullRequest", "branch", "worktree"] {
                receipt[key]["headRevision"] = json!(sibling);
            }
            write_json_value(
                &receipt_path,
                &receipt,
                "record the non-ancestor fixture PR source",
            )?;
            commit_fixture_changes(&repo, "record a different fixture PR source")?;
        }
        if annotated {
            run_fixture_git(
                &repo,
                &["tag", "-fa", "v9.9.9", "-m", "selected synthetic source"],
            )?;
        } else {
            run_fixture_git(&repo, &["tag", "-f", "v9.9.9"])?;
        }
        let tested = run_fixture_git_output(&repo, &["rev-parse", "HEAD^{commit}"])?;
        let contract_path = format!(".ai/work-items/archive/{RELEASE_ITEM}.contract.json");
        let contract_bytes =
            fs::read(repo.join(&contract_path)).map_err(|error| error.to_string())?;
        let contract: Value =
            serde_json::from_slice(&contract_bytes).map_err(|error| error.to_string())?;
        let base = contract["baseRevision"]
            .as_str()
            .ok_or("fixture Contract has no base")?;
        let digest = cockpit_core::Digest::sha256_bytes(&contract_bytes);
        let changes = run_fixture_git_output(&repo, &["diff", "--name-only", base, &tested, "--"])?;
        let route = plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: base.to_owned(),
                head_revision: tested.clone(),
                stage: "release".into(),
                risk: "high".into(),
                requested_profile: None,
                manifest_digest: cockpit_core::Digest::sha256_bytes(&manifest_bytes).to_string(),
                changed_paths: changes.lines().map(str::to_owned).collect(),
                contract_path: Some(contract_path.clone()),
                contract_digest: Some(digest.to_string()),
                contract_risk: Some("normal".into()),
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        let request: ReleaseRequest = serde_json::from_value(json!({
            "schemaVersion": 1, "mode": "normal_release",
            "repositoryId": contract["repositoryId"], "workItemId": RELEASE_ITEM,
            "headRevision": tested, "sourceRevision": tested, "baseRevision": base,
            "contractPath": contract_path, "contractDigest": digest, "fromTag": "v9.9.8",
            "version": "9.9.9", "tag": "v9.9.9",
        }))
        .map_err(|error| error.to_string())?;
        let plan = ReleasePlan::resolve(request)
            .and_then(ReleasePlanEnvelope::new)
            .map_err(|error| error.to_string())?;
        plan.verify().map_err(|error| error.to_string())?;
        let result = hosted_ordinary_archived_governance_inventory(
            &repo,
            "9.9.9",
            &route,
            Some(&plan.plan.request),
            None,
        );
        if !annotated {
            match result {
                Err(error) if error.contains("bound Git source") => {}
                Err(error) => return Err(format!("{case}: unexpected release error: {error}")),
                Ok(_) => {
                    return Err(format!(
                        "{case}: a lightweight tag must fail the release source binding"
                    ));
                }
            }
            continue;
        }
        let PromotionRead::Native(projection) = result? else {
            return Err(format!(
                "{case}: a selected release must return a native report"
            ));
        };
        let report = &projection["ordinaryAttachedReport"];
        let findings = report["findings"]
            .as_array()
            .ok_or("missing release findings")?;
        if omit_evidence || nonancestor {
            let expected_codes: &[&str] = if omit_evidence {
                &["missing_evidence", INVALID_FINALIZE]
            } else {
                &[INVALID_FINALIZE]
            };
            for &code in expected_codes {
                if !findings
                    .iter()
                    .any(|finding| finding["workItemId"] == RELEASE_ITEM && finding["code"] == code)
                {
                    return Err(format!("{case}: expected {code}, got {report}"));
                }
            }
            check_report_lifecycle_state(report, RELEASE_ITEM, "closure_missing", case)?;
        } else {
            if !findings.is_empty() {
                return Err(format!(
                    "{case}: verified tagged release produced findings: {report}"
                ));
            }
            let row = find_governance_inventory_item(report, RELEASE_ITEM)?;
            if row["lifecycleState"] != "awaiting_merge_close"
                || row["decisionPath"] != format!(".ai/decisions/{RELEASE_ITEM}.finalize.json")
            {
                return Err(format!(
                    "{case}: expected bound waiting finalization, got {row}"
                ));
            }
        }
    }
    Ok(())
}

fn build_provider_fixture(
    fixtures: &Path,
    workspace: &Path,
    case: &str,
    fixture_name: &str,
) -> Result<PathBuf, String> {
    let repository = workspace.join(case);
    fixture::build_fixture(
        &fixtures.join(format!("{fixture_name}.json")),
        &fixtures.join("parity_layout.json"),
        &repository,
    )?;
    Ok(repository)
}

fn check_provider_fixture_registry(repository: &Path, case: &str) -> Result<(), String> {
    let registry = repository.join("docs/reference/pending-parity-registry.json");
    let metadata = fs::symlink_metadata(&registry)
        .map_err(|error| format!("{case}: inspect pending parity registry: {error}"))?;
    if !metadata.is_file()
        || read_json_value(&registry, "read fixture pending parity registry")?
            != json!({"schemaVersion": 1, "entries": []})
    {
        return Err(format!(
            "{case}: expected an empty regular pending parity registry"
        ));
    }
    Ok(())
}

fn check_provider_report(
    command: &mut Command,
    report_path: &Path,
    case: &str,
    work_item: &str,
    expected_finding: Option<&str>,
) -> Result<Value, String> {
    let output = command
        .output()
        .map_err(|error| format!("launch governance {case}: {error}"))?;
    let (expected_exit, expected_state) = match expected_finding {
        Some(_) => (1, "failed"),
        None => (0, "passed"),
    };
    if output.status.code() != Some(expected_exit) {
        return Err(format!(
            "governance {case} expected exit {expected_exit}, got {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let report = read_governance_report(report_path).map_err(|error| {
        format!(
            "{case}: {error}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })?;
    check_governance_findings(&report, expected_finding, case)?;
    if report["state"] != expected_state {
        return Err(format!(
            "governance {case} expected report state {expected_state}, got {}",
            report["state"]
        ));
    }
    if let Some(code) = expected_finding
        && !report["findings"].as_array().is_some_and(|findings| {
            findings
                .iter()
                .any(|finding| finding["workItemId"] == work_item && finding["code"] == code)
        })
    {
        return Err(format!(
            "governance {case} expected {code} for {work_item}, got {}",
            report["findings"]
        ));
    }
    Ok(report)
}
