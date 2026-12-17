use super::*;
use serde_json::json;
use std::fs;
use std::io::Write;
use std::process::Stdio;

const ENTRY: &str =
    "local_repository_gates::hosted::diagnostic_schedule::tests::owned_registered_fixture_entry";
const MARKER: &str = "COCKPIT_OWNED_DIAGNOSTIC_SCHEDULE_LOCAL_FIXTURE";

pub(super) const POSITIVE: &str =
    "#[test]\nfn fixture_enrolled_case() {}\n#[test]\nfn fixture_dependent_case() {}\n";
const ABSENT: &str =
    "#[test]\nfn fixture_other_case() {}\n#[test]\nfn fixture_dependent_case() {}\n";
const WARNING: &str = "#[warn(dead_code)]\nfn fixture_unused_marker() {}\n#[test]\nfn fixture_enrolled_case() {}\n#[test]\nfn fixture_dependent_case() {}\n";

pub(super) fn explicit_manifest() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schemaVersion": serde_json::from_slice::<serde_json::Value>(
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST
        ).unwrap()["schemaVersion"],
        "gates": [
            { "id": FOLLOWUP_ID, "category": "ci", "command": FOLLOWUP_COMMAND, "dependsOn": [ROOT_ID] },
            { "id": ROOT_ID, "category": "ci", "command": ROOT_COMMAND }
        ],
    }))
    .unwrap()
}

pub(super) fn write_fixture(root: &Path, code: &str) {
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), code).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"fixture-diagnostic-schedule\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"fixture-diagnostic-schedule\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
}

pub(super) fn fixture_cargo<'a>(
    source: &'a Path,
    owner_scope: &'a Path,
) -> RegisteredFixtureCargo<'a> {
    let cargo = PathBuf::from(env!("CARGO")).canonicalize().unwrap();
    RegisteredFixtureCargo {
        source,
        owner_scope,
        cargo,
        rustup_home: std::env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".rustup")),
        system_path: std::env::var_os("PATH").unwrap(),
    }
}

#[test]
fn canonical_complete_order_and_special_rows_cannot_use_an_ordinary_launcher() {
    let manifest = explicit_manifest();
    let mut foreign_bytes = manifest.clone();
    foreign_bytes.push(b'\n');
    assert!(DiagnosticGateSchedule::parse(&foreign_bytes, &manifest_digest(&manifest)).is_err());
    let schedule = DiagnosticGateSchedule::parse(&manifest, &manifest_digest(&manifest)).unwrap();
    assert_eq!(
        schedule
            .rows
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        [ROOT_ID, FOLLOWUP_ID]
    );
    let canonical = cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let schedule = DiagnosticGateSchedule::parse(canonical, &manifest_digest(canonical)).unwrap();
    let manifest = crate::repository_gate_inventory::parse_manifest(canonical).unwrap();
    assert_eq!(schedule.rows.len(), manifest.gates.len());
    assert!(schedule.rows.iter().any(|gate| gate.category != "release"));
    assert_eq!(
        schedule
            .rows
            .iter()
            .map(|gate| gate.id.as_str())
            .collect::<Vec<_>>(),
        full_gate_inventory(&manifest).unwrap().1
    );
    let expected_ids = [
        ("ci_repository_prechecks", RequiredHandler::SourceOrder),
        (
            cockpit_verification::gate_plan::SOURCE_GOVERNANCE_GATE_ID,
            RequiredHandler::SourceGovernance,
        ),
        (
            cockpit_verification::gate_plan::RUNTIME_SHADOW_GATE_ID,
            RequiredHandler::ScopedShadow,
        ),
        (
            crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID,
            RequiredHandler::NativeWorkspaceCoverage,
        ),
        (
            cockpit_cli::cross_wi_acceptance::GATE_ID,
            RequiredHandler::CrossWorkItemEvidence,
        ),
        (
            cockpit_verification::retirement_policy::GATE_ID,
            RequiredHandler::RetirementBase,
        ),
        ("workspace_clippy", RequiredHandler::NativeBehavior),
    ];
    for (id, expected) in expected_ids {
        let gate = schedule.rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(classify_handler(gate).unwrap(), expected);
    }
    assert!(
        schedule
            .rows
            .iter()
            .any(|gate| classify_handler(gate).unwrap() == RequiredHandler::PairedCapture)
    );
    assert!(schedule.rows.iter().any(|gate| {
        crate::cargo_test_evidence::required_rule_publication_cases(&gate.id).is_some()
            && classify_handler(gate).unwrap() == RequiredHandler::RulePublicationCases
    }));
    let annotated_tag = schedule
        .rows
        .iter()
        .find(|gate| gate.id == "release_annotated_tag")
        .unwrap();
    assert_eq!(
        classify_handler(annotated_tag).unwrap(),
        RequiredHandler::ReviewedCommand
    );
}

#[test]
fn actual_named_child_and_zero_test_child_are_distinct_component_observations() {
    let request = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", ENTRY, "--ignored", "--nocapture"])
        .env(MARKER, "workspace-local-fixture")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        request.status.success(),
        "{}",
        String::from_utf8_lossy(&request.stderr)
    );
    let stdout = String::from_utf8(request.stdout).unwrap();
    assert!(
        stdout.lines().any(|line| line
            == "gate-fixture named-ok=0 missing-test=0 refused=true warning=0 refused=true")
    );
    assert!(stdout.contains("1 passed; 0 failed"));
}

#[test]
#[ignore = "Runs one explicit synthetic component regression in its own process-owner session"]
fn owned_registered_fixture_entry() {
    assert!(
        std::env::args()
            .skip(1)
            .eq(["--exact", ENTRY, "--ignored", "--nocapture"])
            && std::env::var(MARKER).as_deref() == Ok("workspace-local-fixture")
    );
    let _owner = session::enter().unwrap();
    check_real_owned_capture_budget();

    let temporary = tempfile::tempdir().unwrap();
    let owned = temporary.path().canonicalize().unwrap();
    let manifest = explicit_manifest();
    let schedule = DiagnosticGateSchedule::parse(&manifest, &manifest_digest(&manifest)).unwrap();
    for (name, source) in [
        ("positive", POSITIVE),
        ("absent", ABSENT),
        ("warning", WARNING),
    ] {
        let root = owned.join(name);
        let tools = owned.join(format!("{name}-tool-scope"));
        fs::create_dir(&tools).unwrap();
        write_fixture(&root, source);
        let cargo = fixture_cargo(&root, &tools);
        let observation = schedule.observe_fixture(&cargo).unwrap();
        for (_, row) in &observation.rows {
            if let ComponentRow::ObservedNamed { stdout_digest, .. } = row {
                assert!(stdout_digest.starts_with("sha256:"));
            }
        }
        assert_eq!(observation.expected_order, [ROOT_ID, FOLLOWUP_ID]);
        assert_eq!(observation.manifest_digest, schedule.manifest_digest);
        match name {
            "positive" => {
                assert_eq!(observation.launched, [ROOT_ID, FOLLOWUP_ID]);
                assert!(matches!(
                    &observation.rows[..],
                    [
                        (
                            _,
                            ComponentRow::ObservedNamed {
                                child_exit: 0,
                                selector: ROOT_SELECTOR,
                                stdout_digest: _
                            }
                        ),
                        (
                            _,
                            ComponentRow::ObservedNamed {
                                child_exit: 0,
                                selector: FOLLOWUP_SELECTOR,
                                stdout_digest: _
                            }
                        ),
                    ]
                ));
            }
            _ => {
                assert_eq!(observation.launched, [ROOT_ID]);
                let expected_selector = if name == "absent" {
                    Some("gate_test_execution_unconfirmed")
                } else {
                    None
                };
                assert!(matches!(&observation.rows[..], [
                    (_, ComponentRow::Refused { child_exit: Some(0), selector_issue, warning_or_capture_rejected, .. }),
                    (_, ComponentRow::BlockedByDependency(dependency)),
                ] if *selector_issue == expected_selector
                     && *warning_or_capture_rejected == (name == "warning")
                     && dependency == ROOT_ID));
            }
        }
    }
    println!("gate-fixture named-ok=0 missing-test=0 refused=true warning=0 refused=true");
    std::io::stdout().flush().unwrap();
}

#[test]
fn committed_candidate_gate_changes_select_fresh_order_command_and_native_role_without_workflow_edit()
 {
    use cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().canonicalize().unwrap();
    let manifest_path = source.join(MANIFEST);
    let workflow_path = source.join(".github/workflows/release.yml");
    fs::create_dir_all(manifest_path.parent().unwrap()).unwrap();
    fs::create_dir_all(workflow_path.parent().unwrap()).unwrap();
    let controller_digest = manifest_digest(REGISTERED_REPOSITORY_GATE_MANIFEST);
    let workflow = b"name: constant-controller-fixture\non: workflow_dispatch\n";
    fs::write(&workflow_path, workflow).unwrap();
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command
            .current_dir(&source)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .args(args);
        let outcome = command.output().unwrap();
        assert!(
            outcome.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&outcome.stderr)
        );
        String::from_utf8(outcome.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);

    let mut old_manifest: serde_json::Value = serde_json::from_slice(&explicit_manifest()).unwrap();
    let old_rows = old_manifest["gates"].as_array_mut().unwrap();
    old_rows.insert(1, json!({
        "id": "old_renamed_fixture",
        "category": "ci",
        "command": ["cargo", "test", "--locked", "--offline", "--lib", "--", "--exact", "fixture_old"],
    }));
    old_rows.insert(1, json!({
        "id": "deleted_fixture",
        "category": "ci",
        "command": ["cargo", "test", "--locked", "--offline", "--lib", "--", "--exact", "fixture_to_delete"],
    }));
    let commit = |manifest: &serde_json::Value| {
        let bytes = serde_json::to_vec(manifest).unwrap();
        fs::write(&manifest_path, &bytes).unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "register local fixture",
        ]);
        (git(&["rev-parse", "HEAD"]), manifest_digest(&bytes))
    };
    let (old_head, old_digest) = commit(&old_manifest);
    let before =
        DiagnosticGateSchedule::from_committed_candidate(&source, &old_head, &old_digest).unwrap();
    assert_eq!(
        before
            .rows
            .iter()
            .map(|row| row.id.as_str())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            ROOT_ID,
            FOLLOWUP_ID,
            "deleted_fixture",
            "old_renamed_fixture"
        ])
    );

    let next: serde_json::Value = json!({
        "schemaVersion": old_manifest["schemaVersion"],
        "gates": [
            {"id": FOLLOWUP_ID, "category": "ci", "command": FOLLOWUP_COMMAND, "dependsOn": [ROOT_ID],
             "nativeEvidence": [{"platform": "macos", "reason": "synthetic native requirement"}]},
            {"id": "added_fixture", "category": "ci", "command": ["unreviewed-local-fixture-command"]},
            {"id": "new_renamed_fixture", "category": "ci",
             "command": ["cargo", "test", "--locked", "--offline", "--lib", "--", "--exact", "fixture_old"]},
            {"id": ROOT_ID, "category": "ci",
             "command": ["cargo", "test", "--locked", "--offline", "--lib", "--", "--exact", "modified_fixture"]},
        ],
    });
    let (next_head, next_digest) = commit(&next);
    assert_ne!(old_head, next_head);
    assert_ne!(old_digest, next_digest);
    assert_ne!(next_digest, controller_digest);
    assert_eq!(fs::read(&workflow_path).unwrap(), workflow);
    assert!(
        DiagnosticGateSchedule::from_committed_candidate(&source, &next_head, &old_digest).is_err()
    );
    assert!(
        DiagnosticGateSchedule::from_committed_candidate(&source, &old_head, &next_digest).is_err()
    );
    let fresh = DiagnosticGateSchedule::from_committed_candidate(&source, &next_head, &next_digest)
        .unwrap();
    let ids = fresh
        .rows
        .iter()
        .map(|row| row.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        ids.iter().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from([ROOT_ID, FOLLOWUP_ID, "added_fixture", "new_renamed_fixture"])
    );
    assert!(
        ids.iter().position(|id| *id == ROOT_ID).unwrap()
            < ids.iter().position(|id| *id == FOLLOWUP_ID).unwrap()
    );
    let modified_root = fresh.rows.iter().find(|row| row.id == ROOT_ID).unwrap();
    assert_eq!(modified_root.command.last().unwrap(), "modified_fixture");
    assert_eq!(
        classify_handler(modified_root).unwrap(),
        RequiredHandler::ReviewedCommand
    );
    let changed_role = fresh.rows.iter().find(|row| row.id == FOLLOWUP_ID).unwrap();
    assert_eq!(changed_role.native_evidence[0].platform.as_os(), "macos");
    assert_eq!(
        classify_handler(changed_role).unwrap(),
        RequiredHandler::NativeBehavior
    );

    let owner = tempfile::tempdir().unwrap();
    let owner = owner.path().canonicalize().unwrap();
    let refused = fresh
        .observe_fixture(&fixture_cargo(&source, &owner))
        .unwrap();
    assert!(refused.launched.is_empty());
    assert!(refused.rows.iter().any(|(id, row)| id == "added_fixture"
        && matches!(row, ComponentRow::NotRun(RequiredHandler::ReviewedCommand))));
    assert!(refused.rows.iter().any(|(id, row)| id == FOLLOWUP_ID
        && matches!(row, ComponentRow::BlockedByDependency(blocking) if blocking == ROOT_ID)));
    fs::write(&manifest_path, b"uncommitted manifest").unwrap();
    assert!(
        DiagnosticGateSchedule::from_committed_candidate(&source, &next_head, &next_digest)
            .is_err()
    );
}

#[test]
fn shared_terminal_preserves_owned_timeout_even_with_child_exit_zero() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};
    let output = || Output {
        status: ExitStatus::from_raw(0),
        stdout: b"fixture stdout".to_vec(),
        stderr: b"fixture stderr".to_vec(),
    };
    let timed_out = super::super::observe_registered_child_terminal(
        ROOT_ID,
        Ok((output(), Some(session::Stop::TimedOut))),
        None,
    )
    .unwrap();
    assert_eq!(timed_out.exit_code, Some(0));
    assert!(timed_out.timed_out);
    assert!(!timed_out.interrupted);
    assert!(timed_out.stderr.contains("exceeded"));
    assert!(timed_out.stderr.ends_with("fixture stderr"));
    let normal =
        super::super::observe_registered_child_terminal(ROOT_ID, Ok((output(), None)), None)
            .unwrap();
    assert_eq!(normal.exit_code, Some(0));
    assert!(!normal.timed_out);
    assert_eq!(normal.stdout, "fixture stdout");
    assert_eq!(normal.stderr, "fixture stderr");
}

const CAPTURE_ENTRY: &str =
    "local_repository_gates::hosted::diagnostic_schedule::tests::fixture_capture_probe";

fn check_real_owned_capture_budget() {
    let command = || {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", CAPTURE_ENTRY, "--ignored", "--nocapture"])
            .env(MARKER, "workspace-local-cap-fixture")
            .stdin(Stdio::null());
        command
    };
    let budget = |bytes| {
        session::capture_bounded_until(
            &mut command(),
            Some(Duration::from_secs(5)),
            Instant::now() + Duration::from_secs(5),
            std::num::NonZeroUsize::new(bytes).unwrap(),
        )
    };
    let (captured, stop) = budget(8192).unwrap();
    assert!(captured.status.success() && stop.is_none());
    assert!(captured.stdout.windows(128).any(|part| part == [b'A'; 128]));
    assert!(captured.stderr.windows(128).any(|part| part == [b'B'; 128]));
    let error = budget(128)
        .err()
        .expect("actual owned overflow must not produce a terminal");
    assert!(format!("{error:#}").contains("bounded hosted Gate output limit exceeded"));
}

#[test]
#[ignore = "Runs only within the dedicated owned-capture fixture session"]
fn fixture_capture_probe() {
    assert!(
        std::env::args()
            .skip(1)
            .eq(["--exact", CAPTURE_ENTRY, "--ignored", "--nocapture"])
            && std::env::var(MARKER).as_deref() == Ok("workspace-local-cap-fixture")
    );
    std::io::stdout().write_all(&[b'A'; 512]).unwrap();
    std::io::stdout().flush().unwrap();
    std::io::stderr().write_all(&[b'B'; 512]).unwrap();
    std::io::stderr().flush().unwrap();
}
