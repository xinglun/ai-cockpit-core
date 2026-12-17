use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const REGISTERED_GATE_PATH: &str = "tests/ci/repository_gate_manifest.json";
const RELEASE_TEST_WORKFLOW: &str = ".github/workflows/release-verification.yml";

#[derive(Clone, Copy)]
pub(super) struct LocalLaneContext<'a> {
    pub(super) repository: &'a str,
    pub(super) controller_revision: &'a str,
    pub(super) workflow_reference: &'a str,
    pub(super) expected_workflow_blob: &'a str,
    pub(super) owner: &'a str,
    pub(super) actor: &'a str,
    pub(super) triggering_actor: &'a str,
    pub(super) run_id: u64,
    pub(super) attempt: u32,
    pub(super) source_revision: &'a str,
    pub(super) lane: NativeReleaseTestLane,
}

type Read = Result<String, &'static str>;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct LocalObservation {
    lane: NativeReleaseTestLane,
    controller: PathBuf,
    candidate: PathBuf,
    controller_head: String,
    controller_tree: String,
    workflow_blob: String,
    run_id: u64,
    attempt: u32,
    candidate_head: String,
    candidate_tree: String,
    candidate_gate_manifest_blob: String,
    candidate_gate_manifest_size: usize,
    origin: String,
    source_reference: String,
    source_tip: String,
    base_tip: String,
    merge_base: String,
}

impl LocalObservation {
    pub(super) fn lane(&self) -> NativeReleaseTestLane {
        self.lane
    }

    pub(super) fn source_revision(&self) -> &str {
        &self.candidate_head
    }
    pub(super) fn source_tree(&self) -> &str {
        &self.candidate_tree
    }
    pub(super) fn common_base(&self) -> &str {
        &self.merge_base
    }
    pub(super) fn workflow_blob(&self) -> &str {
        &self.workflow_blob
    }
    pub(super) fn run_attempt(&self) -> (u64, u32) {
        (self.run_id, self.attempt)
    }
    pub(super) fn controller_revision(&self) -> &str {
        &self.controller_head
    }

    pub(super) fn require_unchanged(&self, after: &Self) -> Result<(), &'static str> {
        (self == after)
            .then_some(())
            .ok_or("release_verification_checkout_changed")
    }
}

#[derive(Debug)]
pub(super) struct CommittedNativeObservation {
    before: LocalObservation,
    manifest_bytes: Vec<u8>,
}

impl CommittedNativeObservation {
    pub(super) fn identity(&self) -> &LocalObservation {
        &self.before
    }
    pub(super) fn manifest_bytes(&self) -> &[u8] {
        &self.manifest_bytes
    }
}

pub(super) fn observe_committed_native_source(
    git: &impl Fn(&Path, &[&str]) -> Read,
    blob: &impl Fn(&Path, &str, usize) -> Result<Vec<u8>, &'static str>,
    expected: LocalLaneContext<'_>,
    controller: &Path,
    candidate: &Path,
    source_reference: &str,
) -> Result<CommittedNativeObservation, &'static str> {
    let before = observe(git, expected, controller, candidate, source_reference)?;
    let bytes = blob(
        &before.candidate,
        &before.candidate_gate_manifest_blob,
        before.candidate_gate_manifest_size,
    )?;
    if bytes.len() != before.candidate_gate_manifest_size {
        return Err("committed_native_manifest_capture_incomplete");
    }
    let after = observe(git, expected, controller, candidate, source_reference)?;
    before.require_unchanged(&after)?;
    Ok(CommittedNativeObservation {
        before,
        manifest_bytes: bytes,
    })
}

fn manifest_tree_entry(value: &str) -> Result<(String, usize), &'static str> {
    let value = value
        .strip_suffix('\0')
        .ok_or("missing_committed_manifest")?;
    let (metadata, path) = value
        .split_once('\t')
        .ok_or("invalid_committed_manifest_entry")?;
    let mut fields = metadata.split_ascii_whitespace();
    if path != REGISTERED_GATE_PATH
        || !matches!(fields.next(), Some("100644" | "100755"))
        || fields.next() != Some("blob")
    {
        return Err("nonregular_committed_manifest_entry");
    }
    let id = fields.next().ok_or("invalid_committed_manifest_entry")?;
    let id = oid(format!("{id}\n"))?;
    let size = fields
        .next()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|size| *size > 0)
        .ok_or("invalid_committed_manifest_entry")?;
    if fields.next().is_some() {
        return Err("invalid_committed_manifest_entry");
    }
    Ok((id, size))
}

fn canonical_directory(path: &Path) -> Result<PathBuf, &'static str> {
    if !path.is_absolute() {
        return Err("absolute_checkout_path_required");
    }
    path.canonicalize()
        .ok()
        .filter(|path| path.is_dir())
        .ok_or("checkout_directory_unavailable")
}

fn disjoint(left: &Path, right: &Path) -> bool {
    !left.starts_with(right) && !right.starts_with(left)
}

fn regular_file(root: &Path, relative: &str) -> Result<PathBuf, &'static str> {
    let path = root.join(relative);
    if !fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file())
        || !path.canonicalize().is_ok_and(|canonical| canonical == path)
    {
        return Err("expected_regular_checkout_file");
    }
    Ok(path)
}

fn oid(output: String) -> Read {
    let value = output
        .strip_suffix("\r\n")
        .or_else(|| output.strip_suffix('\n'))
        .ok_or("incomplete_git_object_id")?;
    if value.len() != 40
        || value.bytes().all(|byte| byte == b'0')
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err("invalid_git_object_id");
    }
    Ok(value.to_owned())
}

fn exact_line(output: &str) -> Result<&str, &'static str> {
    output
        .strip_suffix("\r\n")
        .or_else(|| output.strip_suffix('\n'))
        .filter(|value| !value.is_empty() && !value.contains(['\r', '\n', '\0']))
        .ok_or("not_one_git_output_line")
}

fn check_git_admin_files(
    git: &impl Fn(&Path, &[&str]) -> Read,
    root: &Path,
) -> Result<(), &'static str> {
    for relative in [
        ".git/config.worktree",
        ".git/info/grafts",
        ".git/objects/info/alternates",
        ".git/objects/info/http-alternates",
    ] {
        match fs::symlink_metadata(root.join(relative)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("unmanaged_git_admin_file"),
        }
    }
    let config = regular_file(root, ".git/config")?;
    let parent = root.parent().ok_or("checkout_parent_missing")?;
    let keys = git(
        parent,
        &[
            "config",
            "--file",
            config.to_str().ok_or("git_config_path_not_unicode")?,
            "--no-includes",
            "--name-only",
            "--null",
            "--list",
        ],
    )?;
    let keys = keys
        .strip_suffix('\0')
        .ok_or("git_config_inventory_incomplete")?;
    if keys.split('\0').any(|key| {
        !matches!(
            key,
            "core.repositoryformatversion"
                | "core.filemode"
                | "core.bare"
                | "core.logallrefupdates"
                | "core.ignorecase"
                | "core.precomposeunicode"
                | "core.symlinks"
                | "core.longpaths"
                | "remote.origin.url"
                | "remote.origin.fetch"
                | "branch.main.remote"
                | "branch.main.merge"
                | "gc.auto"
        )
    }) {
        return Err("unmanaged_git_local_config");
    }
    Ok(())
}

fn checkout(
    git: &impl Fn(&Path, &[&str]) -> Read,
    root: &Path,
) -> Result<(String, String), &'static str> {
    let git_dir = root.join(".git");
    if !fs::symlink_metadata(&git_dir).is_ok_and(|metadata| metadata.is_dir())
        || canonical_directory(&git_dir)? != git_dir
    {
        return Err("plain_independent_git_checkout_required");
    }
    check_git_admin_files(git, root)?;
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    let git_storage = git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    if canonical_directory(Path::new(exact_line(&top)?))? != root
        || canonical_directory(Path::new(exact_line(&git_storage)?))? != git_dir
    {
        return Err("git_checkout_boundary_mismatch");
    }
    let status = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
            "--ignore-submodules=none",
        ],
    )?;
    if !status.is_empty() {
        return Err("dirty_checkout");
    }
    Ok((
        oid(git(root, &["rev-parse", "--verify", "HEAD^{commit}"])?)?,
        oid(git(root, &["rev-parse", "--verify", "HEAD^{tree}"])?)?,
    ))
}

pub(super) fn observe(
    git: &impl Fn(&Path, &[&str]) -> Read,
    request: LocalLaneContext<'_>,
    controller_root: &Path,
    candidate_root: &Path,
    source_reference: &str,
) -> Result<LocalObservation, &'static str> {
    let Some((owner, _)) = request.repository.split_once('/') else {
        return Err("managed_workflow_context_mismatch");
    };
    if request.run_id == 0
        || request.attempt == 0
        || request.owner != owner
        || request.actor != owner
        || request.triggering_actor != owner
        || request.workflow_reference
            != format!(
                "{}/{RELEASE_TEST_WORKFLOW}@refs/heads/main",
                request.repository
            )
    {
        return Err("managed_workflow_context_mismatch");
    }
    if !request.lane.matches_current_process() {
        return Err("native_release_test_host_mismatch");
    }
    let controller = canonical_directory(controller_root)?;
    let candidate = canonical_directory(candidate_root)?;
    if !disjoint(&controller, &candidate) {
        return Err("release_verification_checkouts_not_disjoint");
    }
    let (controller_head, controller_tree) = checkout(git, &controller)?;
    let (candidate_head, candidate_tree) = checkout(git, &candidate)?;
    if controller_head != request.controller_revision || candidate_head != request.source_revision {
        return Err("release_verification_checkout_identity_mismatch");
    }
    if !fs::read_to_string(regular_file(&candidate, ".git/HEAD")?)
        .is_ok_and(|head| exact_line(&head) == Ok(candidate_head.as_str()))
    {
        return Err("candidate_head_is_not_detached");
    }

    regular_file(&controller, RELEASE_TEST_WORKFLOW)?;
    let workflow_blob = oid(git(
        &controller,
        &[
            "rev-parse",
            "--verify",
            &format!("{controller_head}:{RELEASE_TEST_WORKFLOW}"),
        ],
    )?)?;
    if workflow_blob != request.expected_workflow_blob {
        return Err("controller_workflow_blob_mismatch");
    }
    if oid(git(
        &controller,
        &["hash-object", "--no-filters", "--", RELEASE_TEST_WORKFLOW],
    )?)? != workflow_blob
    {
        return Err("controller_workflow_bytes_changed");
    }
    let config = |root: &Path| {
        let modern = regular_file(root, ".cargo/config.toml")?;
        match fs::symlink_metadata(root.join(".cargo/config")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("legacy_cargo_config_not_allowed"),
        }
        fs::read(modern).map_err(|_| "cargo_config_unavailable")
    };
    if config(&controller)? != config(&candidate)? {
        return Err("candidate_cargo_config_changed");
    }

    let origin = git(
        &candidate,
        &[
            "config",
            "--local",
            "--no-includes",
            "--get-all",
            "remote.origin.url",
        ],
    )?;
    let origin = exact_line(&origin)?.to_owned();
    let canonical_origin = origin.strip_suffix(".git").unwrap_or(&origin);
    let component = |part: &str| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    };
    if !request
        .repository
        .split_once('/')
        .is_some_and(|(owner, repo)| component(owner) && component(repo))
        || canonical_origin != format!("https://github.com/{}", request.repository)
    {
        return Err("candidate_origin_not_same_repository");
    }
    let source_branch = source_reference
        .strip_prefix("refs/remotes/origin/")
        .filter(|name| !name.is_empty() && *name != "HEAD")
        .ok_or("release_verification_source_branch_not_observed")?;
    git(&candidate, &["check-ref-format", source_reference])?;
    for reference in [source_reference, "refs/remotes/origin/main"] {
        let refs = git(
            &candidate,
            &["for-each-ref", "--format=%(refname)%00%(symref)", reference],
        )?;
        if refs != format!("{reference}\0\n") && refs != format!("{reference}\0\r\n") {
            return Err("remote_branch_reference_not_direct");
        }
    }
    git(
        &candidate,
        &["show-ref", "--verify", "--quiet", source_reference],
    )?;
    let source_tip = oid(git(
        &candidate,
        &[
            "rev-parse",
            "--verify",
            &format!("{source_reference}^{{commit}}"),
        ],
    )?)?;
    let base_tip = oid(git(
        &candidate,
        &["rev-parse", "--verify", "refs/remotes/origin/main^{commit}"],
    )?)?;
    git(
        &candidate,
        &["merge-base", "--is-ancestor", &candidate_head, &source_tip],
    )?;
    git(
        &candidate,
        &["merge-base", "--is-ancestor", &controller_head, &base_tip],
    )?;
    let merge_base = oid(git(
        &candidate,
        &["merge-base", "--all", &candidate_head, &base_tip],
    )?)?;

    if source_branch == "main" && source_tip != base_tip {
        return Err("release_verification_base_changed_during_read");
    }
    regular_file(&candidate, REGISTERED_GATE_PATH)?;
    let (candidate_gate_manifest_blob, candidate_gate_manifest_size) = manifest_tree_entry(&git(
        &candidate,
        &[
            "--literal-pathspecs",
            "ls-tree",
            "--full-tree",
            "-l",
            "-z",
            &candidate_head,
            "--",
            REGISTERED_GATE_PATH,
        ],
    )?)?;
    if oid(git(
        &candidate,
        &["hash-object", "--no-filters", "--", REGISTERED_GATE_PATH],
    )?)? != candidate_gate_manifest_blob
    {
        return Err("candidate_gate_manifest_bytes_changed");
    }
    let observed = LocalObservation {
        lane: request.lane,
        controller,
        candidate,
        controller_head,
        controller_tree,
        workflow_blob,
        run_id: request.run_id,
        attempt: request.attempt,
        candidate_head,
        candidate_tree,
        candidate_gate_manifest_blob,
        candidate_gate_manifest_size,
        origin,
        source_reference: source_reference.to_owned(),
        source_tip,
        base_tip,
        merge_base,
    };
    Ok(observed)
}

#[cfg(test)]
#[path = "release_native_test_observation_tests.rs"]
pub(super) mod tests;
