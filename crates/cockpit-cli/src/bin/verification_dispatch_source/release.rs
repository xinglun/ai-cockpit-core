use super::{read_committed_manifest, verify_exact_checkout};
use crate::{Result, executable, git, root, value, verify_candidate};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use cockpit_verification::{
    committed_gate_manifest::REGISTERED_GATE_PATH,
    github_dispatch_observation::{
        DiagnosticWorkflow, ManagedOwnerContext, full_workflow_revision, observe_owner_context,
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path};

const WORKFLOW: DiagnosticWorkflow = DiagnosticWorkflow::FullReleaseTests;

fn route(scope: ManagedOwnerContext<'_>, attempt: &str, default: &str) -> bool {
    default == "main"
        && attempt == "1"
        && observe_owner_context(scope, WORKFLOW, default)
            .is_some_and(|observed| observed.matches_workflow_route && observed.matches_owner)
}

pub(super) fn recorded_file(root: &Path, relative: &str, bytes: &[u8]) -> Result<()> {
    let path = root.join(relative);
    if !path
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == bytes.len() as u64)
        || path.canonicalize().ok().as_deref() != Some(path.as_path())
        || fs::read(path).ok().as_deref() != Some(bytes)
    {
        return Err("release_test_checkout_bytes_differ_from_commit");
    }
    Ok(())
}

fn positive_integer(raw: &str) -> Result<u64> {
    raw.parse::<u64>()
        .ok()
        .filter(|id| *id != 0 && id.to_string() == raw)
        .ok_or("missing_exact_release_dispatch_identity")
}

pub(super) fn snapshot() -> Result<Value> {
    let repository = value("GITHUB_REPOSITORY")?;
    let native = value("RELEASE_TEST_TARGET")?;
    let lane = NativeReleaseTestLane::parse(&native)
        .filter(|lane| lane.matches_current_process())
        .ok_or("release_test_target_is_not_this_native_host")?;
    if !route(
        ManagedOwnerContext {
            repository: &repository,
            event: &value("GITHUB_EVENT_NAME")?,
            reference: &value("GITHUB_REF")?,
            workflow_reference: &value("GITHUB_WORKFLOW_REF")?,
            owner: &value("GITHUB_REPOSITORY_OWNER")?,
            actor: &value("GITHUB_ACTOR")?,
            triggering_actor: &value("GITHUB_TRIGGERING_ACTOR")?,
        },
        &value("GITHUB_RUN_ATTEMPT")?,
        &value("RELEASE_TEST_DEFAULT_BRANCH")?,
    ) {
        return Err("release_test_dispatch_not_in_canonical_owner_route");
    }
    let repository_id = positive_integer(&value("GITHUB_REPOSITORY_ID")?)?;
    let run_id = positive_integer(&value("GITHUB_RUN_ID")?)?;
    let controller_sha = value("GITHUB_WORKFLOW_SHA")?;
    let base = value("RELEASE_TEST_BASE")?;
    let head = value("RELEASE_TEST_HEAD")?;
    if value("GITHUB_SHA")? != controller_sha
        || ![&controller_sha, &base, &head]
            .into_iter()
            .all(|sha| full_workflow_revision(sha))
    {
        return Err("release_test_dispatch_needs_exact_committed_identities");
    }
    let controller = root("CONTROLLER_ROOT")?;
    let candidate = root("CANDIDATE_ROOT")?;
    let git_path = executable("git")?
        .canonicalize()
        .map_err(|_| "release_test_needs_the_runner_git_path")?;
    if controller.starts_with(&candidate)
        || candidate.starts_with(&controller)
        || git_path.starts_with(&controller)
        || git_path.starts_with(&candidate)
    {
        return Err("release_test_controller_and_candidate_must_be_disjoint");
    }
    verify_exact_checkout(&controller, &controller_sha)?;
    let branch = verify_candidate(&candidate, &head, &repository)?;
    for root in [&controller, &candidate] {
        if !git(root, &["branch", "--show-current"])?.is_empty() {
            return Err("release_test_checkout_must_be_detached");
        }
        let origin = git(root, &["remote", "get-url", "origin"])?;
        let origin = origin.trim_end();
        if origin.strip_suffix(".git").unwrap_or(origin)
            != format!("https://github.com/{repository}")
        {
            return Err("release_test_sources_must_share_the_actual_repository");
        }
    }
    let workflow_ref = format!("{controller_sha}:{}", WORKFLOW.path());
    let workflow_blob = git(&controller, &["rev-parse", "--verify", &workflow_ref])?;
    let workflow_blob = workflow_blob.trim_end();
    let workflow_bytes = git(&controller, &["cat-file", "blob", &workflow_ref])?;
    recorded_file(&controller, WORKFLOW.path(), workflow_bytes.as_bytes())?;
    let tree = git(&candidate, &["rev-parse", "--verify", "HEAD^{tree}"])?;
    let tree = tree.trim_end();
    if !full_workflow_revision(tree)
        || !full_workflow_revision(workflow_blob)
        || git(
            &candidate,
            &["merge-base", &head, "refs/remotes/origin/main"],
        )?
        .trim_end()
            != base
    {
        return Err("release_test_baseline_not_the_observed_canonical_merge_base");
    }
    let (manifest, manifest_digest) = read_committed_manifest(&git_path, &candidate, &head)?;
    let lock = git(
        &candidate,
        &["cat-file", "blob", &format!("{head}:Cargo.lock")],
    )?;
    recorded_file(&candidate, REGISTERED_GATE_PATH, manifest.bytes())?;
    recorded_file(&candidate, "Cargo.lock", lock.as_bytes())?;
    verify_exact_checkout(&controller, &controller_sha)?;
    verify_exact_checkout(&candidate, &head)?;
    Ok(json!({
        "schemaVersion":1, "kind":"release_tests_local_source_observation",
        "identityClass":"local_checked_source_only", "providerVerified":false,
        "complete":false, "formalAcceptance":false,
        "repositoryId":repository_id, "runId":run_id, "attempt":1,
        "controller":controller_sha, "workflowBlob":workflow_blob,
        "target":lane.target(), "runnerImage":lane.runner_image(), "sourceReference":branch,
        "base":base, "head":head, "tree":tree, "manifestDigest":manifest_digest,
        "lockDigest":Digest::sha256_bytes(lock.as_bytes()),
    }))
}

pub(crate) fn observe_release_source() -> Result<()> {
    println!("{}", snapshot()?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_diagnostic_route_checks_owner_default_ref_and_first_attempt_without_protection() {
        let good = ManagedOwnerContext {
            repository: "owner/repo",
            event: "workflow_dispatch",
            reference: "refs/heads/main",
            workflow_reference: "owner/repo/.github/workflows/release-verification.yml@refs/heads/main",
            owner: "owner",
            actor: "owner",
            triggering_actor: "owner",
        };
        assert!(route(good, "1", "main"));
        assert!(!route(good, "2", "main"));
        assert!(!route(good, "1", "other"));
        for bad in [
            ManagedOwnerContext {
                actor: "collaborator",
                ..good
            },
            ManagedOwnerContext {
                triggering_actor: "collaborator",
                ..good
            },
            ManagedOwnerContext {
                event: "push",
                ..good
            },
            ManagedOwnerContext {
                reference: "refs/heads/validation",
                ..good
            },
            ManagedOwnerContext {
                workflow_reference: "owner/repo/.github/workflows/verification-ci.yml@refs/heads/main",
                ..good
            },
        ] {
            assert!(!route(bad, "1", "main"));
        }
    }
}
