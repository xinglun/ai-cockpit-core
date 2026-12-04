use anyhow::{Context, Result, bail, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Lane {
    Windows,
    MacWorkspace,
    Quality,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut arguments = env::args_os().skip(1);
    let lane = match arguments.next() {
        None => Lane::Windows,
        Some(argument) if argument == "--mac-workspace" => Lane::MacWorkspace,
        Some(argument) if argument == "--quality" => Lane::Quality,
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
        &env::var("EVENT_NAME")?,
        &env::var("GITHUB_SHA")?,
        event_path.as_deref().map(Path::new),
        &env::var("PR_HEAD_SHA").unwrap_or_default(),
        &env::var("PR_BASE_SHA").unwrap_or_default(),
        lane,
    )
}

fn bind(
    repo: &Path,
    event: &str,
    github: &str,
    event_path: Option<&Path>,
    pr_head: &str,
    pr_base: &str,
    lane: Lane,
) -> Result<()> {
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
        let path =
            event_path.context("GitHub event payload is unavailable for pull_request binding")?;
        let payload = fs::read(path)
            .context("GitHub event payload is unavailable for pull_request binding")?;
        let payload: Value = serde_json::from_slice(
            payload
                .strip_prefix(&[0xef, 0xbb, 0xbf])
                .unwrap_or(&payload),
        )?;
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
    write_binding(
        repo,
        &json!({
            "schemaVersion": 1,
            "kind": "ci_revision_binding",
            "eventName": event,
            "sourceHeadRevision": source,
            "routeHeadRevision": route_head,
            "testedRevision": tested,
            "eventBaseRevision": event_base,
            "testedBaseRevision": tested_base,
            "testedParents": parents,
        }),
    )?;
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
        )?;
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
    let profile = route["selectedProfile"]
        .as_str()
        .filter(|profile| matches!(*profile, "light" | "standard" | "strict"))
        .context("quality route has an invalid profile")?;
    let base = route["baseRevision"]
        .as_str()
        .context("quality route has no base revision")?;
    let base = commit(repo, base)?;
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    let mut output = fs::OpenOptions::new().append(true).open(output)?;
    write!(
        output,
        "profile={profile}
base_revision={base}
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
