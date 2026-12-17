use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_release::version_consistency::WorkspaceVersion;
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Output;

use super::ObservedSourceOnlyRoot;

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const LOCK: &str = "Cargo.lock";

struct CandidateView<'a> {
    root: &'a Path,
    branch: &'a str,
    repository_id: u64,
    run_id: u64,
    attempt: u64,
    head: String,
    tree: String,
    manifest_digest: String,
    lock_digest: String,
}

#[derive(Debug)]
struct SourceFacts {
    branch: String,
    repository_id: u64,
    run_id: u64,
    attempt: u64,
    head: String,
    tree: String,
    manifest_digest: String,
    lock_digest: String,
    version: WorkspaceVersion,
    findings: Vec<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    GitRoot,
    GitHead,
    GitTree,
    GitStatus,
    CargoMetadata,
}

impl Probe {
    fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::GitRoot => &[
                "--no-replace-objects",
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
            ],
            Self::GitHead => &[
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "HEAD^{commit}",
            ],
            Self::GitTree => &[
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "HEAD^{tree}",
            ],
            Self::GitStatus => &[
                "--no-replace-objects",
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignored",
                "--ignore-submodules=none",
            ],
            Self::CargoMetadata => &[
                "metadata",
                "--no-deps",
                "--locked",
                "--offline",
                "--format-version",
                "1",
            ],
        }
    }
}

trait ProbeSession {
    fn require_expected_source(&mut self, candidate: &CandidateView<'_>) -> Result<()>;
    fn observe(&mut self, request: Probe, root: &Path) -> Result<Output>;
}

fn observe_source(
    candidate: &CandidateView<'_>,
    session: &mut impl ProbeSession,
) -> Result<SourceFacts> {
    observe_source_after_enrollment(candidate, session, |_| Ok(())).map(|(facts, ())| facts)
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct SourceGovernanceComponent {
    gate_id: String,
    facts: SourceFacts,
}

#[cfg(target_os = "linux")]
fn observe_registered_source_role(
    candidate: &CandidateView<'_>,
    session: &mut impl ProbeSession,
) -> Result<SourceGovernanceComponent> {
    use crate::local_repository_gates::hosted::diagnostic_schedule::DiagnosticGateSchedule;
    let (facts, gate_id) = observe_source_after_enrollment(candidate, session, |manifest| {
        let schedule = DiagnosticGateSchedule::from_committed_capture(
            candidate.root,
            &candidate.head,
            &candidate.manifest_digest,
            manifest,
        )?;
        Ok(schedule.registered_source_governance_id()?.to_owned())
    })?;
    ensure!(
        !facts
            .findings
            .iter()
            .any(crate::repository_gate_report::governance_finding_blocks),
        "registered source-governance Gate has blocking findings"
    );
    Ok(SourceGovernanceComponent { gate_id, facts })
}

fn observe_source_after_enrollment<T>(
    candidate: &CandidateView<'_>,
    session: &mut impl ProbeSession,
    enroll: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<(SourceFacts, T)> {
    ensure!(
        candidate.repository_id != 0
            && candidate.run_id != 0
            && candidate.attempt != 0
            && candidate
                .branch
                .strip_prefix("refs/heads/")
                .is_some_and(|name| !name.is_empty()),
        "source observation lacks a same-repository branch/run binding"
    );
    session.require_expected_source(candidate)?;
    let before = check_candidate_source(candidate, session)?;
    let enrolled = enroll(&before.manifest)?;
    let observer = ObservedSourceOnlyRoot::observe(candidate.root)?.read_registry();
    let metadata = checked_probe(session, Probe::CargoMetadata, candidate.root)?;
    let (version, records) = observer.complete_with_locked_metadata(&metadata, &before.lock)?;
    let after = check_candidate_source(candidate, session)?;
    ensure!(
        before.manifest == after.manifest && before.lock == after.lock,
        "observed source inputs changed before completion"
    );
    session.require_expected_source(candidate)?;
    Ok((
        SourceFacts {
            branch: candidate.branch.to_owned(),
            repository_id: candidate.repository_id,
            run_id: candidate.run_id,
            attempt: candidate.attempt,
            head: candidate.head.clone(),
            tree: candidate.tree.clone(),
            manifest_digest: candidate.manifest_digest.clone(),
            lock_digest: candidate.lock_digest.clone(),
            version,
            findings: records.findings,
        },
        enrolled,
    ))
}

struct CapturedSourceInputs {
    manifest: Vec<u8>,
    lock: Vec<u8>,
}

fn check_candidate_source(
    candidate: &CandidateView<'_>,
    session: &mut impl ProbeSession,
) -> Result<CapturedSourceInputs> {
    let root = candidate.root;
    ensure!(
        root.is_absolute()
            && fs::symlink_metadata(root).is_ok_and(|metadata| metadata.is_dir())
            && root.canonicalize()? == root,
        "source is not the bound canonical checkout"
    );
    match fs::symlink_metadata(root.join("cargo-metadata.json")) {
        Err(error) if error.kind() == ErrorKind::NotFound => (),
        _ => anyhow::bail!("source observation refuses a checkout-root Cargo metadata fixture"),
    }
    let git_root = checked_probe(session, Probe::GitRoot, root)?;
    let actual_root = PathBuf::from(single_git_line(&git_root)?);
    ensure!(
        actual_root.is_absolute() && actual_root.canonicalize()? == root,
        "observed git root differs from the admitted source checkout"
    );
    let head = checked_probe(session, Probe::GitHead, root)?;
    ensure!(
        single_git_line(&head)? == candidate.head,
        "source HEAD changed"
    );
    let tree = checked_probe(session, Probe::GitTree, root)?;
    ensure!(
        single_git_line(&tree)? == candidate.tree,
        "source tree changed"
    );
    let manifest = crate::read_bounded_regular(root, &root.join(MANIFEST))?;
    ensure!(
        digest(&manifest) == candidate.manifest_digest,
        "source Gate manifest digest changed"
    );
    let lock = crate::read_bounded_regular(root, &root.join(LOCK))?;
    ensure!(
        digest(&lock) == candidate.lock_digest,
        "source Cargo.lock digest changed"
    );
    ensure!(
        checked_probe(session, Probe::GitStatus, root)?.is_empty(),
        "source checkout has tracked, untracked, ignored, or submodule changes"
    );
    Ok(CapturedSourceInputs { manifest, lock })
}

fn checked_probe(session: &mut impl ProbeSession, request: Probe, root: &Path) -> Result<Vec<u8>> {
    let observed = session.observe(request, root)?;
    ensure!(
        observed.status.success() && observed.stderr.is_empty(),
        "source observation probe {request:?} did not return a clean terminal"
    );
    Ok(observed.stdout)
}

fn single_git_line(bytes: &[u8]) -> Result<&str> {
    let value = std::str::from_utf8(bytes)?
        .strip_suffix('\n')
        .context("incomplete source Git line")?;
    let value = value.strip_suffix('\r').unwrap_or(value);
    ensure!(
        !value.is_empty() && !value.contains(['\r', '\n', '\0']),
        "invalid source Git line"
    );
    Ok(value)
}

fn digest(bytes: &[u8]) -> String {
    Digest::sha256_bytes(bytes).to_string()
}

mod tests;
