#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

#[path = "support/case_step_trace.rs"]
mod case_step_trace;
#[path = "support/committed_scope_trace.rs"]
mod committed_scope_trace;

const TRACE_CASE: &str = "committed_scope";

const ID: &str = "WI-COMMITTED-SCOPE";
const CONTRACT: &str = ".ai/work-items/active/WI-COMMITTED-SCOPE.contract.json";

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git");
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn fixture_cockpit_command(root: &Path) -> Command {
    let directory = root.join(".git/cockpit-cli-fixture-cwd");
    fs::create_dir_all(&directory).expect("isolated CLI fixture working directory");
    let mut command = Command::new(crate::stable_fixture_cli::path());
    command.current_dir(directory);
    command
}

fn cli(root: &Path, args: &[&str]) -> Output {
    fixture_cockpit_command(root)
        .args(args)
        .arg("--repo")
        .arg(root)
        .output()
        .expect("Cockpit CLI")
}

fn json_stdout(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

fn cli_ok(root: &Path, args: &[&str]) -> Value {
    let output = cli(root, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    json_stdout(&output)
}

fn mcp_result(root: &Path, name: &str, arguments: Value) -> Value {
    let mut command = fixture_cockpit_command(root);
    command.args(["mcp", "--repo"]).arg(root);
    if name == "verify" {
        command.env("CARGO_TARGET_DIR", root.join("target"));
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Cockpit MCP");
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}})
    )
    .unwrap();
    let output = child.wait_with_output().expect("wait for MCP");
    assert!(output.status.success(), "{output:?}");
    json_stdout(&output)["result"].clone()
}

fn mcp(root: &Path, name: &str, arguments: Value) -> Value {
    let result = mcp_result(root, name, arguments);
    assert_eq!(result["isError"], false, "{result}");
    result["structuredContent"].clone()
}

fn candidate(changed: &str, upstream: bool) -> (tempfile::TempDir, String, String) {
    candidate_with_baseline(changed, upstream, "git diff --check", |_| {})
}

fn candidate_with_baseline(
    changed: &str,
    upstream: bool,
    verification: &str,
    prepare_baseline: impl FnOnce(&Path),
) -> (tempfile::TempDir, String, String) {
    candidate_with_scope(changed, upstream, verification, &[], prepare_baseline)
}

fn candidate_with_scope(
    changed: &str,
    upstream: bool,
    verification: &str,
    extra_scope: &[&str],
    prepare_baseline: impl FnOnce(&Path),
) -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().expect("isolated fixture");
    let root = dir.path();
    git(root, &["init", "-q", "-b", "integration"]);
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    prepare_baseline(root);
    git(root, &["commit", "-qm", "baseline", "--allow-empty"]);
    let previous_base = git(root, &["rev-parse", "HEAD"]);
    if upstream {
        fs::write(root.join("upstream.txt"), "upstream baseline\n").unwrap();
        git(root, &["add", "upstream.txt"]);
        git(root, &["commit", "-qm", "already included upstream change"]);
    }
    git(root, &["switch", "-qc", "work"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    cli_ok(root, &["attach"]);
    let mut args = vec![
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        ID,
        "--intent",
        "Check declared path scope",
        "--goal",
        "Resolve committed paths from a fixed base",
        "--scope",
        "owned.txt",
        "--authority",
        "authorized",
        "--acceptance",
        "Scope is checked",
        "--verification",
        verification,
        "--prepare",
    ];
    for path in extra_scope {
        args.extend(["--scope", path]);
    }
    let started = cli_ok(root, &args);
    assert_eq!(started["state"], "checkpointed", "{started}");
    fs::write(root.join(changed), "plain synthetic source\n").unwrap();
    git(root, &["add", "--", changed]);
    git(root, &["commit", "-qm", "candidate"]);
    (dir, base, previous_base)
}

#[test]
fn committed_scope_is_enforced_by_preflight_verification_and_pr_gate() {
    for (changed, allowed) in [("foreign.txt", false), ("owned.txt", true)] {
        for surface in ["cli", "mcp"] {
            let branch = match (surface, allowed) {
                ("cli", false) => "cli_foreign",
                ("cli", true) => "cli_owned",
                (_, false) => "mcp_foreign",
                (_, true) => "mcp_owned",
            };
            let _branch = case_step_trace::Scope::new(TRACE_CASE, branch);
            let (repo, base, _) =
                case_step_trace::step(TRACE_CASE, "fixture", || candidate(changed, false));
            let root = repo.path();
            let pre = case_step_trace::step(TRACE_CASE, "preflight", || match surface {
                "cli" => cli_ok(root, &["preflight", "--contract", CONTRACT]),
                _ => mcp(root, "preflight", json!({"contract":CONTRACT})),
            });
            assert!(!pre["material_manifest_digest"].is_null(), "{pre}");
            assert_eq!(
                pre["blockers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|code| code == "scope_exceeded"),
                !allowed,
                "preflight {surface} must observe committed path {changed}: {pre}",
            );
            for args in ["--plan-only", "--fresh"] {
                let step = if args == "--fresh" {
                    "verify_fresh"
                } else {
                    "verify_plan"
                };
                let _step = case_step_trace::Scope::new(TRACE_CASE, step);
                let output = case_step_trace::step(TRACE_CASE, "invoke_verify", || {
                    cli(root, &["verify", "--work-item", ID, args])
                });
                let projection =
                    case_step_trace::step(TRACE_CASE, "decode", || json_stdout(&output));
                let _status = case_step_trace::Scope::new(TRACE_CASE, "verify_status");
                if output.status.success() != allowed {
                    committed_scope_trace::write_verify_mismatch(
                        std::io::stderr().lock(),
                        branch,
                        step,
                        &output,
                        &projection,
                    );
                }
                assert_eq!(
                    output.status.success(),
                    allowed,
                    "{surface} {args} {projection}"
                );
                if allowed {
                    if args == "--fresh" {
                        assert_eq!(projection["passed"], true, "{projection}");
                        assert_eq!(projection["processesSpawned"], 1, "{projection}");
                    } else {
                        assert_eq!(projection["state"], "planned", "{projection}");
                        assert_eq!(projection["processesSpawned"], 0, "{projection}");
                    }
                } else {
                    assert_eq!(
                        projection["gate"], "verification_preconditions",
                        "{projection}"
                    );
                }
            }
            let _gate = case_step_trace::Scope::new(TRACE_CASE, "pr_gate");
            let gate = cli(
                root,
                &[
                    "gate",
                    "--contract",
                    CONTRACT,
                    "--stage",
                    "pr",
                    "--runner",
                    "local",
                    "--base-revision",
                    &base,
                ],
            );
            let projection = json_stdout(&gate);
            assert_eq!(gate.status.success(), allowed, "{projection}");
        }
    }
}

#[test]
fn current_contract_anchor_keeps_bound_upstream_out_of_work_scope() {
    let (repo, base, previous_base) = candidate("owned.txt", true);
    let root = repo.path();
    assert_ne!(base, previous_base);
    let contract: Value = serde_json::from_slice(&fs::read(root.join(CONTRACT)).unwrap()).unwrap();
    assert_eq!(contract["baseRevision"], base);
    let pre = cli_ok(root, &["preflight", "--contract", CONTRACT]);
    assert!(!pre["material_manifest_digest"].is_null());
    assert_eq!(pre["blockers"], json!([]), "{pre}");
    let plan = cli_ok(root, &["verify", "--work-item", ID, "--plan-only"]);
    assert_eq!(plan["state"], "planned", "{plan}");
    let gate = cli_ok(
        root,
        &[
            "gate",
            "--contract",
            CONTRACT,
            "--stage",
            "pr",
            "--runner",
            "local",
            "--base-revision",
            &previous_base,
        ],
    );
    assert_eq!(gate["blockers"], json!([]), "{gate}");
}

#[test]
fn status_and_preflight_return_to_current_scope_after_an_old_green_result() {
    for surface in ["cli", "mcp"] {
        let (repo, _, _) = candidate("owned.txt", false);
        let root = repo.path();
        let preflight = || match surface {
            "cli" => cli_ok(root, &["preflight", "--contract", CONTRACT]),
            _ => mcp(root, "preflight", json!({"contract":CONTRACT})),
        };
        let status = || match surface {
            "cli" => cli_ok(root, &["work-item", "status", "--id", ID, "--json"]),
            _ => mcp(root, "work_item_status", json!({"workItemId":ID})),
        };
        let summary_path = root
            .join(".ai/work-items/active")
            .join(format!("{ID}.summary.json"));
        let summary =
            || serde_json::from_slice::<Value>(&fs::read(&summary_path).unwrap()).unwrap();
        let initial = preflight();
        assert_eq!(initial["blockers"], json!([]), "{surface}: {initial}");
        assert_eq!(summary()["preflightState"], "green");
        fs::write(root.join("foreign.txt"), "another synthetic path\n").unwrap();
        git(root, &["add", "foreign.txt"]);
        git(root, &["commit", "-qm", "unrelated path"]);
        let stale = status();
        assert_eq!(stale["governanceState"], "red", "{surface}: {stale}");
        assert!(
            stale["blockers"]
                .as_array()
                .unwrap()
                .contains(&json!("scope_exceeded")),
            "{stale}"
        );
        assert_eq!(summary()["preflightState"], "green", "status is read-only");
        let red = preflight();
        assert!(
            red["blockers"]
                .as_array()
                .unwrap()
                .contains(&json!("scope_exceeded")),
            "{red}"
        );
        assert_eq!(summary()["preflightState"], "red");
        git(root, &["revert", "--no-edit", "HEAD"]);
        let back = status();
        assert!(
            back["safeActions"]
                .as_array()
                .unwrap()
                .contains(&json!("run_preflight")),
            "{back}"
        );
        let ready = preflight();
        assert_eq!(ready["blockers"], json!([]), "{ready}");
        assert_eq!(summary()["preflightState"], "green");
        let verified = cli_ok(root, &["verify", "--work-item", ID, "--fresh"]);
        assert_eq!(verified["passed"], true, "{verified}");
        assert_eq!(verified["processesSpawned"], 1, "{verified}");
    }
}

fn install_cargo_probe(root: &Path) {
    fs::create_dir(root.join("src")).unwrap();
    for (path, contents) in [
        (".gitignore", "/target/\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"committed-scope-probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"committed-scope-probe\"\nversion = \"0.1.0\"\n",
        ),
        (
            "src/lib.rs",
            r#"
#[test]
fn record_target_process_start() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/target/committed-scope-started");
    std::fs::write(path, b"started").expect("write native verification target marker");
}
"#,
        ),
    ] {
        fs::write(root.join(path), contents).unwrap();
    }
    git(
        root,
        &[
            "add",
            "--",
            ".gitignore",
            "Cargo.toml",
            "Cargo.lock",
            "src/lib.rs",
        ],
    );
}

#[test]
fn mcp_verification_rejects_a_committed_scope_change_despite_old_green() {
    const COMMAND: &str = "cargo test --locked --offline";
    let arguments = |plan_only| {
        json!({
            "workItemId": ID,
            "command": "cargo",
            "args": ["test", "--locked", "--offline"],
            "planOnly": plan_only,
        })
    };

    for plan_only in [true, false] {
        let (repo, base, _) =
            candidate_with_baseline("owned.txt", false, COMMAND, install_cargo_probe);
        let root = repo.path();
        let marker = root.join("target/committed-scope-started");
        let formal_receipt = root.join(format!(".ai/evidence/{ID}.verification.json"));
        let summary_read = || {
            serde_json::from_slice::<Value>(
                &fs::read(root.join(format!(".ai/work-items/active/{ID}.summary.json"))).unwrap(),
            )
            .unwrap()
        };

        let preflight = mcp(root, "preflight", json!({"contract": CONTRACT}));
        assert_eq!(preflight["blockers"], json!([]), "{preflight}");
        assert_eq!(summary_read()["preflightState"], "green");
        let plan = mcp(root, "verify", arguments(true));
        assert_eq!(plan["state"], "planned", "{plan}");
        assert_eq!(plan["nodesToExecute"], 1, "{plan}");
        assert_eq!(plan["processesSpawned"], 0, "{plan}");
        assert!(
            !marker.exists(),
            "authorized planning must not launch a target"
        );
        assert!(
            !formal_receipt.exists(),
            "planning must not write formal evidence"
        );

        let executed = mcp(root, "verify", arguments(false));
        assert_eq!(executed["passed"], true, "{executed}");
        assert_eq!(executed["processesSpawned"], 1, "{executed}");
        let records = executed["executionRecords"].as_array().unwrap();
        assert_eq!(records.len(), 1, "{executed}");
        assert_eq!(records[0]["spawned"], true, "{executed}");
        assert_eq!(records[0]["exitCode"], 0, "{executed}");
        assert_eq!(fs::read(&marker).unwrap(), b"started");
        fs::remove_file(&marker).unwrap();
        let old_evidence = fs::read(&formal_receipt).expect("authorized verification receipt");

        fs::write(root.join("foreign.txt"), "outside the authorized scope\n").unwrap();
        git(root, &["add", "--", "foreign.txt"]);
        git(root, &["commit", "-qm", "foreign committed path"]);
        assert_eq!(
            git(root, &["diff", "--name-only", &base, "HEAD"]),
            "foreign.txt\nowned.txt"
        );
        assert_eq!(
            summary_read()["preflightState"],
            "green",
            "leave the old green summary in place before the MCP call"
        );

        let denied = mcp_result(root, "verify", arguments(plan_only));
        assert_eq!(denied["isError"], true, "planOnly={plan_only}: {denied}");
        let diagnostic = denied["content"][0]["text"].as_str().unwrap();
        assert!(
            diagnostic.starts_with("verification preconditions rejected:"),
            "{denied}"
        );
        assert!(diagnostic.contains("scope_exceeded"), "{denied}");
        let (_, attempt_path) = diagnostic
            .rsplit_once("; verification attempt persisted at ")
            .expect("MCP names a durable denial");
        let file = attempt_path
            .strip_prefix(".ai/evidence/")
            .expect("attempt evidence path");
        assert!(file.starts_with(&format!("{ID}.verification-attempt.")) && !file.contains('/'));
        let attempt: Value = serde_json::from_slice(
            &fs::read(root.join(".ai/evidence").join(file)).expect("read durable denial"),
        )
        .unwrap();
        assert_eq!(attempt["workItemId"], ID, "{attempt}");
        assert_eq!(attempt["state"], "precondition_rejected", "{attempt}");
        assert_eq!(
            attempt["diagnostic"]["code"], "verification_preconditions",
            "{attempt}"
        );
        assert_eq!(attempt["processesSpawned"], 0, "{attempt}");
        assert_eq!(attempt["executionRecords"], json!([]), "{attempt}");
        assert_eq!(attempt["receipt"], Value::Null, "{attempt}");
        assert_eq!(
            attempt["commands"][0]["commandDigest"], records[0]["commandDigest"],
            "the rejected request and the authorized control must be the same command"
        );
        assert_ne!(
            attempt["repositorySnapshotDigest"],
            plan["repositorySnapshotDigest"]
        );
        assert!(
            !marker.exists(),
            "denied MCP request must not launch a target"
        );
        assert_eq!(
            fs::read(&formal_receipt).unwrap(),
            old_evidence,
            "a denied request must not rewrite the earlier authorized receipt"
        );
    }
}

#[test]
fn file_size_is_reported_immediately_in_cli_and_mcp_for_core_and_object_repositories() {
    for (core, markers_removed) in [(false, false), (true, false), (true, true)] {
        let extra_scope: &[&str] = if markers_removed {
            &["oversized.md", "crates/**"]
        } else if core {
            &["oversized.md"]
        } else {
            &[]
        };
        let (repo, base, _) = candidate_with_scope(
            "owned.txt",
            false,
            "cargo test --locked --offline",
            extra_scope,
            |root| {
                install_cargo_probe(root);
                if core {
                    for path in ["crates/cockpit-cli", "crates/cockpit-verification"] {
                        fs::create_dir_all(root.join(path)).unwrap();
                        fs::write(root.join(path).join("Cargo.toml"), "[package]\n").unwrap();
                    }
                    fs::write(root.join("oversized.md"), vec![b'a'; 32769]).unwrap();
                    git(root, &["add", "crates", "oversized.md"]);
                }
            },
        );
        let root = repo.path();
        if markers_removed {
            for marker in cockpit_core::core_source_file_budget::IDENTITY_PATHS {
                git(root, &["rm", "-q", "--", marker]);
            }
            git(
                root,
                &["commit", "-qm", "candidate without Core marker files"],
            );
            let checked = cli(
                root,
                &[
                    "__first-party-script-policy",
                    "--base",
                    &base,
                    "--head",
                    "HEAD",
                ],
            );
            assert_eq!(checked.status.code(), Some(3), "{checked:?}");
            let stderr = String::from_utf8_lossy(&checked.stderr);
            assert!(
                stderr.contains("oversized.md") && stderr.contains("green target"),
                "{stderr}"
            );
        }
        if !core {
            let config = root.join(".ai/cockpit.toml");
            let existing = fs::read_to_string(&config).unwrap();
            fs::write(config, format!("{existing}\n[file_size]\nred_action = \"block\"\n[file_size.source]\nyellow_bytes = 10000\nred_bytes = 20000\n[file_size.documentation]\nyellow_bytes = 5\nred_bytes = 10\n")).unwrap();
        }
        let preflight = cli_ok(root, &["preflight", "--contract", CONTRACT]);
        assert!(
            preflight["blockers"].as_array().unwrap().is_empty(),
            "{preflight}"
        );
        let original_contract = fs::read(root.join(CONTRACT)).unwrap();
        let output = cli(root, &["verify", "--work-item", ID, "--plan-only"]);
        let verify = json_stdout(&output);
        if !core {
            assert!(output.status.success(), "{output:?}");
            assert_eq!(verify["state"], "planned", "{verify}");
            let advisory = mcp(
                root,
                "verify",
                json!({
                    "workItemId": ID,
                    "command": "cargo",
                    "args": ["test", "--locked", "--offline"],
                    "planOnly": true
                }),
            );
            assert_eq!(advisory["state"], "planned", "{advisory}");
            assert!(!root.join("target/committed-scope-started").exists());
            assert_eq!(fs::read(root.join(CONTRACT)).unwrap(), original_contract);
            continue;
        }
        assert!(!output.status.success(), "{output:?}");
        let result = mcp_result(
            root,
            "verify",
            json!({
                "workItemId": ID,
                "command": "cargo",
                "args": ["test", "--locked", "--offline"],
                "planOnly": true
            }),
        );
        assert_eq!(result["isError"], true, "{result}");
        let mcp_error = result.to_string();
        let cli_error = verify["diagnostic"].as_str().unwrap_or_default();
        let path = "oversized.md";
        for diagnostic in [cli_error, mcp_error.as_str()] {
            assert!(diagnostic.contains("🔴"), "{diagnostic}");
            assert!(diagnostic.contains(path), "{diagnostic}");
            assert!(diagnostic.contains("green <="), "{diagnostic}");
            assert!(diagnostic.contains("same work item"), "{diagnostic}");
        }
        assert!(!root.join("target/committed-scope-started").exists());

        fs::write(root.join(path), b"ok\n").unwrap();
        git(root, &["add", "--", path]);
        git(root, &["commit", "-qm", "split oversized fixture"]);
        let preflight = cli_ok(root, &["preflight", "--contract", CONTRACT]);
        assert!(
            preflight["blockers"].as_array().unwrap().is_empty(),
            "{preflight}"
        );
        let recovered_cli = cli_ok(root, &["verify", "--work-item", ID, "--plan-only"]);
        assert_eq!(recovered_cli["state"], "planned", "{recovered_cli}");
        let recovered_mcp = mcp(
            root,
            "verify",
            json!({
                "workItemId": ID,
                "command": "cargo",
                "args": ["test", "--locked", "--offline"],
                "planOnly": true
            }),
        );
        assert_eq!(recovered_mcp["state"], "planned", "{recovered_mcp}");
        assert_eq!(fs::read(root.join(CONTRACT)).unwrap(), original_contract);
        assert!(!root.join("target/committed-scope-started").exists());
    }
}

#[test]
fn wi_checklist_reports_invalid_manifest_and_recovers_on_the_original_item_in_cli_and_mcp() {
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
    for (surface, reason) in [
        ("cli", "invalid_manifest"),
        ("cli", "manifest_unavailable"),
        ("mcp", "invalid_manifest"),
        ("mcp", "manifest_unavailable"),
    ] {
        let (repo, _, _) = candidate_with_scope(
            "owned.txt",
            false,
            "git diff --check",
            &[MANIFEST],
            |root| {
                fs::create_dir_all(root.join("tests/ci")).unwrap();
                if reason == "invalid_manifest" {
                    fs::write(root.join(MANIFEST), b"{ invalid manifest }\n").unwrap();
                    git(root, &["add", MANIFEST]);
                }
                for marker in cockpit_core::core_source_file_budget::IDENTITY_PATHS {
                    let path = root.join(marker);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, b"synthetic Core identity marker\n").unwrap();
                    git(root, &["add", "--", marker]);
                }
            },
        );
        let root = repo.path();
        let contract = fs::read(root.join(CONTRACT)).unwrap();
        let observed = || match surface {
            "mcp" => mcp(root, "preflight", json!({"contract":CONTRACT})),
            _ => cli_ok(root, &["preflight", "--contract", CONTRACT]),
        };
        {
            let result = observed();
            let checklist = &result["executionChecklist"];
            let advisory = &checklist["gatePreparationAdvisory"];
            assert_eq!(advisory["reason"], reason, "{result}");
            assert_eq!(advisory["workItemId"], ID, "{result}");
            assert!(
                advisory["nextStep"]
                    .as_str()
                    .unwrap()
                    .contains("original Work Item"),
                "{result}"
            );
            assert!(checklist["publicHelpPreparation"].is_null(), "{result}");
            assert!(
                result["blockers"].as_array().unwrap().is_empty(),
                "{result}"
            );
        }

        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(
            root.join(MANIFEST),
            include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
        )
        .unwrap();
        git(root, &["add", MANIFEST]);
        git(root, &["commit", "-qm", "restore exact gate manifest"]);
        {
            let result = observed();
            let checklist = &result["executionChecklist"];
            assert!(checklist["gatePreparationAdvisory"].is_null(), "{result}");
            assert_eq!(
                checklist["publicHelpPreparation"]["gateId"], "ci_public_help",
                "{result}"
            );
        }
        assert_eq!(fs::read(root.join(CONTRACT)).unwrap(), contract);
    }
}

#[test]
fn wi_checklist_tracks_effective_scope_amendments_at_same_head_in_cli_and_mcp() {
    for surface in ["cli", "mcp"] {
        assert_checklist_scope_amendments(surface);
    }
}

fn assert_checklist_scope_amendments(surface: &str) {
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
    const CHECK: &str = "crates/cockpit-repository/src/execution_checklist.rs";
    const HELP: &str = "docs/reference/commands.md";
    const HELP_TREE: &str = "docs/reference/**";
    const PARITY_LEDGER: &str = "docs/reference/reference-parity.ja.md";
    let (repo, _, _) = candidate_with_scope("owned.txt", false, "git diff --check", &[], |root| {
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(
            root.join(MANIFEST),
            include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
        )
        .unwrap();
        git(root, &["add", MANIFEST]);
    });
    let root = repo.path();
    let head = git(root, &["rev-parse", "HEAD"]);
    let amend = |change_id: &str, scope: &[&str], exclusions: &[&str]| {
        let contract: Value =
            serde_json::from_slice(&fs::read(root.join(CONTRACT)).unwrap()).unwrap();
        mcp(
            root,
            "work_item_amend",
            json!({"workItemId": ID, "request": {
                "schemaVersion": 1, "changeId": change_id,
                "expectedContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
                "reason": "Recalculate the same work item checklist after a scope change",
                "changes": [
                    {"path": "/scope", "operation": "replace", "value": scope},
                    {"path": "/outOfScope", "operation": "replace", "value": exclusions}
                ]
            }}),
        );
    };
    let assert_checklist = |pre_push: &[&str], help: bool, documentation: &str| {
        let result = if surface == "cli" {
            cli_ok(root, &["preflight", "--contract", CONTRACT])
        } else {
            mcp(root, "preflight", json!({"contract": CONTRACT}))
        };
        let checks = &result["executionChecklist"];
        assert_eq!(
            checks["documentation"], documentation,
            "{surface}: {result}"
        );
        assert!(checks["gatePreparationAdvisory"].is_null(), "{result}");
        assert_eq!(
            checks["publicHelpPreparation"]["gateId"].as_str(),
            help.then_some("ci_public_help"),
            "{result}"
        );
        let actual = checks["prePushChecks"]
            .as_array()
            .map_or_else(Vec::new, |checks| {
                checks
                    .iter()
                    .map(|check| check["id"].as_str().unwrap())
                    .collect()
            });
        assert_eq!(actual, pre_push, "{surface}: {result}");
        assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    };

    if surface == "cli" {
        assert_checklist(&[], false, "not_applicable");
    }
    amend(
        "expand-checklist-scope",
        &["owned.txt", CHECK, HELP_TREE],
        &["unrelated.txt"],
    );
    assert_checklist(
        &[
            "projection_reviewed_module_sources_pre_push",
            "ordinary_verification_prepush_scope_pre_push",
            "collaboration_scenario_matrix_pre_push",
            "formal_root_route_custody",
            "projection_lifecycle",
        ],
        true,
        "not_applicable",
    );
    amend(
        "exclude-checklist-help",
        &["owned.txt", CHECK, HELP_TREE],
        &[HELP_TREE],
    );
    assert_checklist(
        &[
            "projection_reviewed_module_sources_pre_push",
            "ordinary_verification_prepush_scope_pre_push",
            "formal_root_route_custody",
            "projection_lifecycle",
        ],
        false,
        "not_applicable",
    );
    amend(
        "narrow-checklist-scope",
        &["owned.txt", HELP],
        &["unrelated.txt"],
    );
    assert_checklist(&[], true, "not_applicable");
    amend(
        "admit-exact-parity-ledger",
        &["owned.txt", PARITY_LEDGER],
        &["unrelated.txt"],
    );
    assert_checklist(&[], false, "required");
    amend(
        "exclude-exact-parity-ledger",
        &["owned.txt", PARITY_LEDGER],
        &[HELP_TREE],
    );
    assert_checklist(&[], false, "not_applicable");
}
