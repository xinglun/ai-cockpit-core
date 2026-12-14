use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(super) const MAX_CASES: usize = 16;

fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn revision(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn read_binding(path: &Path) -> Option<String> {
    let info = fs::symlink_metadata(path).ok()?;
    if !info.is_file() || info.len() > 4096 {
        return None;
    }
    let binding: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if binding["kind"] != "ci_revision_binding" {
        return None;
    }
    let sha = binding["testedRevision"].as_str()?;
    revision(sha).then(|| sha.to_owned())
}

pub(crate) fn record(
    stage: &str,
    target: Option<&str>,
    reason: &str,
    exit: Option<i32>,
    cases: &[String],
    truncated: bool,
) {
    let Some(directory) = env::var_os("CI_FAILURE_DIAGNOSTIC_DIR") else {
        return;
    };
    let Some(workflow) = env::var("GITHUB_WORKFLOW_SHA")
        .ok()
        .filter(|value| revision(value))
    else {
        eprintln!("CI failure diagnostic unavailable: missing workflow revision");
        return;
    };
    let scope = env::var("CI_FAILURE_DIAGNOSTIC_SCOPE")
        .ok()
        .filter(|value| token(value));
    let action = env::var("GITHUB_ACTION").ok().filter(|value| token(value));
    if !token(stage) || !token(reason) || target.is_some_and(|value| !token(value)) {
        return;
    }
    let identity = [scope.as_deref(), action.as_deref(), Some(stage)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("-");
    let platform = env::var("RUNNER_OS").ok().filter(|value| token(value));
    let number = |key| {
        env::var(key)
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
    };
    let tested = [
        "target/ci-revision-binding.json",
        "target/ci-revision-binding-macos.json",
    ]
    .iter()
    .find_map(|path| read_binding(Path::new(path)));
    let candidate = env::var("GITHUB_SHA").ok().filter(|value| revision(value));
    let red = serde_json::json!({
        "schemaVersion": 1, "kind": "ci_failure_diagnostic", "complete": false,
        "coverageClaimed": false, "workflowSha": workflow, "candidateRevision": candidate, "testedRevision": tested,
        "runId": number("GITHUB_RUN_ID"), "attempt": number("GITHUB_RUN_ATTEMPT"),
        "platform": platform, "scope": scope, "stepId": action, "stage": stage, "target": target,
        "reason": reason, "exitCode": exit,
        "failedCases": cases.iter().take(MAX_CASES).collect::<Vec<_>>(),
        "failedCasesTruncated": truncated || cases.len() > MAX_CASES,
    });
    let directory = PathBuf::from(directory);
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(&directory)?;
        if !fs::symlink_metadata(&directory)?.is_dir() {
            return Err(std::io::Error::other("diagnostic path is not a regular directory").into());
        }
        let file = fs::File::create_new(directory.join(format!("{identity}.json")))?;
        serde_json::to_writer(file, &red)?;
        Ok(())
    })();
    if result.is_err() {
        eprintln!("CI failure diagnostic unavailable: cannot persist bounded record");
    }
}
