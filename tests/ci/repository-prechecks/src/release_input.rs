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

pub(super) fn validate(root: &Path) -> Result<(), String> {
    git(
        root,
        &[
            "rev-parse",
            "--verify",
            &format!("{}^{{commit}}", input("GITHUB_SHA")?),
        ],
    )?;
    let stage_intel = input("STAGE_INTEL_CANDIDATE")? == "true";
    let stage_apple_silicon = env::var("STAGE_APPLE_SILICON_CANDIDATE").as_deref() == Ok("true");
    let publish_intel = input("PUBLISH_INTEL_CANDIDATE")? == "true";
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
    if scoped_selections != 0
        && (scoped_selections != 1
            || input("EVENT_NAME")? != "workflow_dispatch"
            || publish_candidate != "false"
            || input("INPUT_POST_RELEASE_ACCEPTANCE")? != "false"
            || input("INPUT_CLOSE_ONLY")? != "false"
            || !input("INPUT_HANDOFF_RUN_ID")?.is_empty()
            || !input("INPUT_REUSE_RUN_ID")?.is_empty()
            || !input("INPUT_REUSE_ACCEPTANCE_RUN_ID")?.is_empty())
    {
        return Err("select one macOS candidate route in a manual dispatch; it cannot combine with full publication, public acceptance, close or reuse".into());
    }
    if input("EVENT_NAME")? != "workflow_dispatch" {
        return Ok(());
    }
    let tag = input("INPUT_TO_TAG")?;
    if tag.is_empty() {
        return Err("release dispatch requires to_tag".into());
    }
    if env::var("INPUT_SOURCE_ONLY_PREVIEW").as_deref() == Ok("true") {
        let numbered = |name| {
            env::var(name)
                .ok()
                .and_then(|value| value.parse::<std::num::NonZeroU64>().ok())
                .is_some()
        };
        if publish_candidate != "false"
            || scoped_selections != 0
            || input("INPUT_POST_RELEASE_ACCEPTANCE")? != "false"
            || input("INPUT_CLOSE_ONLY")? != "false"
            || !semantic_tag(&tag)
            || !numbered("INPUT_SOURCE_ONLY_PULL_REQUEST")
            || !numbered("INPUT_SOURCE_ONLY_CI_RUN")
        {
            return Err("source-only preview needs a semantic label, exact PR and CI inputs and no publication or acceptance mode".into());
        }
        return Ok(());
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
