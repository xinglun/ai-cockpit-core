use std::{env, path::Path, process::Command};

fn input(name: &str) -> Result<String, String> {
    env::var(name).map_err(|error| format!("release workflow input {name}: {error}"))
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|error| format!("start git {}: {error}", args[0]))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    String::from_utf8(output.stdout)
        .map(|output| output.trim_end_matches('\n').to_owned())
        .map_err(|error| format!("git {}: {error}", args[0]))
}

fn semantic_tag(tag: &str) -> bool {
    let Some(parts) = tag.strip_prefix('v') else {
        return false;
    };
    let mut parts = parts.split('.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    }) && parts.next().is_none()
}

fn require_first_attempt(attempt: &str) -> Result<(), String> {
    if attempt == "1" {
        return Ok(());
    }
    Err("release_fresh_run_required: start a new Release workflow run; rerunning jobs cannot establish fresh release acceptance".into())
}

pub(super) fn validate_fresh_attempt() -> Result<(), String> {
    let attempt = env::var("GITHUB_RUN_ATTEMPT").unwrap_or_default();
    require_first_attempt(&attempt)
}

fn numbered(name: &str) -> bool {
    env::var(name)
        .ok()
        .and_then(|value| value.parse::<std::num::NonZeroU64>().ok())
        .is_some()
}

fn validate_independent_release_branch(root: &Path, tag: &str) -> Result<(), String> {
    let revision = input("GITHUB_SHA")?;
    let reference = format!("refs/heads/release/{tag}");
    if input("GITHUB_REF")? != reference
        || git(root, &["ls-remote", "--heads", "origin", &reference])?
            != format!("{revision}\t{reference}")
    {
        return Err("independent publication must bind the exact release branch tip".into());
    }
    let tag_ref = format!("refs/tags/{tag}");
    let peeled = format!("{tag_ref}^{{}}");
    let remote = git(root, &["ls-remote", "origin", &tag_ref, &peeled])?;
    if remote.is_empty() {
        if git(root, &["cat-file", "-t", &tag_ref]).is_ok() {
            return Err("planned release tag conflicts with an unbound local tag".into());
        }
        return Ok(());
    }
    let mut lines = remote.lines();
    let Some((object, name)) = lines.next().and_then(|line| line.split_once('\t')) else {
        return Err("independent release tag observation is malformed".into());
    };
    if name != tag_ref
        || object.len() != 40
        || !object
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || object.bytes().all(|b| b == b'0')
        || lines.next() != Some(format!("{revision}\t{peeled}").as_str())
        || lines.next().is_some()
    {
        return Err(
            "existing release tag is not an annotated immutable tag of this candidate".into(),
        );
    }
    if let Ok(kind) = git(root, &["cat-file", "-t", &tag_ref])
        && (kind != "tag"
            || git(root, &["rev-parse", &tag_ref])? != object
            || git(root, &["rev-parse", &peeled])? != revision)
    {
        return Err("local release tag differs from the remote binding".into());
    }
    Ok(())
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    git(
        root,
        &[
            "rev-parse",
            "--verify",
            &format!("{}^{{commit}}", input("GITHUB_SHA")?),
        ],
    )?;
    let stage_intel = env::var("STAGE_INTEL_CANDIDATE").as_deref() == Ok("true");
    let stage_apple_silicon = env::var("STAGE_APPLE_SILICON_CANDIDATE").as_deref() == Ok("true");
    let publish_intel = env::var("PUBLISH_INTEL_CANDIDATE").as_deref() == Ok("true");
    let publish_candidate = input("PUBLISH_CANDIDATE")?;
    if publish_candidate == "true" {
        validate_fresh_attempt()?;
    }
    if input("PUBLISH_EXISTING_TAG")? != "false" {
        return Err("historical release recovery is retired".into());
    }
    let scoped_selections = [stage_intel, stage_apple_silicon, publish_intel]
        .into_iter()
        .filter(|selected| *selected)
        .count();
    if scoped_selections != 0 || env::var("INPUT_SOURCE_ONLY_PREVIEW").as_deref() == Ok("true") {
        return Err("retired Release mode: use full five-platform publication or existing public acceptance".into());
    }
    let independent_branch = env::var("INPUT_SOURCE_ONLY_RELEASE_BRANCH").as_deref() == Ok("true");
    if input("EVENT_NAME")? != "workflow_dispatch" {
        if independent_branch {
            return Err("independent release requires an explicit manual dispatch".into());
        }
        return Ok(());
    }
    let tag = input("INPUT_TO_TAG")?;
    if tag.is_empty() {
        return Err("release dispatch requires to_tag".into());
    }
    if independent_branch {
        if publish_candidate != "true"
            || scoped_selections != 0
            || env::var("INPUT_SOURCE_ONLY_PREVIEW").as_deref() == Ok("true")
            || input("INPUT_POST_RELEASE_ACCEPTANCE")? != "false"
            || input("INPUT_CLOSE_ONLY")? != "false"
            || !input("INPUT_HANDOFF_RUN_ID")?.is_empty()
            || !input("INPUT_REUSE_RUN_ID")?.is_empty()
            || !input("INPUT_REUSE_ACCEPTANCE_RUN_ID")?.is_empty()
            || !semantic_tag(&tag)
            || !numbered("INPUT_SOURCE_ONLY_PULL_REQUEST")
            || !numbered("INPUT_SOURCE_ONLY_CI_RUN")
        {
            return Err("independent release requires full publication, a semantic label and accepted main anchor without other Release modes".into());
        }
        return validate_independent_release_branch(root, &tag);
    }
    if publish_candidate == "true"
        && ["INPUT_SOURCE_ONLY_PULL_REQUEST", "INPUT_SOURCE_ONLY_CI_RUN"]
            .iter()
            .any(|name| env::var(name).is_ok_and(|value| !value.is_empty()))
    {
        return Err("legacy clean-source publication is retired; use the independent release branch and five-host validation".into());
    }
    if input("INPUT_FROM_TAG")?.is_empty()
        && (publish_candidate != "true"
            || scoped_selections != 0
            || input("INPUT_POST_RELEASE_ACCEPTANCE")? != "false"
            || input("INPUT_CLOSE_ONLY")? != "false")
    {
        return Err("from_tag is required except for a first full release".into());
    }
    if !(scoped_selections != 0 || publish_candidate == "true") {
        return Ok(());
    }
    if !semantic_tag(&tag) {
        return Err("publication dispatch requires a semantic to_tag".into());
    }
    if !git(root, &["cat-file", "-t", &tag]).is_ok_and(|kind| kind == "tag") {
        return Err("publication dispatch requires an annotated immutable tag".into());
    }
    let revision = git(root, &["rev-parse", &format!("{tag}^{{}}")])?;
    let reference = format!("refs/tags/{tag}^{{}}");
    let remote = git(root, &["ls-remote", "origin", &reference])?;
    if remote != format!("{revision}\t{reference}") {
        return Err("publication tag must match the remote immutable peeled commit".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::require_first_attempt;

    #[test]
    fn new_publication_needs_the_first_attempt_of_a_new_run() {
        assert!(require_first_attempt("1").is_ok());
        for stale in ["", "0", "2", "123", "01", "invalid"] {
            assert!(
                require_first_attempt(stale)
                    .unwrap_err()
                    .contains("release_fresh_run_required"),
                "{stale:?}"
            );
        }
    }
}
