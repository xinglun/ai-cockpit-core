use std::{fs, process::Command, time::Duration};

#[path = "support/native_fixture.rs"]
mod native_fixture;

const RUNTIME: &str = r#"
use std::{env, fs::{self, OpenOptions}, io::Write, thread, time::Duration};
fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let marker_path = env::var_os("MANAGED_DEADLINE_MARKER").unwrap();
    let status_was_read = fs::read_to_string(&marker_path).unwrap_or_default().contains("status\n");
    let phase = match (args[0].as_str(), args.get(1).map(String::as_str)) {
        ("work-item", Some("validate")) => "validate",
        ("work-item", Some("status")) if status_was_read => "status-after",
        ("work-item", Some("status")) => "status",
        ("preflight", _) => "preflight",
        ("__repository-prechecks", _) => "repository-prechecks",
        ("verify", _) => "verify",
        _ => panic!("unexpected Runtime invocation"),
    };
    let mut marker = OpenOptions::new().create(true).append(true)
        .open(marker_path).unwrap();
    writeln!(marker, "{phase}").unwrap();
    drop(marker);
    let scenario = env::var("MANAGED_DEADLINE_SCENARIO").unwrap();
    match (scenario.as_str(), phase) {
        ("first", "validate") | ("preflight", "preflight")
        | ("refresh", "status-after") | ("native-prechecks", "repository-prechecks") =>
            thread::sleep(Duration::from_millis(2_700)),
        ("shared", "validate" | "status") => thread::sleep(Duration::from_millis(1_350)),
        _ => {}
    }
    match phase {
        "validate" => println!("{{\"findings\":[]}}"),
        "status" if scenario == "prepared-held" =>
            println!("{{\"workItemId\":\"WI-DEADLINE\",\"safeActions\":[\"run_preflight\"],\"blockers\":[\"prepared_start_retry_held\"]}}"),
        "status" if ["preflight", "refresh"].contains(&scenario.as_str()) =>
            println!("{{\"workItemId\":\"WI-DEADLINE\",\"safeActions\":[\"run_preflight\"],\"blockers\":[]}}"),
        "status" | "status-after" =>
            println!("{{\"workItemId\":\"WI-DEADLINE\",\"safeActions\":[\"run_verification\"],\"blockers\":[]}}"),
        "verify" => {
            let index = args.iter().position(|arg| arg == "--timeout-seconds").unwrap();
            println!("verification timeout was forwarded: {}", args[index + 1]);
        }
        _ => {}
    }
}
"#;

#[test]
fn managed_prerequisite_deadline_stops_once_and_preserves_final_dispatch() {
    let fixture = tempfile::tempdir().unwrap();
    let runtime = native_fixture::compile(fixture.path(), "managed-deadline-runtime", RUNTIME);
    for (scenario, budget, phases, diagnostic) in [
        ("first", "1", "validate\n", Some("prerequisite validate")),
        (
            "shared",
            "2",
            "validate\nstatus\n",
            Some("prerequisite status before preflight"),
        ),
        (
            "preflight",
            "1",
            "validate\nstatus\npreflight\n",
            Some("prerequisite preflight"),
        ),
        (
            "refresh",
            "1",
            "validate\nstatus\npreflight\nstatus-after\n",
            Some("prerequisite status after preflight"),
        ),
        (
            "native-prechecks",
            "1",
            "validate\nstatus\nrepository-prechecks\n",
            Some("prerequisite repository prechecks"),
        ),
        (
            "success",
            "5",
            "validate\nstatus\nrepository-prechecks\nverify\n",
            None,
        ),
    ] {
        let directory = tempfile::tempdir_in(fixture.path()).unwrap();
        let marker = directory.path().join("started");
        let contract = directory
            .path()
            .join(".ai/work-items/active/WI-DEADLINE.contract.json");
        fs::create_dir_all(contract.parent().unwrap()).unwrap();
        fs::write(
            contract,
            serde_json::json!({
                "protocolVersion": 1,
                "repositoryId": "fixture",
                "workItemId": "WI-DEADLINE",
                "intent": "test the managed deadline",
                "goal": "exercise the prerequisite observer",
                "scope": ["sample.txt"],
                "outOfScope": [],
                "risk": "normal",
                "authority": "authorized",
                "acceptanceCriteria": [],
                "requiredEvidenceClasses": ["verification"],
                "verification": ["git diff --check"],
                "baseRevision": "1".repeat(40),
                "projectProfileDigest": format!("sha256:{}", "1".repeat(64)),
                "repositorySnapshotDigest": format!("sha256:{}", "2".repeat(64))
            })
            .to_string(),
        )
        .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        let entry = if ["success", "native-prechecks"].contains(&scenario) {
            "__managed-work-item-verification"
        } else {
            "verify-managed"
        };
        child
            .args([entry, "--runtime"])
            .arg(&runtime)
            .arg("--repo")
            .arg(directory.path())
            .args(["--work-item", "WI-DEADLINE", "--timeout-seconds", budget])
            .env("MANAGED_DEADLINE_MARKER", &marker)
            .env("MANAGED_DEADLINE_SCENARIO", scenario);
        let output =
            cockpit_agent::run_bounded_probe(child, Duration::from_secs(8), 64_000, 64_000)
                .expect("top-level managed verification must finish within its watchdog");
        let stderr = String::from_utf8(output.stderr).unwrap();
        let recorded = fs::read_to_string(&marker).unwrap_or_else(|error| {
            panic!("managed deadline phase marker unavailable ({scenario}, budget={budget}, exit={}): {error}; stderr={stderr}; stdout={}", output.status, String::from_utf8_lossy(&output.stdout))
        });
        assert_eq!(recorded, phases, "scenario={scenario}; {stderr}");
        if let Some(diagnostic) = diagnostic {
            assert!(!output.status.success(), "{stderr}");
            assert!(stderr.contains(diagnostic), "{stderr}");
            assert!(stderr.contains("deadline"), "{stderr}");
            assert!(stderr.contains("direct_child=reaped"), "{stderr}");
            assert!(stderr.contains("verification was not started"), "{stderr}");
        } else {
            assert!(output.status.success(), "{stderr}");
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(
                stdout.contains("verification timeout was forwarded: 5"),
                "{stdout}"
            );
        }
    }
}

#[test]
fn managed_verification_never_redispatches_an_exhausted_prepared_start() {
    let fixture = tempfile::tempdir().unwrap();
    let runtime = native_fixture::compile(fixture.path(), "managed-paused-runtime", RUNTIME);
    let marker = fixture.path().join("started");
    let contract = fixture
        .path()
        .join(".ai/work-items/active/WI-DEADLINE.contract.json");
    fs::create_dir_all(contract.parent().unwrap()).unwrap();
    fs::write(&contract, b"{}").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    child
        .args(["verify-managed", "--runtime"])
        .arg(runtime)
        .arg("--repo")
        .arg(fixture.path())
        .args(["--work-item", "WI-DEADLINE", "--timeout-seconds", "5"])
        .env("MANAGED_DEADLINE_MARKER", &marker)
        .env("MANAGED_DEADLINE_SCENARIO", "prepared-held");
    let output = cockpit_agent::run_bounded_probe(child, Duration::from_secs(8), 64_000, 64_000)
        .expect("held driver must finish without running preflight");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        fs::read_to_string(marker).unwrap(),
        "validate\nstatus\n",
        "{stderr}"
    );
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("prepared_start_retry_held"), "{stderr}");
    assert!(stderr.contains("resolve"), "{stderr}");
}
