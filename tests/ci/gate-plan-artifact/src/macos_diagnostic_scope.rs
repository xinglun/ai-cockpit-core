use anyhow::{Context, Result, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde_json::Value;
use std::{
    env,
    io::Read,
    path::{Component, Path, PathBuf},
};

fn required(name: &str) -> Result<String> {
    env::var(name).with_context(|| format!("missing Mac diagnostic binding {name}"))
}

fn no_provider_tokens() -> Result<()> {
    for token in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
    ] {
        ensure!(
            env::var_os(token).is_none_or(|value| value.is_empty()),
            "Mac diagnostic cannot inherit a provider token"
        );
    }
    Ok(())
}

fn native_host() -> Result<&'static str> {
    match env::consts::ARCH {
        "aarch64" => Ok("aarch64-apple-darwin"),
        "x86_64" => Ok("x86_64-apple-darwin"),
        _ => anyhow::bail!("unsupported Mac diagnostic architecture"),
    }
}

pub(super) fn mode_for(scope: &Value) -> Result<&'static str> {
    let mode = match required("AI_COCKPIT_VERIFICATION_MODE")?.as_str() {
        "ordinary" => "ordinary",
        "release_tests" => "release_tests",
        _ => anyhow::bail!("unsupported Mac diagnostic mode"),
    };
    no_provider_tokens()?;
    let owner = required("GITHUB_REPOSITORY_OWNER")?;
    let actor = required("GITHUB_ACTOR")?;
    let triggering = required("GITHUB_TRIGGERING_ACTOR")?;
    let candidate = required("AI_COCKPIT_VERIFICATION_CANDIDATE_SHA")?;
    let workflow = required("GITHUB_WORKFLOW_SHA")?;
    let run = required("GITHUB_RUN_ID")?.parse::<u64>()?;
    let attempt = required("GITHUB_RUN_ATTEMPT")?.parse::<u64>()?;
    let host = native_host()?;
    let oid = |s: &str| cockpit_release_platform_verifier::shared_lower_hex::has_width(s, &[40]);
    ensure!(
        required("GITHUB_ACTIONS")? == "true"
            && required("GITHUB_EVENT_NAME")? == "workflow_dispatch"
            && required("GITHUB_REF_TYPE")? == "branch"
            && required("GITHUB_SHA")? == candidate
            && !owner.is_empty()
            && owner == actor
            && owner == triggering
            && oid(&candidate)
            && oid(&workflow)
            && run > 0
            && attempt > 0
            && scope["source"] == candidate
            && scope["workflow"] == workflow
            && scope["host"] == host
            && scope["run"] == run
            && scope["attempt"] == attempt,
        "Mac diagnostic scope or owner event differs"
    );
    let provider_root = PathBuf::from(required("AI_COCKPIT_VERIFICATION_PROVIDER_TEMP")?);
    let event_path = PathBuf::from(required("GITHUB_EVENT_PATH")?);
    let event = provider_event(&provider_root, &event_path)?;
    let repository = required("GITHUB_REPOSITORY")?;
    let workflow_ref = required("GITHUB_REF")?;
    let event_ref = event["ref"]
        .as_str()
        .context("missing Mac diagnostic event ref")?;
    ensure!(
        event["sender"]["login"] == owner
            && event["repository"]["full_name"] == repository
            && event["repository"]["owner"]["login"] == owner
            && (event_ref == workflow_ref
                || workflow_ref.strip_prefix("refs/heads/") == Some(event_ref))
            && (matching_inputs(&event, mode, &candidate, host)
                || (event["inputs"]["mode"] == mode
                    && event["inputs"]["candidate_sha"] == candidate
                    && required("RUNNER_ENVIRONMENT")? == "github-hosted"
                    && parallel::matches_parallel_release_host(
                        &required("VERIFICATION_COMMON_COMPONENT")?,
                        mode,
                        &event["inputs"]["native_target"],
                        &required("VERIFICATION_NATIVE_TARGET")?,
                        host,
                        (
                            &required("GITHUB_WORKFLOW_REF")?,
                            &repository,
                            &workflow_ref
                        ),
                    ))),
        "Mac diagnostic event payload differs",
    );
    Ok(mode)
}

#[path = "../../native_verification_parallel.rs"]
mod parallel;

fn matching_inputs(event: &Value, mode: &str, candidate: &str, host: &str) -> bool {
    event["inputs"]["mode"] == mode
        && event["inputs"]["candidate_sha"] == candidate
        && event["inputs"]["native_target"] == host
}

fn provider_event(root: &Path, path: &Path) -> Result<Value> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let canonical = root.canonicalize()?;
    let relative = path
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(&canonical))?;
    ensure!(
        path.canonicalize()? == canonical.join(relative),
        "Mac event alias is not canonical"
    );
    let mut directory = Dir::open_ambient_dir(canonical, ambient_authority())?;
    let mut parts = relative.components().peekable();
    while let Some(Component::Normal(name)) = parts.next() {
        if parts.peek().is_some() {
            directory = directory.open_dir_nofollow(name)?;
            continue;
        }
        let metadata = directory.symlink_metadata(name)?;
        ensure!(
            metadata.is_file() && metadata.len() <= LIMIT,
            "Mac event is not a bounded file"
        );
        let file = directory.open_with(
            name,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?;
        ensure!(file.metadata()?.is_file(), "Mac event is not regular");
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= LIMIT,
            "Mac event payload is oversized"
        );
        return Ok(serde_json::from_slice(
            bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
        )?);
    }
    anyhow::bail!("Mac diagnostic event is not in provider temporary directory")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn inputs_must_bind_the_exact_test_mode_candidate_and_native_architecture() {
        let a = "aarch64-apple-darwin";
        let x = "x86_64-apple-darwin";
        let event = serde_json::json!({"inputs": {"mode": "release_tests", "candidate_sha": "candidate", "native_target": a}});
        assert!(matching_inputs(&event, "release_tests", "candidate", a));
        assert!(!matching_inputs(&event, "ordinary", "candidate", a));
        assert!(!matching_inputs(&event, "release_tests", "different", a));
        assert!(!matching_inputs(&event, "release_tests", "candidate", x));
    }

    #[test]
    fn owner_event_must_be_bounded_regular_and_below_runner_temp() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let event = root.path().join("actual");
        fs::write(&event, b"{\"inputs\":{\"mode\":\"ordinary\"}}").unwrap();
        assert_eq!(
            provider_event(root.path(), &event).unwrap()["inputs"]["mode"],
            "ordinary"
        );

        let foreign = outside.path().join("event");
        fs::write(&foreign, b"{}").unwrap();
        assert!(provider_event(root.path(), &foreign).is_err());
        let alias = root.path().join("alias");
        symlink(&event, &alias).unwrap();
        assert!(provider_event(root.path(), &alias).is_err());

        let parent_alias = root.path().join("dir_alias");
        symlink(outside.path(), &parent_alias).unwrap();
        assert!(provider_event(root.path(), &parent_alias.join("event")).is_err());
    }
}
