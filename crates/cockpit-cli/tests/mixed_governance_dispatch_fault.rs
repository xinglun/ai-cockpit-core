#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

#[path = "../../../tests/support/mixed_fixture_worker_capture.rs"]
mod fixture_worker_capture;
use fixture_worker_capture::{capture_fixture_worker, fixture_worker_diagnostics};

const WI: &str = "WI-MIXED-INTENT";
const WORKER_TEST: &str =
    "governance_controls::mixed_governance_publication::tests::mixed_governance_publication_child";

fn caller() -> Value {
    json!({
        "schemaVersion":1,"actor":"agent:fixture",
        "authoritySource":"conversation:fixture","assurance":"self_declared"
    })
}

fn mcp(cli: &Path, repo: &Path, tool: &str, arguments: Value) -> Value {
    let mut child = Command::new(cli)
        .args(["mcp", "--repo"])
        .arg(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native MCP subprocess");
    let request = json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
        "name":tool,"arguments":arguments
    }});
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["id"], json!(100), "{response}");
    response["result"].clone()
}

fn expect_mcp_success(result: Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    result["structuredContent"].clone()
}

struct Fixture {
    cli: PathBuf,
    repo: tempfile::TempDir,
    summary: PathBuf,
    canonical: PathBuf,
    request: Value,
    original_summary: Vec<u8>,
    original_receipt: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let cli = std::env::var_os("COCKPIT_MIXED_PUBLICATION_TEST_CLI")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(crate::stable_fixture_cli::path()));
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        for args in [
            vec!["init", "-q"],
            vec![
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "fixture",
                "--allow-empty",
            ],
        ] {
            let output = Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        let output = Command::new(&cli)
            .args(["attach", "--repo"])
            .arg(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        expect_mcp_success(mcp(
            &cli,
            root,
            "work_item_start",
            json!({"deliverable":"repository_work",
                "workItemId":WI,"intent":"Exercise native mixed publication","goal":"Resume only exact retained controls",
                "scope":["README.md"],"authority":"authorized","prepare":false,
                "acceptanceCriteria":["S01: synthetic criterion"],"verification":["git diff --check"],
                "taskAuthorization":{
                    "schemaVersion":1,"agentActor":"agent:fixture","authoritySource":"conversation:fixture",
                    "allowedActions":["run_preflight","record_governance_controls"],"closeoutActions":[],
                    "expiresAt":"2099-01-01T00:00:00Z"
                }
            }),
        ));
        let contract = format!(".ai/work-items/active/{WI}.contract.json");
        expect_mcp_success(mcp(&cli, root, "preflight", json!({"contract":contract})));
        let summary = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
        let observed: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
        let mut review = json!({
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":WI,"repositoryId":observed["repositoryId"],"contractDigest":observed["preflightContractDigest"],
            "preflightDecisionDigest":observed["preflightDecisionDigest"],
            "repositorySnapshotDigest":observed["preflightRepositorySnapshotDigest"],
            "recordedAt":"2026-10-27T00:00:00Z","recordedBy":"human:synthetic-mcp-fixture",
            "reason":"first synthetic review bound to the actual preflight"
        });
        expect_mcp_success(mcp(
            &cli,
            root,
            "work_item_controls",
            json!({
                "workItemId":WI,"controls":{"decisionEvidence":review}
            }),
        ));
        let canonical = root.join(format!(".ai/decisions/{WI}.preflight-review.json"));
        let original_receipt = fs::read(&canonical).unwrap();
        let original_summary = fs::read(&summary).unwrap();
        review["reason"] =
            json!("supplemental synthetic review bound to the same observed preflight");
        let request = json!({
            "decisionEvidence":review,
            "acceptanceEvidence":[{"acceptanceId":"S01","evidence":[{
                "type":"plan","path":contract,"locator":"/acceptanceCriteria/0","verification":"unverified"
            }]}]
        });
        Self {
            cli,
            repo,
            summary,
            canonical,
            request,
            original_summary,
            original_receipt,
        }
    }

    fn root(&self) -> &Path {
        self.repo.path()
    }

    fn suffix(&self) -> PathBuf {
        let digest = cockpit_protocol::digest_json(&self.request["decisionEvidence"]).unwrap();
        self.canonical.with_file_name(format!(
            "{WI}.preflight-review.{}.json",
            digest.as_str().strip_prefix("sha256:").unwrap()
        ))
    }

    fn submit_via_mcp(&self, controls: &Value) -> Value {
        mcp(
            &self.cli,
            self.root(),
            "work_item_controls",
            json!({
                "workItemId":WI,"controls":controls,"taskCaller":caller()
            }),
        )
    }

    fn submit_via_cli(&self, controls: &Value) -> Output {
        let input = self.root().join(".git/cli-fixture-controls.json");
        let identity = self.root().join(".git/cli-fixture-caller.json");
        fs::write(&input, serde_json::to_vec(controls).unwrap()).unwrap();
        fs::write(&identity, serde_json::to_vec(&caller()).unwrap()).unwrap();
        Command::new(&self.cli)
            .args(["work-item", "controls", "--repo"])
            .arg(self.root())
            .args(["--id", WI, "--input"])
            .arg(input)
            .arg("--task-caller")
            .arg(identity)
            .output()
            .unwrap()
    }

    fn prepare_worker(&self) {
        let git = self.root().join(".git");
        fs::write(git.join("mixed-governance-fixture"), b"synthetic test only").unwrap();
        fs::write(
            git.join("prepared-synthetic-controls.json"),
            serde_json::to_vec(&self.request).unwrap(),
        )
        .unwrap();
        let runtime = RuntimeContext {
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
            runtime_digest: Digest::sha256_bytes(&fs::read(&self.cli).unwrap()),
        };
        fs::write(
            git.join("mixed-governance-runtime.json"),
            serde_json::to_vec(&runtime).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn mixed_governance_native_cli_and_mcp_refuse_unbound_legacy_receipt_state() {
    let fixture = Fixture::new();
    let published = expect_mcp_success(fixture.submit_via_mcp(&fixture.request));
    assert_eq!(
        published["decisionEvidence"],
        fixture.request["decisionEvidence"]
    );
    let receipt = fs::read(fixture.suffix()).unwrap();
    fs::write(&fixture.summary, &fixture.original_summary).unwrap();
    let mcp = fixture.submit_via_mcp(&fixture.request);
    assert_eq!(mcp["isError"], true, "{mcp}");
    assert!(
        mcp.to_string()
            .contains("mixed_governance_legacy_receipt_unbound"),
        "{mcp}"
    );
    let cli = fixture.submit_via_cli(&fixture.request);
    assert!(!cli.status.success(), "{cli:?}");
    assert!(
        String::from_utf8_lossy(&cli.stderr).contains("mixed_governance_legacy_receipt_unbound"),
        "{cli:?}"
    );
    assert_eq!(fs::read(fixture.suffix()).unwrap(), receipt);
    assert_eq!(
        fs::read(&fixture.canonical).unwrap(),
        fixture.original_receipt
    );
    assert_eq!(
        fs::read(&fixture.summary).unwrap(),
        fixture.original_summary
    );
}

struct Worker(Child);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn stop_test_worker_at(fixture: &Fixture, worker: &Path, phase: &str) {
    let root = fixture.root();
    let marker = root.join(".git/cli-fixture-marker");
    if marker.exists() {
        fs::remove_file(&marker).unwrap();
    }
    let mut command = Command::new(worker);
    command
        .args(["--exact", WORKER_TEST, "--nocapture"])
        .env("COCKPIT_MIXED_PUBLICATION_TEST_ROOT", root)
        .env("COCKPIT_MIXED_PUBLICATION_TEST_CUT", phase)
        .env("COCKPIT_MIXED_PUBLICATION_TEST_MARKER", &marker);
    let (stdout, stderr) = capture_fixture_worker(&mut command, &root.join(".git"));
    let diagnostics = || fixture_worker_diagnostics(&stdout, &stderr);
    let mut child = Worker(command.spawn().expect("start paired fixture worker"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while fs::read_to_string(&marker).ok().as_deref() != Some(phase) {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "worker exited before {phase}: {}",
            diagnostics()
        );
        assert!(
            Instant::now() < deadline,
            "worker did not reach {phase}: {}",
            diagnostics()
        );
        thread::sleep(Duration::from_millis(15));
    }
    child.0.kill().unwrap();
    assert!(
        !child.0.wait().unwrap().success(),
        "worker unexpectedly succeeded after {phase}: {}",
        diagnostics()
    );
    fs::remove_file(marker).unwrap();
}

#[test]
#[ignore = "explicit paired run requires the prebuilt repository unit-test executable"]
fn mixed_governance_native_dispatch_resumes_real_repository_child_cut() {
    let worker = PathBuf::from(
        std::env::var_os("COCKPIT_MIXED_PUBLICATION_TEST_WORKER")
            .expect("provide the exact compiled cockpit-repository lib test executable"),
    );
    for (phase, receipt_published, summary_published, use_cli) in [
        ("before-intent", false, false, true),
        ("intent", false, false, false),
        ("before-receipt", false, false, true),
        ("receipt", true, false, false),
        ("before-summary", true, false, true),
        ("summary", true, true, false),
    ] {
        let fixture = Fixture::new();
        fixture.prepare_worker();
        stop_test_worker_at(&fixture, &worker, phase);
        assert_eq!(fixture.suffix().is_file(), receipt_published, "{phase}");
        assert_eq!(
            fs::read(&fixture.summary).unwrap() != fixture.original_summary,
            summary_published,
            "{phase}"
        );
        if phase == "receipt" {
            let before = fs::read(fixture.suffix()).unwrap();
            stop_test_worker_at(&fixture, &worker, phase);
            assert_eq!(fs::read(fixture.suffix()).unwrap(), before);
        }
        let resolved = if use_cli {
            let output = fixture.submit_via_cli(&fixture.request);
            assert!(output.status.success(), "{phase}: {output:?}");
            serde_json::from_slice::<Value>(&output.stdout).unwrap()
        } else {
            expect_mcp_success(fixture.submit_via_mcp(&fixture.request))
        };
        assert_eq!(
            resolved["decisionEvidence"],
            fixture.request["decisionEvidence"]
        );
        assert_eq!(
            resolved["acceptanceEvidence"],
            fixture.request["acceptanceEvidence"]
        );
        assert_eq!(
            fs::read(&fixture.canonical).unwrap(),
            fixture.original_receipt
        );
        let summary = fs::read(&fixture.summary).unwrap();
        let receipt = fs::read(fixture.suffix()).unwrap();
        let replay = expect_mcp_success(fixture.submit_via_mcp(&fixture.request));
        assert_eq!(replay, resolved, "{phase}");
        assert_eq!(fs::read(&fixture.summary).unwrap(), summary);
        assert_eq!(fs::read(fixture.suffix()).unwrap(), receipt);
    }
}

#[test]
#[ignore = "explicit paired run requires the prebuilt repository unit-test executable"]
fn mixed_governance_native_terminal_receipt_loss_reports_safe_exit_without_writing() {
    let worker = PathBuf::from(
        std::env::var_os("COCKPIT_MIXED_PUBLICATION_TEST_WORKER")
            .expect("provide the exact compiled cockpit-repository lib test executable"),
    );
    let fixture = Fixture::new();
    fixture.prepare_worker();
    stop_test_worker_at(&fixture, &worker, "summary");
    fs::remove_file(fixture.suffix()).unwrap();
    let summary = fs::read(&fixture.summary).unwrap();
    let canonical = fs::read(&fixture.canonical).unwrap();
    let read_intent = || {
        fs::read(fixture.root().join(format!(
            ".ai/locks/.cockpit-transactions/{WI}.mixed-governance-intent.json"
        )))
        .unwrap()
    };
    let intent = read_intent();
    let refusal = fixture.submit_via_mcp(&fixture.request);
    assert_eq!(refusal["isError"], true, "{refusal}");
    let mcp = refusal["content"][0]["text"].as_str().unwrap();
    let refusal = fixture.submit_via_cli(&fixture.request);
    assert!(!refusal.status.success(), "{refusal:?}");
    let cli = String::from_utf8(refusal.stderr).unwrap();
    for diagnostic in [mcp, &cli] {
        assert!(
            diagnostic.contains("mixed_governance_terminal_receipt_missing"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains(WI)
                && diagnostic.contains("restore")
                && diagnostic.contains("retire"),
            "{diagnostic}"
        );
        assert!(!diagnostic.contains(".preflight-review."), "{diagnostic}");
        assert!(
            !diagnostic.contains(fixture.root().to_str().unwrap()),
            "{diagnostic}"
        );
        assert!(
            !diagnostic.contains(fixture.root().canonicalize().unwrap().to_str().unwrap()),
            "{diagnostic}"
        );
    }
    assert_eq!(fs::read(&fixture.summary).unwrap(), summary);
    assert_eq!(fs::read(&fixture.canonical).unwrap(), canonical);
    assert_eq!(read_intent(), intent);
    assert!(!fixture.suffix().exists());
}
