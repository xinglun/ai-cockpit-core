use super::*;

const ARM_TYPED: bool = cfg!(cockpit_arm_typed_status);

fn arm_write(root: &Path, name: &str, body: &str) {
    use std::io::Write;
    if ARM_TYPED
        && let Ok(mut file) = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))
    {
        let _ = writeln!(file, "{body}");
    }
}

fn arm_terminal(
    phase: &str,
    substage: &str,
    count: usize,
    role: &str,
    lane: &str,
    terminal: &str,
    value: i32,
) -> String {
    format!(
        "mac_arm_stock_failure phase={phase} substage={substage} count={count} first_role={role} first_lane={lane} terminal={terminal} value={value} formal=false complete=false"
    )
}

fn arm_phase(root: &Path, phase: &str, substage: &str, terminal: &str, value: i32) {
    arm_write(
        root,
        "mac-arm-typed-status",
        &arm_terminal(phase, substage, 1, "none", "none", terminal, value),
    );
}

fn arm_status(status: std::process::ExitStatus) -> (&'static str, i32) {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal @ 1..=64) = status.signal() {
            return ("signal", signal);
        }
    }
    match status.code() {
        Some(code @ 0..=255) => ("exit", code),
        _ => ("unknown", 0),
    }
}

fn arm_child_note(root: &Path, lane: &str, stage: &str, terminal: &str, value: i32) {
    arm_write(
        root,
        "mac-arm-typed-child",
        &format!("{lane} {stage} {terminal} {value}"),
    );
}

fn arm_read_child(root: &Path, role: &str) -> Option<(String, String, String, i32)> {
    let path = root.join("mac-arm-typed-child");
    let m = fs::symlink_metadata(&path).ok()?;
    if !m.is_file() || m.len() > 96 {
        return None;
    }
    let s = fs::read_to_string(path).ok()?;
    let parts = s.strip_suffix('\n')?.split(' ').collect::<Vec<_>>();
    let [lane, stage, terminal, v] = parts.as_slice() else {
        return None;
    };
    let value = v.parse::<i32>().ok()?;
    if v.to_string() != value.to_string() {
        return None;
    }
    let expected_lane = matches!(
        (role, *lane),
        ("libraries-docs", "libraries" | "rustdoc")
            | ("harness-a", "harness-a")
            | ("harness-b", "harness-b")
    );
    if !expected_lane
        || !matches!(
            *stage,
            "observer_dispatch" | "observer_child" | "lane_plan_copy"
        )
        || !matches!(
            (*terminal, value),
            ("unknown", 0) | ("exit", 1..=255) | ("signal", 1..=64)
        )
    {
        return None;
    }
    Some((
        (*lane).to_owned(),
        (*stage).to_owned(),
        (*terminal).to_owned(),
        value,
    ))
}

#[cfg(test)]
#[test]
fn test_only_mac_sequence_rejects_each_partial_terminal_and_never_aggregates_it() {
    let expected = [
        "precompile",
        "plan",
        "scanner",
        "roles",
        "cleanup",
        "aggregate",
    ];
    for failed in 0..expected.len() {
        let mut visited = Vec::new();
        let result = run_test_only_mac_sequence(|phase| {
            visited.push(phase);
            Ok(if phase == expected[failed] { 9 } else { 0 })
        });
        assert_eq!(result.unwrap(), 9);
        assert_eq!(visited, expected[..=failed]);
    }
    let mut visited = Vec::new();
    assert_eq!(
        run_test_only_mac_sequence(|phase| {
            visited.push(phase);
            Ok(0)
        })
        .unwrap(),
        0
    );
    assert_eq!(visited, expected);
}

#[cfg(test)]
#[test]
fn test_only_cleanup_passes_candidate_argument_without_minting_provider_or_outcome_env() {
    let runner = Path::new("/reviewed/native-tools/warning-runner");
    let candidate = "a123456789a123456789a123456789a123456789";
    for (seal, official_verb, diagnostic_verb) in [
        (
            true,
            "seal-macos-cleanup-cli",
            "seal-test-only-macos-cleanup-cli",
        ),
        (
            false,
            "verify-macos-cleanup-cli",
            "verify-test-only-macos-cleanup-cli",
        ),
    ] {
        let official = cleanup_binding_command(runner, seal, None);
        assert!(official.get_args().eq([official_verb]));
        let diagnostic = cleanup_binding_command(runner, seal, Some(candidate));
        assert!(diagnostic.get_args().eq([diagnostic_verb, candidate]));
        assert_eq!(diagnostic.get_program(), runner.as_os_str());
        assert_eq!(diagnostic.get_envs().count(), 0);
    }
}

fn run_test_only_mac_sequence(mut phase: impl FnMut(&'static str) -> Result<i32>) -> Result<i32> {
    for name in [
        "precompile",
        "plan",
        "scanner",
        "roles",
        "cleanup",
        "aggregate",
    ] {
        let code = phase(name)?;
        if code != 0 {
            return Ok(code);
        }
    }
    Ok(0)
}

pub(super) fn test_only_workspace(candidate: &str, tree: &str, target: &str) -> Result<i32> {
    let exact_oid = |value: &str| {
        value.len() == 40
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && value.bytes().any(|b| b != b'0')
    };
    if ARM_TYPED
        && (candidate != "5bf0030a2928467f2ca907784c864754cb6a0887"
            || tree != "70f0547c2e26ecf279aef8af4e42e6d2cc26b063"
            || target != "aarch64-apple-darwin")
    {
        return Err("wrong ARM diagnostic subject".into());
    }
    if env::consts::OS != "macos"
        || native_host()? != target
        || ![candidate, tree].into_iter().all(exact_oid)
    {
        return Err(
            "Mac tests-only observer requires its exact native host, candidate and tree".into(),
        );
    }
    let translated = Command::new("/usr/sbin/sysctl")
        .args(["-in", "sysctl.proc_translated"])
        .output()?;
    if !translated.status.success()
        || !matches!(std::str::from_utf8(&translated.stdout)?.trim(), "" | "0")
    {
        return Err(
            "Mac tests-only observer cannot establish untranslated native execution".into(),
        );
    }
    let checkout = path("GITHUB_WORKSPACE")?.canonicalize()?;
    let scratch = path("RUNNER_TEMP")?.canonicalize()?;
    if env::current_dir()?.canonicalize()? != checkout
        || scratch.starts_with(&checkout)
        || checkout.starts_with(&scratch)
    {
        return Err("Mac tests-only observer requires separate source and scratch".into());
    }
    for reserved in [
        "mac-workspace-build.jsonl",
        "mac-authority",
        "mac-local-plan",
        "mac-role-work",
        "mac-role-libraries-docs",
        "mac-role-harness-a",
        "mac-role-harness-b",
        "mac-observation-pairs",
        "mac-cleanup-cli-test-only.json",
    ] {
        if !fs::symlink_metadata(scratch.join(reserved))
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        {
            return Err("Mac tests-only observer refuses reused phase evidence".into());
        }
    }
    let verify = || -> Result<()> {
        verify_source(&checkout, candidate)?;
        let observed_tree = Command::new("git")
            .current_dir(&checkout)
            .args([
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "HEAD^{tree}",
            ])
            .output()?;
        if !observed_tree.status.success()
            || std::str::from_utf8(&observed_tree.stdout)?.trim() != tree
        {
            return Err("Mac tests-only observer tree differs from the candidate".into());
        }
        let tracked = Command::new("git")
            .current_dir(&checkout)
            .args([
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
            ])
            .output()?;
        if !tracked.status.success() || !tracked.stdout.is_empty() {
            return Err(
                "Mac tests-only observer source is not the exact clean tracked candidate".into(),
            );
        }
        Ok(())
    };
    verify()?;
    let code = run_test_only_mac_sequence(|phase| {
        verify().inspect_err(|_| arm_phase(&scratch, phase, "source_precheck", "unknown", 0))?;
        let code = match phase {
            "precompile" => mac_precompile_inner(Some(candidate)),
            "plan" => authority_inner(Some(candidate)),
            "scanner" => scanner(),
            "roles" => local_roles(),
            "cleanup" => mac_cleanup_inner(Some(candidate)),
            "aggregate" => aggregate_inner(Some(candidate)),
            _ => Err("unknown Mac tests-only phase".into()),
        }
        .inspect_err(|_| {
            arm_phase(
                &scratch,
                phase,
                if phase == "roles" {
                    "roles_setup"
                } else {
                    "phase_error"
                },
                "unknown",
                0,
            )
        })?;
        if code != 0 {
            arm_phase(&scratch, phase, "phase_child", "exit", code);
        }
        println!("mac_native_test_only phase={phase} exit={code}");
        Ok(code)
    })?;
    verify().inspect_err(|_| arm_phase(&scratch, "aggregate", "source_postcheck", "unknown", 0))?;
    if code == 0 {
        println!(
            "mac_native_test_only class=local_phase_observation candidate={candidate} tree={tree} target={target} phases=6 formal_receipt=false"
        );
    }
    Ok(code)
}

fn require_success(command: &mut Command) -> Result<()> {
    let code = status(command)?;
    if code != 0 {
        return Err(format!("Mac workflow-owned phase failed: {code}").into());
    }
    Ok(())
}

fn bind_args(command: &mut Command, diagnostic_candidate: Option<&str>) -> Result<()> {
    match diagnostic_candidate {
        Some(candidate) => command.arg(candidate),
        None => command.arg(env::var("GITHUB_SHA")?),
    };
    for name in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
        command.arg(env::var(name)?);
    }
    Ok(())
}

pub(super) fn authority() -> Result<i32> {
    authority_inner(None)
}

fn authority_inner(diagnostic_candidate: Option<&str>) -> Result<i32> {
    let source = path("GITHUB_WORKSPACE")?;
    let temp = path("RUNNER_TEMP")?;
    let cargo = path("CI_MAC_CARGO")?;
    let authority_dir = temp.join("mac-authority");
    fs::create_dir(&authority_dir)?;
    let host = native_host()?;
    let metadata = temp.join("mac-metadata.json");
    let output = fs::File::create_new(&metadata)?;
    require_success(
        Command::new(&cargo)
            .current_dir(&source)
            .args([
                "metadata",
                "--format-version",
                "1",
                "--locked",
                "--offline",
                "--filter-platform",
                host,
            ])
            .stdout(output),
    )?;
    let population = authority_dir.join("population.json");
    let mut command = Command::new(path("CI_MAC_POPULATION")?);
    command
        .current_dir(&source)
        .arg(&source)
        .arg(&metadata)
        .arg(&cargo)
        .arg(path("CI_MAC_WARNING_RUNNER")?);
    bind_args(&mut command, diagnostic_candidate)?;
    require_success(command.arg(&population))?;
    let local = temp.join("mac-local-plan");
    fs::create_dir(&local)?;
    let mut command = Command::new(path("CI_MAC_PLAN")?);
    command
        .current_dir(&source)
        .arg(&source)
        .arg(&metadata)
        .arg(temp.join("mac-workspace-build.jsonl"))
        .arg(&population)
        .arg(&cargo);
    bind_args(&mut command, diagnostic_candidate)?;
    require_success(command.arg(&local))?;
    fs::copy(
        local.join("inventory.json"),
        authority_dir.join("inventory.json"),
    )?;
    fs::copy(
        local.join("portable-capsule.json"),
        authority_dir.join("portable-capsule.json"),
    )?;
    fs::copy(
        local.join("scanner.json"),
        authority_dir.join("scanner.plan.json"),
    )?;
    Ok(0)
}

fn native_host() -> Result<&'static str> {
    match env::consts::ARCH {
        "aarch64" => Ok("aarch64-apple-darwin"),
        "x86_64" => Ok("x86_64-apple-darwin"),
        _ => Err("unsupported Mac workspace architecture".into()),
    }
}

pub(super) fn fetch() -> Result<i32> {
    status(
        Command::new(path("CI_MAC_CARGO")?)
            .current_dir(path("GITHUB_WORKSPACE")?)
            .args(["fetch", "--locked", "--target", native_host()?]),
    )
}

pub(super) fn scanner() -> Result<i32> {
    let temp = path("RUNNER_TEMP")?;
    let scope = temp.join("mac-authority");
    status(
        Command::new(path("CI_MAC_WARNING_RUNNER")?)
            .current_dir(path("GITHUB_WORKSPACE")?)
            .arg("check-macos-scanner")
            .arg(temp.join("mac-workspace-build.jsonl"))
            .arg("--receipt")
            .arg(scope.join("inventory.json"))
            .arg(scope.join("scanner.plan.json"))
            .arg(scope.join("scanner.receipt.json")),
    )
}

pub(super) fn role() -> Result<i32> {
    let role = env::var("MAC_ROLE")?;
    let roles: &[&str] = match role.as_str() {
        "libraries-docs" => &["libraries", "rustdoc"],
        "harness-a" => &["harness-a"],
        "harness-b" => &["harness-b"],
        _ => return Err("unknown planned Mac lane role".into()),
    };
    let source = path("GITHUB_WORKSPACE")?;
    let temp = path("RUNNER_TEMP")?;
    let local = path("CI_MAC_SEALED_PLAN")?;
    let receipt = temp.join("mac-role-result");
    fs::create_dir(&receipt)?;
    for lane in roles {
        let original = local.join(format!("{lane}.json"));
        let result = receipt.join(format!("{lane}.receipt.json"));
        let mut observer = Command::new(path("CI_MAC_WARNING_RUNNER")?);
        observer
            .current_dir(&source)
            .arg("observe-macos-cargo-plan")
            .arg(&original)
            .arg(path("CI_MAC_CHILD_OBSERVER")?)
            .arg(lane)
            .arg(local.join("inventory.json"))
            .arg(&result);
        if ARM_TYPED && matches!(*lane, "harness-a" | "harness-b") {
            observer.env("CI_MAC_ARM_HARNESS_EVIDENCE", "1").env(
                "CI_FAILURE_DIAGNOSTIC_DIR",
                receipt.join(format!("{lane}.case-evidence")),
            );
        }
        let terminal = observer
            .status()
            .inspect_err(|_| arm_child_note(&temp, lane, "observer_dispatch", "unknown", 0))?;
        let code = exit_code(terminal);
        if code != 0 {
            let (kind, value) = arm_status(terminal);
            arm_child_note(&temp, lane, "observer_child", kind, value);
            return Ok(code);
        }
        fs::copy(original, receipt.join(format!("{lane}.plan.json")))
            .inspect_err(|_| arm_child_note(&temp, lane, "lane_plan_copy", "unknown", 0))?;
    }
    Ok(0)
}

const LOCAL_ROLES: [&str; 3] = ["libraries-docs", "harness-a", "harness-b"];

fn create_short_root(base: &Path) -> Result<PathBuf> {
    let root = base.canonicalize()?.join(format!(
        "cockpit-roles-{:x}-{:x}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    fs::create_dir(&root)?;
    Ok(root)
}

fn role_command(
    workflow: &Path,
    work: &Path,
    tmp: &Path,
    sealed: &Path,
    role: &str,
    jobs: &str,
) -> Command {
    let mut command = Command::new(workflow);
    command
        .arg("mac-run-role")
        .env("RUNNER_TEMP", work)
        .env("CI_MAC_SEALED_PLAN", sealed)
        .env("MAC_ROLE", role)
        .env("TMPDIR", tmp)
        .env("CARGO_BUILD_JOBS", jobs)
        .env("RUST_TEST_THREADS", jobs)
        .env("CI_FAILURE_DIAGNOSTIC_SCOPE", format!("macos-{role}"));
    command
}

pub(super) fn local_roles() -> Result<i32> {
    use std::{
        cell::Cell,
        num::NonZeroUsize,
        sync::atomic::{AtomicUsize, Ordering},
        thread,
        time::Instant,
    };

    let root = path("RUNNER_TEMP")?.canonicalize()?;
    let workflow = env::current_exe()?;
    let sealed = root.join("mac-local-plan");
    let requested = match env::var("COCKPIT_LOCAL_ROLE_SLOTS") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let (slots, threads) = local_role_batch::capacity(
        thread::available_parallelism()?,
        NonZeroUsize::new(LOCAL_ROLES.len()).expect("nonempty Mac role inventory"),
        requested.as_deref(),
    )?;
    let jobs = threads.to_string();
    println!(
        "Mac local acceptance slots={slots} threads_per_role={threads} plans=sealed_same_runner"
    );
    let scratch = root.join("mac-role-work");
    let short_root = create_short_root(Path::new("/tmp"))?;
    fs::create_dir(&scratch)?;
    let sequence = AtomicUsize::new(0);
    let run_role = |role: &&str| -> Option<(usize, String, String, String, String, i32, String)> {
        let work = scratch.join(role);
        let stage = Cell::new("role_prepare");
        let fallback = Cell::new(("unknown", 0));
        let run = || -> Result<()> {
            fs::create_dir(&work)?;
            let tmp = short_root.join(role);
            fs::create_dir(&tmp)?;
            stage.set("role_dispatch");
            let terminal = role_command(&workflow, &work, &tmp, &sealed, role, &jobs).status()?;
            if !terminal.success() {
                stage.set("role_child");
                fallback.set(arm_status(terminal));
                return Err(format!(
                    "Mac workflow-owned role exited with status {}",
                    exit_code(terminal)
                )
                .into());
            }
            stage.set("role_promotion");
            fs::rename(
                work.join("mac-role-result"),
                root.join(format!("mac-role-{role}")),
            )?;
            Ok(())
        };
        let started = Instant::now();
        println!("Mac local role {role} started");
        let result = run().map_err(|error| error.to_string());
        println!(
            "Mac local role {role} finished: elapsed_ms={} passed={}",
            started.elapsed().as_millis(),
            result.is_ok()
        );
        result.err().map(|error| {
            let order = sequence.fetch_add(1, Ordering::SeqCst);
            let (terminal, value) = fallback.get();
            let (lane, substage, terminal, value) = if ARM_TYPED && stage.get() == "role_child" {
                arm_read_child(&work, role)
            } else {
                None
            }
            .unwrap_or_else(|| ("none".into(), stage.get().into(), terminal.into(), value));
            (
                order,
                (*role).into(),
                lane,
                substage,
                terminal,
                value,
                format!("{role}: {error}"),
            )
        })
    };
    let failed = local_role_batch::run_roles(&LOCAL_ROLES, slots, run_role)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    let cleanup = fs::remove_dir_all(&short_root);
    if let Some((_, role, lane, substage, kind, value, _)) = failed.iter().min_by_key(|item| item.0)
    {
        arm_write(
            &root,
            "mac-arm-typed-status",
            &arm_terminal(
                "roles",
                substage,
                failed.len() + usize::from(cleanup.is_err()),
                role,
                lane,
                kind,
                *value,
            ),
        );
    } else if cleanup.is_err() {
        arm_phase(&root, "roles", "role_cleanup", "unknown", 0);
    }
    cleanup?;
    if failed.is_empty() {
        Ok(0)
    } else {
        Err(failed
            .into_iter()
            .map(|item| item.6)
            .collect::<Vec<_>>()
            .join("; ")
            .into())
    }
}

pub(super) fn aggregate() -> Result<i32> {
    aggregate_inner(None)
}

fn aggregate_inner(diagnostic_candidate: Option<&str>) -> Result<i32> {
    let temp = path("RUNNER_TEMP")?;
    let authority = temp.join("mac-authority");
    let receipts = temp.join("mac-observation-pairs");
    fs::create_dir(&receipts)?;
    for (directory, lanes) in [
        ("mac-authority", &["scanner"][..]),
        ("mac-role-libraries-docs", &["libraries", "rustdoc"][..]),
        ("mac-role-harness-a", &["harness-a"][..]),
        ("mac-role-harness-b", &["harness-b"][..]),
    ] {
        for lane in lanes {
            for suffix in ["plan", "receipt"] {
                let name = format!("{lane}.{suffix}.json");
                let input = temp.join(directory).join(&name);
                let stat = fs::symlink_metadata(&input)?;
                if !stat.is_file() || stat.len() > 1024 * 1024 {
                    return Err("invalid Mac transported observation file".into());
                }
                fs::copy(input, receipts.join(name))?;
            }
        }
    }
    let mut command = Command::new(path("CI_MAC_WARNING_RUNNER")?);
    command.current_dir(path("GITHUB_WORKSPACE")?);
    if let Some(candidate) = diagnostic_candidate {
        command
            .arg("aggregate-test-only-macos-receipts")
            .arg(candidate);
    } else {
        command.arg("aggregate-macos-receipts");
    }
    command.arg(authority.join("inventory.json")).arg(receipts);
    status(&mut command)
}

pub(super) fn prepare_cleanup(diagnostic_candidate: Option<&str>) -> Result<i32> {
    let runner = path("CI_MAC_WARNING_RUNNER")?;
    require_success(Command::new(&runner).args([
        "check-command",
        "--",
        "cargo",
        "build",
        "--locked",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
    ]))?;
    require_success(&mut cleanup_binding_command(
        &runner,
        true,
        diagnostic_candidate,
    ))?;
    status(Command::new(runner).args([
        "check-command",
        "--",
        "cargo",
        "test",
        "--locked",
        "-p",
        "cockpit-verification",
        "--lib",
        "--no-run",
    ]))
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn mac_roles_inherit_the_precompiled_cargo_target_and_isolate_scratch() {
        let workflow = Path::new("/bin/runner");
        let sealed = Path::new("/authority/sealed");
        let a = role_command(
            workflow,
            Path::new("/work/a"),
            Path::new("/tmp/a"),
            sealed,
            "harness-a",
            "1",
        );
        let b = role_command(
            workflow,
            Path::new("/work/b"),
            Path::new("/tmp/b"),
            sealed,
            "harness-b",
            "1",
        );
        for (command, role, work, tmp) in [
            (a, "harness-a", "/work/a", "/tmp/a"),
            (b, "harness-b", "/work/b", "/tmp/b"),
        ] {
            assert_eq!(command.get_program(), workflow.as_os_str());
            assert!(command.get_args().eq(["mac-run-role"]));
            let vars: std::collections::BTreeMap<_, _> = command.get_envs().collect();
            for (name, value) in [
                ("CI_MAC_SEALED_PLAN", "/authority/sealed"),
                ("RUNNER_TEMP", work),
                ("TMPDIR", tmp),
                ("MAC_ROLE", role),
            ] {
                assert_eq!(
                    vars[std::ffi::OsStr::new(name)],
                    Some(std::ffi::OsStr::new(value))
                );
            }
            assert!(!vars.contains_key(std::ffi::OsStr::new("CARGO_TARGET_DIR")));
        }
    }

    #[test]
    fn local_mac_role_scratch_resolves_system_tmp_alias() {
        let fixture = create_short_root(&env::temp_dir()).unwrap();
        let physical = fixture.join("physical");
        let alias = fixture.join("alias");
        fs::create_dir(&physical).unwrap();
        symlink(&physical, &alias).unwrap();
        let root = create_short_root(&alias).unwrap();
        assert_eq!(root.parent(), Some(physical.as_path()));
        assert_eq!(root, root.canonicalize().unwrap());
        fs::remove_dir_all(fixture).unwrap();
    }
}
