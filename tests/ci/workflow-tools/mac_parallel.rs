use super::*;

fn require_success(command: &mut Command) -> Result<()> {
    let code = status(command)?;
    if code != 0 {
        return Err(format!("Mac workflow-owned phase failed: {code}").into());
    }
    Ok(())
}

fn require_diagnostic_dispatch(diagnostic: bool, event: Option<&str>) -> Result<()> {
    if diagnostic && event != Some("workflow_dispatch") {
        return Err("Mac diagnostic requires workflow dispatch".into());
    }
    Ok(())
}

pub(super) fn source_for(diagnostic: bool) -> Result<PathBuf> {
    require_diagnostic_dispatch(diagnostic, env::var("GITHUB_EVENT_NAME").ok().as_deref())?;
    path("GITHUB_WORKSPACE")
}

fn bind_args(command: &mut Command, diagnostic: bool) -> Result<()> {
    for name in [
        if diagnostic {
            "AI_COCKPIT_VERIFICATION_CANDIDATE_SHA"
        } else {
            "GITHUB_SHA"
        },
        "GITHUB_WORKFLOW_SHA",
        "GITHUB_RUN_ID",
        "GITHUB_RUN_ATTEMPT",
    ] {
        command.arg(env::var(name)?);
    }
    Ok(())
}

pub(super) fn authority() -> Result<i32> {
    authority_for(false)
}

pub(super) fn verification_authority() -> Result<i32> {
    authority_for(true)
}

fn authority_for(diagnostic: bool) -> Result<i32> {
    let source = source_for(diagnostic)?;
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
    bind_args(&mut command, diagnostic)?;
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
    bind_args(&mut command, diagnostic)?;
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

pub(super) fn native_host() -> Result<&'static str> {
    match env::consts::ARCH {
        "aarch64" => Ok("aarch64-apple-darwin"),
        "x86_64" => Ok("x86_64-apple-darwin"),
        _ => Err("unsupported Mac workspace architecture".into()),
    }
}

pub(super) fn fetch() -> Result<i32> {
    fetch_for(false)
}

pub(super) fn fetch_for(diagnostic: bool) -> Result<i32> {
    let source = source_for(diagnostic)?;
    status(
        Command::new(path("CI_MAC_CARGO")?)
            .current_dir(source)
            .args(["fetch", "--locked", "--target", native_host()?]),
    )
}

pub(super) fn scanner() -> Result<i32> {
    scanner_for(false)
}

pub(super) fn verification_scanner() -> Result<i32> {
    scanner_for(true)
}

fn scanner_for(diagnostic: bool) -> Result<i32> {
    let temp = path("RUNNER_TEMP")?;
    let scope = temp.join("mac-authority");
    status(
        Command::new(path("CI_MAC_WARNING_RUNNER")?)
            .current_dir(source_for(diagnostic)?)
            .arg("check-macos-scanner")
            .arg(temp.join("mac-workspace-build.jsonl"))
            .arg(if diagnostic {
                "--diagnostic"
            } else {
                "--receipt"
            })
            .arg(scope.join("inventory.json"))
            .arg(scope.join("scanner.plan.json"))
            .arg(scope.join(if diagnostic {
                "scanner.diagnostic.json"
            } else {
                "scanner.receipt.json"
            })),
    )
}

pub(super) fn role() -> Result<i32> {
    role_for(false)
}

pub(super) fn verification_role() -> Result<i32> {
    role_for(true)
}

fn role_for(diagnostic: bool) -> Result<i32> {
    let role = env::var("MAC_ROLE")?;
    let lanes = role_lanes(&role)?;
    let source = source_for(diagnostic)?;
    let temp = path("RUNNER_TEMP")?;
    let local = path("CI_MAC_SEALED_PLAN")?;
    let receipt = temp.join("mac-role-result");
    fs::create_dir(&receipt)?;
    for lane in lanes {
        let original = local.join(format!("{lane}.json"));
        let suffix = if diagnostic { "diagnostic" } else { "receipt" };
        let result = receipt.join(format!("{lane}.{suffix}.json"));
        let code = status(
            Command::new(path("CI_MAC_WARNING_RUNNER")?)
                .current_dir(&source)
                .arg(if diagnostic {
                    "observe-macos-diagnostic-plan"
                } else {
                    "observe-macos-cargo-plan"
                })
                .arg(&original)
                .arg(path("CI_MAC_CHILD_OBSERVER")?)
                .arg(lane)
                .arg(local.join("inventory.json"))
                .arg(&result),
        )?;
        if code != 0 {
            return Ok(code);
        }
        if !diagnostic {
            fs::copy(original, receipt.join(format!("{lane}.plan.json")))?;
        }
    }
    Ok(0)
}

const LOCAL_ROLES: [(&str, &[&str]); 3] = [
    ("libraries-docs", &["libraries", "rustdoc"]),
    ("harness-a", &["harness-a"]),
    ("harness-b", &["harness-b"]),
];

fn role_lanes(role: &str) -> Result<&'static [&'static str]> {
    LOCAL_ROLES
        .into_iter()
        .find_map(|(name, lanes)| (name == role).then_some(lanes))
        .ok_or_else(|| "unknown planned Mac lane role".into())
}

fn formal_role_directory(role: &str) -> String {
    format!("mac-role-{role}")
}

fn receipt_sources() -> impl Iterator<Item = (String, &'static [&'static str])> {
    std::iter::once((String::from("mac-authority"), &["scanner"][..])).chain(
        LOCAL_ROLES
            .into_iter()
            .map(|(role, lanes)| (formal_role_directory(role), lanes)),
    )
}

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
    role_command_for(workflow, work, tmp, sealed, role, jobs, RoleRoute::Formal)
}

enum RoleRoute {
    Formal,
    Diagnostic,
}

fn role_command_for(
    workflow: &Path,
    work: &Path,
    tmp: &Path,
    sealed: &Path,
    role: &str,
    jobs: &str,
    route: RoleRoute,
) -> Command {
    let mut command = Command::new(workflow);
    command
        .arg(if matches!(route, RoleRoute::Formal) {
            "mac-run-role"
        } else {
            "mac-run-verification-role"
        })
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
    local_roles_for(false)
}

pub(super) fn verification_local_roles() -> Result<i32> {
    source_for(true)?;
    if env::var("AI_COCKPIT_VERIFICATION_CANDIDATE_SHA")? != env::var("GITHUB_SHA")? {
        return Err(
            "Mac verification cleanup requires tested source to match the dispatch revision".into(),
        );
    }
    require_dedicated_cleanup(local_roles_for(true)?, || super::mac_cleanup_for(true))
}

fn require_dedicated_cleanup(
    roles_code: i32,
    cleanup: impl FnOnce() -> Result<i32>,
) -> Result<i32> {
    if roles_code != 0 {
        return Ok(roles_code);
    }
    eprintln!("Mac verification dedicated cleanup started (nonformal)");
    let code = cleanup()?;
    eprintln!("Mac verification dedicated cleanup finished: exit={code} (nonformal)");
    Ok(code)
}

fn local_roles_for(diagnostic: bool) -> Result<i32> {
    use std::{num::NonZeroUsize, thread, time::Instant};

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
    let run_role = |&(role, _): &(&str, &[&str])| -> Option<String> {
        let run = || -> Result<()> {
            let work = scratch.join(role);
            fs::create_dir(&work)?;
            let tmp = short_root.join(role);
            fs::create_dir(&tmp)?;
            if diagnostic {
                let mut command = role_command_for(
                    &workflow,
                    &work,
                    &tmp,
                    &sealed,
                    role,
                    &jobs,
                    RoleRoute::Diagnostic,
                );
                let result = require_success(&mut command);
                if work.join("mac-role-result").is_dir() {
                    fs::rename(
                        work.join("mac-role-result"),
                        root.join(format!("mac-verification-role-{role}")),
                    )?;
                }
                result?;
            } else {
                require_success(&mut role_command(
                    &workflow, &work, &tmp, &sealed, role, &jobs,
                ))?;
                fs::rename(
                    work.join("mac-role-result"),
                    root.join(formal_role_directory(role)),
                )?;
            }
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
        result.err().map(|error| format!("{role}: {error}"))
    };
    let failed = local_role_batch::run_roles(&LOCAL_ROLES, slots, run_role)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    fs::remove_dir_all(&short_root)?;
    if failed.is_empty() {
        Ok(0)
    } else {
        Err(failed.join("; ").into())
    }
}

pub(super) fn aggregate() -> Result<i32> {
    let temp = path("RUNNER_TEMP")?;
    let authority = temp.join("mac-authority");
    let receipts = temp.join("mac-observation-pairs");
    fs::create_dir(&receipts)?;
    for (directory, lanes) in receipt_sources() {
        let directory = temp.join(directory);
        for lane in lanes {
            for suffix in ["plan", "receipt"] {
                let name = format!("{lane}.{suffix}.json");
                let input = directory.join(&name);
                let stat = fs::symlink_metadata(&input)?;
                if !stat.is_file() || stat.len() > 1024 * 1024 {
                    return Err("invalid Mac transported observation file".into());
                }
                fs::copy(input, receipts.join(name))?;
            }
        }
    }
    status(
        Command::new(path("CI_MAC_WARNING_RUNNER")?)
            .current_dir(path("GITHUB_WORKSPACE")?)
            .arg("aggregate-macos-receipts")
            .arg(authority.join("inventory.json"))
            .arg(receipts),
    )
}

pub(super) fn prepare_cleanup() -> Result<i32> {
    let runner = path("CI_MAC_WARNING_RUNNER")?;
    let mut build = Command::new(&runner);
    let mut seal = Command::new(&runner);
    let mut test = Command::new(runner);
    require_success(build.args([
        "check-command",
        "--",
        "cargo",
        "build",
        "--locked",
        "--offline",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
    ]))?;
    require_success(seal.arg("seal-macos-cleanup-cli"))?;
    status(test.args([
        "check-command",
        "--",
        "cargo",
        "test",
        "--locked",
        "--offline",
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
    fn local_roles_match_the_ordered_execution_and_receipt_lanes() {
        assert_eq!(
            LOCAL_ROLES.map(|(name, _)| name),
            ["libraries-docs", "harness-a", "harness-b"]
        );
        assert_eq!(
            role_lanes("libraries-docs").unwrap(),
            ["libraries", "rustdoc"]
        );
        assert_eq!(role_lanes("harness-a").unwrap(), ["harness-a"]);
        assert_eq!(role_lanes("harness-b").unwrap(), ["harness-b"]);
        for unknown in ["", "scanner", "libraries", "harness-a "] {
            assert!(role_lanes(unknown).is_err());
        }
        let sources = receipt_sources().collect::<Vec<_>>();
        assert_eq!(
            sources
                .iter()
                .map(|(directory, lanes)| (directory.as_str(), *lanes))
                .collect::<Vec<_>>(),
            [
                ("mac-authority", &["scanner"][..]),
                ("mac-role-libraries-docs", &["libraries", "rustdoc"][..]),
                ("mac-role-harness-a", &["harness-a"][..]),
                ("mac-role-harness-b", &["harness-b"][..]),
            ]
        );
    }

    #[test]
    fn diagnostic_roles_reject_push_and_keep_distinct_local_scratch() {
        assert!(require_diagnostic_dispatch(true, Some("push")).is_err());
        assert!(require_diagnostic_dispatch(true, None).is_err());
        assert!(require_diagnostic_dispatch(true, Some("workflow_dispatch")).is_ok());
        assert!(require_diagnostic_dispatch(false, Some("push")).is_ok());
        for (role, work) in [("harness-a", "/scratch/a"), ("harness-b", "/scratch/b")] {
            let command = role_command_for(
                Path::new("/controller/runner"),
                Path::new(work),
                Path::new(work),
                Path::new("/provider/plan"),
                role,
                "2",
                RoleRoute::Diagnostic,
            );
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                ["mac-run-verification-role"]
            );
            let options = command
                .get_envs()
                .collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(
                options[std::ffi::OsStr::new("RUNNER_TEMP")],
                Some(std::ffi::OsStr::new(work))
            );
            assert_eq!(
                options[std::ffi::OsStr::new("TMPDIR")],
                Some(std::ffi::OsStr::new(work))
            );
        }
    }

    #[test]
    fn diagnostic_mac_workspace_cannot_pass_without_real_cleanup_success() {
        assert_eq!(
            require_dedicated_cleanup(51, || panic!("roles failed")).unwrap(),
            51
        );
        assert_eq!(require_dedicated_cleanup(0, || Ok(0)).unwrap(), 0);
        assert_eq!(require_dedicated_cleanup(0, || Ok(71)).unwrap(), 71);
        assert!(require_dedicated_cleanup(0, || Err("cleanup seal rejected".into())).is_err());
    }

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
