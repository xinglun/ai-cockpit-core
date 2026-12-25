#[path = "../../../../crates/cockpit-verification/src/workflow_structure/hosted_runner_temp.rs"]
mod hosted_runner_temp;
#[path = "../../../../crates/cockpit-cli/src/shell_exit_status.rs"]
mod shell_exit_status;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[path = "../../../../crates/cockpit-cli/src/work_item_selection/conflict_handoff.rs"]
mod conflict_handoff;
mod hosted_active_advisory_rule;
#[path = "../../../../crates/cockpit-cli/src/hosted_active_availability.rs"]
mod hosted_active_availability;

use hosted_active_advisory_rule::{
    advisory_event_method_matches, advisory_expected_path, advisory_id_character,
    advisory_id_valid, advisory_match_derived_path, advisory_optional_identity,
    current_active_selection, exact_active_selection_binding, hosted_active_advisory,
};
use hosted_active_availability::{HOSTED_ACTIVE_AVAILABILITY, HostedActiveAvailability};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    selection_method: String,
    work_item_id: Option<String>,
    base_revision: Option<String>,
    schema_version: Option<u32>,
    kind: Option<String>,
    state: Option<String>,
    event: Option<String>,
    head_revision: Option<String>,
    contract_path: Option<String>,
    contract_digest: Option<String>,
}

fn main() {
    let result = run().unwrap_or_else(|error| {
        eprintln!("{error:#}");
        1
    });
    std::process::exit(result);
}

fn run() -> Result<i32> {
    let workspace =
        PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?);
    match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => select(&workspace).map(|()| 0),
        [operation] if operation == "build-selector" => {
            ensure!(
                env::var("WORKFLOW_CONTROLLER_COMPILED").as_deref() == Ok("success"),
                "workflow controller build was not verified"
            );
            installed_controller()?;
            check_checkout(
                &workspace.join("target/route-controller-source"),
                &env::var("GITHUB_WORKFLOW_SHA")?,
                "workflow controller source revision mismatch",
            )?;
            build_selector(&workspace).map(|()| 0)
        }

        [operation] if operation == "build-runtime" => build_runtime(&workspace),
        [operation] if operation == "execute-route" => {
            installed_controller()?;
            let status = Command::new(workspace.join("target/release/ai-cockpit"))
                .arg("__ci-quality-route")
                .current_dir(workspace)
                .stdout(Stdio::null())
                .status()?;
            Ok(shell_exit_status::shell_exit_code(&status))
        }
        _ => anyhow::bail!(
            "CI route selector requires no argument, build-selector, build-runtime, or execute-route"
        ),
    }
}

fn build_selector(workspace: &Path) -> Result<()> {
    let source = workspace.join("target/route-selector-source");
    check_checkout(
        &source,
        &env::var("EXPECTED_SELECTOR_SHA")?,
        "trusted selector source revision mismatch",
    )?;
    let temporary = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let build = tempfile::Builder::new()
        .prefix("route-selector-build.")
        .tempdir_in(temporary)?;
    let status = Command::new("cargo")
        .args(["build", "--locked", "--manifest-path"])
        .arg(source.join("Cargo.toml"))
        .args(["--package", "cockpit-cli", "--bin", "ai-cockpit"])
        .env("CARGO_TARGET_DIR", build.path())
        .status()?;
    ensure!(
        status.success(),
        "trusted route selector build failed: {status}"
    );
    let runtime = build
        .path()
        .join("debug")
        .join(format!("ai-cockpit{}", env::consts::EXE_SUFFIX));
    let sha256 = selector_digest(&runtime)?;
    let status = Command::new(&runtime)
        .args(["__resolve-work-item", "--help"])
        .stdout(Stdio::null())
        .status()?;
    ensure!(
        status.success(),
        "trusted selector source does not provide __resolve-work-item"
    );
    let controller = env::current_exe()?;
    let runtime = runtime
        .to_str()
        .context("trusted selector executable path is not UTF-8")?;
    let controller = controller
        .to_str()
        .context("trusted route controller path is not UTF-8")?;
    ensure!(
        !runtime.contains(['\n', '\r']) && !controller.contains(['\n', '\r']),
        "CI selector paths must be single lines"
    );
    let mut outputs = github_output()?;
    writeln!(
        outputs,
        "sha256={sha256}\nbinary={runtime}\ncontroller={controller}"
    )?;
    let _retained_build = build.keep();
    Ok(())
}

fn runner_temp() -> Result<PathBuf> {
    hosted_runner_temp::hosted_runner_temp().context("resolve runner temporary directory")
}

fn installed_controller() -> Result<PathBuf> {
    let expected = runner_temp()?.join("ci-route-tools/debug").join(format!(
        "cockpit-ci-select-route{}",
        env::consts::EXE_SUFFIX
    ));
    let actual = env::current_exe()?.canonicalize()?;
    ensure!(
        fs::symlink_metadata(&expected).is_ok_and(|metadata| metadata.is_file())
            && expected == actual,
        "route controller is not the regular trusted build"
    );
    Ok(actual)
}

fn build_runtime(workspace: &Path) -> Result<i32> {
    let controller = installed_controller()?;
    let provided =
        env::var_os("ROUTE_SELECTOR_CONTROL").context("ROUTE_SELECTOR_CONTROL missing")?;
    ensure!(
        controller.as_os_str() == provided,
        "route controller path does not match the verified selector output"
    );
    let _output = github_output()?;
    check_checkout(
        workspace,
        &env::var("GITHUB_SHA")?,
        "candidate checkout does not match GITHUB_SHA",
    )?;
    let runner = controller.with_file_name(format!(
        "cockpit-ci-build-warning-runner{}",
        env::consts::EXE_SUFFIX
    ));
    require_executable(&runner)?;
    let mut command = Command::new(runner);
    command.arg("route");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec()).context("launch the verified route warning runner")
    }
    #[cfg(not(unix))]
    {
        Ok(command.status()?.code().unwrap_or(1))
    }
}

fn select(workspace: &Path) -> Result<()> {
    check_checkout(
        workspace,
        &env::var("GITHUB_SHA")?,
        "candidate checkout does not match GITHUB_SHA",
    )?;
    let event = env::var("EVENT_NAME")?;
    let (head, base, pr) = match event.as_str() {
        "pull_request" => (
            commit(workspace, &env::var("PR_HEAD_SHA")?)?,
            Some(commit(workspace, &env::var("PR_BASE_SHA")?)?),
            Some((
                env::var_os("PR_HEAD_REF").context("PR_HEAD_REF missing")?,
                env::var_os("PR_URL").context("PR_URL missing")?,
            )),
        ),
        "push" => (commit(workspace, &env::var("GITHUB_SHA")?)?, None, None),
        _ => anyhow::bail!("unsupported CI route selector event"),
    };
    let runtime = PathBuf::from(env::var_os("ROUTE_SELECTOR").context("ROUTE_SELECTOR missing")?);
    verify_selector(&runtime, &env::var("ROUTE_RUNTIME_SHA256")?)?;
    let selection_path = workspace.join("target/quality-selection.json");
    let mut command = Command::new(&runtime);
    command
        .current_dir(workspace)
        .args(["__resolve-work-item", "--repo"])
        .arg(workspace)
        .args(["--event", &event, "--head", &head, "--output"])
        .arg(&selection_path);
    if let Some((reference, url)) = &pr {
        command.args([
            OsString::from("--pr-head-ref"),
            reference.clone(),
            OsString::from("--pr-url"),
            url.clone(),
        ]);
    }
    let status = command.status()?;
    if status.code() == Some(2)
        && fs::symlink_metadata(&selection_path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= 1024 * 1024)
        && let Ok(bytes) = fs::read(&selection_path)
        && let Ok(report) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && conflict_handoff::matches(&report, &event, &head)
        && pr.as_ref().is_some_and(|(reference, url)| {
            report["prHeadRef"].as_str() == reference.to_str()
                && report["prUrl"].as_str() == url.to_str()
        })
    {
        eprintln!(
            "work_item_selection_handoff: {}",
            serde_json::to_string(&report)?
        );
    }
    ensure!(status.success(), "trusted route selector failed: {status}");
    ensure!(
        fs::symlink_metadata(&selection_path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= 1024 * 1024),
        "expected a regular bounded route selection receipt"
    );
    let selection: Selection = serde_json::from_slice(&fs::read(selection_path)?)?;
    write_route_selection(
        &selection,
        &event,
        &head,
        base.as_deref(),
        &mut github_output()?,
        &mut io::stderr().lock(),
    )
}

fn write_route_selection(
    selection: &Selection,
    event: &str,
    head: &str,
    base: Option<&str>,
    route_outputs: &mut impl Write,
    advisory_output: &mut impl Write,
) -> Result<()> {
    let fields = [
        ("selection_method", selection.selection_method.as_str()),
        (
            "work_item_id",
            selection.work_item_id.as_deref().unwrap_or_default(),
        ),
        (
            "base_revision",
            base.or(selection.base_revision.as_deref())
                .unwrap_or_default(),
        ),
        ("head_revision", head),
    ];
    ensure!(
        fields
            .iter()
            .all(|(_, value)| !value.contains(['\r', '\n'])),
        "route selector output is not a single line"
    );
    let _ = write_hosted_active_advisory(selection, event, head, advisory_output);
    for (name, value) in fields {
        writeln!(route_outputs, "{name}={value}")?;
    }
    Ok(())
}

fn write_hosted_active_advisory(
    selection: &Selection,
    event: &str,
    head: &str,
    output: &mut impl Write,
) -> Result<()> {
    let current_selection = current_active_selection!(
        selection.schema_version,
        selection.kind.as_deref(),
        selection.state.as_deref(),
        selection.event.as_deref(),
        event,
        selection.head_revision.as_deref(),
        head,
        |left: &str, right: &str| left == right,
        typed
    );
    let Some(id) = selection.work_item_id.as_deref().filter(|id| {
        advisory_id_valid!(id, |value: &str| !value.is_empty(), |value: &str| value
            .chars()
            .all(|character| advisory_id_character!(character)))
    }) else {
        return Ok(());
    };
    let active_path = advisory_expected_path!(id, |prefix: &str, value: &str, suffix: &str| {
        format!("{prefix}{value}{suffix}")
    });
    let active_binding = exact_active_selection_binding!(
        event,
        selection.selection_method.as_str(),
        selection.contract_path.as_deref(),
        active_path.as_str(),
        selection.contract_digest.as_deref(),
        |left: &str, right: &str| left == right,
        |digest: &str| digest.strip_prefix("sha256:").is_some_and(|hex| {
            cockpit_release_platform_verifier::shared_lower_hex::has_width(hex, &[64])
        })
    );
    let HostedActiveAvailability::Unavailable(reason) = HOSTED_ACTIVE_AVAILABILITY;
    if let Some(reason) = hosted_active_advisory!(current_selection, active_binding, Some(reason)) {
        writeln!(
            output,
            "::warning title=Hosted Active verification unavailable::hosted_active_provider_unavailable ({id}): {reason}. Do not rerun this unchanged route. Continue only with local work allowed by this Contract, or use an independently eligible and explicitly linked successor if authorized. Neither satisfies Hosted verification."
        )?;
    }
    Ok(())
}

fn check_checkout(repo: &Path, expected: &str, diagnosis: &str) -> Result<()> {
    let expected = commit(repo, expected).with_context(|| diagnosis.to_owned())?;
    let observed = Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "--show-toplevel", "HEAD"])
        .output()?;
    ensure!(observed.status.success(), "{diagnosis}");
    let facts = String::from_utf8(observed.stdout)?;
    let mut lines = facts.lines();
    let root = lines.next().context("Git checkout root missing")?;
    ensure!(
        Path::new(root).canonicalize()? == repo.canonicalize()?
            && lines.next() == Some(expected.as_str())
            && lines.next().is_none(),
        "{diagnosis}"
    );
    Ok(())
}

fn commit(repo: &Path, value: &str) -> Result<String> {
    ensure!(
        matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "CI route selection requires a full commit ID"
    );
    let output = Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "--verify", "--end-of-options"])
        .arg(format!("{value}^{{commit}}"))
        .output()?;
    ensure!(
        output.status.success(),
        "CI route commit lookup failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn github_output() -> Result<File> {
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    OpenOptions::new()
        .append(true)
        .open(output)
        .context("open GITHUB_OUTPUT")
}

fn verify_selector(path: &Path, expected: &str) -> Result<()> {
    ensure!(
        selector_digest(path)? == expected,
        "trusted route selector digest does not match its build"
    );
    Ok(())
}

fn selector_digest(path: &Path) -> Result<String> {
    require_executable(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

fn require_executable(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        path.is_absolute() && metadata.is_file(),
        "trusted route selector must be a regular absolute file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o111 != 0,
            "trusted route selector must be executable"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_active_selection_reports_unavailable_before_expensive_route_work() {
        let head = "a".repeat(40);
        let selection = serde_json::json!({
            "schemaVersion": 1,
            "kind": "work_item_selection",
            "state": "ready",
            "event": "pull_request",
            "selectionMethod": "pull_request_binding",
            "headRevision": head,
            "workItemId": "WI-1",
            "contractPath": ".ai/work-items/active/WI-1.contract.json",
            "contractDigest": format!("sha256:{}", "b".repeat(64)),
        });
        let project = |value: serde_json::Value, event: &str, exact_head: &str| {
            let selection: Selection = serde_json::from_value(value).unwrap();
            let mut route = Vec::new();
            let mut output = Vec::new();
            write_route_selection(
                &selection,
                event,
                exact_head,
                Some("test-base"),
                &mut route,
                &mut output,
            )
            .unwrap();
            assert_eq!(
                String::from_utf8(route).unwrap(),
                format!(
                    "selection_method={}\nwork_item_id={}\nbase_revision=test-base\nhead_revision={exact_head}\n",
                    selection.selection_method,
                    selection.work_item_id.as_deref().unwrap_or_default(),
                ),
            );
            String::from_utf8(output).unwrap()
        };
        for (event, method) in [
            ("pull_request", "pull_request_binding"),
            ("pull_request", "pull_request_branch_work_item"),
            ("push", "merged_pull_request_binding"),
        ] {
            let mut fixture = selection.clone();
            fixture["event"] = event.into();
            fixture["selectionMethod"] = method.into();
            let notice = project(fixture.clone(), event, &head);
            assert_eq!(notice, project(fixture, event, &head));
            assert!(
                notice.contains("hosted_active_provider_unavailable (WI-1)"),
                "{notice}"
            );
            assert!(
                notice.contains("Do not rerun this unchanged route"),
                "{notice}"
            );
            assert!(
                notice.contains("local work allowed by this Contract"),
                "{notice}"
            );
            assert!(
                notice.contains("explicitly linked successor if authorized"),
                "{notice}"
            );
            assert!(
                notice.contains("Neither satisfies Hosted verification"),
                "{notice}"
            );
        }
        for (field, value) in [
            ("schemaVersion", serde_json::json!(0)),
            ("kind", serde_json::json!("other")),
            ("state", serde_json::json!("failed")),
            ("event", serde_json::json!("push")),
            ("headRevision", serde_json::json!("a different revision")),
            ("workItemId", serde_json::json!("WI-2")),
            (
                "contractPath",
                serde_json::json!(".ai/work-items/archive/WI-1.contract.json"),
            ),
            ("contractDigest", serde_json::json!(null)),
            (
                "selectionMethod",
                serde_json::json!("archived_contract_read_only"),
            ),
            (
                "selectionMethod",
                serde_json::json!("ordinary_repository_route"),
            ),
            ("selectionMethod", serde_json::json!("unknown")),
            (
                "selectionMethod",
                serde_json::json!("merged_pull_request_binding"),
            ),
        ] {
            let mut wrong = selection.clone();
            wrong[field] = value;
            assert!(project(wrong, "pull_request", &head).is_empty(), "{field}");
        }
        for digest in [
            format!("sha256:{}g", "a".repeat(63)),
            format!("sha256:{}A", "a".repeat(63)),
            format!("sha257:{}", "a".repeat(64)),
            format!("sha256:{}", "a".repeat(63)),
        ] {
            let mut wrong = selection.clone();
            wrong["contractDigest"] = digest.into();
            assert!(project(wrong, "pull_request", &head).is_empty());
        }
        for invalid_id in ["", "WI/1", "WI.1", "WI-é", "WI 1"] {
            let mut wrong = selection.clone();
            wrong["workItemId"] = invalid_id.into();
            wrong["contractPath"] =
                format!(".ai/work-items/active/{invalid_id}.contract.json").into();
            assert!(
                project(wrong, "pull_request", &head).is_empty(),
                "{invalid_id}"
            );
        }
        for valid_id in ["a", "WI_1-Az9", "_", "-"] {
            let mut valid = selection.clone();
            valid["workItemId"] = valid_id.into();
            valid["contractPath"] =
                format!(".ai/work-items/active/{valid_id}.contract.json").into();
            assert!(project(valid, "pull_request", &head).contains(&format!("({valid_id})")));
        }
        let mut stale = selection.clone();
        stale["headRevision"] = format!("{}b", "a".repeat(39)).into();
        assert!(project(stale, "pull_request", &head).is_empty());
        for field in [
            "contractPath",
            "contractDigest",
            "headRevision",
            "state",
            "workItemId",
        ] {
            let mut incomplete = selection.clone();
            incomplete.as_object_mut().unwrap().remove(field);
            assert!(
                project(incomplete, "pull_request", &head).is_empty(),
                "{field}"
            );
        }
        assert!(project(selection.clone(), "tag", &head).is_empty());
        struct BrokenAdvisory;
        impl Write for BrokenAdvisory {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let exact: Selection = serde_json::from_value(selection).unwrap();
        let mut route = Vec::new();
        write_route_selection(
            &exact,
            "pull_request",
            &head,
            Some("test-base"),
            &mut route,
            &mut BrokenAdvisory,
        )
        .unwrap();
        assert!(
            String::from_utf8(route)
                .unwrap()
                .starts_with("selection_method=pull_request_binding\n")
        );
        let workflow = include_str!("../../../../.github/workflows/ci.yml");
        let plan = workflow
            .find("- name: Plan the dynamic quality route")
            .unwrap();
        let build = workflow
            .find("- name: Build the shared Rust gate-plan tool once")
            .unwrap();
        let bootstrap = workflow
            .find("- name: Block hosted Work Item verification pending trusted bootstrap")
            .unwrap();
        assert!(plan < build && build < bootstrap);
    }

    #[test]
    fn selector_digest_binds_the_existing_executable() {
        let binary = env::current_exe().unwrap();
        let mut digest = Sha256::new();
        io::copy(&mut File::open(&binary).unwrap(), &mut digest).unwrap();
        verify_selector(&binary, &hex::encode(digest.finalize())).unwrap();
        assert!(verify_selector(&binary, &"0".repeat(64)).is_err());
    }
}
