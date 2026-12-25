use super::tested_impact::{
    ImpactUnavailable, MAX_GIT_OUTPUT, VerifiedTestedChanges, verify_with_git_reader,
};
use serde_json::Value;
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn git_read(source: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new("git")
        .arg("--no-replace-objects")
        .args(args)
        .current_dir(source)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let bounded = child.stdout.take().is_some_and(|stdout| {
        stdout
            .take(MAX_GIT_OUTPUT + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() as u64 <= MAX_GIT_OUTPUT
    });
    if !bounded {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    (bounded && status.success()).then_some(bytes)
}

pub(crate) fn verified_tested_changes(
    source: &Path,
    revision: &str,
    plan: &Value,
    quality: &Value,
    trusted_push_event: Option<&Value>,
) -> Result<VerifiedTestedChanges, ImpactUnavailable> {
    verify_with_git_reader(revision, plan, quality, trusted_push_event, |args| {
        git_read(source, args)
    })
}
