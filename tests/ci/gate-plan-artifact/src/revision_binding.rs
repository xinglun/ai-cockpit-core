use anyhow::{Context, Result, bail, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod platform_impact;
mod platform_impact_output;
mod tested_impact;
mod tested_impact_revision_git;
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Lane {
    Windows,
    MacWorkspace,
    Quality,
}

#[derive(Clone, Copy)]
enum ImpactAction {
    Record,
    Verify,
    SelectPlatforms,
}

struct EventRevisions<'a> {
    name: &'a str,
    tested: &'a str,
    payload_path: Option<&'a Path>,
    pr_head: &'a str,
    pr_base: &'a str,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut arguments = env::args_os().skip(1);
    let (lane, impact_action) = match arguments.next() {
        None => (Lane::Windows, None),
        Some(argument) if argument == "--mac-workspace" => (Lane::MacWorkspace, None),
        Some(argument) if argument == "--quality" => (Lane::Quality, None),
        Some(argument) if argument == "--record-tested-impact" => {
            (Lane::Quality, Some(ImpactAction::Record))
        }
        Some(argument) if argument == "--verify-tested-impact" => {
            (Lane::Quality, Some(ImpactAction::Verify))
        }
        Some(argument) if argument == "--select-platform-impact" => {
            (Lane::Quality, Some(ImpactAction::SelectPlatforms))
        }
        Some(argument) if argument == "--reject-missing-platform-impact" => {
            ensure!(
                arguments.next().is_none(),
                "unexpected revision binding arguments"
            );
            bail!(
                "Platform selection was not verified. Native jobs use the full fallback; this check remains failed."
            );
        }
        Some(argument) => bail!("unsupported revision binding option: {argument:?}"),
    };
    ensure!(
        arguments.next().is_none(),
        "unexpected revision binding arguments"
    );
    let repository =
        PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?);
    let event_path = env::var_os(if lane == Lane::Quality {
        "CI_QUALITY_EVENT_PATH"
    } else {
        "GITHUB_EVENT_PATH"
    });
    bind(
        &repository,
        EventRevisions {
            name: &env::var("EVENT_NAME")?,
            tested: &env::var("GITHUB_SHA")?,
            payload_path: event_path.as_deref().map(Path::new),
            pr_head: &env::var("PR_HEAD_SHA").unwrap_or_default(),
            pr_base: &env::var("PR_BASE_SHA").unwrap_or_default(),
        },
        lane,
        impact_action,
    )
}

fn bind(
    repo: &Path,
    revisions: EventRevisions<'_>,
    lane: Lane,
    impact_action: Option<ImpactAction>,
) -> Result<()> {
    let EventRevisions {
        name: event,
        tested: github,
        payload_path: event_path,
        pr_head,
        pr_base,
    } = revisions;
    ensure!(
        matches!(event, "pull_request" | "push"),
        "unsupported CI event: {event}"
    );
    ensure!(
        lane != Lane::MacWorkspace || event == "pull_request",
        "Mac workspace requires a pull_request event"
    );
    let tested = commit(repo, github)?;
    let checkout = git_text(repo, &["rev-parse", "HEAD"])?;
    let parent_text = git_text(repo, &["show", "-s", "--format=%P", &tested])?;
    let parents: Vec<_> = parent_text.split_ascii_whitespace().collect();
    let tested_base = parents.first().copied().unwrap_or_default();
    let (source, event_base) = if event == "pull_request" {
        let payload: Value = if impact_action.is_some() {
            tested_impact::trusted_actions_event(&tested, "pull_request", event_path)
                .context("tested impact requires the canonical bounded runner PR event")?
        } else {
            let path = event_path
                .context("GitHub event payload is unavailable for pull_request binding")?;
            let payload = fs::read(path)
                .context("GitHub event payload is unavailable for pull_request binding")?;
            serde_json::from_slice(
                payload
                    .strip_prefix(&[0xef, 0xbb, 0xbf])
                    .unwrap_or(&payload),
            )?
        };
        let (head, base) = payload["pull_request"]["head"]["sha"]
            .as_str()
            .zip(payload["pull_request"]["base"]["sha"].as_str())
            .context("GitHub event payload does not contain a pull_request base and head")?;
        ensure!(
            pr_base == base,
            "PR base context does not match the trusted event payload"
        );
        ensure!(
            pr_head == head,
            "PR head context does not match the trusted event payload"
        );
        (commit(repo, head)?, commit(repo, base)?)
    } else {
        (tested.clone(), String::new())
    };
    if lane == Lane::MacWorkspace {
        check_lineage(
            repo,
            &tested,
            &checkout,
            &parents,
            &source,
            &event_base,
            event,
        )?;
        let directory = Dir::open_ambient_dir(repo, ambient_authority())?;
        return write_receipt(
            &directory,
            "ci-revision-binding-macos.json",
            &json!({
                "schemaVersion": 1,
                "kind": "ci_revision_binding",
                "eventName": event,
                "sourceHeadRevision": source,
                "testedRevision": tested,
                "eventBaseRevision": event_base,
                "testedBaseRevision": tested_base,
            }),
        );
    }
    let mut route = None;
    if lane == Lane::Quality {
        ensure!(
            tested == checkout,
            "checked-out commit does not match GITHUB_SHA"
        );
        route = open_json(repo, "quality-route.json").ok();
    }
    let route_head = if lane == Lane::Quality {
        route
            .as_ref()
            .and_then(|record| record["headRevision"].as_str())
            .unwrap_or_default()
    } else {
        &source
    };
    let binding = json!({
        "schemaVersion": 1,
        "kind": "ci_revision_binding",
        "eventName": event,
        "sourceHeadRevision": source,
        "routeHeadRevision": route_head,
        "testedRevision": tested,
        "eventBaseRevision": event_base,
        "testedBaseRevision": tested_base,
        "testedParents": parents,
    });
    if let Some(action) = impact_action {
        let route = route
            .as_ref()
            .context("quality route receipt is missing or unreadable")?;
        check_lineage(
            repo,
            &tested,
            &checkout,
            &parents,
            &source,
            &event_base,
            event,
        )?;
        validate_quality_route(repo, event, &source, &tested, route, false)?;
        return tested_impact_receipt(repo, &tested, route, &binding, action);
    }
    write_binding(repo, &binding)?;
    check_lineage(
        repo,
        &tested,
        &checkout,
        &parents,
        &source,
        &event_base,
        event,
    )?;
    if lane == Lane::Quality {
        validate_quality_route(
            repo,
            event,
            &source,
            &tested,
            route
                .as_ref()
                .context("quality route receipt is missing or unreadable")?,
            true,
        )?;
    }
    Ok(())
}

const IMPACT_RECEIPT: &str = "ci-tested-impact.json";
const GATE_MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn tested_impact_receipt(
    repo: &Path,
    tested: &str,
    route: &Value,
    binding: &Value,
    action: ImpactAction,
) -> Result<()> {
    ensure!(
        env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
        "tested-impact receipt requires its existing hosted workflow identity"
    );
    let event = binding["eventName"]
        .as_str()
        .context("tested event missing")?;
    ensure!(
        env::var("GITHUB_EVENT_NAME").as_deref() == Ok(event),
        "tested event identity mismatch"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let workflow = env::var("GITHUB_WORKFLOW_SHA")?;
    let run = env::var("GITHUB_RUN_ID")?;
    let attempt = env::var("GITHUB_RUN_ATTEMPT")?;
    ensure!(
        repository.split_once('/').is_some_and(|(owner, name)| {
            [owner, name].into_iter().all(|part| {
                !part.is_empty()
                    && part.bytes().all(|value| {
                        value.is_ascii_alphanumeric() || matches!(value, b'.' | b'_' | b'-')
                    })
            })
        }) && tested_impact::is_commit_id(&workflow)
            && [&run, &attempt]
                .iter()
                .all(|value| value.parse::<u64>().is_ok_and(|number| number > 0)),
        "tested-impact receipt workflow identity is invalid"
    );
    let tree = tested_impact_revision_git::git_read(
        repo,
        &["rev-parse", "--verify", &format!("{tested}^{{tree}}")],
    )
    .and_then(|bytes| String::from_utf8(bytes).ok())
    .map(|value| value.trim().to_owned())
    .filter(|value| tested_impact::is_commit_id(value))
    .context("tested tree identity is unavailable")?;
    let manifest = tested_impact_revision_git::git_read(
        repo,
        &["cat-file", "blob", &format!("{tested}:{GATE_MANIFEST}")],
    )
    .map(|bytes| sha256(&bytes));
    let ordinary = open_json(repo, "quality-selection.json")?["selectionMethod"]
        == "ordinary_repository_route"
        && route["contractPath"].is_null();
    let clean = tested_impact_revision_git::git_read(
        repo,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .is_some_and(|status| status.is_empty());
    let observation = if !ordinary {
        json!({"state":"unknown","reason":"governed_route_requires_full"})
    } else if !clean {
        json!({"state":"unknown","reason":"tested_checkout_not_clean"})
    } else if manifest
        .as_deref()
        .is_none_or(|digest| route["manifestDigest"] != digest)
    {
        json!({"state":"unknown","reason":"tested_manifest_not_bound"})
    } else {
        let push = (event == "push")
            .then(|| tested_impact::trusted_push_event(tested))
            .flatten();
        match tested_impact_revision_git::verified_tested_changes(
            repo,
            tested,
            route,
            binding,
            push.as_ref(),
        ) {
            Ok(observed) => {
                json!({"state":"confirmed","baseRevision":observed.base,"changes":observed.changes})
            }
            Err(reason) => json!({"state":"unknown","reason":reason}),
        }
    };
    let mut expected = json!({
        "schemaVersion": 1, "kind": "ci_tested_impact",
        "repository": repository, "workflowRevision": workflow, "runId": run, "runAttempt": attempt,
        "eventName": event, "sourceHeadRevision": binding["sourceHeadRevision"],
        "testedRevision": tested, "testedTree": tree,
        "routeDigest": sha256(&serde_json::to_vec(route)?), "testedManifestDigest": manifest,
        "observation": observation,
    });
    expected["receiptDigest"] = sha256(&serde_json::to_vec(&expected)?).into();
    let mut expected_bytes = serde_json::to_vec_pretty(&expected)?;
    expected_bytes.push(b'\n');
    let directory = Dir::open_ambient_dir(repo, ambient_authority())?;
    let target = directory.open_dir_nofollow("target")?;
    match action {
        ImpactAction::Record => {
            let mut file = target.open_with(
                IMPACT_RECEIPT,
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .follow(FollowSymlinks::No),
            )?;
            file.write_all(&expected_bytes)?;
            file.sync_all()?;
        }
        ImpactAction::Verify | ImpactAction::SelectPlatforms => {
            let file = target.open_with(
                IMPACT_RECEIPT,
                OpenOptions::new().read(true).follow(FollowSymlinks::No),
            )?;
            ensure!(
                file.metadata()?.is_file(),
                "tested-impact receipt is not a regular file"
            );
            let mut observed = Vec::new();
            file.take((expected_bytes.len() + 1) as u64)
                .read_to_end(&mut observed)?;
            ensure!(
                observed == expected_bytes,
                "tested-impact receipt does not match verified current input"
            );
            if matches!(action, ImpactAction::SelectPlatforms) {
                return platform_impact_output::emit(repo, route, &expected);
            }
            io::stdout().lock().write_all(&expected_bytes)?;
        }
    }
    Ok(())
}

fn open_json(repo: &Path, name: &str) -> Result<Value> {
    let directory = Dir::open_ambient_dir(repo, ambient_authority())?;
    let target = directory.open_dir_nofollow("target")?;
    let file = target.open_with(
        name,
        OpenOptions::new().read(true).follow(FollowSymlinks::No),
    )?;
    ensure!(file.metadata()?.is_file(), "{name} is not a regular file");
    Ok(serde_json::from_reader(file)?)
}

fn validate_quality_route(
    repo: &Path,
    event: &str,
    source: &str,
    tested: &str,
    route: &Value,
    emit_outputs: bool,
) -> Result<()> {
    ensure!(
        route["headRevision"].as_str() == Some(source),
        "quality route receipt is bound to a different source revision"
    );
    let stage = if event == "pull_request" {
        "pull_request"
    } else {
        "merge"
    };
    ensure!(
        route["stage"].as_str() == Some(stage),
        "quality route receipt is bound to a different event stage"
    );
    let selection = open_json(repo, "quality-selection.json")?;
    let contract_path = |record: &Value| -> Result<String> {
        match &record["contractPath"] {
            Value::Null => Ok(String::new()),
            Value::String(path) if !path.contains(['\n', '\r']) => Ok(path.clone()),
            _ => bail!("invalid quality Contract path"),
        }
    };
    let contract = contract_path(route)?;
    ensure!(
        contract_path(&selection)? == contract,
        "quality selection and typed route disagree on Contract path"
    );
    let contract_in = |area: &str| {
        contract
            .strip_prefix(&format!(".ai/work-items/{area}/"))
            .and_then(|path| path.strip_suffix(".contract.json"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/'))
    };
    let lane = match selection["selectionMethod"].as_str() {
        Some("pull_request_binding" | "pull_request_branch_work_item")
            if event == "pull_request" && contract_in("active") =>
        {
            "active"
        }
        Some("merged_pull_request_binding") if event == "push" && contract_in("active") => "active",
        Some("archived_contract_read_only")
            if event == "pull_request" && contract_in("archive") =>
        {
            "archived"
        }
        Some("ordinary_repository_route") if contract.is_empty() => "ordinary",
        _ => bail!("unsupported quality selection method or Contract path"),
    };
    ensure!(
        contract.is_empty() || repo.join(&contract).is_file(),
        "selected quality Contract is missing"
    );
    let base = route["baseRevision"]
        .as_str()
        .context("quality route has no base revision")?;
    let base = commit(repo, base)?;
    if !emit_outputs {
        return Ok(());
    }
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    let mut output = fs::OpenOptions::new().append(true).open(output)?;
    write!(
        output,
        "base_revision={base}
head_revision={source}
tested_revision={tested}
stage={stage}
contract_path={contract}
lane={lane}
"
    )?;
    Ok(())
}

fn check_lineage(
    repo: &Path,
    tested: &str,
    checkout: &str,
    parents: &[&str],
    source: &str,
    event_base: &str,
    event: &str,
) -> Result<()> {
    ensure!(
        tested == checkout,
        "checked-out commit does not match GITHUB_SHA"
    );
    if event == "pull_request" {
        let [first, second] = parents else {
            bail!("tested PR merge commit must have exactly two parents");
        };
        ensure!(
            *second == source,
            "tested PR merge commit does not bind the declared source head"
        );
        ensure!(
            git(repo, &["merge-base", "--is-ancestor", event_base, first])?
                .status
                .success(),
            "declared event base is not an ancestor of the tested base revision"
        );
    }
    Ok(())
}

fn write_binding(repo: &Path, receipt: &Value) -> Result<()> {
    let directory = Dir::open_ambient_dir(repo, ambient_authority())?;
    match directory.create_dir("target") {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let target = directory.open_dir_nofollow("target")?;
    write_receipt(&target, "ci-revision-binding.json", receipt)
}

fn write_receipt(directory: &Dir, basename: &str, receipt: &Value) -> Result<()> {
    let mut file =
        directory.open_with(basename, OpenOptions::new().write(true).create_new(true))?;
    serde_json::to_writer_pretty(&mut file, receipt)?;
    writeln!(file)?;
    Ok(())
}

fn commit(repo: &Path, rev: &str) -> Result<String> {
    ensure!(
        matches!(rev.len(), 40 | 64)
            && rev
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "pull_request event base and head must be full commit IDs"
    );
    git_text(
        repo,
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )
}

fn git_text(repo: &Path, arguments: &[&str]) -> Result<String> {
    let output = git(repo, arguments)?;
    ensure!(
        output.status.success(),
        "git command failed: {} ({})",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn git(repo: &Path, arguments: &[&str]) -> io::Result<Output> {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(arguments)
        .output()
}
