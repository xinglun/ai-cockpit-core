use super::Request;
use anyhow::{Context, Result, ensure};
use cockpit_git::{GitRepository, observation_output, with_observation_deadline};
use cockpit_verification::{
    committed_gate_manifest::REGISTERED_GATE_PATH,
    github_dispatch_observation::{DiagnosticWorkflow, ManagedOwnerContext, observe_owner_context},
};
use std::{
    env, fs,
    path::Path,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PROTECTED_WORKFLOW: &str = DiagnosticWorkflow::FullReleaseTests.path();

pub(super) struct OwnerJob {
    pub(super) repository: String,
    pub(super) event: String,
    pub(super) reference: String,
    pub(super) workflow_reference: String,
    pub(super) owner: String,
    pub(super) actor: String,
    pub(super) triggering_actor: String,
    pub(super) run: u64,
    pub(super) attempt: u64,
}

pub(super) fn verify_owner_job_context(request: &Request) -> Result<OwnerJob> {
    let repository = env::var("GITHUB_REPOSITORY")?;
    let event = env::var("GITHUB_EVENT_NAME")?;
    let reference = env::var("GITHUB_REF")?;
    let workflow_reference = env::var("GITHUB_WORKFLOW_REF")?;
    let owner = env::var("GITHUB_REPOSITORY_OWNER")?;
    let actor = env::var("GITHUB_ACTOR")?;
    let triggering_actor = env::var("GITHUB_TRIGGERING_ACTOR")?;
    let observed = observe_owner_context(
        ManagedOwnerContext {
            repository: &repository,
            event: &event,
            reference: &reference,
            workflow_reference: &workflow_reference,
            owner: &owner,
            actor: &actor,
            triggering_actor: &triggering_actor,
        },
        DiagnosticWorkflow::FullReleaseTests,
        "main",
    )
    .context("not the enrolled Release tests-only controller")?;
    let repository_id = env::var("GITHUB_REPOSITORY_ID")?.parse::<u64>()?;
    let run = env::var("GITHUB_RUN_ID")?.parse::<u64>()?;
    let attempt = env::var("GITHUB_RUN_ATTEMPT")?.parse::<u64>()?;
    let origin = format!("https://github.com/{repository}");
    ensure!(
        observed.matches_workflow_route
            && observed.matches_owner
            && env::var("GITHUB_REF_PROTECTED")? == "true"
            && repository_id > 0
            && repository_id == request.approved_repository_id
            && env::var("GITHUB_WORKFLOW_SHA")? == request.approved_controller
            && [origin.as_str(), &format!("{origin}.git")]
                .contains(&request.approved_origin.as_str())
            && run == request.approved_run_id
            && run > 0
            && attempt == 1,
        "missing matching protected controller job facts"
    );
    Ok(OwnerJob {
        repository,
        event,
        reference,
        workflow_reference,
        owner,
        actor,
        triggering_actor,
        run,
        attempt,
    })
}

#[derive(Eq, PartialEq)]
pub(super) struct SourceSnapshot {
    pub(super) manifest: Vec<u8>,
    pub(super) lock: Vec<u8>,
    pub(super) candidate: String,
    pub(super) tree: String,
    pub(super) controller: String,
    pub(super) workflow_blob: String,
}

fn full_oid(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && value.bytes().any(|byte| byte != b'0')
}

pub(super) fn cutoff(expires_at: u64) -> Result<Instant> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let remaining = Duration::from_secs(expires_at)
        .checked_sub(now)
        .filter(|duration| !duration.is_zero())
        .context("approved owner lease is already expired")?;
    Ok(Instant::now() + remaining.min(Duration::from_secs(1800)))
}

pub(super) fn require_outside(path: &Path, request: &Request, is_directory: bool) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        path.is_absolute()
            && path.canonicalize()? == path
            && !path.starts_with(&request.source)
            && !path.starts_with(&request.controller)
            && !request.source.starts_with(path)
            && !request.controller.starts_with(path)
            && (if is_directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            }),
        "reviewed tool and scratch paths cannot overlap a source checkout"
    );
    Ok(())
}

pub(super) fn verify_bootstrap_tools(request: &Request, deadline: Instant) -> Result<()> {
    ensure!(
        Instant::now() < deadline
            && request.cargo.parent() == request.rustc.parent()
            && request.cargo.starts_with(&request.rustup_home)
            && request
                .cargo
                .file_name()
                .is_some_and(|name| name == "cargo")
            && request
                .rustc
                .file_name()
                .is_some_and(|name| name == "rustc")
            && request
                .rustup
                .file_name()
                .is_some_and(|name| name == "rustup"),
        "candidate toolchain must be the reviewed separate Cargo/rustc pair"
    );
    for (path, expected) in [
        (&request.cargo, &request.cargo_sha256),
        (&request.rustc, &request.rustc_sha256),
        (&request.rustup, &request.rustup_sha256),
    ] {
        require_outside(path, request, false)?;
        ensure!(
            cockpit_release::manifest::sha256_file(path)? == *expected,
            "a reviewed executable digest is missing or changed"
        );
    }
    for dir in [&request.scratch, &request.cargo_home, &request.rustup_home] {
        require_outside(dir, request, true)?;
    }
    for name in ["credentials", "credentials.toml", "config", "config.toml"] {
        ensure!(
            fs::symlink_metadata(request.cargo_home.join(name))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            "unreviewed Cargo settings or credentials cannot enter a test"
        );
    }
    ensure!(
        Instant::now() < deadline,
        "tool observation exceeded the approved lease"
    );
    Ok(())
}

pub(super) fn verify_tools(request: &Request, deadline: Instant) -> Result<()> {
    verify_bootstrap_tools(request, deadline)?;
    for (path, expected) in [
        (&request.runtime, &request.runtime_sha256),
        (&request.formal, &request.formal_sha256),
        (&request.verus, &request.verus_sha256),
    ] {
        require_outside(path, request, false)?;
        ensure!(
            cockpit_release::manifest::sha256_file(path)? == *expected,
            "owned staged Runtime or proof executable differs from its reviewed pin"
        );
    }
    require_outside(&request.verus_tool_root, request, true)?;
    ensure!(
        Instant::now() < deadline,
        "approved staged tool check reached its cutoff"
    );
    Ok(())
}

pub(super) fn git(root: &Path, argv: &[&str], deadline: Instant) -> Result<Vec<u8>> {
    let mut command = Command::new("/usr/bin/git");
    command
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(root)
        .arg("--no-replace-objects")
        .args(argv);
    let output = with_observation_deadline(deadline, || observation_output(command))?;
    ensure!(
        output.success && output.stderr.is_empty(),
        "could not bind an exact reviewed Git object"
    );
    Ok(output.stdout)
}

pub(super) fn git_line(root: &Path, argv: &[&str], deadline: Instant) -> Result<String> {
    let line = String::from_utf8(git(root, argv, deadline)?)?;
    Ok(line
        .strip_suffix('\n')
        .context("Git produced no canonical line")?
        .to_owned())
}

pub(super) fn source_snapshot(request: &Request, deadline: Instant) -> Result<SourceSnapshot> {
    ensure!(
        [
            &request.approved_controller,
            &request.approved_workflow_blob,
            &request.base,
            &request.head,
            &request.tree
        ]
        .into_iter()
        .all(|id| full_oid(id))
            && request.baseline_ref == "refs/remotes/origin/main"
            && request.candidate_ref.starts_with("refs/remotes/origin/")
            && !request.source.starts_with(&request.controller)
            && !request.controller.starts_with(&request.source),
        "release diagnostic requires separate reviewed controller, exact baseline and exact candidate"
    );
    for (repo, expected) in [
        (&request.controller, &request.approved_controller),
        (&request.source, &request.head),
    ] {
        ensure!(
            repo.is_absolute()
                && repo.canonicalize()? == *repo
                && Path::new(&git_line(
                    repo,
                    &["rev-parse", "--show-toplevel"],
                    deadline
                )?)
                .canonicalize()?
                    == *repo
                && git_line(repo, &["rev-parse", "--verify", "HEAD^{commit}"], deadline)?
                    == *expected
                && git_line(
                    repo,
                    &["config", "--local", "--get", "remote.origin.url"],
                    deadline
                )? == request.approved_origin
                && git(
                    repo,
                    &["status", "--porcelain=v1", "--untracked-files=all"],
                    deadline
                )?
                .is_empty(),
            "dirty, foreign or moved workflow/candidate checkout"
        );
    }
    let workflow = format!("{}:{PROTECTED_WORKFLOW}", request.approved_controller);
    let controller = git_line(
        &request.controller,
        &["rev-parse", "--verify", "HEAD^{commit}"],
        deadline,
    )?;
    let workflow_blob = git_line(
        &request.controller,
        &["rev-parse", "--verify", &workflow],
        deadline,
    )?;
    let candidate = git_line(
        &request.source,
        &["rev-parse", "--verify", "HEAD^{commit}"],
        deadline,
    )?;
    let tree = git_line(
        &request.source,
        &["rev-parse", "--verify", "HEAD^{tree}"],
        deadline,
    )?;
    ensure!(
        controller == request.approved_controller
            && workflow_blob == request.approved_workflow_blob
            && candidate == request.head
            && tree == request.tree,
        "reviewed controller workflow blob or source tree does not match"
    );
    let repository =
        with_observation_deadline(deadline, || GitRepository::discover(&request.source))?;
    ensure!(
        repository.matches_worktree_root(&request.source),
        "candidate is not the canonical reviewed repository root"
    );
    for (older, newer) in [
        (request.base.as_str(), request.baseline_ref.as_str()),
        (request.head.as_str(), request.candidate_ref.as_str()),
        (request.base.as_str(), request.head.as_str()),
    ] {
        ensure!(
            git(
                &request.source,
                &["merge-base", "--is-ancestor", older, newer],
                deadline
            )?
            .is_empty(),
            "candidate or baseline not on its independently bound history"
        );
    }
    let exact_blob = |name: &str| -> Result<Vec<u8>> {
        let file = request.source.join(name);
        let metadata = fs::symlink_metadata(&file)?;
        ensure!(
            metadata.is_file() && file.canonicalize()? == file && metadata.len() <= 1024 * 1024,
            "candidate registry/lock is redirected or outside the fixed input limit"
        );
        let object = format!("{}:{name}", request.head);
        let committed = git(&request.source, &["show", &object], deadline)?;
        ensure!(
            fs::read(file)? == committed,
            "worktree registry or Cargo.lock differs from its committed bytes"
        );
        Ok(committed)
    };
    Ok(SourceSnapshot {
        manifest: exact_blob(REGISTERED_GATE_PATH)?,
        lock: exact_blob("Cargo.lock")?,
        candidate,
        tree,
        controller,
        workflow_blob,
    })
}

pub(super) fn verify_proof_tool_inputs(request: &Request, published_toolchain: &str) -> Result<()> {
    ensure!(
        published_toolchain.ends_with("-x86_64-unknown-linux-gnu")
            && published_toolchain
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')),
        "formal tool did not identify its exact independent native proof Rust"
    );
    let rust = request
        .verus_tool_root
        .join("rustup/toolchains")
        .join(published_toolchain)
        .join("bin");
    for (path, approved_digest) in [
        (rust.join("cargo"), &request.proof_cargo_sha256),
        (rust.join("rustc"), &request.proof_rustc_sha256),
        (request.verus.with_file_name("z3"), &request.solver_sha256),
        (
            request.verus_tool_root.join("rustup-bin/rustup"),
            &request.rustup_sha256,
        ),
    ] {
        require_outside(&path, request, false)?;
        ensure!(
            path.starts_with(&request.verus_tool_root)
                && cockpit_release::manifest::sha256_file(&path)? == *approved_digest,
            "independently approved proof compiler, solver or Rustup is missing or changed"
        );
    }
    Ok(())
}
