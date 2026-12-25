use super::*;
use serde_json::json;
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

const ID: &str = "WI-MATERIAL-INTERRUPTED";
const CUT: &str = "COCKPIT_TEST_MATERIAL_REVIEW_CUT";
const CUT_CODE: i32 = 78;

thread_local! {
    static REPLACEMENT_INTENT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

const UNRELATED_INTENT: &[u8] = b"unrelated same-name journal intent";

pub(super) fn replace_intent_after_summary() {
    REPLACEMENT_INTENT.with(|replacement| {
        if let Some(path) = replacement.borrow_mut().take() {
            let replacement = path.with_extension("replacement");
            fs::write(&replacement, UNRELATED_INTENT).unwrap();
            fs::rename(replacement, path).unwrap();
        }
    });
}

pub(super) fn cut_at(stage: &str) {
    if std::env::var(CUT).as_deref() == Ok(stage) {
        std::process::exit(CUT_CODE);
    }
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "isolated-material-review-recovery".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"isolated material review recovery Runtime"),
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

struct Fixture {
    _temporary: tempfile::TempDir,
    root: PathBuf,
    summary: PathBuf,
    input: MaterialInspectionReviewDecisionInput,
    sidecar: PathBuf,
    intent: PathBuf,
}

fn fixture() -> Fixture {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("src/reviewed.rs"),
        "fn material() -> String { String::new() }\n",
    )
    .unwrap();
    git(&root, &["add", "src"]);
    git(&root, &["commit", "-qm", "base"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    crate::attach(&root).unwrap();
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(".ai/project.json")).unwrap()).unwrap();
    fs::write(
        root.join("src/reviewed.rs"),
        "fn material() -> String { let mut label = String::from(\"token\"); label.push_str(\"ization\"); label }\n",
    ).unwrap();
    git(&root, &["add", "src"]);
    git(&root, &["commit", "-qm", "candidate"]);
    let contract = json!({
        "protocolVersion": 1,
        "repositoryId": repository_id(&root).to_string(),
        "workItemId": ID,
        "intent": "review exact committed syntax", "goal": "preserve and resume exact material review",
        "scope": ["src/**"], "outOfScope": [], "risk": "high", "authority": "authorized",
        "acceptanceCriteria": ["preserve candidate review data"], "requiredEvidenceClasses": [],
        "baseRevision": base, "projectProfileDigest": project["profileDigest"],
        "repositorySnapshotDigest": Digest::sha256_bytes(b"fixture snapshot"),
        "requiredRuntimeCapabilities": [MATERIAL_INSPECTION_REVIEW_CAPABILITY],
        "governanceProfile": {"materialInspectionReview": {
            "schemaVersion": 1, "permittedUnknown": "repository_material_inspection_unavailable",
            "permittedCause": "readable_committed_rust_syntax_unknown", "assurance": "self_declared",
            "reviewerActor": "agent:fixture", "authoritySource": "isolated-test-review",
            "acceptResidualRisk": true
        }}
    });
    let active = root.join(".ai/work-items/active");
    fs::create_dir_all(&active).unwrap();
    let contract_path = active.join(format!("{ID}.contract.json"));
    let summary = active.join(format!("{ID}.summary.json"));
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    fs::write(
        &summary,
        serde_json::to_vec_pretty(&json!({
            "workItemId": ID, "state": "implementation_active",
            "checkpointCount": 0, "createdAt": "2026-10-07T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let request = plan_work_item_material_review(&root, ID).unwrap();
    crate::preflight_work_item_with_runtime(&root, &contract_path, &runtime()).unwrap();
    let entry = request
        .entries
        .iter()
        .find(|entry| entry.path == "src/reviewed.rs")
        .unwrap();
    assert!(entry.reviewable);
    let input = serde_json::from_value(json!({
        "schemaVersion": 1, "decision": "accept_permitted_unknowns",
        "requestDigest": request.request_digest, "reviewerActor": "agent:fixture",
        "authoritySource": "isolated-test-review", "assurance": "self_declared",
        "evidenceRefs": [{"path": "src/reviewed.rs", "digest": entry.after_blob_digest}],
        "rationale": "Review exact syntax in this isolated test.",
        "residualRisk": "Machine syntax inspection remains incomplete."
    }))
    .unwrap();
    let hex = request
        .request_digest
        .as_str()
        .strip_prefix("sha256:")
        .unwrap();
    let sidecar = root.join(format!(
        ".ai/evidence/material-inspection-review/{ID}/{hex}.json"
    ));
    let intent = root.join(format!(
        ".ai/locks/.cockpit-transactions/{ID}.{hex}.material-review-intent.json"
    ));
    Fixture {
        _temporary: temporary,
        root,
        summary,
        input,
        sidecar,
        intent,
    }
}

fn hard_cut(fixture: &Fixture, stage: &str) {
    let data = serde_json::to_string(&fixture.input).unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "material_review::material_review_record_recovery_tests::material_review_recovery_cut_child"])
        .env(CUT, stage)
        .env("COCKPIT_TEST_MATERIAL_REVIEW_ROOT", &fixture.root)
        .env("COCKPIT_TEST_MATERIAL_REVIEW_INPUT", data)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(CUT_CODE), "{result:?}");
}

#[test]
fn material_review_recovery_cut_child() {
    let Some(root) = std::env::var_os("COCKPIT_TEST_MATERIAL_REVIEW_ROOT") else {
        return;
    };
    let input = serde_json::from_str(&std::env::var("COCKPIT_TEST_MATERIAL_REVIEW_INPUT").unwrap())
        .unwrap();
    let result = record_work_item_material_review(Path::new(&root), ID, &input, &runtime());
    panic!("expected process termination at publication boundary: {result:?}");
}

#[test]
fn material_review_resumes_exact_intent_after_a_real_process_cut() {
    for stage in ["intent", "sidecar"] {
        let fixture = fixture();
        let summary_before = fs::read(&fixture.summary).unwrap();
        hard_cut(&fixture, stage);
        assert_eq!(fs::read(&fixture.summary).unwrap(), summary_before);
        let intent_before = fs::read(&fixture.intent).unwrap();
        let intent: serde_json::Value = serde_json::from_slice(&intent_before).unwrap();
        let sidecar_before = fs::read(&fixture.sidecar).ok();
        assert_eq!(sidecar_before.is_some(), stage == "sidecar");

        let mut wrong = fixture.input.clone();
        wrong.rationale.push_str(" Different decision.");
        let rejected =
            record_work_item_material_review(&fixture.root, ID, &wrong, &runtime()).unwrap_err();
        assert!(
            rejected
                .to_string()
                .contains("material_review_intent_binding_changed"),
            "{rejected:?}"
        );
        assert_eq!(fs::read(&fixture.summary).unwrap(), summary_before);
        assert_eq!(fs::read(&fixture.intent).unwrap(), intent_before);
        assert_eq!(fs::read(&fixture.sidecar).ok(), sidecar_before);

        let mut changed_summary = summary_before.clone();
        changed_summary.push(b'\n');
        fs::write(&fixture.summary, &changed_summary).unwrap();
        let rejected =
            record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime())
                .unwrap_err();
        assert!(
            rejected
                .to_string()
                .contains("material_review_intent_binding_changed"),
            "{rejected:?}"
        );
        assert_eq!(fs::read(&fixture.summary).unwrap(), changed_summary);
        assert_eq!(fs::read(&fixture.intent).unwrap(), intent_before);
        assert_eq!(fs::read(&fixture.sidecar).ok(), sidecar_before);
        fs::write(&fixture.summary, &summary_before).unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while intent["recordedAt"] == super::super::now() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        let receipt =
            record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime())
                .unwrap();
        assert_eq!(intent["recordedAt"], receipt.recorded_at);
        let stored = fs::read(&fixture.sidecar).unwrap();
        if let Some(before) = sidecar_before {
            assert_eq!(stored, before);
        }
        let published = fs::read(&fixture.summary).unwrap();
        let summary: serde_json::Value = serde_json::from_slice(&published).unwrap();
        assert_eq!(
            summary["materialReviewReceipt"]["digest"],
            Digest::sha256_bytes(&stored).to_string()
        );
        assert_eq!(
            summary["materialReviewReceipt"]["receiptDigest"],
            receipt.receipt_digest.to_string()
        );
        assert!(!fixture.intent.exists());
        assert!(
            record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime())
                .is_err()
        );
        assert_eq!(fs::read(&fixture.summary).unwrap(), published);
        assert_eq!(fs::read(&fixture.sidecar).unwrap(), stored);
    }
}

#[test]
fn material_review_cuts_preserve_an_unjournaled_sidecar_and_a_committed_receipt() {
    for stage in ["sidecar", "summary"] {
        let fixture = fixture();
        hard_cut(&fixture, stage);
        if stage == "sidecar" {
            fs::remove_file(&fixture.intent).expect("model legacy cut without private intent");
        } else {
            let mut legacy: serde_json::Value =
                serde_json::from_slice(&fs::read(&fixture.intent).unwrap()).unwrap();
            legacy
                .as_object_mut()
                .unwrap()
                .remove("terminalBindingDigest")
                .expect("new intent has witnessed terminal binding");
            fs::write(&fixture.intent, serde_json::to_vec(&legacy).unwrap()).unwrap();
        }
        let summary = fs::read(&fixture.summary).unwrap();
        let sidecar = fs::read(&fixture.sidecar).unwrap();
        let intent = fs::read(&fixture.intent).ok();
        let error = record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime())
            .unwrap_err();
        if stage == "sidecar" {
            assert!(
                error
                    .to_string()
                    .contains("material_review_orphaned_sidecar"),
                "{error:?}"
            );
        }
        assert_eq!(fs::read(&fixture.summary).unwrap(), summary);
        assert_eq!(fs::read(&fixture.sidecar).unwrap(), sidecar);
        assert_eq!(fs::read(&fixture.intent).ok(), intent);
    }
}

#[test]
fn material_review_exact_terminal_retry_clears_only_its_bound_intent() {
    let fixture = fixture();
    hard_cut(&fixture, "summary");
    let committed_summary = fs::read(&fixture.summary).unwrap();
    let committed_sidecar = fs::read(&fixture.sidecar).unwrap();
    let own_intent = fs::read(&fixture.intent).unwrap();
    let unrelated = fixture
        .intent
        .with_file_name("WI-UNRELATED.material-review-intent.json");
    fs::write(&unrelated, b"unrelated private intent").unwrap();

    let mut wrong = fixture.input.clone();
    wrong.rationale.push_str(" Different decision.");
    assert!(record_work_item_material_review(&fixture.root, ID, &wrong, &runtime()).is_err());
    assert_eq!(fs::read(&fixture.intent).unwrap(), own_intent);
    assert_eq!(fs::read(&fixture.summary).unwrap(), committed_summary);
    assert_eq!(fs::read(&fixture.sidecar).unwrap(), committed_sidecar);

    let mut changed = committed_summary.clone();
    changed.push(b'\n');
    fs::write(&fixture.summary, &changed).unwrap();
    assert!(
        record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime()).is_err()
    );
    assert_eq!(fs::read(&fixture.intent).unwrap(), own_intent);
    assert_eq!(fs::read(&fixture.summary).unwrap(), changed);
    assert_eq!(fs::read(&fixture.sidecar).unwrap(), committed_sidecar);
    fs::write(&fixture.summary, &committed_summary).unwrap();

    for _ in 0..2 {
        let refusal =
            record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime())
                .expect_err("committed review must never be replayed");
        assert!(
            refusal
                .to_string()
                .contains("current action admission rejected")
                || refusal.to_string().contains("replay is rejected"),
            "{refusal}"
        );
        assert!(!fixture.intent.exists(), "{refusal}");
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated private intent");
        assert_eq!(fs::read(&fixture.summary).unwrap(), committed_summary);
        assert_eq!(fs::read(&fixture.sidecar).unwrap(), committed_sidecar);
    }
}

#[test]
fn material_review_committed_summary_preserves_replaced_same_name_intent() {
    let fixture = fixture();
    REPLACEMENT_INTENT.with(|replacement| {
        *replacement.borrow_mut() = Some(fixture.intent.clone());
    });
    let receipt =
        record_work_item_material_review(&fixture.root, ID, &fixture.input, &runtime()).unwrap();
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&fixture.summary).unwrap()).unwrap();
    assert_eq!(
        summary["materialReviewReceipt"]["receiptDigest"],
        receipt.receipt_digest.to_string()
    );
    assert_eq!(
        summary["materialReviewReceipt"]["digest"],
        Digest::sha256_bytes(&fs::read(&fixture.sidecar).unwrap()).to_string()
    );
    assert_eq!(
        fs::read(&fixture.intent).ok().as_deref(),
        Some(UNRELATED_INTENT)
    );
}
