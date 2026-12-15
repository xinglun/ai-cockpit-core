use crate::{OfflinePlan, WorldlineError};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn run(
    repo: &Path,
    operation: &'static str,
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<String, WorldlineError> {
    let mut command = git_command(repo);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn()?;
    if let Some(bytes) = input
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin.write_all(bytes)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(WorldlineError::Git {
            operation,
            detail: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

fn git_command(repo: &Path) -> Command {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .arg("-C")
        .arg(repo);
    command
}

pub(crate) fn check_fixture(
    repo: &Path,
    plan: &OfflinePlan,
    require_current_rules: bool,
) -> Result<(), WorldlineError> {
    let base = plan.base.as_str();
    let target = plan.target_ref.as_str();
    let document = plan.document.as_str();
    let local_rule_remote = plan.local_rule_remote.as_deref();
    let local_rule_ref = plan.local_rule_ref.as_deref();
    let local_rule_tip = plan.local_rule_tip.as_deref();
    if document != "document.md"
        || !target.starts_with("refs/worldline/offline/")
        || target.len() <= "refs/worldline/offline/".len()
    {
        return Err(WorldlineError::InvalidPlan(
            "only document.md and a dedicated offline ref are supported",
        ));
    }
    if base.len() != 40 || !base.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(WorldlineError::InvalidPlan(
            "the base must be a full Git object ID",
        ));
    }
    run(repo, "check ref", &["check-ref-format", target], None)?;
    if require_current_rules {
        check_rule_remote(repo, local_rule_remote)?;
    }
    match (local_rule_remote, local_rule_ref, local_rule_tip) {
        (None, None, None) => (),
        (Some(_), Some(rule_ref), Some(tip))
            if rule_ref.starts_with("refs/heads/")
                && tip.len() == 40
                && tip.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            run(
                repo,
                "check rule ref",
                &["check-ref-format", rule_ref],
                None,
            )?;
            if require_current_rules {
                let actual = run(
                    repo,
                    "read local rule tip",
                    &["ls-remote", "origin", rule_ref],
                    None,
                )?;
                if actual != format!("{tip}\t{rule_ref}") {
                    return Err(WorldlineError::InvalidPlan("the local rule tip changed"));
                }
            }
        }
        _ => {
            return Err(WorldlineError::InvalidPlan(
                "local rule source, ref and tip must be pinned together",
            ));
        }
    }
    let names = run(
        repo,
        "check base tree",
        &["ls-tree", "--name-only", base],
        None,
    )?;
    if names != document {
        return Err(WorldlineError::InvalidPlan(
            "the base tree must contain exactly the allowed document",
        ));
    }
    let entry = run(
        repo,
        "check document mode",
        &["ls-tree", base, document],
        None,
    )?;
    if !entry.starts_with("100644 blob ") {
        return Err(WorldlineError::InvalidPlan(
            "the allowed document must be a regular Git blob",
        ));
    }
    ref_oid(repo, target)?;
    Ok(())
}

fn check_rule_remote(repo: &Path, allowed: Option<&str>) -> Result<(), WorldlineError> {
    let remotes = run(repo, "check remotes", &["remote"], None)?;
    let Some(allowed) = allowed else {
        return if remotes.is_empty() {
            Ok(())
        } else {
            Err(WorldlineError::InvalidPlan(
                "the fixture repository must have no remote",
            ))
        };
    };
    let path = Path::new(allowed);
    if remotes != "origin"
        || !path.is_absolute()
        || path.canonicalize().ok().as_deref() != Some(path)
        || path.starts_with(repo)
        || run(
            path,
            "check bare rule source",
            &["rev-parse", "--is-bare-repository"],
            None,
        )? != "true"
        || run(
            repo,
            "check fetch rule URL",
            &["remote", "get-url", "--all", "origin"],
            None,
        )? != allowed
        || run(
            repo,
            "check push rule URL",
            &["remote", "get-url", "--push", "--all", "origin"],
            None,
        )? != allowed
    {
        return Err(WorldlineError::InvalidPlan(
            "only one pinned local bare rule source is supported",
        ));
    }
    Ok(())
}

pub(crate) fn read_document(
    repo: &Path,
    base: &str,
    document: &str,
) -> Result<Vec<u8>, WorldlineError> {
    let spec = format!("{base}:{document}");
    let output = git_command(repo).args(["show", &spec]).output()?;
    if !output.status.success() {
        return Err(WorldlineError::Git {
            operation: "read document",
            detail: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    Ok(output.stdout)
}

pub(crate) fn ref_oid(repo: &Path, target: &str) -> Result<String, WorldlineError> {
    let value = run(
        repo,
        "read direct ref",
        &[
            "for-each-ref",
            "--format=%(refname)%00%(symref)%00%(objectname)",
            target,
        ],
        None,
    )?;
    let mut fields = value.split('\0');
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some(name), Some(""), Some(oid), None)
            if name == target
                && oid.len() == 40
                && oid.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            Ok(oid.into())
        }
        _ => Err(WorldlineError::InvalidPlan(
            "target must be one existing direct 40-hex ref",
        )),
    }
}

pub(crate) fn prepare_commit(
    repo: &Path,
    base: &str,
    document: &str,
    bytes: &[u8],
    operation: &str,
) -> Result<String, WorldlineError> {
    let blob = run(
        repo,
        "write blob",
        &["hash-object", "-w", "--stdin"],
        Some(bytes),
    )?;
    let tree_line = format!("100644 blob {blob}\t{document}\n");
    let tree = run(repo, "write tree", &["mktree"], Some(tree_line.as_bytes()))?;
    let message = format!("Worldline offline operation {operation}");
    let output = git_command(repo)
        .args(["commit-tree", &tree, "-p", base, "-m", &message])
        .env("GIT_AUTHOR_NAME", "Worldline Fixture")
        .env("GIT_AUTHOR_EMAIL", "worldline@example.invalid")
        .env("GIT_COMMITTER_NAME", "Worldline Fixture")
        .env("GIT_COMMITTER_EMAIL", "worldline@example.invalid")
        .env("GIT_AUTHOR_DATE", "2001-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2001-01-01T00:00:00Z")
        .output()?;
    if !output.status.success() {
        return Err(WorldlineError::Git {
            operation: "write commit",
            detail: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

pub(crate) fn update_ref(
    repo: &Path,
    target: &str,
    new: &str,
    old: &str,
) -> Result<(), WorldlineError> {
    run(
        repo,
        "compare and update ref",
        &["update-ref", "--no-deref", target, new, old],
        None,
    )
    .map(|_| ())
}
