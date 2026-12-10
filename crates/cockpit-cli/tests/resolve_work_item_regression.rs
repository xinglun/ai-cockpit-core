#![cfg(unix)]

use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

#[path = "support/native_fixture.rs"]
mod native_fixture;

const ROUTE_PROCESS_FIXTURE: &str = r#"
use std::{env, ffi::OsStr, fs, path::Path, process::exit};

fn main() {
    let mut args = env::args_os();
    let executable = args.next().expect("fixture executable name");
    match Path::new(&executable).file_name().and_then(OsStr::to_str) {
        Some("cargo") => {
            let marker = env::var_os("LINEAGE_PACKAGE_MARKER").expect("package launch marker");
            fs::write(marker, b"launched\n").expect("record fixture package launch");
            exit(99);
        }
        Some("gh") => {
            let Ok(scenario) = env::var("COCKPIT_TEST_GH_SCENARIO") else {
                exit(95);
            };
            match (args.next().as_deref(), scenario.as_str()) {
                (Some(operation), "empty") if operation == OsStr::new("api") => {}
                (Some(operation), "merged") if operation == OsStr::new("api") => {
                    println!("https://github.com/example/repo/pull/7\tcodex/test-route");
                }
                _ => {
                    eprintln!("unexpected fake gh invocation");
                    exit(1);
                }
            }
        }
        _ => panic!("unexpected fixture executable: {executable:?}"),
    }
}
"#;

fn fixture_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env("GIT_CONFIG_COUNT", "2")
        .env("GIT_CONFIG_KEY_0", "maintenance.autoDetach")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_CONFIG_KEY_1", "gc.autoDetach")
        .env("GIT_CONFIG_VALUE_1", "false")
        .env("GIT_ALLOW_PROTOCOL", "file");
    command
}

fn git(args: &[&str]) -> Vec<u8> {
    let output = fixture_command("git").args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    output.stdout
}

fn jq_bytes(args: &[&str]) -> Vec<u8> {
    let output = Command::new("jq").args(args).output().unwrap();
    assert!(output.status.success(), "jq {args:?}: {output:?}");
    output.stdout
}

fn digest(mut bytes: Vec<u8>, with_prefix: bool, canonical: bool) -> String {
    if canonical {
        bytes.retain(|byte| *byte != b'\n');
    }
    let digest = hex::encode(Sha256::digest(bytes));
    if with_prefix {
        format!("sha256:{digest}")
    } else {
        digest
    }
}

#[test]
fn offline_work_item_resolution_routes_preserve_bindings_and_refusals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let fixture = workspace.path().to_str().unwrap();
    let repo = workspace.path().join("repo");
    let fake_bin = workspace.path().join("fake-bin");
    fs::create_dir(&fake_bin).unwrap();
    let native_fixture = native_fixture::compile(
        workspace.path(),
        "route-process-fixture",
        ROUTE_PROCESS_FIXTURE,
    );
    fs::hard_link(&native_fixture, fake_bin.join("gh")).expect("install native gh fixture");
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let invoke = |args: &[&str], env: &[(&str, &str)], accepted: bool| {
        let mut paths = Vec::new();
        if env.iter().any(|(key, _)| *key == "LINEAGE_PACKAGE_MARKER") {
            paths.push(workspace.path().join("lineage-bin"));
        }
        paths.push(fake_bin.clone());
        paths.extend(std::env::split_paths(&inherited));
        let mut command = fixture_command(env!("CARGO_BIN_EXE_ai-cockpit"));
        command.arg("__resolve-work-item");
        for key in [
            "COCKPIT_TEST_GH_SCENARIO",
            "GH_TOKEN",
            "GITHUB_REPOSITORY",
            "GITHUB_REF",
            "GITHUB_REF_NAME",
        ] {
            command.env_remove(key);
        }
        let output = command
            .envs(env.iter().copied())
            .env("PATH", std::env::join_paths(paths).unwrap())
            .arg("--repo")
            .arg(&repo)
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            accepted,
            "resolve {args:?}: {output:?}"
        );
    };
    let lineage_reject = |case: &str, head: &str, branch: &str, pr: &str, marker: &str| {
        if Path::new(marker).exists() {
            fs::remove_file(marker).unwrap();
        }
        let output = format!("{fixture}/lineage-{case}.json");
        invoke(
            &[
                "--event",
                "pull_request",
                "--head",
                head,
                "--pr-head-ref",
                branch,
                "--pr-url",
                pr,
                "--output",
                &output,
            ],
            &[("LINEAGE_PACKAGE_MARKER", marker)],
            false,
        );
        jq_bytes(&[
            "-e",
            r#".state == "failed" and (.failureCode == "recovery_binding_invalid" or .failureCode == "work_item_contract_ambiguous" or .failureCode == "archive_manifest_digest_mismatch")"#,
            &output,
        ]);
        assert!(
            !Path::new(marker).exists(),
            "package subprocess started for rejected lineage: {case}"
        );
    };
    git(&["init", "-q", &format!("{fixture}/repo")]);
    git(&[
        "-C",
        &format!("{fixture}/repo"),
        "config",
        "user.name",
        "Work Item Resolution Test",
    ]);
    git(&[
        "-C",
        &format!("{fixture}/repo"),
        "config",
        "user.email",
        "work-item-resolution@example.invalid",
    ]);
    fs::create_dir_all(format!("{fixture}/repo/.ai/work-items/active")).unwrap();
    fs::create_dir_all(format!("{fixture}/repo/.ai/decisions")).unwrap();
    fs::write(
        format!("{fixture}/repo/.ai/agent-interface.json"),
        "{\"repositoryId\":\"fixture-repository\"}\n",
    )
    .unwrap();
    git(&["-C", &format!("{fixture}/repo"), "add", "."]);
    git(&["-C", &format!("{fixture}/repo"), "commit", "-qm", "base"]);
    let base = String::from_utf8(git(&[
        "-C",
        &format!("{fixture}/repo"),
        "rev-parse",
        "HEAD",
    ]))
    .unwrap();
    let base = base.trim();
    fs::write(format!("{fixture}/repo/README.md"), "head\n").unwrap();
    git(&["-C", &format!("{fixture}/repo"), "add", "README.md"]);
    git(&["-C", &format!("{fixture}/repo"), "commit", "-qm", "head"]);
    let head = String::from_utf8(git(&[
        "-C",
        &format!("{fixture}/repo"),
        "rev-parse",
        "HEAD",
    ]))
    .unwrap();
    let head = head.trim();
    let empty_inventory_output = &format!("{fixture}/empty-inventory.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-NO-CONTRACT",
            "--source-work-item-id",
            "WI-SOURCE",
            "--output",
            empty_inventory_output,
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"contract_not_regular\" and .state == \"failed\"",
        empty_inventory_output,
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-TEST.contract.json"), format!("{{\n  \"workItemId\": \"WI-TEST\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"baseBranch\": \"main\",\n    \"baseRemote\": \"origin\",\n    \"branch\": \"codex/test-route\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/7\",\n    \"provider\": \"github\",\n    \"worktree\": \"{fixture}/repo\"\n  }},\n  \"predecessorWorkItemId\": \"WI-PREVIOUS\",\n  \"predecessorContractDigest\": \"sha256:previous\",\n  \"recoveryDecisionPath\": \".ai/decisions/WI-TEST.recovery.json\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    fs::write(format!("{fixture}/repo/.ai/decisions/WI-TEST.recovery.json"), "{\"decision\":\"successor\",\"predecessorWorkItemId\":\"WI-PREVIOUS\",\"successorWorkItemId\":\"WI-TEST\"}\n").unwrap();
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-SOURCE.contract.json"), format!("{{\n  \"workItemId\": \"WI-SOURCE\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{head}\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    let pull_request_output = &format!("{fixture}/pull-request.json");
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/test-route",
            "--pr-url",
            "https://github.com/example/repo/pull/7",
            "--output",
            pull_request_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".mode == \"pull_request\" and .workItemId == \"WI-TEST\" and .contractPath == \".ai/work-items/active/WI-TEST.contract.json\" and .baseRevision == $base",
        "--arg",
        "base",
        base,
        pull_request_output,
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-NO-RESOURCE.contract.json"), format!("{{\n  \"workItemId\": \"WI-NO-RESOURCE\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    let no_resource_output = &format!("{fixture}/no-resource-pull-request.json");
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/wi-no-resource",
            "--pr-url",
            "https://github.com/example/repo/pull/8",
            "--output",
            no_resource_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".mode == \"pull_request\" and .workItemId == \"WI-NO-RESOURCE\" and .selectionMethod == \"pull_request_branch_work_item\" and .contractPath == \".ai/work-items/active/WI-NO-RESOURCE.contract.json\"",
        no_resource_output,
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-PROVISIONAL.contract.json"), format!("{{\n  \"workItemId\": \"WI-PROVISIONAL\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"codex/wi-provisional\",\n    \"pullRequest\": \"pending\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/wi-provisional",
            "--pr-url",
            "https://github.com/example/repo/pull/11",
            "--output",
            &format!("{fixture}/provisional.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .selectionMethod == \"ordinary_repository_route\" and .workItemId == null",
        &format!("{fixture}/provisional.json"),
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-SHADOW.contract.json"), format!("{{\n  \"workItemId\": \"WI-SHADOW\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-SHADOW-BOUND.contract.json"), format!("{{\n  \"workItemId\": \"WI-SHADOW-BOUND\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"codex/wi-shadow\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/12\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/wi-shadow",
            "--pr-url",
            "https://github.com/example/repo/pull/13",
            "--output",
            &format!("{fixture}/shadow-conflict.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"work_item_branch_conflict\" and .state == \"failed\"",
        &format!("{fixture}/shadow-conflict.json"),
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-AMBIGUOUS.contract.json"), format!("{{\n  \"workItemId\": \"WI-AMBIGUOUS\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"codex/wi-ambiguous\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/14\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-AMBIGUOUS-ALT.contract.json"), format!("{{\n  \"workItemId\": \"WI-AMBIGUOUS-ALT\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"codex/wi-ambiguous\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/14\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/wi-ambiguous",
            "--pr-url",
            "https://github.com/example/repo/pull/14",
            "--output",
            &format!("{fixture}/ambiguous.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"work_item_contract_ambiguous\" and (.message | contains(\"WI-AMBIGUOUS\")) and (.message | contains(\"WI-AMBIGUOUS-ALT\"))",
        &format!("{fixture}/ambiguous.json"),
    ]);
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/wi-missing",
            "--pr-url",
            "https://github.com/example/repo/pull/10",
            "--output",
            &format!("{fixture}/unmatched.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .selectionMethod == \"ordinary_repository_route\" and .workItemId == null",
        &format!("{fixture}/unmatched.json"),
    ]);
    fs::rename(
        format!("{fixture}/repo/.ai/agent-interface.json"),
        format!("{fixture}/agent-interface-saved.json"),
    )
    .unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/wi-still-unmatched",
            "--pr-url",
            "https://github.com/example/repo/pull/10",
            "--output",
            &format!("{fixture}/unmatched-without-interface.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .selectionMethod == \"ordinary_repository_route\" and .workItemId == null",
        &format!("{fixture}/unmatched-without-interface.json"),
    ]);
    fs::rename(
        format!("{fixture}/agent-interface-saved.json"),
        format!("{fixture}/repo/.ai/agent-interface.json"),
    )
    .unwrap();
    fs::create_dir_all(format!("{fixture}/repo/.ai/work-items/archive")).unwrap();
    fs::copy(
        format!("{fixture}/repo/.ai/work-items/active/WI-TEST.contract.json"),
        format!("{fixture}/repo/.ai/work-items/archive/WI-TEST.contract.json"),
    )
    .unwrap();
    let collision_contract_digest = digest(
        fs::read(format!(
            "{fixture}/repo/.ai/work-items/archive/WI-TEST.contract.json"
        ))
        .unwrap(),
        true,
        false,
    );
    let collision_contract_digest = collision_contract_digest.as_str();
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-TEST.archive.json"), format!("{{\n  \"workItemId\": \"WI-TEST\",\n  \"state\": \"archived\",\n  \"files\": {{\n    \"contractPath\": \".ai/work-items/archive/WI-TEST.contract.json\",\n    \"contractDigest\": \"{collision_contract_digest}\"\n  }}\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/test-route",
            "--pr-url",
            "https://github.com/example/repo/pull/7",
            "--output",
            &format!("{fixture}/collision.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"work_item_contract_ambiguous\" and .state == \"failed\"",
        &format!("{fixture}/collision.json"),
    ]);
    let lineage_branch = "codex/lineage-route";
    let lineage_pr = "https://github.com/example/repo/pull/15";
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.contract.json"), format!("{{\n  \"workItemId\": \"WI-LINEAGE-PREV\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"{lineage_branch}\",\n    \"pullRequest\": \"{lineage_pr}\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    let lineage_predecessor_raw_digest = digest(
        fs::read(format!(
            "{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.contract.json"
        ))
        .unwrap(),
        true,
        false,
    );
    let lineage_predecessor_raw_digest = lineage_predecessor_raw_digest.as_str();
    let lineage_predecessor_contract_digest = digest(
        jq_bytes(&[
            "-cS",
            ".",
            &format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.contract.json"),
        ]),
        true,
        true,
    );
    let lineage_predecessor_contract_digest = lineage_predecessor_contract_digest.as_str();
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.archive.json"), format!("{{\n  \"workItemId\": \"WI-LINEAGE-PREV\",\n  \"state\": \"archived\",\n  \"files\": {{\n    \"contractPath\": \".ai/work-items/archive/WI-LINEAGE-PREV.contract.json\",\n    \"contractDigest\": \"{lineage_predecessor_raw_digest}\"\n  }}\n}}\n")).unwrap();
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-LINEAGE-NEXT.contract.json"), format!("{{\n  \"workItemId\": \"WI-LINEAGE-NEXT\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"{lineage_branch}\",\n    \"pullRequest\": \"{lineage_pr}\"\n  }},\n  \"predecessorWorkItemId\": \"WI-LINEAGE-PREV\",\n  \"predecessorContractDigest\": \"{lineage_predecessor_contract_digest}\",\n  \"recoveryDecisionPath\": \".ai/decisions/WI-LINEAGE-PREV.recovery.json\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    fs::write(format!("{fixture}/repo/.ai/decisions/WI-LINEAGE-PREV.recovery.json"), format!("{{\n  \"schemaVersion\": 1,\n  \"workItemId\": \"WI-LINEAGE-PREV\",\n  \"repositoryId\": \"fixture-repository\",\n  \"decision\": \"successor\",\n  \"predecessorWorkItemId\": \"WI-LINEAGE-PREV\",\n  \"predecessorContractDigest\": \"{lineage_predecessor_contract_digest}\",\n  \"successorWorkItemId\": \"WI-LINEAGE-NEXT\"\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            lineage_branch,
            "--pr-url",
            lineage_pr,
            "--output",
            &format!("{fixture}/lineage-active.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .selectionMethod == \"pull_request_binding\" and .workItemId == \"WI-LINEAGE-NEXT\" and .contractPath == \".ai/work-items/active/WI-LINEAGE-NEXT.contract.json\"",
        &format!("{fixture}/lineage-active.json"),
    ]);
    let lineage_bin = workspace.path().join("lineage-bin");
    fs::create_dir(&lineage_bin).unwrap();
    let lineage_cargo = lineage_bin.join("cargo");
    fs::hard_link(&native_fixture, &lineage_cargo).expect("install native package launch probe");
    let lineage_package_marker = &format!("{fixture}/lineage-package-launched");
    let probe = fixture_command(&lineage_cargo)
        .env("LINEAGE_PACKAGE_MARKER", lineage_package_marker)
        .output()
        .expect("exercise the package launch probe");
    assert_eq!(probe.status.code(), Some(99), "{probe:?}");
    assert_eq!(fs::read(lineage_package_marker).unwrap(), b"launched\n");
    fs::remove_file(lineage_package_marker).unwrap();
    let lineage_active_contract =
        &format!("{fixture}/repo/.ai/work-items/active/WI-LINEAGE-NEXT.contract.json");
    let lineage_decision = &format!("{fixture}/repo/.ai/decisions/WI-LINEAGE-PREV.recovery.json");
    fs::copy(
        lineage_active_contract,
        format!("{fixture}/lineage-active-original.json"),
    )
    .unwrap();
    fs::copy(
        lineage_decision,
        format!("{fixture}/lineage-decision-original.json"),
    )
    .unwrap();
    fs::rename(
        lineage_decision,
        format!("{fixture}/lineage-decision-missing.json"),
    )
    .unwrap();
    lineage_reject(
        "missing-decision",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::rename(
        format!("{fixture}/lineage-decision-missing.json"),
        lineage_decision,
    )
    .unwrap();
    fs::write(
        lineage_decision,
        jq_bytes(&[
            ".repositoryId = \"foreign-repository\"",
            &format!("{fixture}/lineage-decision-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "foreign-decision-repository",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-decision-original.json"),
        lineage_decision,
    )
    .unwrap();
    fs::write(
        lineage_decision,
        jq_bytes(&[
            ".successorWorkItemId = \"WI-OTHER\"",
            &format!("{fixture}/lineage-decision-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "wrong-decision-edge",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-decision-original.json"),
        lineage_decision,
    )
    .unwrap();
    fs::write(
        lineage_decision,
        jq_bytes(&[
            ".predecessorContractDigest = \"sha256:wrong\"",
            &format!("{fixture}/lineage-decision-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "wrong-decision-digest",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-decision-original.json"),
        lineage_decision,
    )
    .unwrap();
    fs::write(
        lineage_active_contract,
        jq_bytes(&[
            ".predecessorContractDigest = \"sha256:wrong\"",
            &format!("{fixture}/lineage-active-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "wrong-predecessor-digest",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-active-original.json"),
        lineage_active_contract,
    )
    .unwrap();
    fs::write(
        lineage_active_contract,
        jq_bytes(&[
            ".repositoryId = \"foreign-repository\"",
            &format!("{fixture}/lineage-active-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "foreign-successor-repository",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-active-original.json"),
        lineage_active_contract,
    )
    .unwrap();
    fs::write(
        lineage_active_contract,
        jq_bytes(&[
            ".recoveryDecisionPath = \".ai/decisions/../outside.json\"",
            &format!("{fixture}/lineage-active-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "unsafe-decision-path",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-active-original.json"),
        lineage_active_contract,
    )
    .unwrap();
    let lineage_predecessor_manifest =
        &format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.archive.json");
    fs::copy(
        lineage_predecessor_manifest,
        format!("{fixture}/lineage-predecessor-manifest-original.json"),
    )
    .unwrap();
    fs::write(
        lineage_predecessor_manifest,
        jq_bytes(&[
            ".files.contractDigest = \"sha256:wrong\"",
            &format!("{fixture}/lineage-predecessor-manifest-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "wrong-archive-anchor",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-predecessor-manifest-original.json"),
        lineage_predecessor_manifest,
    )
    .unwrap();
    fs::copy(
        lineage_active_contract,
        format!("{fixture}/repo/.ai/work-items/active/WI-LINEAGE-COMPETITOR.contract.json"),
    )
    .unwrap();
    lineage_reject(
        "competing-active-successor",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::remove_file(format!(
        "{fixture}/repo/.ai/work-items/active/WI-LINEAGE-COMPETITOR.contract.json"
    ))
    .unwrap();
    let lineage_archive =
        &format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.archive.json");
    let lineage_retirement =
        &format!("{fixture}/repo/.ai/decisions/WI-LINEAGE-PREV.retirement.json");
    fs::write(
        format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.summary.json"),
        "{}\n",
    )
    .unwrap();
    fs::write(
        format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.outcome.json"),
        "{}\n",
    )
    .unwrap();
    let summary_digest = digest(
        fs::read(format!(
            "{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.summary.json"
        ))
        .unwrap(),
        true,
        false,
    );
    let summary_digest = summary_digest.as_str();
    let outcome_digest = digest(
        fs::read(format!(
            "{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.outcome.json"
        ))
        .unwrap(),
        true,
        false,
    );
    let outcome_digest = outcome_digest.as_str();
    fs::write(lineage_archive, jq_bytes(&["--arg", "sd", summary_digest, "--arg", "od", outcome_digest, ".state=\"replaced\" | .protocolVersion=1 | .historicalEvidence=true | .closeRequired=false | .retirementDisposition=\"replaced\" | .successorWorkItemId=\"WI-LINEAGE-NEXT\" | .retirementReceiptPath=\".ai/decisions/WI-LINEAGE-PREV.retirement.json\" | .files.summaryPath=\".ai/work-items/archive/WI-LINEAGE-PREV.summary.json\" | .files.summaryDigest=$sd | .files.outcomePath=\".ai/work-items/archive/WI-LINEAGE-PREV.outcome.json\" | .files.outcomeDigest=$od", &format!("{fixture}/lineage-predecessor-manifest-original.json")])).unwrap();
    let manifest_digest = digest(jq_bytes(&["-cS", ".", lineage_archive]), true, true);
    let manifest_digest = manifest_digest.as_str();
    fs::write(lineage_retirement, jq_bytes(&["-n", "--arg", "md", manifest_digest, "--arg", "cd", lineage_predecessor_contract_digest, "--arg", "raw", lineage_predecessor_raw_digest, "--arg", "sd", summary_digest, "--arg", "od", outcome_digest, "{schemaVersion:1,decisionId:\"work-item-retirement\",disposition:\"replaced\",workItemId:\"WI-LINEAGE-PREV\",repositoryId:\"fixture-repository\",successorWorkItemId:\"WI-LINEAGE-NEXT\",contractDigest:$cd,verificationClaim:\"not_verified\",originalBytesPreserved:true,archiveManifestDigest:$md,runtimeVersion:\"fixture\",runtimeDigest:\"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",repositorySnapshotDigest:\"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",actor:\"agent:test\",authoritySource:\"fixture\",reason:\"fixture\",recordedAt:\"2026-01-01T00:00:00Z\",artifacts:{contract:{path:\".ai/work-items/archive/WI-LINEAGE-PREV.contract.json\",digest:$raw},summary:{path:\".ai/work-items/archive/WI-LINEAGE-PREV.summary.json\",digest:$sd},outcome:{path:\".ai/work-items/archive/WI-LINEAGE-PREV.outcome.json\",digest:$od}}}"])).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            lineage_branch,
            "--pr-url",
            lineage_pr,
            "--output",
            &format!("{fixture}/lineage-replaced.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .workItemId == \"WI-LINEAGE-NEXT\"",
        &format!("{fixture}/lineage-replaced.json"),
    ]);
    let lineage_decision_digest = digest(jq_bytes(&["-cS", ".", lineage_decision]), false, true);
    let lineage_decision_digest = lineage_decision_digest.as_str();
    let lineage_digest_decision =
        &format!(".ai/decisions/WI-LINEAGE-PREV.recovery.{lineage_decision_digest}.json");
    fs::copy(
        lineage_decision,
        format!("{fixture}/repo/{lineage_digest_decision}"),
    )
    .unwrap();
    fs::write(
        format!("{fixture}/lineage-digest-contract.json"),
        jq_bytes(&[
            "--arg",
            "p",
            lineage_digest_decision,
            ".recoveryDecisionPath=$p",
            lineage_active_contract,
        ]),
    )
    .unwrap();
    fs::copy(
        format!("{fixture}/lineage-digest-contract.json"),
        lineage_active_contract,
    )
    .unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            lineage_branch,
            "--pr-url",
            lineage_pr,
            "--output",
            &format!("{fixture}/lineage-digest.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .workItemId == \"WI-LINEAGE-NEXT\"",
        &format!("{fixture}/lineage-digest.json"),
    ]);
    fs::write(
        format!("{fixture}/repo/{lineage_digest_decision}"),
        jq_bytes(&[
            ".reason=\"tampered\"",
            &format!("{fixture}/lineage-decision-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "tampered-digest-decision",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-active-original.json"),
        lineage_active_contract,
    )
    .unwrap();
    fs::remove_file(format!("{fixture}/repo/{lineage_digest_decision}")).unwrap();
    fs::copy(
        lineage_retirement,
        format!("{fixture}/lineage-retirement-original.json"),
    )
    .unwrap();
    fs::write(
        lineage_retirement,
        jq_bytes(&[
            ".successorWorkItemId=\"WI-OTHER\"",
            &format!("{fixture}/lineage-retirement-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "replaced-wrong-successor",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::write(
        lineage_retirement,
        jq_bytes(&[
            ".archiveManifestDigest=\"sha256:wrong\"",
            &format!("{fixture}/lineage-retirement-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "replaced-tampered-manifest",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-retirement-original.json"),
        lineage_retirement,
    )
    .unwrap();
    fs::remove_file(lineage_retirement).unwrap();
    lineage_reject(
        "replaced-missing-retirement",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-predecessor-manifest-original.json"),
        lineage_archive,
    )
    .unwrap();
    let lineage_archived_successor =
        &format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-NEXT.contract.json");
    fs::rename(lineage_active_contract, lineage_archived_successor).unwrap();
    let lineage_successor_raw_digest =
        digest(fs::read(lineage_archived_successor).unwrap(), true, false);
    let lineage_successor_raw_digest = lineage_successor_raw_digest.as_str();
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-NEXT.archive.json"), format!("{{\n  \"workItemId\": \"WI-LINEAGE-NEXT\",\n  \"state\": \"archived\",\n  \"files\": {{\n    \"contractPath\": \".ai/work-items/archive/WI-LINEAGE-NEXT.contract.json\",\n    \"contractDigest\": \"{lineage_successor_raw_digest}\"\n  }}\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            lineage_branch,
            "--pr-url",
            lineage_pr,
            "--output",
            &format!("{fixture}/lineage-archived.json"),
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .selectionMethod == \"archived_contract_read_only\" and .workItemId == \"WI-LINEAGE-NEXT\" and .contractPath == \".ai/work-items/archive/WI-LINEAGE-NEXT.contract.json\"",
        &format!("{fixture}/lineage-archived.json"),
    ]);
    let lineage_predecessor_contract =
        &format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-PREV.contract.json");
    fs::copy(
        lineage_predecessor_contract,
        format!("{fixture}/lineage-predecessor-original.json"),
    )
    .unwrap();
    fs::write(
        lineage_predecessor_contract,
        jq_bytes(&[
            ".predecessorWorkItemId = \"WI-LINEAGE-NEXT\"",
            &format!("{fixture}/lineage-predecessor-original.json"),
        ]),
    )
    .unwrap();
    lineage_reject(
        "cyclic-archived-edge",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::copy(
        format!("{fixture}/lineage-predecessor-original.json"),
        lineage_predecessor_contract,
    )
    .unwrap();
    fs::copy(
        lineage_predecessor_contract,
        format!("{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-THIRD.contract.json"),
    )
    .unwrap();
    lineage_reject(
        "competing-archived-candidate",
        head,
        lineage_branch,
        lineage_pr,
        lineage_package_marker,
    );
    fs::remove_file(format!(
        "{fixture}/repo/.ai/work-items/archive/WI-LINEAGE-THIRD.contract.json"
    ))
    .unwrap();
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-ARCHIVED.contract.json"), format!("{{\n  \"workItemId\": \"WI-ARCHIVED\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"branch\": \"codex/archived-route\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/8\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    let archived_contract_digest = digest(
        fs::read(format!(
            "{fixture}/repo/.ai/work-items/archive/WI-ARCHIVED.contract.json"
        ))
        .unwrap(),
        true,
        false,
    );
    let archived_contract_digest = archived_contract_digest.as_str();
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-ARCHIVED.archive.json"), format!("{{\n  \"workItemId\": \"WI-ARCHIVED\",\n  \"state\": \"archived\",\n  \"files\": {{\n    \"contractPath\": \".ai/work-items/archive/WI-ARCHIVED.contract.json\",\n    \"contractDigest\": \"{archived_contract_digest}\"\n  }}\n}}\n")).unwrap();
    let archived_pull_request_output = &format!("{fixture}/archived-pull-request.json");
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/archived-route",
            "--pr-url",
            "https://github.com/example/repo/pull/8",
            "--output",
            archived_pull_request_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .mode == \"pull_request\" and .selectionMethod == \"archived_contract_read_only\" and .workItemId == \"WI-ARCHIVED\" and .contractPath == \".ai/work-items/archive/WI-ARCHIVED.contract.json\" and .baseRevision == $base and .sourceWorkItemId == .workItemId and .sourceContractPath == .contractPath and .sourceContractDigest == .contractDigest and .sourceBaseRevision == .baseRevision and .sourceSelectionMethod == \"same_as_governance\"",
        "--arg",
        "base",
        base,
        archived_pull_request_output,
    ]);
    let archived_dual_identity_output = &format!("{fixture}/archived-dual-identity.json");
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/archived-route",
            "--pr-url",
            "https://github.com/example/repo/pull/8",
            "--source-work-item-id",
            "WI-SOURCE",
            "--output",
            archived_dual_identity_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".workItemId == \"WI-ARCHIVED\" and .selectionMethod == \"archived_contract_read_only\" and .sourceWorkItemId == \"WI-SOURCE\" and .sourceContractPath == \".ai/work-items/active/WI-SOURCE.contract.json\" and .sourceSelectionMethod == \"explicit_source_work_item_id\" and .sourceContractDigest != .contractDigest",
        archived_dual_identity_output,
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-ARCHIVED-NO-RESOURCE.contract.json"), format!("{{\n  \"workItemId\": \"WI-ARCHIVED-NO-RESOURCE\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    let no_resource_contract_digest = digest(
        fs::read(format!(
            "{fixture}/repo/.ai/work-items/archive/WI-ARCHIVED-NO-RESOURCE.contract.json"
        ))
        .unwrap(),
        true,
        false,
    );
    let no_resource_contract_digest = no_resource_contract_digest.as_str();
    fs::write(format!("{fixture}/repo/.ai/work-items/archive/WI-ARCHIVED-NO-RESOURCE.archive.json"), format!("{{\n  \"workItemId\": \"WI-ARCHIVED-NO-RESOURCE\",\n  \"state\": \"archived\",\n  \"files\": {{\n    \"contractPath\": \".ai/work-items/archive/WI-ARCHIVED-NO-RESOURCE.contract.json\",\n    \"contractDigest\": \"{no_resource_contract_digest}\"\n  }}\n}}\n")).unwrap();
    let no_resource_pull_request_output =
        &format!("{fixture}/archived-no-resource-pull-request.json");
    invoke(
        &[
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            "codex/archived-no-resource",
            "--pr-url",
            "https://github.com/example/repo/pull/9",
            "--output",
            no_resource_pull_request_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .mode == \"pull_request\" and .selectionMethod == \"ordinary_repository_route\" and .contractPath == null and .workItemId == null",
        no_resource_pull_request_output,
    ]);
    let ordinary_push_output = &format!("{fixture}/ordinary-push.json");
    invoke(
        &[
            "--event",
            "push",
            "--head",
            head,
            "--output",
            ordinary_push_output,
        ],
        &[
            ("COCKPIT_TEST_GH_SCENARIO", "empty"),
            ("GH_TOKEN", "test-token"),
            ("GITHUB_REPOSITORY", "example/repo"),
            ("GITHUB_REF", "refs/heads/codex/wi-push-no-resource"),
            ("GITHUB_REF_NAME", "codex/wi-push-no-resource"),
        ],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .mode == \"merge\" and .selectionMethod == \"ordinary_repository_route\" and .contractPath == null and .workItemId == null and .baseRevision == null and .releaseSourceRevision == null",
        ordinary_push_output,
    ]);
    let tag_push_output = &format!("{fixture}/tag-push.json");
    invoke(
        &[
            "--event",
            "push",
            "--head",
            head,
            "--release-source-revision",
            base,
            "--output",
            tag_push_output,
        ],
        &[
            ("COCKPIT_TEST_GH_SCENARIO", "merged"),
            ("GH_TOKEN", "test-token"),
            ("GITHUB_REPOSITORY", "example/repo"),
            ("GITHUB_REF", "refs/tags/v0.2.91"),
            ("GITHUB_REF_NAME", "v0.2.91"),
        ],
        true,
    );
    jq_bytes(&[
        "-e",
        ".state == \"ready\" and .mode == \"tag_release\" and .selectionMethod == \"merged_pull_request_binding\" and .workItemId == \"WI-TEST\" and .releaseSourceRevision == $source",
        "--arg",
        "source",
        base,
        tag_push_output,
    ]);
    let recovery_output = &format!("{fixture}/recovery.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            recovery_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".mode == \"release_recovery\" and .workItemId == \"WI-TEST\" and .recoveryLineage == \"successor\" and .releaseSourceRevision == $source and .headRevision == $head",
        "--arg",
        "source",
        base,
        "--arg",
        "head",
        head,
        recovery_output,
    ]);
    let dual_identity_output = &format!("{fixture}/dual-identity.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            dual_identity_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".workItemId == \"WI-TEST\" and .contractPath == \".ai/work-items/active/WI-TEST.contract.json\" and .sourceWorkItemId == \"WI-SOURCE\" and .sourceContractPath == \".ai/work-items/active/WI-SOURCE.contract.json\" and .sourceBaseRevision == $source_base and .sourceSelectionMethod == \"explicit_source_work_item_id\" and .contractDigest != .sourceContractDigest",
        "--arg",
        "source_base",
        head,
        dual_identity_output,
    ]);
    let default_source_output = &format!("{fixture}/default-source.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--release-source-revision",
            base,
            "--output",
            default_source_output,
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"source_identity_required\" and .state == \"failed\"",
        default_source_output,
    ]);
    let post_release_missing_source_output = &format!("{fixture}/post-release-missing-source.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--post-release-acceptance",
            "true",
            "--reuse-run-id",
            "34698637044",
            "--work-item-id",
            "WI-TEST",
            "--release-source-revision",
            base,
            "--output",
            post_release_missing_source_output,
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"source_identity_required\" and .state == \"failed\"",
        post_release_missing_source_output,
    ]);
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--source-work-item-id",
            "WI-MISSING",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/missing-source.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"source_contract_not_regular\" and .state == \"failed\"",
        &format!("{fixture}/missing-source.json"),
    ]);
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--source-work-item-id",
            "WI-SOURCE",
            "--source-contract-path",
            ".ai/work-items/active/WI-TEST.contract.json",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/mismatched-source.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"source_work_item_id_mismatch\" and .state == \"failed\"",
        &format!("{fixture}/mismatched-source.json"),
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-STANDALONE.contract.json"), format!("{{\n  \"workItemId\": \"WI-STANDALONE\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"baseBranch\": \"main\",\n    \"baseRemote\": \"origin\",\n    \"branch\": \"codex/wi-standalone\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/15\",\n    \"provider\": \"github\",\n    \"worktree\": \"{fixture}/repo\"\n  }},\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    let standalone_output = &format!("{fixture}/standalone-retry.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-STANDALONE",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            standalone_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".mode == \"release_recovery\" and .workItemId == \"WI-STANDALONE\" and .recoveryLineage == \"standalone_retry\"",
        standalone_output,
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-RELEASE-NO-RESOURCE.contract.json"), format!("{{\n  \"workItemId\": \"WI-RELEASE-NO-RESOURCE\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-candidate",
            "true",
            "--work-item-id",
            "WI-RELEASE-NO-RESOURCE",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/release-without-resource.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"release_resource_context_missing\" and .state == \"failed\"",
        &format!("{fixture}/release-without-resource.json"),
    ]);
    fs::write(format!("{fixture}/repo/.ai/work-items/active/WI-PARTIAL.contract.json"), format!("{{\n  \"workItemId\": \"WI-PARTIAL\",\n  \"state\": \"implementation_active\",\n  \"repositoryId\": \"fixture-repository\",\n  \"baseRevision\": \"{base}\",\n  \"resourceContext\": {{\n    \"baseBranch\": \"main\",\n    \"baseRemote\": \"origin\",\n    \"branch\": \"codex/wi-partial\",\n    \"pullRequest\": \"https://github.com/example/repo/pull/16\",\n    \"provider\": \"github\",\n    \"worktree\": \"{fixture}/repo\"\n  }},\n  \"predecessorWorkItemId\": \"WI-PREVIOUS\",\n  \"scope\": [\"README.md\"]\n}}\n")).unwrap();
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--work-item-id",
            "WI-PARTIAL",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/partial-binding.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"recovery_binding_missing\" and .state == \"failed\"",
        &format!("{fixture}/partial-binding.json"),
    ]);
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--output",
            &format!("{fixture}/missing-id.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"work_item_id_required\" and .state == \"failed\"",
        &format!("{fixture}/missing-id.json"),
    ]);
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--post-release-acceptance",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/missing-reuse-run.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"reuse_run_id_required\" and .state == \"failed\"",
        &format!("{fixture}/missing-reuse-run.json"),
    ]);
    let close_only_output = &format!("{fixture}/close-only.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--post-release-acceptance",
            "true",
            "--close-only",
            "true",
            "--reuse-acceptance-run-id",
            "34728828164",
            "--work-item-id",
            "WI-TEST",
            "--release-source-revision",
            base,
            "--output",
            close_only_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".mode == \"close_only\" and .closeOnly == true and .reuseAcceptanceRunId == \"34728828164\" and .workItemId == \"WI-TEST\"",
        close_only_output,
    ]);
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--post-release-acceptance",
            "true",
            "--close-only",
            "true",
            "--work-item-id",
            "WI-TEST",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/missing-close-only-run.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"reuse_acceptance_run_id_required\" and .state == \"failed\"",
        &format!("{fixture}/missing-close-only-run.json"),
    ]);
    let post_release_output = &format!("{fixture}/post-release.json");
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--post-release-acceptance",
            "true",
            "--reuse-run-id",
            "34698637044",
            "--work-item-id",
            "WI-TEST",
            "--source-work-item-id",
            "WI-SOURCE",
            "--release-source-revision",
            base,
            "--output",
            post_release_output,
        ],
        &[],
        true,
    );
    jq_bytes(&[
        "-e",
        ".mode == \"post_release_acceptance\" and .workItemId == \"WI-TEST\" and .reuseRunId == \"34698637044\" and .releaseSourceRevision == $source and .headRevision == $head",
        "--arg",
        "source",
        base,
        "--arg",
        "head",
        head,
        post_release_output,
    ]);
    invoke(
        &[
            "--event",
            "workflow_dispatch",
            "--head",
            head,
            "--from-tag",
            "v0.2.90",
            "--to-tag",
            "v0.2.91",
            "--publish-existing-tag",
            "true",
            "--post-release-acceptance",
            "true",
            "--reuse-run-id",
            "34698637044",
            "--work-item-id",
            "WI-TEST",
            "--release-source-revision",
            base,
            "--output",
            &format!("{fixture}/conflicting-modes.json"),
        ],
        &[],
        false,
    );
    jq_bytes(&[
        "-e",
        ".failureCode == \"conflicting_release_modes\" and .state == \"failed\"",
        &format!("{fixture}/conflicting-modes.json"),
    ]);
}
