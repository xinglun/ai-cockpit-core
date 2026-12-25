use super::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Lane {
    Quality,
    Workspace,
}

#[derive(Clone, Copy)]
enum WorkspaceCase {
    Pass,
    Timeout,
    Dirty,
}

#[derive(Debug)]

struct Terminal {
    lane: Lane,
    revision: String,
    started: Instant,
    stopped: Instant,
}

struct FixedTool {
    path: PathBuf,
    digest: String,
}

fn stage_error(stage: &str, deadline: Instant) {
    eprintln!(
        "COCKPIT_FORK_JOIN:{stage}:{}",
        deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
    );
}

impl FixedTool {
    fn fixture() -> Result<Self> {
        let path = std::env::current_exe()?.canonicalize()?;
        let bytes = fs::read(&path)?;
        let digest = format!("{:x}", Sha256::digest(bytes));
        Ok(Self { path, digest })
    }

    fn execute(
        &self,
        ws: &PrivateWorkspace,
        lane: Lane,
        case: WorkspaceCase,
        deadline: Instant,
    ) -> Result<Terminal> {
        let (mode, marker, expected) = match lane {
            Lane::Quality => (
                if matches!(case, WorkspaceCase::Timeout) {
                    "quality_immediate"
                } else {
                    "quality"
                },
                "quality-result",
                b"quality".as_slice(),
            ),
            Lane::Workspace => (
                match case {
                    WorkspaceCase::Pass => "workspace",
                    WorkspaceCase::Dirty => "dirty",
                    WorkspaceCase::Timeout => "timeout",
                },
                "workspace-result",
                b"workspace".as_slice(),
            ),
        };
        let (identity, copy, before_spawn, probe) = match lane {
            Lane::Quality => (
                "quality_identity",
                "quality_copy",
                "quality_before_spawn",
                "quality_probe",
            ),
            Lane::Workspace => (
                "workspace_identity",
                "workspace_copy",
                "workspace_before_spawn",
                match case {
                    WorkspaceCase::Pass => "workspace_pass_probe",
                    WorkspaceCase::Timeout => "timeout_workspace_probe",
                    WorkspaceCase::Dirty => "workspace_dirty_probe",
                },
            ),
        };
        ws.verify_identity(deadline)
            .inspect_err(|_| stage_error(identity, deadline))?;
        let destination = ws.capture.join("runner");
        copy_verified_tool(&self.path, &destination, &self.digest, deadline)
            .inspect_err(|_| stage_error(copy, deadline))?;
        let test_name = format!(
            "{}::fixed_branch_child",
            module_path!()
                .split_once("::")
                .context("fixture module path")?
                .1,
        );
        let mut command = Command::new(destination);
        command
            .current_dir(&ws.target)
            .env_clear()
            .env("COCKPIT_TEST_FORK_JOIN_CHILD", mode)
            .args(["--exact", &test_name, "--test-threads=1"]);
        let started = Instant::now();
        let budget = remaining(deadline).inspect_err(|_| stage_error(before_spawn, deadline))?;
        let result = cockpit_agent::run_bounded_probe(command, budget, 4096, 4096)
            .inspect_err(|error| {
                stage_error(probe, deadline);
                eprintln!(
                    "FORK_JOIN_PROBE lane={lane:?} mode={mode} kind={:?} child={:?} detail={error}",
                    error.kind, error.direct_child
                );
            })
            .map_err(|error| anyhow::anyhow!("bounded branch {lane:?}: {error}"))?;
        let stopped = Instant::now();
        ensure!(
            result.status.success(),
            "branch {lane:?} exited unsuccessfully"
        );
        let marker = ws.target.join(marker);
        ensure!(
            fs::symlink_metadata(&marker)?.file_type().is_file() && fs::read(marker)? == expected,
            "invalid terminal marker for {lane:?}"
        );
        Ok(Terminal {
            lane,
            revision: ws.exact_revision.clone(),
            started,
            stopped,
        })
    }
}

#[test]
fn fixed_branch_child() {
    use std::io::Write;

    let Ok(mode) = std::env::var("COCKPIT_TEST_FORK_JOIN_CHILD") else {
        return;
    };
    let (marker, bytes) = match mode.as_str() {
        "quality" => {
            std::thread::sleep(Duration::from_secs(1));
            ("quality-result", b"quality".as_slice())
        }
        "quality_immediate" => ("quality-result", b"quality".as_slice()),
        "workspace" => {
            std::thread::sleep(Duration::from_secs(1));
            ("workspace-result", b"workspace".as_slice())
        }
        "timeout" => {
            std::thread::sleep(Duration::from_secs(10));
            ("workspace-result", b"workspace".as_slice())
        }
        "dirty" => {
            fs::write("../source/README.md", b"dirty").unwrap();
            ("workspace-result", b"workspace".as_slice())
        }
        _ => panic!("invalid fixed branch mode"),
    };
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(marker)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

fn join_lane_terminals(
    quality: Result<Terminal>,
    workspace: Result<Terminal>,
) -> Result<(Terminal, Terminal)> {
    match (quality, workspace) {
        (Ok(quality), Ok(workspace)) => Ok((quality, workspace)),
        (Err(error), Ok(_)) | (Ok(_), Err(error)) => Err(error),
        (Err(quality), Err(workspace)) => {
            anyhow::bail!("quality and workspace branches failed: {quality:#}; {workspace:#}")
        }
    }
}

#[test]
fn simultaneous_branch_errors_preserve_each_cause() {
    let error = join_lane_terminals(
        Err(anyhow::anyhow!("bounded branch Quality")),
        Err(anyhow::anyhow!("bounded branch Workspace")),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("bounded branch Quality"), "{error}");
    assert!(error.contains("bounded branch Workspace"), "{error}");
}

fn execute_pair(
    source: &Path,
    revision: &str,
    prerequisite_passed: bool,
    case: WorkspaceCase,
    deadline: Instant,
    attempted: &std::sync::atomic::AtomicUsize,
) -> Result<(Terminal, Terminal)> {
    ensure!(prerequisite_passed, "prerequisite red");
    let tool = FixedTool::fixture().inspect_err(|_| stage_error("fixture_hash", deadline))?;
    let quality = PrivateWorkspace::materialize(source, revision, deadline)
        .inspect_err(|_| stage_error("quality_checkout", deadline))?;
    let workspace = PrivateWorkspace::materialize(source, revision, deadline)
        .inspect_err(|_| stage_error("workspace_checkout", deadline))?;
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            attempted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tool.execute(&quality, Lane::Quality, case, deadline)
        });
        let b = scope.spawn(|| {
            attempted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tool.execute(&workspace, Lane::Workspace, case, deadline)
        });
        (a.join(), b.join())
    });
    let joined = (|| -> Result<_> {
        let (a, b) = join_lane_terminals(
            a.unwrap_or_else(|_| Err(anyhow::anyhow!("quality branch panicked"))),
            b.unwrap_or_else(|_| Err(anyhow::anyhow!("workspace branch panicked"))),
        )?;
        ensure!(
            a.lane == Lane::Quality
                && b.lane == Lane::Workspace
                && a.revision == revision
                && b.revision == revision,
            "terminal receipts are not bound to both exact branches"
        );
        quality
            .verify_identity(deadline)
            .inspect_err(|_| stage_error("quality_postjoin", deadline))?;
        workspace
            .verify_identity(deadline)
            .inspect_err(|_| stage_error("workspace_postjoin", deadline))?;
        Ok((a, b))
    })();
    let cleanup_quality = quality.cleanup();
    let cleanup_workspace = workspace.cleanup();
    cleanup_quality.inspect_err(|_| stage_error("quality_cleanup", deadline))?;
    cleanup_workspace.inspect_err(|_| stage_error("workspace_cleanup", deadline))?;
    joined
}

#[test]
fn fixed_branches_overlap_before_one_deadline_and_join_once() {
    let (source, revision) = fixture_source();
    let count = std::sync::atomic::AtomicUsize::new(0);
    let deadline = Instant::now() + Duration::from_secs(10);
    let (a, b) = execute_pair(
        source.path(),
        &revision,
        true,
        WorkspaceCase::Pass,
        deadline,
        &count,
    )
    .unwrap();
    assert_eq!(count.into_inner(), 2);
    assert!(a.started.max(b.started) < a.stopped.min(b.stopped));
    assert!(a.stopped.max(b.stopped) < deadline);
}

#[test]
fn red_prerequisite_timeout_and_source_mutation_cannot_join() {
    let (source, revision) = fixture_source();
    let count = std::sync::atomic::AtomicUsize::new(0);
    let red_deadline = Instant::now() + Duration::from_secs(10);
    assert!(
        execute_pair(
            source.path(),
            &revision,
            false,
            WorkspaceCase::Pass,
            red_deadline,
            &count
        )
        .unwrap_err()
        .to_string()
        .contains("prerequisite red")
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 0);
    let now = Instant::now();
    assert!(
        execute_pair(
            source.path(),
            &revision,
            true,
            WorkspaceCase::Timeout,
            now + Duration::from_secs(3),
            &count
        )
        .unwrap_err()
        .to_string()
        .contains("bounded branch Workspace")
    );
    assert!(now.elapsed() < Duration::from_secs(8));
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
    let deadline = Instant::now() + Duration::from_secs(10);
    assert!(
        execute_pair(
            source.path(),
            &revision,
            true,
            WorkspaceCase::Dirty,
            deadline,
            &count
        )
        .unwrap_err()
        .to_string()
        .contains("clean exact checkout")
    );
    assert_eq!(count.into_inner(), 4);
    assert_eq!(
        fs::read_to_string(source.path().join("README.md")).unwrap(),
        "exact fixture"
    );
}
