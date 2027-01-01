#![cfg(unix)]

#[path = "common/coverage/local_test_environment.rs"]
mod local_test_environment;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = "fixture-package/src/lib.rs";
const CLEAN: &str =
    "#[cfg(test)] mod tests { #[test] fn fixture_case() { assert_eq!(2 + 2, 4); } }\n";

#[derive(Clone, Copy)]
enum Route {
    Task,
    Merge,
}

struct Observed {
    exit: Option<i32>,
    summary: Value,
    report: Value,
}

fn run(root: &Path, command: &mut Command) {
    let output = command.current_dir(root).output().expect("fixture command");
    assert!(output.status.success(), "{output:?}");
}

fn git(root: &Path, args: &[&str]) {
    run(root, Command::new("git").args(args));
}

fn gate(id: &str, category: &str, command: Value, depends_on: &[&str]) -> Value {
    json!({
        "id": id,
        "category": category,
        "command": command,
        "dependsOn": depends_on,
        "minimumProfile": "light",
        "impactInputs": ["**"]
    })
}

fn fixture(mutation_target: &str) -> tempfile::TempDir {
    let root = tempfile::Builder::new()
        .prefix("cockpit-prerequisite-exit-")
        .tempdir()
        .expect("fixture directory");
    let repo = root.path();
    fs::write(
        repo.join(".cockpit-test-fixture-root"),
        b"cockpit synthetic fixture workspace v1\n",
    )
    .expect("fixture marker");
    git(repo, &["init", "-q"]);
    git(repo, &["config", "user.name", "Gate fixture"]);
    git(
        repo,
        &["config", "user.email", "gate-fixture@example.invalid"],
    );
    fs::write(repo.join(".gitignore"), "/target/\n").expect("gitignore");
    fs::write(repo.join("seed.txt"), "seed\n").expect("seed");
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);

    let manifest = json!({
        "gates": [
            gate(
                "ci_hci_workspace_timeout_cli",
                "ci",
                json!(["true", "case"]),
                &["ci_repository_prechecks"],
            ),
            gate("ci_repository_prechecks", "ci", json!(["true"]), &[]),
            gate(
                "fixture_last_step",
                "ci",
                json!(["cp", "fixture-mutation.txt", mutation_target]),
                &["workspace_package_tests"],
            ),
            gate(
                "workspace_package_tests",
                "workspace",
                json!([
                    "cargo", "run", "--locked", "--offline", "--quiet", "-p", "cockpit-cli",
                    "--bin", "ai-cockpit", "--", "__workspace-package-tests", "--repo", ".",
                    "--report", "target/workspace-package-coverage.json"
                ]),
                &["ci_repository_prechecks"],
            )
        ],
        "pathProfiles": {
            "light": ["docs/**"],
            "standard": ["crates/**"],
            "strict": ["Cargo.toml", "tests/ci/**"]
        },
        "profileOrder": ["light", "standard", "strict"],
        "releaseOwnedPatterns": [".github/workflows/release.yml"],
        "schemaVersion": 2,
        "stageFloors": {
            "task": "light",
            "pre_ci": "light",
            "pull_request": "standard",
            "merge": "standard",
            "release": "strict"
        },
        "unknownProfile": "strict"
    });
    fs::create_dir_all(repo.join("tests/ci")).expect("manifest directory");
    fs::write(
        repo.join("tests/ci/repository_gate_manifest.json"),
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("manifest");
    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"fixture-package\"]\n",
    )
    .expect("workspace manifest");
    fs::create_dir_all(repo.join("fixture-package/src")).expect("package source directory");
    fs::write(
        repo.join("fixture-package/Cargo.toml"),
        "[package]\nname = \"fixture-package\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("package manifest");
    fs::write(repo.join(SOURCE), CLEAN).expect("package source");
    fs::write(
        repo.join("fixture-mutation.txt"),
        format!("{CLEAN}pub fn changed_during_execution() {{}}\n"),
    )
    .expect("mutation source");
    run(
        repo,
        Command::new("cargo").args(["generate-lockfile", "--offline"]),
    );
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "add synthetic package fixture"]);
    fs::create_dir_all(repo.join("target")).expect("ignored output directory");
    root
}

fn tool_path(root: &Path) -> PathBuf {
    let tools = root.join("target/local-tools");
    fs::create_dir_all(&tools).expect("isolated tool path");
    for name in [
        "git",
        "cargo",
        "rustc",
        "cc",
        "ld",
        "ar",
        "id",
        "cp",
        "true",
        #[cfg(target_os = "macos")]
        "xcrun",
    ] {
        let found = Command::new("which")
            .arg(name)
            .output()
            .expect("locate local tool");
        assert!(found.status.success(), "missing local test tool {name}");
        let found = String::from_utf8(found.stdout).expect("UTF-8 tool path");
        std::os::unix::fs::symlink(found.trim(), tools.join(name)).expect("expose local tool");
    }
    tools
}

fn cli(root: &Path, subcommand: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    for name in [
        "GITHUB_ACTIONS",
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "GITHUB_EVENT_PATH",
        "GITHUB_BASE_REF",
    ] {
        command.env_remove(name);
    }
    local_test_environment::isolate(&mut command);
    command
        .arg(subcommand)
        .arg("--repo")
        .arg(root)
        .current_dir(root);
    command
}

fn execute(route: Route, root: &Path) -> Observed {
    let tools = tool_path(root);
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    let merge_receipt = root.join("target/merge-fixture/route.json");
    if let Route::Merge = route {
        let planned = cli(root, "gate-plan")
            .arg("--manifest")
            .arg(&manifest)
            .args(["--base", "HEAD~1", "--head", "HEAD", "--stage", "merge"])
            .arg("--receipt")
            .arg(&merge_receipt)
            .output()
            .expect("plan the fixture merge route");
        assert!(planned.status.success(), "{planned:?}");
    }
    let mut command = cli(root, "local-gates");
    command.arg("--manifest").arg(&manifest);
    match route {
        Route::Task => {
            command.args(["--base", "HEAD~1"]);
        }
        Route::Merge => {
            command
                .args(["--stage", "merge", "--route-receipt"])
                .arg(&merge_receipt);
        }
    }
    let output = command
        .args(["--report", "target/run/gates.json"])
        .args(["--result", "target/run/result.json"])
        .args(["--timeout-seconds", "120"])
        .env("PATH", tools)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", root.join("target/package-cargo"))
        .env("CARGO_BUILD_BUILD_DIR", root.join("target/package-build"))
        .output()
        .expect("run the local gate route");
    let read = |name: &str| -> Value {
        let bytes = fs::read(root.join("target/run").join(name)).unwrap_or_else(|error| {
            panic!("{name}: {error}; {output:?}");
        });
        serde_json::from_slice(&bytes).expect("gate output JSON")
    };
    Observed {
        exit: output.status.code(),
        summary: read("result.json"),
        report: read("gates.json"),
    }
}

fn assert_every_row_passed(observed: &Observed) {
    let mut rows = observed.report["gates"]
        .as_array()
        .expect("gate rows")
        .iter()
        .map(|row| {
            (
                row["id"].as_str().expect("row id").to_owned(),
                row["state"].as_str().expect("row state").to_owned(),
            )
        })
        .collect::<Vec<_>>();
    rows.sort();
    assert_eq!(
        rows,
        [
            "ci_hci_workspace_timeout_cli",
            "ci_repository_prechecks",
            "fixture_last_step",
            "workspace_package_tests",
        ]
        .map(|id| (id.to_owned(), "passed".to_owned())),
        "{}",
        observed.report
    );
}

fn observations(observed: &Observed) -> Value {
    observed.report["gates"]
        .as_array()
        .expect("gate rows")
        .iter()
        .find(|row| row["id"] == "workspace_package_tests")
        .expect("runner row")["prerequisiteObservations"]
        .clone()
}

fn absent(case: &str) -> Value {
    json!({
        "gateId": case,
        "prerequisite": null,
        "observation": "not_run",
        "reason": "prerequisite_result_absent",
        "prerequisiteState": "unknown"
    })
}

fn expected_observations(route: Route) -> Value {
    match route {
        Route::Task => json!([
            absent("ci_hci_human_takeover_outcome"),
            absent("ci_hci_published_predecessor_exit"),
            absent("ci_hci_work_item_retry_summary"),
            {
                "gateId": "ci_hci_workspace_timeout_cli",
                "prerequisite": "ci_repository_prechecks",
                "observation": "observed",
                "reason": null,
                "prerequisiteState": "passed"
            },
            absent("ci_retired_feature_policy_regression"),
            absent("release_adopter_receipt_schema"),
        ]),
        Route::Merge => Value::Array(
            [
                ("ci_hci_human_takeover_outcome", Value::Null),
                ("ci_hci_published_predecessor_exit", Value::Null),
                ("ci_hci_work_item_retry_summary", Value::Null),
                (
                    "ci_hci_workspace_timeout_cli",
                    json!("ci_repository_prechecks"),
                ),
                ("ci_retired_feature_policy_regression", Value::Null),
                ("release_adopter_receipt_schema", Value::Null),
            ]
            .map(|(case, prerequisite)| {
                json!({
                    "gateId": case,
                    "prerequisite": prerequisite,
                    "observation": "not_run",
                    "reason": "route_without_closure_check",
                    "prerequisiteState": "unknown"
                })
            })
            .to_vec(),
        ),
    }
}

fn assert_control(route: Route) {
    let root = fixture("target/mutation-control.rs");
    let observed = execute(route, root.path());
    assert_eq!(observed.exit, Some(0), "{}", observed.summary);
    assert_eq!(observed.summary["passed"], true);
    assert_eq!(observed.report["state"], "passed");
    assert_every_row_passed(&observed);
    assert_eq!(observations(&observed), expected_observations(route));
}

fn assert_final_invalidation(route: Route, code: &str) {
    let root = fixture(SOURCE);
    let observed = execute(route, root.path());
    assert_eq!(observed.exit, Some(1), "{}", observed.summary);
    assert_eq!(observed.summary["passed"], false);
    assert_eq!(observed.summary["gateReportState"], "failed");
    assert_eq!(observed.report["state"], "failed");
    assert_every_row_passed(&observed);
    let roots = observed.summary["failureRoots"]
        .as_array()
        .expect("failure roots");
    assert_eq!(roots.len(), 1, "{}", observed.summary);
    assert_eq!(roots[0]["gateId"], "execution");
    assert_eq!(roots[0]["code"], code);
    assert_eq!(observations(&observed), expected_observations(route));
}

#[test]
fn task_route_exits_zero_without_final_invalidation() {
    assert_control(Route::Task);
}

#[test]
fn task_route_exits_one_when_only_the_final_check_is_stale() {
    assert_final_invalidation(Route::Task, "impact_snapshot_stale");
}

#[test]
fn merge_route_exits_zero_without_final_invalidation() {
    assert_control(Route::Merge);
}

#[test]
fn merge_route_exits_one_when_only_the_final_check_is_stale() {
    assert_final_invalidation(Route::Merge, "merge_snapshot_stale");
}
