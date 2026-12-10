use super::*;
use serde_json::json;
use std::process::Command;

const WORK_ITEM_ID: &str = "WI-SAME-GREEN-MATERIAL-GATE";

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("run fixture Git command");
    assert!(
        output.status.success(),
        "Git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("fixture Git output is UTF-8")
        .trim()
        .to_owned()
}

fn commit(root: &Path, message: &str) {
    git(
        root,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            message,
        ],
    );
}

fn fixture() -> (tempfile::TempDir, Contract, PathBuf, PathBuf, PathBuf) {
    let directory = tempfile::tempdir().expect("isolated repository");
    let fixture_root = directory.path().join("..").join(
        directory
            .path()
            .file_name()
            .expect("fixture directory name"),
    );
    let root = fs::canonicalize(fixture_root).expect("canonical fixture root");
    git(&root, &["init", "-q"]);
    git(&root, &["config", "core.autocrlf", "false"]);
    fs::create_dir(root.join("src")).expect("source directory");

    let padding = "// bounded comparison padding\n".repeat(12_000);
    fs::write(
        root.join("src/clean.rs"),
        format!("{padding}fn material() {{ let count = 1; }}\n"),
    )
    .expect("baseline source");
    git(&root, &["add", "."]);
    commit(&root, "base");
    let base = git(&root, &["rev-parse", "HEAD"]);
    attach(&root).expect("attach isolated repository");
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(".ai/project.json")).unwrap()).unwrap();

    fs::write(
        root.join("src/clean.rs"),
        format!("{padding}fn material() {{ let token_count = 2; }}\n"),
    )
    .expect("candidate clean source");
    fs::write(
            root.join("src/reviewed.rs"),
            "fn material() -> String { let mut label = String::from(\"token\"); label.push_str(\"ization\"); label }\n",
        )
        .expect("candidate reviewable source");
    git(&root, &["add", "src"]);
    commit(&root, "candidate");

    let contract: Contract = serde_json::from_value(json!({
        "protocolVersion": 1,
        "repositoryId": repository_id(&root).to_string(),
        "workItemId": WORK_ITEM_ID,
        "intent": "review exact committed syntax",
        "goal": "require current material evidence despite unchanged green Summary fields",
        "scope": ["src/**"],
        "outOfScope": [],
        "risk": "high",
        "authority": "authorized",
        "acceptanceCriteria": ["reject stale, missing, and tampered material receipts"],
        "requiredEvidenceClasses": [],
        "baseRevision": base,
        "projectProfileDigest": project["profileDigest"],
        "repositorySnapshotDigest": Digest::sha256_bytes(b"same-green fixture snapshot"),
        "requiredRuntimeCapabilities": [cockpit_protocol::MATERIAL_INSPECTION_REVIEW_CAPABILITY],
        "governanceProfile": {"materialInspectionReview": {
            "schemaVersion": 1,
            "permittedUnknown": "repository_material_inspection_unavailable",
            "permittedCause": "readable_committed_rust_syntax_unknown",
            "assurance": "self_declared",
            "reviewerActor": "agent:fixture",
            "authoritySource": "isolated-same-green-test",
            "acceptResidualRisk": true
        }}
    }))
    .expect("fixture Contract");

    let active = root.join(".ai/work-items/active");
    fs::create_dir_all(&active).expect("active Work Item directory");
    let contract_path = active.join(format!("{WORK_ITEM_ID}.contract.json"));
    let summary_path = active.join(format!("{WORK_ITEM_ID}.summary.json"));
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .expect("write fixture Contract");
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&json!({
            "workItemId": WORK_ITEM_ID,
            "state": "implementation_active",
            "checkpointCount": 0,
            "createdAt": "2026-10-07T00:00:00Z"
        }))
        .unwrap(),
    )
    .expect("write fixture Summary");
    let runtime = RuntimeContext {
        runtime_version: "isolated-same-green-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"isolated same-green test Runtime"),
    };
    let request = plan_work_item_material_review(&root, WORK_ITEM_ID)
        .expect("plan material review through production API");
    let reviewed = request
        .entries
        .iter()
        .find(|entry| entry.path == "src/reviewed.rs")
        .expect("reviewed source entry");
    assert!(reviewed.reviewable, "expected a real reviewable unknown");
    let preflight = preflight_work_item_with_runtime_report(&root, &contract_path, &runtime)
        .expect("preflight fixture through production API");
    assert!(matches!(preflight.decision.state, DecisionState::Yellow));
    assert!(
        preflight
            .decision
            .unknowns
            .iter()
            .any(|unknown| unknown == "scenario_coverage_required_for_high_risk"),
        "the isolated high-risk fixture intentionally does not claim full Work Item readiness"
    );
    let input = serde_json::from_value(json!({
        "schemaVersion": 1,
        "decision": "accept_permitted_unknowns",
        "requestDigest": request.request_digest,
        "reviewerActor": "agent:fixture",
        "authoritySource": "isolated-same-green-test",
        "assurance": "self_declared",
        "evidenceRefs": [{
            "path": "src/reviewed.rs",
            "digest": reviewed.after_blob_digest
        }],
        "rationale": "Review exact committed syntax in this isolated fixture.",
        "residualRisk": "Machine syntax inspection remains incomplete."
    }))
    .expect("typed review decision");
    record_work_item_material_review(&root, WORK_ITEM_ID, &input, &runtime)
        .expect("record real material receipt through production API");
    let summary: serde_json::Value = serde_json::from_slice(&fs::read(&summary_path).unwrap())
        .expect("read Summary after current receipt");
    assert!(summary["materialReviewReceipt"].is_object());
    (directory, contract, contract_path, summary_path, root)
}

fn green_cache_fields(summary_path: &Path) -> serde_json::Value {
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(summary_path).unwrap()).unwrap();
    json!({
        "preflightState": summary["preflightState"],
        "preflightDecisionDigest": summary["preflightDecisionDigest"],
        "preflightAt": summary["preflightAt"]
    })
}

fn set_synthetic_cached_green(summary_path: &Path) -> serde_json::Value {
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(summary_path).unwrap()).unwrap();
    summary["preflightState"] = "green".into();
    summary["preflightDecisionDigest"] =
        Digest::sha256_bytes(b"synthetic cached green preflight fixture")
            .to_string()
            .into();
    summary["preflightAt"] = "2026-11-12T00:00:00Z".into();
    fs::write(summary_path, serde_json::to_vec_pretty(&summary).unwrap())
        .expect("write synthetic cached-green Summary input");
    let fields = green_cache_fields(summary_path);
    assert_eq!(fields["preflightState"], "green");
    fields
}

fn assert_same_green_summary(summary_path: &Path, expected: &serde_json::Value) {
    let fields = green_cache_fields(summary_path);
    assert_eq!(
        &fields, expected,
        "cached-green Summary fields must be unchanged"
    );
    assert_eq!(fields["preflightState"], "green");
}

#[test]
fn same_green_summary_does_not_bypass_current_material_review_gate() {
    let (_directory, contract, _contract_path, summary_path, root) = fixture();
    let green_fields = set_synthetic_cached_green(&summary_path);

    let accepted =
        material_review::require_material_review_gate(&root, &contract, &summary_path, "archive")
            .expect("valid current receipt must pass the material gate");
    assert!(accepted.review_receipt_digest.is_some());
    assert!(accepted.effective_unknowns.is_empty());
    assert_same_green_summary(&summary_path, &green_fields);

    let summary_bytes = fs::read(&summary_path).expect("read Summary");
    let mut summary: serde_json::Value = serde_json::from_slice(&summary_bytes).unwrap();
    summary
        .as_object_mut()
        .unwrap()
        .remove("materialReviewReceipt");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap())
        .expect("remove receipt pointer");
    let missing =
        material_review::require_material_review_gate(&root, &contract, &summary_path, "archive")
            .expect_err("missing receipt must not pass on unchanged green preflight");
    assert!(
        missing
            .to_string()
            .contains("repository_material_inspection_unavailable")
    );
    assert_same_green_summary(&summary_path, &green_fields);
    fs::write(&summary_path, summary_bytes).expect("restore Summary");

    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    let receipt_relative = summary["materialReviewReceipt"]["path"]
        .as_str()
        .expect("receipt path");
    let receipt_path = root.join(receipt_relative);
    let receipt_bytes = fs::read(&receipt_path).expect("real receipt sidecar");
    let mut receipt: serde_json::Value = serde_json::from_slice(&receipt_bytes).unwrap();
    receipt["rationale"] = "tampered receipt".into();
    fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap())
        .expect("tamper receipt sidecar");
    let tampered =
        material_review::require_material_review_gate(&root, &contract, &summary_path, "archive")
            .expect_err("tampered receipt must not pass on unchanged green preflight");
    assert!(
        tampered
            .to_string()
            .contains("material_review_receipt_invalid")
    );
    assert_same_green_summary(&summary_path, &green_fields);
    fs::write(&receipt_path, receipt_bytes).expect("restore receipt sidecar");

    fs::write(
            root.join("src/reviewed.rs"),
            "fn material() -> String { let mut label = String::from(\"tokens\"); label.push_str(\"ization\"); label }\n",
        )
        .expect("change reviewed source");
    git(&root, &["add", "src/reviewed.rs"]);
    commit(&root, "change reviewed source after receipt");
    let changed_source =
        material_review::require_material_review_gate(&root, &contract, &summary_path, "archive")
            .expect_err("receipt for old source must not pass on unchanged green preflight");
    assert!(
        changed_source
            .to_string()
            .contains("material_review_receipt_stale")
    );
    assert_same_green_summary(&summary_path, &green_fields);
}
