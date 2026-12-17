use super::{
    CommittedNativeObservation, LocalLaneContext, LocalObservation, observe,
    observe_committed_native_source,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
const ORIGIN: &str = "https://github.com/owner/repository.git";
const BRANCH: &str = "refs/remotes/origin/release/2.0.0";

pub(crate) struct Fixture {
    root: PathBuf,
    controller: PathBuf,
    candidate: PathBuf,
    workflow_sha: String,
    workflow_blob: String,
    source_sha: String,
}

impl Fixture {
    fn new() -> Self {
        Self::with_manifest(b"{\"gates\":[]}\n")
    }

    pub(crate) fn with_manifest(manifest: &[u8]) -> Self {
        let root = env::temp_dir().join(format!(
            "cockpit-release-observe-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&root).unwrap();
        let controller = root.join("controller");
        let candidate = root.join("candidate");
        fs::create_dir(&controller).unwrap();
        fixture_git(&controller, &["init", "-q", "--initial-branch=main"]).unwrap();
        fs::create_dir_all(controller.join(".github/workflows")).unwrap();
        fs::create_dir_all(controller.join(".cargo")).unwrap();
        fs::write(
            controller.join(".github/workflows/release-verification.yml"),
            b"name: inert synthetic fixture\n",
        )
        .unwrap();
        fs::write(
            controller.join(".cargo/config.toml"),
            b"[net]\noffline = true\n",
        )
        .unwrap();
        fs::create_dir_all(controller.join("tests/ci")).unwrap();
        fs::write(controller.join(super::REGISTERED_GATE_PATH), manifest).unwrap();
        fs::write(controller.join("source.txt"), b"main\n").unwrap();
        fixture_git(&controller, &["add", "."]).unwrap();
        fixture_git(
            &controller,
            &[
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "controller",
            ],
        )
        .unwrap();
        let workflow_sha = fixture_git(&controller, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_owned();
        let workflow_blob = fixture_git(
            &controller,
            &[
                "rev-parse",
                "HEAD:.github/workflows/release-verification.yml",
            ],
        )
        .unwrap()
        .trim()
        .to_owned();
        fixture_git(
            &root,
            &["clone", "-q", "--no-local", "--", "controller", "candidate"],
        )
        .unwrap();
        fixture_git(&candidate, &["remote", "set-url", "origin", ORIGIN]).unwrap();
        fs::write(candidate.join("source.txt"), b"candidate\n").unwrap();
        fixture_git(&candidate, &["add", "."]).unwrap();
        fixture_git(
            &candidate,
            &[
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "candidate",
            ],
        )
        .unwrap();
        let source_sha = fixture_git(&candidate, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_owned();
        fixture_git(&candidate, &["update-ref", BRANCH, &source_sha]).unwrap();
        fixture_git(&candidate, &["switch", "-q", "--detach", &source_sha]).unwrap();
        Self {
            root,
            controller,
            candidate,
            workflow_sha,
            workflow_blob,
            source_sha,
        }
    }

    fn request(&self) -> LocalLaneContext<'_> {
        let lane = cockpit_release::release_native_test_lane::NativeReleaseTestLane::registered()
            .find(|lane| lane.matches_current_process())
            .unwrap();
        LocalLaneContext {
            repository: "owner/repository",
            controller_revision: &self.workflow_sha,
            workflow_reference: "owner/repository/.github/workflows/release-verification.yml@refs/heads/main",
            expected_workflow_blob: &self.workflow_blob,
            owner: "owner",
            actor: "owner",
            triggering_actor: "owner",
            run_id: 123,
            attempt: 1,
            source_revision: &self.source_sha,
            lane,
        }
    }

    pub(crate) fn observe(&self) -> Result<LocalObservation, &'static str> {
        observe(
            &fixture_git,
            self.request(),
            &self.controller,
            &self.candidate,
            BRANCH,
        )
    }
    pub(crate) fn observe_committed(&self) -> Result<CommittedNativeObservation, &'static str> {
        observe_committed_native_source(
            &fixture_git,
            &fixture_blob,
            self.request(),
            &self.controller,
            &self.candidate,
            BRANCH,
        )
    }

    pub(crate) fn commit_manifest_change(&mut self, manifest: &[u8]) {
        fs::write(self.candidate.join(super::REGISTERED_GATE_PATH), manifest).unwrap();
        fixture_git(&self.candidate, &["add", super::REGISTERED_GATE_PATH]).unwrap();
        fixture_git(
            &self.candidate,
            &[
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "manifest fixture change",
            ],
        )
        .unwrap();
        self.source_sha = fixture_git(&self.candidate, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_owned();
        fixture_git(&self.candidate, &["update-ref", BRANCH, &self.source_sha]).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn fixture_git(cwd: &Path, args: &[&str]) -> Result<String, &'static str> {
    let mut command = Command::new("git");
    command
        .current_dir(cwd)
        .env_clear()
        .args([
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0");
    for key in ["PATH", "SystemRoot", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    let output = command.output().map_err(|_| "git_not_started")?;
    if !output.status.success() {
        return Err("git_read_failed");
    }
    String::from_utf8(output.stdout).map_err(|_| "git_output_not_utf8")
}

fn fixture_blob(root: &Path, oid: &str, size: usize) -> Result<Vec<u8>, &'static str> {
    if size > 4 * 1024 * 1024 {
        return Err("synthetic_blob_too_large");
    }
    Ok(fixture_git(root, &["cat-file", "blob", oid])?.into_bytes())
}

#[test]
fn reads_detached_exact_candidate_and_committed_controller_workflow_from_real_git() {
    let fixture = Fixture::new();
    let before = fixture.observe().unwrap();
    assert_eq!(before.source_revision(), fixture.source_sha);
    assert_eq!(before.controller_revision(), fixture.workflow_sha);
    assert_eq!(before.common_base(), fixture.workflow_sha);
    assert_eq!(before.source_tree().len(), 40);
    assert_eq!(before.lane(), fixture.request().lane);
    assert_eq!(
        fixture.observe_committed().unwrap().manifest_bytes(),
        b"{\"gates\":[]}\n"
    );
    assert_eq!(before.source_reference, BRANCH);
    assert_eq!(before.workflow_blob(), fixture.workflow_blob);
    assert_eq!(before.run_attempt(), (123, 1));
    assert_eq!(before.base_tip, fixture.workflow_sha);
    assert_eq!(before.merge_base, fixture.workflow_sha);
    before
        .require_unchanged(&fixture.observe().unwrap())
        .unwrap();
}

#[test]
fn refuses_foreign_origin_and_missing_branch_witness() {
    let fixture = Fixture::new();
    fixture_git(
        &fixture.candidate,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/other/repository.git",
        ],
    )
    .unwrap();
    assert!(matches!(
        fixture.observe(),
        Err("candidate_origin_not_same_repository")
    ));
    fixture_git(&fixture.candidate, &["remote", "set-url", "origin", ORIGIN]).unwrap();
    fixture_git(&fixture.candidate, &["update-ref", "-d", BRANCH]).unwrap();
    assert!(matches!(
        fixture.observe(),
        Err("git_read_failed" | "remote_branch_reference_not_direct")
    ));
}

#[test]
fn refuses_dirty_attached_or_nonindependent_checkout() {
    let fixture = Fixture::new();
    fs::write(fixture.candidate.join("unexpected.txt"), b"synthetic\n").unwrap();
    assert!(matches!(fixture.observe(), Err("dirty_checkout")));
    fs::remove_file(fixture.candidate.join("unexpected.txt")).unwrap();
    fixture_git(&fixture.candidate, &["switch", "-q", "main"]).unwrap();
    assert!(matches!(
        fixture.observe(),
        Err("candidate_head_is_not_detached")
    ));
    assert!(matches!(
        observe(
            &fixture_git,
            fixture.request(),
            &fixture.controller,
            &fixture.controller,
            BRANCH
        ),
        Err("release_verification_checkouts_not_disjoint")
    ));
}

#[test]
fn rejects_candidate_without_ancestry_and_detects_a_changed_branch_tip_on_recheck() {
    let fixture = Fixture::new();
    let before = fixture.observe().unwrap();
    fixture_git(
        &fixture.candidate,
        &["update-ref", BRANCH, &fixture.workflow_sha],
    )
    .unwrap();
    assert!(matches!(fixture.observe(), Err("git_read_failed")));
    fs::write(
        fixture.candidate.join("source.txt"),
        b"later synthetic revision\n",
    )
    .unwrap();
    fixture_git(&fixture.candidate, &["add", "."]).unwrap();
    fixture_git(
        &fixture.candidate,
        &[
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "later",
        ],
    )
    .unwrap();
    let later = fixture_git(&fixture.candidate, &["rev-parse", "HEAD"]).unwrap();
    fixture_git(&fixture.candidate, &["update-ref", BRANCH, later.trim()]).unwrap();
    fixture_git(
        &fixture.candidate,
        &["switch", "-q", "--detach", &fixture.source_sha],
    )
    .unwrap();
    let after = fixture.observe().unwrap();
    assert_eq!(after.candidate_tree, before.candidate_tree);
    assert_eq!(
        before.require_unchanged(&after),
        Err("release_verification_checkout_changed")
    );
}

#[test]
fn refuses_unknown_admin_config_and_a_missing_controller_workflow() {
    let fixture = Fixture::new();
    fixture_git(
        &fixture.candidate,
        &["config", "--local", "core.autocrlf", "false"],
    )
    .unwrap();
    assert!(matches!(
        fixture.observe(),
        Err("unmanaged_git_local_config")
    ));
    fixture_git(
        &fixture.candidate,
        &["config", "--local", "--unset", "core.autocrlf"],
    )
    .unwrap();
    fs::remove_file(
        fixture
            .controller
            .join(".github/workflows/release-verification.yml"),
    )
    .unwrap();
    assert!(matches!(fixture.observe(), Err("dirty_checkout")));
}

#[test]
fn refuses_missing_base_symbolic_branch_and_wrong_controller_commit() {
    let fixture = Fixture::new();
    fixture_git(
        &fixture.candidate,
        &["symbolic-ref", BRANCH, "refs/remotes/origin/main"],
    )
    .unwrap();
    assert!(matches!(
        fixture.observe(),
        Err("remote_branch_reference_not_direct")
    ));
    fixture_git(&fixture.candidate, &["symbolic-ref", "--delete", BRANCH]).unwrap();
    fixture_git(
        &fixture.candidate,
        &["update-ref", BRANCH, &fixture.source_sha],
    )
    .unwrap();
    fixture_git(
        &fixture.candidate,
        &["update-ref", "-d", "refs/remotes/origin/main"],
    )
    .unwrap();
    assert!(matches!(
        fixture.observe(),
        Err("remote_branch_reference_not_direct")
    ));
    let mut request = fixture.request();
    request.controller_revision = &fixture.source_sha;
    assert!(matches!(
        observe(
            &fixture_git,
            request,
            &fixture.controller,
            &fixture.candidate,
            BRANCH
        ),
        Err("release_verification_checkout_identity_mismatch")
    ));
}

#[test]
fn rejects_workflow_blob_ref_actor_and_attempt_mismatch_before_manifest_access() {
    let fixture = Fixture::new();
    for request in [
        LocalLaneContext {
            expected_workflow_blob: &fixture.workflow_sha,
            ..fixture.request()
        },
        LocalLaneContext {
            workflow_reference: "owner/repository/.github/workflows/release.yml@refs/heads/main",
            ..fixture.request()
        },
        LocalLaneContext {
            triggering_actor: "foreign-user",
            ..fixture.request()
        },
        LocalLaneContext {
            attempt: 0,
            ..fixture.request()
        },
    ] {
        let never =
            |_: &Path, _: &str, _: usize| panic!("invalid workflow must not read source manifest");
        assert!(
            observe_committed_native_source(
                &fixture_git,
                &never,
                request,
                &fixture.controller,
                &fixture.candidate,
                BRANCH
            )
            .is_err()
        );
    }
}

#[test]
fn committed_manifest_is_read_once_and_dirty_swap_invalidates_the_fence() {
    let fixture = Fixture::new();
    let calls = std::cell::Cell::new(0);
    let interrupted = |repository: &Path, oid: &str, size: usize| {
        calls.set(calls.get() + 1);
        let bytes = fixture_blob(repository, oid, size)?;
        fs::write(
            repository.join(super::REGISTERED_GATE_PATH),
            b"{\"gates\":[0]}\n",
        )
        .unwrap();
        Ok(bytes)
    };
    assert!(matches!(
        observe_committed_native_source(
            &fixture_git,
            &interrupted,
            fixture.request(),
            &fixture.controller,
            &fixture.candidate,
            BRANCH
        ),
        Err("dirty_checkout" | "candidate_gate_manifest_bytes_changed")
    ));
    assert_eq!(calls.get(), 1);
}

#[test]
fn advancing_source_candidate_yields_new_committed_bytes_keeps_the_original_observation_immutable()
{
    let mut fixture = Fixture::new();
    let before = fixture.observe_committed().unwrap();
    fixture.commit_manifest_change(b"{\"gates\":[true]}\n");
    let after = fixture.observe_committed().unwrap();
    assert_ne!(
        after.identity().source_revision(),
        before.identity().source_revision()
    );
    assert_eq!(before.manifest_bytes(), b"{\"gates\":[]}\n");
    assert_eq!(after.manifest_bytes(), b"{\"gates\":[true]}\n");
}

#[test]
fn a_run_can_start_after_main_advances_without_relaxing_exact_controller_identity() {
    let fixture = Fixture::new();
    fixture_git(
        &fixture.candidate,
        &["switch", "-q", "--detach", &fixture.workflow_sha],
    )
    .unwrap();
    fs::write(
        fixture.candidate.join("source.txt"),
        b"independent advancement of main\n",
    )
    .unwrap();
    fixture_git(&fixture.candidate, &["add", "source.txt"]).unwrap();
    fixture_git(
        &fixture.candidate,
        &[
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "advance main",
        ],
    )
    .unwrap();
    let advanced_main = fixture_git(&fixture.candidate, &["rev-parse", "HEAD"]).unwrap();
    fixture_git(
        &fixture.candidate,
        &[
            "update-ref",
            "refs/remotes/origin/main",
            advanced_main.trim(),
        ],
    )
    .unwrap();
    fixture_git(
        &fixture.candidate,
        &["switch", "-q", "--detach", &fixture.source_sha],
    )
    .unwrap();
    let proven = fixture.observe_committed().unwrap();
    assert_eq!(
        proven.identity().controller_revision(),
        fixture.workflow_sha
    );
    assert_eq!(proven.identity().common_base(), fixture.workflow_sha);
    assert_ne!(proven.identity().base_tip, fixture.workflow_sha);
    let expected = LocalLaneContext {
        controller_revision: advanced_main.trim(),
        ..fixture.request()
    };
    assert!(matches!(
        observe(
            &fixture_git,
            expected,
            &fixture.controller,
            &fixture.candidate,
            BRANCH
        ),
        Err("release_verification_checkout_identity_mismatch")
    ));
}
