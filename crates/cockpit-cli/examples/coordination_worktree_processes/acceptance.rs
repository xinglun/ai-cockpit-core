use super::{checked, coordination_receipt, git, inventory_observation, recovery_observation};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const INITIAL_EVENT: &str = "impact-concurrent";
const MARKER_PROGRAM: &str = "./coordination-marker.exe";

fn runtime_call(binary: &Path, repo: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(binary);
    command.args(args).arg("--repo").arg(repo);
    command
}

fn output_json(command: &mut Command) -> Result<Value> {
    let output = checked(command)?;
    serde_json::from_slice(&output.stdout).context("decode observed Runtime JSON")
}

fn git_text(repo: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(checked(git(repo).args(args))?.stdout)?
        .trim()
        .into())
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    fs::write(path, serde_json::to_vec(value)?)?;
    Ok(())
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| format!("read {}", path.display()))
}

fn digest_json(value: &Value) -> Result<String> {
    Ok(cockpit_core::Digest::sha256_bytes(&serde_json::to_vec(value)?).to_string())
}

fn guide_checks(repository: &Path) -> Result<Value> {
    let read = |path: &str| -> Result<String> {
        Ok(fs::read_to_string(repository.join(path))?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "))
    };
    let guide = read("agents/skills/ordinary-work-item.md")?;
    let workflow = read("docs/reference/agent-workflow.md")?;
    let combined = format!("{guide} {workflow}");
    let discovers_cli_and_mcp = ["capability show", "CLI help", "MCP `tools/list`"]
        .iter()
        .all(|&phrase| guide.contains(phrase));
    let serial_fallback_when_unsupported = [
        "otherwise use admitted serial work or stop.",
        "continue serially if admitted, or stop if parallel coordination is required.",
        "do not silently ignore or imitate the protocol",
        "declarations, fields, and older Runtime do not prove support.",
    ]
    .iter()
    .all(|&phrase| combined.contains(phrase));
    let checks = json!({
        "serialByDefault": guide.contains("One Work Item is serial by default;"),
        "discoversCliAndMcp": discovers_cli_and_mcp,
        "referencesCoordinationWorkflow": guide.contains("docs/reference/agent-workflow.md")
            && workflow.contains("### Serial fallback and cross-Work-Item coordination"),
        "requiresRuntimeSlotLease": workflow.contains("current slot lease"),
        "serialFallbackWhenUnsupported": serial_fallback_when_unsupported,
    });
    ensure!(
        checks
            .as_object()
            .unwrap()
            .values()
            .all(|value| value == true),
        "ordinary workflow guidance differs: {checks}"
    );
    Ok(checks)
}

fn observe_serial(binary: &Path, root: &Path) -> Result<Value> {
    fs::create_dir(root)?;
    fs::write(root.join("README.md"), "serial acceptance\n")?;
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "acceptance@example.invalid"],
        &["config", "user.name", "Acceptance"],
        &["add", "."],
        &["commit", "-qm", "initial"],
        &["branch", "-M", "main"],
    ] {
        checked(git(root).args(args))?;
    }
    checked(&mut runtime_call(binary, root, &["attach"]))?;
    checked(runtime_call(binary, root, &["start"]).args([
        "--deliverable",
        "repository_work",
        "--id",
        "WI-SERIAL",
        "--intent",
        "ordinary serial acceptance",
        "--goal",
        "verify a single Work Item without parallel eligibility",
        "--scope",
        "README.md",
        "--out-of-scope",
        "target/**",
        "--authority",
        "authorized",
        "--acceptance",
        "one admitted serial verification",
        "--verification",
        "true",
        "--prepare",
    ]))?;
    let inspect = output_json(
        runtime_call(binary, root, &["work-item", "inspect"]).args(["--id", "WI-SERIAL"]),
    )?;
    ensure!(
        inspect["compatibility"]["compatible"] == false
            && inspect["compatibility"]["reasons"].as_array().is_some_and(
                |reasons| reasons.contains(&json!("parallel_compatibility_not_declared"))
            ),
        "serial Work Item must remain ineligible for undeclared parallel coordination"
    );
    let denied = runtime_call(binary, root, &["work-item", "slot", "acquire"])
        .args(["--id", "WI-SERIAL"])
        .output()?;
    ensure!(
        !denied.status.success()
            && String::from_utf8_lossy(&denied.stderr)
                .contains("concurrency boundary is not declared"),
        "slot policy did not reject undeclared parallel coordination"
    );
    let status = output_json(runtime_call(binary, root, &["work-item", "status"]).args([
        "--id",
        "WI-SERIAL",
        "--json",
    ]))?;
    ensure!(
        status["humanDecisionRequired"] == false
            && status["safeActions"]
                .as_array()
                .is_some_and(|actions| actions.contains(&json!("run_verification"))),
        "serial verification not admitted"
    );
    let verified = output_json(runtime_call(binary, root, &["verify"]).args([
        "--work-item",
        "WI-SERIAL",
        "--command",
        "true",
    ]))?;
    ensure!(
        verified["passed"] == true
            && verified["processesSpawned"] == cockpit_cli::cross_wi_acceptance::SEPARATE_PROCESSES,
        "serial verification did not execute exactly once"
    );
    Ok(verified)
}

struct Worktree {
    id: &'static str,
    root: PathBuf,
    branch: String,
    head: String,
    contract_digest: String,
    node: &'static str,
    program: &'static str,
    args: &'static [&'static str],
}

impl Worktree {
    fn observe(
        fixture: &Path,
        dirname: &str,
        id: &'static str,
        node: &'static str,
        program: &'static str,
        args: &'static [&'static str],
    ) -> Result<Self> {
        let root = fixture.join(dirname).canonicalize()?;
        let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
        let mut contract = read_json(&contract_path)?;
        let check = std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        contract["verification"] = json!([{"check": check, "required": true}]);
        write_json(&contract_path, &contract)?;
        Ok(Self {
            id,
            branch: git_text(&root, &["branch", "--show-current"])?,
            head: git_text(&root, &["rev-parse", "HEAD"])?,
            contract_digest: digest_json(&read_json(&contract_path)?)?,
            root,
            node,
            program,
            args,
        })
    }

    fn registration(&self, repository: &str, runtime: &Value, generation: u64) -> Value {
        let provided = if self.id == "WI-A" {
            json!([{
                "outcomeId": "WI-A-api", "interfaceContract": "stable process acceptance API",
                "behaviorContract": "environment changes invalidate consumers", "publishedHead": self.head,
                "stage": "composable_head", "evidenceRefs": [],
            }])
        } else {
            json!([])
        };
        let consumed = if self.id == "WI-B" {
            json!([{"providerWorkItemId": "WI-A", "outcomeId": "WI-A-api",
                    "minimumStage": "composable_head", "verificationRequired": false}])
        } else {
            json!([])
        };
        let order = if self.id == "WI-B" {
            vec!["WI-A", "WI-B"]
        } else {
            vec![self.id]
        };
        json!({
            "schemaVersion": 1, "repositoryId": repository, "workItemId": self.id,
            "contractDigest": self.contract_digest, "worktreePath": self.root,
            "branch": self.branch, "head": self.head, "generation": generation,
            "declaration": {
                "providedOutcomes": provided, "consumedOutcomes": consumed, "resourceClaims": [],
                "integrationResponsibility": {
                    "responsibleWorkItemId": self.id, "targetBranch": "main",
                    "compositionOrder": order, "rationale": "process acceptance"
                },
                "compositionVerification": {
                    "compatibilityConstraints": [], "requiredScenarios": [], "reusableNodes": [self.node]
                }
            },
            "runtime": runtime,
        })
    }

    fn node(&self) -> Value {
        let paths = if self.id == "WI-B" {
            vec!["README.md", MARKER_PROGRAM.trim_start_matches("./")]
        } else {
            vec!["README.md"]
        };
        json!({
            "nodeId": self.node, "program": self.program, "args": self.args, "dependsOn": [],
            "environment": {}, "inputPaths": paths, "coveredScenarios": [], "coveredConstraints": []
        })
    }
}

fn composition(
    owner: &Worktree,
    participants: &[&Worktree],
    state: &Path,
    repository: &str,
    target: &str,
    runtime: &Value,
    id: &str,
) -> Value {
    json!({
        "repositoryRoot": owner.root, "stateDir": state,
        "binding": {
            "schemaVersion": 1, "repositoryId": repository, "bindingId": id,
            "targetBranch": "main", "targetSha": target,
            "participantWorkItems": participants.iter().map(|wi| wi.id).collect::<Vec<_>>(),
            "participantHeads": participants.iter().map(|wi| &wi.head).collect::<Vec<_>>(),
            "contractDigests": participants.iter().map(|wi| &wi.contract_digest).collect::<Vec<_>>(),
            "verifier": runtime,
        },
        "commands": participants.iter().map(|wi| wi.node()).collect::<Vec<_>>(),
        "preconditions": [], "timeoutSeconds": 30,
    })
}

fn mcp_drift(binary: &Path, repo: &Path, action: &str) -> Result<Value> {
    let mut child = runtime_call(binary, repo, &["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let request = json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":"work_item_environment_drift","arguments":{"action":action,"workItemId":"WI-A","generation":1}},
    });
    let sent = child
        .stdin
        .take()
        .context("MCP stdin")?
        .write_all(format!("{request}\n").as_bytes());
    let output = child.wait_with_output()?;
    sent?;
    ensure!(
        output.status.success(),
        "MCP drift {action} exited with {}",
        output.status
    );
    let response: Value = serde_json::from_slice(&output.stdout)?;
    ensure!(
        response["id"] == 1
            && response.get("error").is_none()
            && response["result"]["isError"] != true,
        "MCP drift {action} failed: {response}"
    );
    response
        .pointer("/result/structuredContent")
        .filter(|value| value.is_object())
        .cloned()
        .context("MCP drift returned no structured result")
}

fn prepare_marker_fixture(root: &Path, marker: &Path) -> Result<()> {
    let marker = marker.to_str().context("fixture path is not UTF-8")?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/coordination_worktree_processes/marker_fixture.rs");
    checked(
        Command::new("rustc")
            .arg(source)
            .args(["--edition=2024", "-C", "strip=symbols", "-o"])
            .arg(root.join(MARKER_PROGRAM))
            .env("AI_COCKPIT_COORDINATION_FIXTURE_MARKER", marker),
    )?;
    Ok(())
}

fn verify_bound_cache_hit(
    predecessor: &Value,
    result: &Value,
    generations: Value,
    reusable_node: &str,
    marker: &Path,
) -> Result<()> {
    let record = |attempt: &Value| -> Result<Value> {
        attempt["executionRecords"]
            .as_array()
            .and_then(|records| records.iter().find(|r| r["nodeId"] == reusable_node))
            .cloned()
            .context("missing cache-eligible native utility record")
    };
    let source = record(predecessor)?;
    let hit = record(result)?;
    ensure!(
        result["passed"] == true
            && result["attemptId"] != predecessor["attemptId"]
            && result["processesSpawned"] == 1
            && result["supervisorReceipt"]["registeredScope"]["participantGenerations"]
                == generations,
        "only the marker node may execute in the new scoped receipt: {result}"
    );
    ensure!(
        (source["spawned"] == true || source["reused"] == true)
            && hit["identityDigest"] == source["identityDigest"]
            && hit["outputDigest"] == source["outputDigest"]
            && hit["reused"] == true
            && hit["spawned"] == false
            && hit["passed"] == true
            && hit["predecessorAttemptId"] == predecessor["attemptId"],
        "cache hit must identify its actual historical execution: {hit}"
    );
    verify_native_marker(marker, result)
}

fn verify_native_marker(marker: &Path, result: &Value) -> Result<()> {
    let record = result["executionRecords"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .find(|record| record["nodeId"] == "required-check")
        })
        .context("missing dependent marker execution record")?;
    ensure!(
        record["program"] == "./coordination-marker.exe"
            && record["args"] == json!([])
            && record["spawned"] == true
            && record["reused"] == false
            && record["exitCode"] == 0,
        "the composed Work Item did not execute the native marker directly: {record}"
    );
    ensure!(
        fs::read(marker)? == b"native coordination marker\n",
        "the observed native process failed to write its fixture marker"
    );
    Ok(())
}

pub(super) fn run(binary: &Path, repository: &Path) -> Result<Value> {
    let mut report = run_contract_case(binary, repository, false)?;
    run_contract_case(binary, repository, true)?;
    report[cockpit_cli::cross_wi_acceptance::CROSS_GENERATION_PROVENANCE] = json!(true);
    let mut trace = Trace::new("report", "receipt");
    cockpit_cli::cross_wi_acceptance::validate_report(&report)?;
    trace.finish();
    Ok(report)
}

pub(super) struct Trace {
    case: &'static str,
    phase: &'static str,
    started: std::time::Instant,
}

impl Trace {
    fn new(case: &'static str, phase: &'static str) -> Self {
        let trace = Self {
            case,
            phase,
            started: std::time::Instant::now(),
        };
        trace.emit("in", 0);
        trace
    }

    pub(super) fn next(&mut self, phase: &'static str) {
        self.finish();
        *self = Self::new(self.case, phase);
    }

    fn finish(&mut self) {
        self.emit("out", self.started.elapsed().as_millis());
    }

    fn emit(&self, edge: &str, elapsed: u128) {
        let _ = writeln!(
            std::io::stderr().lock(),
            "COCKPIT_CROSS_WI_EXAMPLE:{}:{}:{edge}:{elapsed}",
            self.case,
            self.phase
        );
    }
}

fn run_contract_case(binary: &Path, repository: &Path, reusable: bool) -> Result<Value> {
    let mut trace = Trace::new(if reusable { "reuse" } else { "fresh" }, "setup");
    let guides = guide_checks(repository)?;
    let temporary = tempfile::Builder::new()
        .prefix("ai-cockpit-cross-wi-")
        .tempdir()?;
    let fixture = temporary.path().canonicalize()?;
    let root = fixture.join("root");
    fs::create_dir(&root)?;
    fs::create_dir(fixture.join("composition-tmp-two"))?;
    let marker = fixture.join("environment-command-started");
    prepare_marker_fixture(&root, &marker)?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"cross-wi-acceptance\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    fs::write(root.join("README.md"), "acceptance\n")?;

    trace.next("worktrees");
    let linked = super::prepare_worktrees(binary, &fixture)?;
    let a_path = fixture.join("wi-a");
    for dirname in ["wi-b", "wi-c"] {
        for name in ["cockpit.toml", "project.json", "agent-interface.json"] {
            fs::copy(
                a_path.join(".ai").join(name),
                fixture.join(dirname).join(".ai").join(name),
            )?;
        }
    }
    let config: toml::Value =
        toml::from_str(&fs::read_to_string(a_path.join(".ai/cockpit.toml"))?)?;
    let repository_id = config
        .get("repository_id")
        .and_then(toml::Value::as_str)
        .context("attached repository identity is not observable")?;
    trace.next("start");
    super::start_work_items(binary, &fixture)?;
    trace.next("interface");
    let mut report = super::current_interface(binary, &a_path)?;
    let digest = coordination_receipt::binary_digest(binary)?;
    let version = env!("CARGO_PKG_VERSION");
    ensure!(
        report["currentRuntimeDigest"] == digest && report["currentRuntimeVersion"] == version,
        "the observed interface does not match the candidate binary"
    );
    let runtime = json!({"schemaVersion": 1, "runtimeVersion": version, "runtimeDigest": digest,
        "capability": "observed_environment_drift_v1"});
    trace.next("serial");
    let serial = observe_serial(binary, &fixture.join("serial-root"))?;
    trace.next("registration");
    let a = Worktree::observe(&fixture, "wi-a", "WI-A", "required-check-a", "true", &[])?;
    let b = Worktree::observe(
        &fixture,
        "wi-b",
        "WI-B",
        "required-check",
        MARKER_PROGRAM,
        &[],
    )?;
    let c = Worktree::observe(&fixture, "wi-c", "WI-C", "unrelated-check", "env", &[])?;
    let input_a = fixture.join("registration-a.json");
    write_json(&input_a, &a.registration(repository_id, &runtime, 1))?;
    let mut owner_registration = b.registration(repository_id, &runtime, 1);
    if reusable {
        owner_registration["declaration"]["compositionVerification"]["reusableNodes"] =
            json!([a.node]);
    }
    write_json(&fixture.join("registration-b.json"), &owner_registration)?;
    write_json(
        &fixture.join("registration-c.json"),
        &c.registration(repository_id, &runtime, 1),
    )?;
    write_json(
        &fixture.join("event.json"),
        &json!({
            "schemaVersion": 1, "eventId": INITIAL_EVENT, "repositoryId": repository_id,
            "workItemId": c.id, "generation": 1, "kind": "impact", "source": "process-acceptance", "evidenceRefs": []
        }),
    )?;
    let registered = super::register_and_inspect(binary, &fixture, INITIAL_EVENT)?;
    ensure!(
        registered.as_u64() == Some(linked as u64),
        "registration count differs from Git worktrees"
    );
    trace.next("first-composition");
    let target = git_text(&root, &["rev-parse", "refs/heads/main"])?;
    trace.next("first-composition-input");
    let mut dependent_input = composition(
        &b,
        &[&a, &b],
        &fixture.join("caller-state"),
        repository_id,
        &target,
        &runtime,
        "process-composition",
    );
    let dependent_path = fixture.join("composition.json");
    if reusable {
        let timeout_to_seed_predecessor_cache = 60;
        dependent_input["timeoutSeconds"] = json!(timeout_to_seed_predecessor_cache);
    }
    trace.next("first-composition-write");
    write_json(&dependent_path, &dependent_input)?;
    let first_raw = super::dependent_result(binary, &fixture, "dependent_first", Some(&mut trace))?;
    trace.next("first-composition-decode");
    let first: Value = serde_json::from_slice(&first_raw)?;
    trace.next("first-receipt");
    let preconditions = first["result"]["preconditions"]
        .as_array()
        .context("missing observed composition preconditions")?;
    ensure!(
        preconditions.len() == 3
            && [
                "registration-identity-observed",
                "composition-target-observed",
                "required-checks-covered"
            ]
            .iter()
            .all(|name| preconditions
                .iter()
                .any(|item| item["name"].as_str() == Some(*name) && item["satisfied"] == true)),
        "composition receipt lacks the Runtime's observed admission conditions"
    );
    verify_native_marker(&marker, &first["result"])?;
    fs::remove_file(&marker)?;
    if reusable {
        dependent_input["timeoutSeconds"] = json!(30);
        write_json(&dependent_path, &dependent_input)?;
    }
    let registration_bytes = fs::read(&input_a)?;
    let dependent_bytes = fs::read(&dependent_path)?;

    trace.next("drift-prepare");
    let cargo_manifest = a.root.join("Cargo.toml");
    let mut manifest = fs::read(&cargo_manifest)?;
    manifest.extend_from_slice(b"\n# observed environment drift\n");
    fs::write(cargo_manifest, manifest)?;
    let drift = fixture.join("environment-drift.json");
    write_json(
        &drift,
        &json!({"schemaVersion": 1, "workItemId": a.id, "expectedGeneration": 1}),
    )?;
    let inspect = || {
        output_json(&mut runtime_call(
            binary,
            &root,
            &["work-item", "coordination", "inspect"],
        ))
    };
    trace.next("drift-cli");
    let before = inspect()?;
    let check = output_json(
        runtime_call(
            binary,
            &b.root,
            &["work-item", "coordination", "check-environment-drift"],
        )
        .arg("--input")
        .arg(&drift),
    )?;
    ensure!(
        check["pending"] == true,
        "CLI did not observe dependency drift"
    );
    trace.next("drift-mcp-check");
    let mcp_check = mcp_drift(binary, &b.root, "check")?;
    ensure!(
        mcp_check == json!({"pending": true, "writePerformed": false})
            && inspect()?["events"] == before["events"],
        "drift query did not preserve event state"
    );
    trace.next("drift-mcp-record");
    let mcp_record = mcp_drift(binary, &b.root, "record")?;
    let event = mcp_record["result"]["eventId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .context("MCP drift record returned no event ID")?;
    trace.next("drift-retry");
    let retry = output_json(
        runtime_call(
            binary,
            &a.root,
            &["work-item", "coordination", "record-environment-drift"],
        )
        .arg("--input")
        .arg(&drift),
    )?;
    ensure!(
        retry["result"]["eventId"].as_str() == Some(event)
            && fs::read(&input_a)? == registration_bytes
            && fs::read(&dependent_path)? == dependent_bytes,
        "drift retry was not idempotent"
    );
    trace.next("drift-denial");
    let denied = runtime_call(binary, &b.root, &["work-item", "composition"])
        .args(["--id", b.id, "--generation", "1", "--input"])
        .arg(&dependent_path)
        .output()?;
    ensure!(
        !denied.status.success() && !marker.exists(),
        "recorded drift did not stop the dependent command"
    );

    write_json(
        &fixture.join("unrelated-composition.json"),
        &composition(
            &c,
            &[&c],
            &fixture.join("caller-state-c"),
            repository_id,
            &target,
            &runtime,
            "unrelated-composition",
        ),
    )?;
    trace.next("head-change");
    let prior_provider_head = git_text(&a.root, &["rev-parse", "HEAD"])?;
    git_text(
        &a.root,
        &[
            "commit",
            "--allow-empty",
            "-qm",
            "independent provider progress",
        ],
    )?;
    ensure!(git_text(&a.root, &["rev-parse", "HEAD"])? != prior_provider_head);
    ensure!(
        inspect()?["staleHeadRegistrations"][a.id]["head"] == prior_provider_head,
        "known stale provider must be visible without treating old registration as current"
    );
    trace.next("head-hold");
    let held = runtime_call(binary, &b.root, &["work-item", "composition"])
        .args(["--id", b.id, "--generation", "1", "--input"])
        .arg(&dependent_path)
        .output()?;
    ensure!(
        !held.status.success()
            && String::from_utf8_lossy(&held.stderr)
                .contains("registration_head_refresh_required:WI-A")
            && !marker.exists(),
        "a known provider HEAD drift must hold actual dependent execution before spawn: {:?}",
        held
    );
    trace.next("head-outcome");
    let outcome = output_json(&mut runtime_call(
        binary,
        &b.root,
        &["work-item", "outcome", "--id", b.id, "--json"],
    ))?;
    ensure!(
        outcome["collaboration"]["state"] == "blocked"
            && outcome["collaboration"]["nextAction"]
                .as_str()
                .is_some_and(|action| action.contains("current HEAD and generation")),
        "dependent Outcome must name the next legal recovery: {outcome}"
    );
    trace.next("unrelated");
    let observations = super::observe_unrelated_compositions(binary, &fixture)?;
    git_text(&a.root, &["reset", "--soft", &prior_provider_head])?;
    let [unrelated, repeated, changed] = observations.as_slice() else {
        anyhow::bail!("expected three unrelated composition receipts")
    };
    trace.next("recovery-register");
    let provider_next = fixture.join("registration-a-generation-2.json");
    write_json(&provider_next, &a.registration(repository_id, &runtime, 2))?;
    checked(
        runtime_call(binary, &a.root, &["work-item", "coordination", "register"])
            .arg("--input")
            .arg(&provider_next),
    )?;
    trace.next("recovery-mcp");
    let recovery = recovery_observation::observe(binary, &b.root, event)?;
    dependent_input["binding"]["bindingId"] = json!("post-recovery-composition");
    write_json(&dependent_path, &dependent_input)?;
    trace.next("recovery-compose");
    let recovered: Value =
        serde_json::from_slice(&super::observe_recovered_composition(binary, &fixture)?)?;
    verify_native_marker(&marker, &recovered["result"])?;
    let inventory = inventory_observation::observe(
        binary,
        &fixture,
        INITIAL_EVENT,
        inventory_observation::Stage::Recovered {
            event_id: event,
            receipt: &recovery,
        },
    )?;
    trace.next("recovery-receipt");
    let receipt = &recovered["result"];
    let recovered_scope = &receipt["supervisorReceipt"]["registeredScope"];
    ensure!(
        recovered_scope["ownerWorkItemId"] == b.id
            && recovered_scope["participantGenerations"] == json!({a.id: 2, b.id: 1}),
        "original observed receipt must bind every participant generation: {recovered_scope}"
    );
    let prior_id = receipt["attemptId"]
        .as_str()
        .context("missing recovered attempt ID")?;
    let prior_path = root
        .join(".git/.ai-cockpit/coordination/v1/compositions")
        .join(format!(
            "composition-{}.json",
            hex::encode(prior_id.as_bytes())
        ));
    let prior_bytes = fs::read(&prior_path)?;
    let applicability = || {
        let outcome = output_json(&mut runtime_call(
            binary,
            &b.root,
            &["work-item", "outcome", "--id", b.id, "--json"],
        ))?;
        Ok::<_, anyhow::Error>(outcome["collaboration"]["compositionApplicability"].clone())
    };
    ensure!(applicability()? == "current");
    trace.next("generation-change");
    let same_content_new_generation = fixture.join("registration-a-generation-3.json");
    write_json(
        &same_content_new_generation,
        &a.registration(repository_id, &runtime, 3),
    )?;
    checked(
        runtime_call(binary, &a.root, &["work-item", "coordination", "register"])
            .arg("--input")
            .arg(&same_content_new_generation),
    )?;
    ensure!(
        applicability()? == "stale" && fs::read(&prior_path)? == prior_bytes,
        "an old result must remain readable but not current after an exact generation-only advance"
    );
    fs::remove_file(&marker)?;
    let start_current_candidate = || {
        output_json(
            runtime_call(binary, &b.root, &["work-item", "composition"])
                .args(["--id", b.id, "--generation", "1", "--input"])
                .arg(&dependent_path),
        )
    };
    trace.next("generation-compose");
    let current = start_current_candidate()?;
    ensure!(
        current["result"]["passed"] == true
            && current["result"]["attemptId"] != prior_id
            && current["result"]["binding"]["participantHeads"]
                == receipt["binding"]["participantHeads"]
            && current["result"]["binding"]["contractDigests"]
                == receipt["binding"]["contractDigests"]
            && current["result"]["supervisorReceipt"]["registeredScope"]["participantGenerations"]
                == json!({a.id: 3, b.id: 1})
            && applicability()? == "current"
            && fs::read(&prior_path)? == prior_bytes,
        "only an admitted new attempt is current, without rewriting original evidence: {current}"
    );
    trace.next("generation-reuse");
    if reusable {
        verify_bound_cache_hit(
            receipt,
            &current["result"],
            json!({a.id: 3, b.id: 1}),
            a.node,
            &marker,
        )?;
        fs::remove_file(&marker)?;
        let same_generation = start_current_candidate()?;
        verify_bound_cache_hit(
            &current["result"],
            &same_generation["result"],
            json!({a.id: 3, b.id: 1}),
            a.node,
            &marker,
        )?;
        ensure!(
            applicability()? == "current" && fs::read(&prior_path)? == prior_bytes,
            "same-generation cache reuse must retain the original receipt"
        );
    } else {
        ensure!(current["result"]["processesSpawned"] == 2);
        verify_native_marker(&marker, &current["result"])?;
    }
    trace.next("assemble");
    let schema_digest = digest_json(&report["mcpCoordinationSchema"])?;
    let observations = json!({
        "state": "passed", "linkedWorktrees": linked,
        "registrations": inventory["registrations"], "deduplicatedEvents": inventory["deduplicatedEvents"],
        "firstCompositionProcesses": first["result"]["processesSpawned"],
        "secondCompositionProcesses": repeated["result"]["processesSpawned"],
        "environmentDriftCheckPending": check["pending"],
        "mcpEnvironmentDriftReadOnly": mcp_check["writePerformed"] == false,
        "mcpEnvironmentDriftEventId": event, "affectedProcessDeniedBeforeSpawn": !denied.status.success(),
        "unrelatedProcessContinued": unrelated["result"]["processesSpawned"] == cockpit_cli::cross_wi_acceptance::SEPARATE_PROCESSES,
        "changedEnvironmentReexecutedUnrelatedCheck": changed["result"]["processesSpawned"] == cockpit_cli::cross_wi_acceptance::SEPARATE_PROCESSES,
        "recoveryRecorded": inventory["recoveryRecorded"],
        "postRecoveryProcesses": recovered["result"]["processesSpawned"],
        "mcpCoordinationSchemaDigest": schema_digest, "ordinaryWorkItemGuideChecks": guides,
        "serialAllowedWithoutParallelDeclaration": serial["passed"], "serialAdmissionObserved": true,
        "serialProcesses": serial["processesSpawned"], "undeclaredParallelLeaseRejected": true
    });
    let entries = report
        .as_object_mut()
        .context("current interface report is not an object")?;
    entries.extend(
        observations
            .as_object()
            .context("coordination report is not an object")?
            .clone(),
    );
    trace.finish();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_marker_is_tracked_and_only_its_child_creates_the_file() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let fixture = temporary
            .path()
            .canonicalize()?
            .join("fixture with ' punctuation");
        let root = fixture.join("root");
        let linked = fixture.join("linked");
        let marker = fixture.join("environment-command-started");
        fs::create_dir_all(&root)?;
        prepare_marker_fixture(&root, &marker)?;
        ensure!(
            root.join("coordination-marker.exe").is_file(),
            "native marker was not staged"
        );
        ensure!(!marker.try_exists()?, "parent must not write the marker");
        for args in [
            &["init", "-q"][..],
            &["config", "user.email", "acceptance@example.invalid"],
            &["config", "user.name", "Acceptance"],
            &["add", "."],
            &["commit", "-qm", "track native fixture"],
        ] {
            checked(git(&root).args(args))?;
        }
        checked(
            git(&root)
                .args(["worktree", "add", "-q", "--detach"])
                .arg(&linked),
        )?;
        let mut child = Command::new(linked.join("coordination-marker.exe"));
        child.current_dir(&linked);
        checked(&mut child)?;
        assert_eq!(fs::read(&marker)?, b"native coordination marker\n");
        ensure!(
            !child.output()?.status.success(),
            "duplicate marker execution must not overwrite the first marker"
        );
        assert_eq!(fs::read(marker)?, b"native coordination marker\n");
        Ok(())
    }
}
