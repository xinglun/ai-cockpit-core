use super::*;
use serde_json::json;
use std::{
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
#[path = "../../../tests/support/mixed_fixture_worker_capture.rs"]
mod fixture_worker_capture;
use fixture_worker_capture::{capture_fixture_worker, fixture_worker_diagnostics};

const WI: &str = "WI-MIXED-INTENT";

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic mixed publication runtime"),
    }
}

fn caller() -> TaskAuthorizationCaller {
    serde_json::from_value(json!({
        "schemaVersion":1,"actor":"agent:fixture",
        "authoritySource":"conversation:fixture","assurance":"self_declared"
    }))
    .unwrap()
}

fn contract_path(root: &Path) -> std::path::PathBuf {
    root.join(format!(".ai/work-items/active/{WI}.contract.json"))
}

fn summary_path(root: &Path) -> std::path::PathBuf {
    root.join(format!(".ai/work-items/active/{WI}.summary.json"))
}

fn controls(root: &Path) -> Value {
    let path = root.join(".git/prepared-synthetic-controls.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn call(root: &Path, value: &Value) -> Result<Value, ObserverError> {
    record_work_item_governance_controls_with_caller(root, WI, value, &runtime(), Some(&caller()))
}

fn fixture() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "baseline",
        ],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    crate::attach(root).unwrap();
    crate::start_work_item_with_options(
        root,
        WI,
        "Synthetic mixed control recovery",
        "Commit only an exact interrupted projection",
        &["README.md".into()],
        &crate::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["S01: synthetic scenario".into()],
            task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: "agent:fixture".into(),
                authority_source: "conversation:fixture".into(),
                allowed_actions: vec!["record_governance_controls".into()],
                closeout_actions: Vec::new(),
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let path = contract_path(root);
    crate::preflight_work_item_with_runtime_report(root, &path, &runtime()).unwrap();
    let summary: Value = serde_json::from_slice(&fs::read(summary_path(root)).unwrap()).unwrap();
    let mut review = json!({
        "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
        "workItemId":WI,"repositoryId":crate::repository_id(root),
        "contractDigest":summary["preflightContractDigest"],"preflightDecisionDigest":summary["preflightDecisionDigest"],
        "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
        "recordedAt":"2026-10-27T00:00:00Z","recordedBy":"human:synthetic-fixture","reason":"original synthetic owner review"
    });
    call(root, &json!({"decisionEvidence":review})).expect("canonical owner review");
    review["reason"] = json!("second synthetic decision goes to a suffix");
    let request = json!({
        "decisionEvidence":review, "acceptanceEvidence":[{
            "acceptanceId":"S01","evidence":[{
                "type":"plan","path":format!(".ai/work-items/active/{WI}.contract.json"),
                "locator":"/acceptanceCriteria/0","verification":"unverified"
            }]
        }]
    });
    fs::write(
        root.join(".git/prepared-synthetic-controls.json"),
        serde_json::to_vec(&request).unwrap(),
    )
    .unwrap();
    fs::write(
        root.join(".git/mixed-governance-fixture"),
        b"synthetic test only",
    )
    .unwrap();
    temp
}

fn suffix_path(root: &Path, request: &Value) -> std::path::PathBuf {
    let digest = cockpit_protocol::digest_json(&request["decisionEvidence"]).unwrap();
    root.join(".ai/decisions").join(format!(
        "{WI}.preflight-review.{}.json",
        digest.as_str().strip_prefix("sha256:").unwrap()
    ))
}

pub(super) fn cut_at(phase: &str) {
    let Ok(requested) = std::env::var("COCKPIT_MIXED_PUBLICATION_TEST_CUT") else {
        return;
    };
    eprintln!("mixed publication worker: reached {phase} (requested {requested})");
    if requested == phase {
        let marker_path = std::env::var_os("COCKPIT_MIXED_PUBLICATION_TEST_MARKER").unwrap();
        fs::write(marker_path, phase).unwrap();
        loop {
            thread::sleep(Duration::from_secs(1));
        }
    }
}

#[test]
fn mixed_governance_publication_child() {
    let Some(root) = std::env::var_os("COCKPIT_MIXED_PUBLICATION_TEST_ROOT") else {
        return;
    };
    let root = Path::new(&root);
    eprintln!("mixed publication worker: entered fixture");
    assert_eq!(
        fs::read(root.join(".git/mixed-governance-fixture")).unwrap(),
        b"synthetic test only"
    );
    let bound_runtime: RuntimeContext =
        match fs::read(root.join(".git/mixed-governance-runtime.json")) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).expect("test-only compiled Runtime identity")
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => runtime(),
            Err(error) => panic!("read test-only Runtime binding: {error}"),
        };
    eprintln!("mixed publication worker: invoking governance controls");
    record_work_item_governance_controls_with_caller(
        root,
        WI,
        &controls(root),
        &bound_runtime,
        Some(&caller()),
    )
    .unwrap();
    panic!("child did not stop at its publication cut");
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn cut_marker_ready(marker: &Path, phase: &str) -> std::io::Result<bool> {
    match fs::read(marker) {
        Ok(bytes) if bytes == phase.as_bytes() => Ok(true),
        Ok(bytes) if phase.as_bytes().starts_with(&bytes) => Ok(false),
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "worker marker does not match the requested cut",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[test]
fn mixed_governance_cut_requires_the_expected_marker_contents() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("cut-marker");
    assert!(!cut_marker_ready(&marker, "summary").unwrap());
    fs::write(&marker, b"").unwrap();
    assert!(!cut_marker_ready(&marker, "summary").unwrap());
    fs::write(&marker, b"summ").unwrap();
    assert!(!cut_marker_ready(&marker, "summary").unwrap());
    fs::write(&marker, b"receipt").unwrap();
    assert!(cut_marker_ready(&marker, "summary").is_err());
    fs::write(&marker, b"summary").unwrap();
    assert!(cut_marker_ready(&marker, "summary").unwrap());
}

fn interrupt(root: &Path, phase: &str) {
    let marker = root.join(".git/prepared-cut-marker");
    if marker.exists() {
        fs::remove_file(&marker).unwrap();
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "governance_controls::mixed_governance_publication::tests::mixed_governance_publication_child",
            "--nocapture",
        ])
        .env("COCKPIT_MIXED_PUBLICATION_TEST_ROOT", root)
        .env("COCKPIT_MIXED_PUBLICATION_TEST_CUT", phase)
        .env("COCKPIT_MIXED_PUBLICATION_TEST_MARKER", &marker);
    let (stdout, stderr) = capture_fixture_worker(&mut command, &root.join(".git"));
    let diagnostics = || fixture_worker_diagnostics(&stdout, &stderr);
    let mut child = Running(
        command
            .spawn()
            .expect("start mixed-publication fixture worker"),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !cut_marker_ready(&marker, phase)
        .unwrap_or_else(|error| panic!("read cut at {phase}: {error}; {}", diagnostics()))
    {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "child exited before {phase}: {}",
            diagnostics()
        );
        assert!(
            Instant::now() < deadline,
            "missing cut at {phase}: {}",
            diagnostics()
        );
        thread::sleep(Duration::from_millis(15));
    }
    child.0.kill().unwrap();
    assert!(
        !child.0.wait().unwrap().success(),
        "child unexpectedly succeeded after {phase}: {}",
        diagnostics()
    );
    fs::remove_file(marker).unwrap();
}

#[test]
fn mixed_governance_exact_request_resumes_at_each_real_process_cut() {
    for phase in [
        "before-intent",
        "intent",
        "before-receipt",
        "receipt",
        "before-summary",
        "summary",
    ] {
        let repo = fixture();
        let root = repo.path();
        let request = controls(root);
        let before = fs::read(summary_path(root)).unwrap();
        interrupt(root, phase);
        let suffix = suffix_path(root, &request);
        assert_eq!(
            suffix.exists(),
            matches!(phase, "receipt" | "before-summary" | "summary")
        );
        assert_eq!(
            fs::read(summary_path(root)).unwrap() == before,
            phase != "summary"
        );

        if phase != "before-intent" {
            let mut differing = request.clone();
            differing["acceptanceEvidence"][0]["evidence"][0]["locator"] =
                json!("/acceptanceCriteria");
            let preserved = fs::read(summary_path(root)).unwrap();
            let wrong = call(root, &differing).unwrap_err();
            assert!(
                wrong
                    .to_string()
                    .contains("mixed_governance_intent_binding_changed"),
                "{wrong}"
            );
            assert_eq!(fs::read(summary_path(root)).unwrap(), preserved);
        }
        if phase == "receipt" {
            interrupt(root, "receipt");
        }
        let written = call(root, &request).expect("only the interrupted exact request resumes");
        assert_eq!(written["decisionEvidence"], request["decisionEvidence"]);
        assert_eq!(written["acceptanceEvidence"], request["acceptanceEvidence"]);
        let after = fs::read(summary_path(root)).unwrap();
        let receipt = fs::read(&suffix).unwrap();
        let replay = call(root, &request).expect("replay of terminal state is read-only");
        assert_eq!(replay, written);
        assert_eq!(fs::read(summary_path(root)).unwrap(), after);
        assert_eq!(fs::read(suffix).unwrap(), receipt);
    }
}

#[test]
fn mixed_governance_revoked_caller_cannot_resume_receipt_only_state() {
    let repo = fixture();
    let root = repo.path();
    let request = controls(root);
    interrupt(root, "receipt");
    let before = fs::read(summary_path(root)).unwrap();
    let suffix = suffix_path(root, &request);
    let receipt = fs::read(&suffix).unwrap();
    let snapshot = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime()).unwrap();
    let grant = snapshot.task_authorization.unwrap().grant_id.unwrap();
    call(
        root,
        &json!({"taskAuthorizationTermination":{
            "schemaVersion":1, "grantId":grant,"caller":caller(),"decision":"withdrawn",
            "reason":"synthetic exact withdrawal while publication is interrupted"
        }}),
    )
    .unwrap();
    let denied = call(root, &request).unwrap_err();
    assert!(denied.to_string().contains("withdrawn"), "{denied}");
    assert_eq!(fs::read(summary_path(root)).unwrap(), before);
    assert_eq!(fs::read(suffix).unwrap(), receipt);
}

#[test]
fn mixed_governance_no_intent_cannot_claim_legacy_receipt_or_foreign_prefix() {
    for legacy in [false, true] {
        let repo = fixture();
        let root = repo.path();
        let request = controls(root);
        interrupt(root, "receipt");
        let before = fs::read(summary_path(root)).unwrap();
        let suffix = suffix_path(root, &request);
        let receipt = if legacy {
            let lock = crate::acquire_lifecycle_lock(&fs::canonicalize(root).unwrap(), WI).unwrap();
            let area = area(&lock, WI, false).unwrap().unwrap();
            area.clear_exact(&area.read().unwrap().unwrap()).unwrap();
            fs::read(&suffix).unwrap()
        } else {
            let foreign = b"{\"fixture\":\"wrong receipt bytes\"}";
            fs::write(&suffix, foreign).unwrap();
            foreign.to_vec()
        };
        let denied = call(root, &request).unwrap_err();
        let expected = if legacy {
            "mixed_governance_legacy_receipt_unbound"
        } else {
            "mixed_governance_publication_prefix_unknown"
        };
        assert!(denied.to_string().contains(expected), "{denied}");
        assert_eq!(fs::read(summary_path(root)).unwrap(), before);
        assert_eq!(fs::read(suffix).unwrap(), receipt);
    }
}

#[test]
fn mixed_governance_pending_work_item_does_not_block_unrelated_controls_or_retirement() {
    let repo = fixture();
    let root = repo.path();
    interrupt(root, "receipt");
    let request = controls(root);
    let suffix_path = suffix_path(root, &request);
    let receipt = fs::read(&suffix_path).unwrap();
    let prior = fs::read(summary_path(root)).unwrap();
    let ids = "WI-MIXED-CONTROLS-INDEPENDENT";
    crate::start_work_item_with_options(
        root,
        ids,
        "Synthetic independent work",
        "Verify lifecycle isolation",
        &["independent.txt".into()],
        &crate::WorkItemStartOptions {
            authority: "missing".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let projected = record_work_item_governance_controls_with_runtime(
        root,
        ids,
        &json!({"intentAlignment":{"state":"unknown","reason":"independent synthetic work"}}),
        &runtime(),
    )
    .expect("independent control publication must not be blocked");
    assert_eq!(projected["intentAlignment"]["state"], "unknown");
    assert_eq!(fs::read(summary_path(root)).unwrap(), prior);
    let retirement: cockpit_protocol::ActiveWorkItemRetirementRequest = serde_json::from_value(json!({
        "schemaVersion":1, "decisionId":"work-item-retirement", "disposition":"integrated",
        "actor":"human:fixture-owner", "authoritySource":"synthetic scoped retirement authorization",
        "reason":"synthetic retirement preserves the pending artifacts"
    })).unwrap();
    crate::retire_active_work_item_with_runtime(root, WI, &retirement, &runtime())
        .expect("independently authorized retirement remains an exit");
    assert!(!summary_path(root).exists());
    assert_eq!(
        fs::read(root.join(format!(".ai/work-items/archive/{WI}.summary.json"))).unwrap(),
        prior
    );
    assert_eq!(fs::read(suffix_path).unwrap(), receipt);
}

#[test]
fn mixed_governance_receipt_loss_restores_only_the_exact_incomplete_prefix() {
    for phase in ["receipt", "summary"] {
        let repo = fixture();
        let root = repo.path();
        let request = controls(root);
        interrupt(root, phase);
        let before = fs::read(summary_path(root)).unwrap();
        let suffix = suffix_path(root, &request);
        let receipt = fs::read(&suffix).unwrap();
        fs::remove_file(&suffix).unwrap();
        if phase == "receipt" {
            call(root, &request).expect("only the exact incomplete prefix can restore its receipt");
            assert_eq!(fs::read(suffix).unwrap(), receipt);
            assert_ne!(fs::read(summary_path(root)).unwrap(), before);
        } else {
            let denied = call(root, &request).unwrap_err();
            assert_eq!(fs::read(summary_path(root)).unwrap(), before);
            assert!(!suffix.exists());
            assert!(
                denied
                    .to_string()
                    .contains("mixed_governance_terminal_receipt_missing"),
                "{denied}"
            );
        }
    }
}
