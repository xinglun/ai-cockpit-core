#[path = "../../../crates/cockpit-cli/src/ci_token.rs"]
mod shared_ci_token;

#[path = "../../../crates/cockpit-cli/src/ci_revision_syntax.rs"]
mod shared_ci_revision;

use std::{collections::BTreeSet, env, fs, io, path::PathBuf};

fn token(value: &str) -> bool {
    shared_ci_token::valid_token(value)
}

fn revision(value: &str) -> bool {
    shared_ci_revision::valid_revision(value)
}

fn failed_stages(stages: &[String]) -> Option<Vec<&str>> {
    if stages.is_empty() || stages.len() > 16 {
        return None;
    }
    let mut distinct = BTreeSet::new();
    let mut failed = Vec::new();
    for stage in stages {
        let (id, outcome) = stage.split_once('=')?;
        if !token(id) || !distinct.insert(id) {
            return None;
        }
        match outcome {
            "failure" => failed.push(id),
            "success" | "skipped" | "cancelled" | "" => {}
            _ => return None,
        }
    }
    Some(failed)
}

pub(super) fn retain_outcomes(keys: &[String]) -> io::Result<()> {
    if keys.is_empty() || keys.len() > 16 || keys.iter().any(|key| !token(key)) {
        return Err(io::Error::other("invalid release stage IDs"));
    }
    let stages = keys
        .iter()
        .map(|key| {
            format!(
                "{key}={}",
                env::var(format!("COCKPIT_OUTCOME_{key}")).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    retain(&stages)
}

fn retain(stages: &[String]) -> io::Result<()> {
    let failed = failed_stages(stages)
        .ok_or_else(|| io::Error::other("invalid release stage outcome envelope"))?;
    if failed.is_empty() {
        return Ok(());
    }
    let read = |key: &str| env::var(key).map_err(io::Error::other);
    let workflow = read("GITHUB_WORKFLOW_SHA")?;
    let scope = read("CI_FAILURE_DIAGNOSTIC_SCOPE")?;
    let platform = read("RUNNER_OS")?;
    if !revision(&workflow) || !token(&scope) || !token(&platform) {
        return Err(io::Error::other("invalid release diagnostic identity"));
    }
    let run = read("GITHUB_RUN_ID")?
        .parse::<u64>()
        .map_err(io::Error::other)?;
    let attempt = read("GITHUB_RUN_ATTEMPT")?
        .parse::<u64>()
        .map_err(io::Error::other)?;
    let identity = env::var("VERIFIED_RELEASE_SOURCE_REVISION")
        .ok()
        .filter(|value| revision(value))
        .map_or_else(|| "null".to_owned(), |value| format!("\"{value}\""));
    let directory = PathBuf::from(read("CI_FAILURE_DIAGNOSTIC_DIR")?);
    fs::create_dir_all(&directory)?;
    if !fs::symlink_metadata(&directory)?.is_dir() {
        return Err(io::Error::other(
            "release diagnostic path is not a directory",
        ));
    }
    for stage in failed {
        use std::io::Write;
        let mut file = fs::File::create_new(directory.join(format!("{scope}-{stage}.json")))?;
        writeln!(
            file,
            "{{\"schemaVersion\":1,\"kind\":\"ci_failure_diagnostic\",\"complete\":false,\"coverageClaimed\":false,\"workflowSha\":\"{workflow}\",\"releaseSourceRevision\":{identity},\"runId\":{run},\"attempt\":{attempt},\"platform\":\"{platform}\",\"scope\":\"{scope}\",\"stage\":\"{stage}\",\"reason\":\"provider_step_failure\"}}"
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &[&str]) -> Option<Vec<String>> {
        let values = input.iter().map(ToString::to_string).collect::<Vec<_>>();
        failed_stages(&values).map(|stages| stages.into_iter().map(ToString::to_string).collect())
    }

    #[test]
    fn retains_all_red_phases_but_never_forges_unexecuted_or_arbitrary_outcomes() {
        assert_eq!(
            parse(&[
                "compile=failure",
                "seal=",
                "package=skipped",
                "install=failure"
            ]),
            Some(vec!["compile".into(), "install".into()])
        );
        assert_eq!(parse(&["compile=success", "seal=cancelled"]), Some(vec![]));
        assert_eq!(parse(&["compile=failure", "compile=success"]), None);
        assert_eq!(parse(&["compile=arbitrary logs"]), None);
        assert_eq!(parse(&["../compile=failure"]), None);
    }
}
