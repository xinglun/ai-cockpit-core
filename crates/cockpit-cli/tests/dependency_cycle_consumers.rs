#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, ConsumedOutcome, ENVIRONMENT_DRIFT_CAPABILITY,
    IntegrationResponsibility, OutcomeStage, ProvidedOutcome, RuntimeCapabilityBinding,
    WorktreeRegistration,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

const A: &str = "WI-CYCLE-A";
const B: &str = "WI-CYCLE-B";
const C: &str = "WI-INDEPENDENT-C";
const D: &str = "WI-CONSUMER-D";

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn cli(binary: &str, repo: &Path, args: &[&str]) -> Output {
    Command::new(binary)
        .args(args)
        .arg("--repo")
        .arg(repo)
        .output()
        .unwrap()
}

fn ok(output: Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

fn mcp(binary: &str, repo: &Path, id: &str) -> Value {
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"work_item_outcome","arguments":{"workItemId":id}}})
    )
    .unwrap();
    let response = ok(child.wait_with_output().unwrap());
    assert_eq!(response["result"]["isError"], false, "{response}");
    response["result"]["structuredContent"].clone()
}

fn register(
    binary: &str,
    repo: &Path,
    id: &str,
    target: Option<&str>,
    runtime: &RuntimeCapabilityBinding,
) -> WorktreeRegistration {
    ok(cli(
        binary,
        repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "dependency cycle fixture",
            "--goal",
            "verify independent dependency admission",
            "--scope",
            "README.md",
            "--scope",
            "target/**",
            "--authority",
            "authorized",
            "--acceptance",
            "check native admission boundaries",
        ],
    ));
    fs::create_dir_all(repo.join("target")).unwrap();
    fs::write(repo.join("target/api.json"), b"{\"api\":1}\n").unwrap();
    let topo = GitRepository::discover(repo).unwrap().topology().unwrap();
    let mut contract: Value = serde_json::from_slice(
        &fs::read(repo.join(format!(".ai/work-items/active/{id}.contract.json"))).unwrap(),
    )
    .unwrap();
    contract["verification"] = json!([{"check":format!("true {id}"),"required":true}]);
    fs::write(
        repo.join(format!(".ai/work-items/active/{id}.contract.json")),
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    let head = topo.head.unwrap();
    let registration = WorktreeRegistration {
        schema_version: 1,
        repository_id: cockpit_repository::repository_id(repo),
        work_item_id: id.into(),
        contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
        worktree_path: topo.repository_root.to_string_lossy().into_owned(),
        branch: topo.branch.unwrap(),
        head: head.clone(),
        generation: 1,
        declaration: CollaborationDeclaration {
            provided_outcomes: vec![ProvidedOutcome {
                outcome_id: "api".into(),
                interface_contract: "v1".into(),
                behavior_contract: "stable response".into(),
                published_head: head,
                stage: OutcomeStage::ComposableHead,
                evidence_refs: vec!["target/api.json".into()],
            }],
            consumed_outcomes: target
                .into_iter()
                .map(|provider| ConsumedOutcome {
                    provider_work_item_id: provider.into(),
                    outcome_id: "api".into(),
                    minimum_stage: OutcomeStage::ComposableHead,
                    verification_required: false,
                })
                .collect(),
            integration_responsibility: IntegrationResponsibility {
                responsible_work_item_id: id.into(),
                target_branch: "main".into(),
                composition_order: Vec::new(),
                rationale: "native dependency closure".into(),
            },
            ..Default::default()
        },
        runtime: runtime.clone(),
        environment: None,
    };
    let input = repo.join("target/registration.json");
    fs::write(&input, serde_json::to_vec(&registration).unwrap()).unwrap();
    ok(cli(
        binary,
        repo,
        &[
            "work-item",
            "coordination",
            "register",
            "--input",
            input.to_str().unwrap(),
        ],
    ));
    registration
}

#[test]
fn real_cycle_members_and_dependents_are_blocked_but_unrelated_work_item_can_continue() {
    let temp = tempfile::tempdir().unwrap();
    let runtime = pin_fixture_cli(temp.path());
    let binary = runtime.as_str();
    let root = temp.path().join("repo");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.invalid"]);
    fs::write(root.join("README.md"), "dependency graph fixture\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "base"]);
    ok(cli(binary, &root, &["attach"]));
    git(&root, &["add", "-f", ".ai"]);
    git(&root, &["commit", "-qm", "attached base"]);
    let runtime = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        runtime_digest: cockpit_core::Digest::sha256_bytes(&fs::read(binary).unwrap()),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    };
    let mut rows = Vec::new();
    for (id, branch, dependency) in [
        (B, "codex/cycle-b", Some(A)),
        (A, "codex/cycle-a", Some(B)),
        (D, "codex/consumer-d", Some(B)),
        (C, "codex/independent-c", None),
    ] {
        let worktree = temp.path().join(id);
        git(
            &root,
            &["worktree", "add", "-qb", branch, worktree.to_str().unwrap()],
        );
        let registration = register(binary, &worktree, id, dependency, &runtime);
        if id == B {
            let published = ok(cli(
                binary,
                &worktree,
                &[
                    "work-item",
                    "coordination",
                    "publish-outcome",
                    "--id",
                    B,
                    "--generation",
                    "1",
                    "--outcome-id",
                    "api",
                ],
            ));
            assert_eq!(
                published["result"]["kind"], "outcome_published",
                "{published}"
            );
        }
        rows.push((id, worktree, registration));
    }
    let inspector = ok(cli(
        binary,
        &root,
        &["work-item", "coordination", "inspect"],
    ));
    assert_eq!(
        inspector["cycles"].as_array().unwrap().len(),
        1,
        "{inspector}"
    );
    let mut reported = Vec::new();
    for (id, worktree, _) in &rows {
        let status = ok(cli(
            binary,
            worktree,
            &["work-item", "outcome", "--id", id, "--json"],
        ));
        let mcp_status = mcp(binary, worktree, id);
        let resume = ok(cli(
            binary,
            worktree,
            &[
                "work-item",
                "coordination",
                "resume",
                "--id",
                id,
                "--generation",
                "1",
            ],
        ));
        reported.push((*id, status, mcp_status, resume["result"].clone()));
    }
    for (id, status, mcp, admission) in &reported {
        let outcome = &status["collaboration"];
        eprintln!("id={id}, admission={admission}, outcome={outcome}");
        assert_eq!(outcome, &mcp["collaboration"], "{id}");
        assert_eq!(admission["allowed"], *id == C, "{id}: {admission}");
        assert_eq!(
            outcome["state"],
            if *id == C { "allowed" } else { "blocked" }
        );
        assert_eq!(outcome["humanDecisionRequired"], *id != C);
        if *id != C {
            let next = outcome["nextAction"].as_str().unwrap();
            assert!(
                next.contains("owners of the affected dependency cycle")
                    && next.contains("register the corrected generation")
                    && next.contains("Do not retry"),
                "{next}"
            );
            assert!(mcp["humanHandoff"].as_str().unwrap().contains(next));
        }
        if *id == D {
            assert!(
                admission["blockers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|reason| {
                        reason.as_str().is_some_and(|value| {
                            value.starts_with(&format!("dependency_cycle_upstream:{B}:"))
                        })
                    }),
                "{admission}"
            );
        }
    }
    #[cfg(target_os = "linux")]
    verify_composition_routes(binary, &rows, &runtime);
}

#[cfg(target_os = "linux")]
fn verify_composition_routes(
    binary: &str,
    rows: &[(&str, std::path::PathBuf, WorktreeRegistration)],
    runtime: &RuntimeCapabilityBinding,
) {
    use cockpit_protocol::CompositionBinding;
    use cockpit_verification::{
        CompositionCommand, CompositionIdentity, CompositionInput, CompositionPrecondition,
        composition_commands_digest,
    };
    for (id, path, owner) in rows {
        let participants = rows
            .iter()
            .filter(|(candidate, _, _)| match *id {
                C => *candidate == C,
                D => matches!(*candidate, A | B | D),
                _ => matches!(*candidate, A | B),
            })
            .map(|(_, _, row)| row)
            .collect::<Vec<_>>();
        let commands = participants
            .iter()
            .map(|row| CompositionCommand {
                node_id: row.work_item_id.clone(),
                program: "true".into(),
                args: vec![row.work_item_id.clone()],
                depends_on: Vec::new(),
                environment: Default::default(),
                input_paths: vec!["README.md".into()],
                covered_scenarios: Vec::new(),
                covered_constraints: Vec::new(),
            })
            .collect::<Vec<_>>();
        let input = CompositionInput {
            repository_root: path.clone(),
            state_dir: path.join("target/composition-unused"),
            binding: CompositionBinding {
                schema_version: 1,
                repository_id: owner.repository_id.clone(),
                binding_id: format!("{id}-composition"),
                target_branch: "main".into(),
                target_sha: owner.head.clone(),
                participant_work_items: participants
                    .iter()
                    .map(|r| r.work_item_id.clone())
                    .collect(),
                participant_heads: participants.iter().map(|r| r.head.clone()).collect(),
                contract_digests: participants
                    .iter()
                    .map(|r| r.contract_digest.clone())
                    .collect(),
                verifier: runtime.clone(),
            },
            identity: CompositionIdentity {
                command_digest: composition_commands_digest(&commands),
                ..Default::default()
            },
            reusable_node_ids: Vec::new(),
            commands,
            preconditions: vec![CompositionPrecondition::satisfied("live graph fixture")],
            timeout_seconds: 30,
        };
        let file = path.join("target/composition.json");
        fs::write(&file, serde_json::to_vec(&input).unwrap()).unwrap();
        let output = cli(
            binary,
            path,
            &[
                "work-item",
                "composition",
                "--id",
                id,
                "--generation",
                "1",
                "--input",
                file.to_str().unwrap(),
            ],
        );
        if *id == C {
            let passed = ok(output);
            assert_eq!(passed["result"]["passed"], true, "{passed}");
            assert_eq!(passed["result"]["processesSpawned"], 1, "{passed}");
        } else {
            assert!(!output.status.success(), "{id}: {output:?}");
            let detail = String::from_utf8_lossy(&output.stderr);
            let code = if *id == D {
                "dependency_cycle_upstream:"
            } else {
                "dependency_cycle:"
            };
            assert!(detail.contains(code), "{id}: {detail}");
        }
    }
}
