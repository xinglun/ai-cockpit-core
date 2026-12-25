#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/native_fixture.rs"]
mod native_fixture;

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const URL: &str = "https://fixture-gitlab.example.invalid/fixture/core/-/merge_requests/3";
const FETCH: &str = "https://fixture-gitlab.example.invalid/fixture/core.git";
const WI: &str = "WI-HOSTED-REGISTER-FIXTURE";

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("synthetic Git");
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .expect("UTF-8 Git")
        .trim()
        .into()
}

fn run(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(args)
        .arg("--repo")
        .arg(root)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .expect("native fixture CLI");
    assert!(output.status.success(), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or_default()
}

#[test]
fn hosted_handoff_mcp_first_publication_requires_exact_open_review_and_current_binding() {
    let fixture = tempfile::tempdir().expect("isolated fixture");
    let repo = fixture.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let root = repo.canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Synthetic Hosted Handoff"]);
    git(&root, &["config", "user.email", "fixture@example.invalid"]);
    git(&root, &["remote", "add", "origin", FETCH]);
    fs::write(root.join("README.md"), "fixture\n").unwrap();
    git(&root, &["add", "README.md"]);
    git(&root, &["commit", "-qm", "fixture"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["update-ref", "refs/remotes/origin/main", &base]);
    git(
        &root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    run(&root, &["attach", "--development-base", "origin:main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "attached baseline"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["update-ref", "refs/remotes/origin/main", &base]);
    let primary = root;
    let linked = fixture.path().join("handoff-worktree");
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-qb",
            "fixture-handoff",
            linked.to_str().unwrap(),
            "main",
        ],
    );
    let root = linked.canonicalize().unwrap();
    git(&root, &["branch", "--set-upstream-to=origin/main"]);
    run(&root, &["attach"]);
    run(
        &root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            WI,
            "--intent",
            "register an isolated hosted handoff",
            "--goal",
            "publish only the exact open reviewed head",
            "--scope",
            ".ai/**",
            "--authority",
            "authorized",
            "--acceptance",
            "registration has exact binding",
            "--required-evidence",
            "verification",
        ],
    );
    let context = fixture.path().join("resource-context.json");
    fs::write(
        &context,
        serde_json::to_vec(&json!({
            "branch": "fixture-handoff", "worktree": root,
            "baseBranch": "main", "baseRemote": "origin", "provider": "gitlab", "pullRequest": URL,
        }))
        .unwrap(),
    )
    .unwrap();
    run(
        &root,
        &[
            "work-item",
            "finalize-plan",
            "--id",
            WI,
            "--input",
            context.to_str().unwrap(),
        ],
    );
    let contract = format!(".ai/work-items/active/{WI}.contract.json");
    git(&root, &["add", "-f", "--", &contract]);
    git(&root, &["commit", "-qm", "review source"]);
    let preflight = run(&root, &["preflight", "--contract", &contract]);
    let summary_path = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    let summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    if preflight["reviewState"] == "needs_human_confirmation" {
        let reviewed = fixture.path().join("synthetic-review.json");
        fs::write(&reviewed, serde_json::to_vec(&json!({"decisionEvidence": {
            "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
            "workItemId":WI, "repositoryId":cockpit_repository::repository_id(&root),
            "contractDigest":summary["preflightContractDigest"],
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":summary["preflightAt"], "recordedBy":"test-data:synthetic-human",
            "reason":"synthetic fixture records the current offered review decision"
        }})).unwrap()).unwrap();
        run(
            &root,
            &[
                "work-item",
                "controls",
                "--id",
                WI,
                "--input",
                reviewed.to_str().unwrap(),
            ],
        );
    }
    run(&root, &["checkpoint", "--id", WI]);
    run(&root, &["verify", "--work-item", WI, "--command", "true"]);
    run(&root, &["finish", "--id", WI]);
    let reviewed = git(&root, &["rev-parse", "HEAD"]);

    let tools = fixture.path().join("local-fixture-tools");
    fs::create_dir(&tools).unwrap();
    native_fixture::compile(
        &tools,
        "glab",
        r#"
use std::{env, fs, process::Command};

fn main() {
    assert_eq!(env::args().skip(1).collect::<Vec<_>>(), [
        "api", "--hostname", "fixture-gitlab.example.invalid", "--method", "GET",
        "projects/fixture%2Fcore/merge_requests/3",
    ]);
    if env::var_os("HANDOFF_FIXTURE_DRIFT").is_some() {
        let git = Command::new("git").args([
            "config", "remote.origin.url", "https://fixture-gitlab.example.invalid/fixture/core",
        ]).status().expect("change only the synthetic Git config");
        assert!(git.success());
    }
    print!("{}", fs::read_to_string(env::var_os("HANDOFF_FIXTURE_RESPONSE").unwrap()).unwrap());
}
"#,
    );
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(tools).chain(std::env::split_paths(&inherited)))
            .unwrap();
    let response_path = fixture.path().join("host-response.json");
    let call =
        |host_head: &str, drift: bool| -> Value {
            fs::write(
                &response_path,
                serde_json::to_vec(&json!({
                    "iid":3, "web_url":URL, "state":"opened", "sha":host_head,
                    "target_branch":"main", "project_id":42, "target_project_id":42,
                    "diff_refs":{"head_sha":host_head},
                }))
                .unwrap(),
            )
            .unwrap();
            let mut command = Command::new(crate::stable_fixture_cli::path());
            command
                .args(["mcp", "--repo"])
                .arg(&root)
                .env("GIT_ALLOW_PROTOCOL", "file")
                .env("PATH", &path)
                .env("HANDOFF_FIXTURE_RESPONSE", &response_path)
                .env_remove("HANDOFF_FIXTURE_DRIFT")
                .env_remove("GITLAB_TOKEN")
                .env_remove("GLAB_TOKEN");
            if drift {
                command.env("HANDOFF_FIXTURE_DRIFT", "1");
            }
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("native MCP on bound fixture only");
            let mut stdin = child.stdin.take().unwrap();
            writeln!(stdin, "{}", json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":"work_item_hosted_handoff_register","arguments":{"workItemId":WI}}
        })).unwrap();
            drop(stdin);
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "{output:?}");
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].clone()
        };

    let index = primary.join(".git/cockpit-cleanup-hosted-v1");
    let wrong = call(&"a".repeat(40), false);
    assert_eq!(wrong["isError"], true, "{wrong}");
    assert!(
        wrong.to_string().contains("requires an open review"),
        "{wrong}"
    );
    assert!(!index.exists());
    let drift = call(&reviewed, true);
    assert_eq!(drift["isError"], true, "{drift}");
    assert!(
        drift
            .to_string()
            .contains("binding changed during review observation"),
        "{drift}"
    );
    assert!(!index.exists());
    git(&root, &["config", "remote.origin.url", FETCH]);

    let summary = fs::read(&summary_path).unwrap();
    let accepted = call(&reviewed, false);
    assert_eq!(accepted["isError"], false, "{accepted}");
    assert_eq!(accepted["structuredContent"]["workItemId"], WI);
    assert_eq!(accepted["structuredContent"]["reviewUrl"], URL);
    assert_eq!(accepted["structuredContent"]["reviewedHead"], reviewed);
    let published: Value =
        serde_json::from_slice(&fs::read(index.join("published")).unwrap()).unwrap();
    assert_eq!(published["last_page"], 1);
    assert_eq!(fs::read(&summary_path).unwrap(), summary);
    assert!(
        !root
            .join(".ai/work-items/archive")
            .join(format!("{WI}.contract.json"))
            .exists()
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), reviewed);
    assert_eq!(git(&root, &["config", "remote.origin.url"]), FETCH);
}
