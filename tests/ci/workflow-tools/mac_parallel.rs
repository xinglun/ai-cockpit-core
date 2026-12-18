use super::{
    mac_phase_status::{
        MAC_PHASE_FAILURE_STATUSES, MAC_PHASES, MacLibraryFailure, MacLibraryLane,
        MacLibraryLaneStep, MacObserverCheckpoint, MacPhase, MacPhaseFailure, MacRole,
        MacRoleFailure, MacRoleStep, decode_mac_phase_status,
    },
    *,
};

#[cfg(test)]
#[test]
fn test_only_mac_roles_metadata_uses_only_locally_owned_branches() {
    for checkpoint in MacObserverCheckpoint::ALL {
        let direct = Some(checkpoint.direct_code());
        let fail = MacRoleFailure::LibraryObserver(checkpoint);
        assert_eq!(
            owned_library_lane(true, "libraries-docs", direct),
            Some(fail)
        );
        assert_eq!(owned_library_lane(false, "libraries-docs", direct), None);
        assert_eq!(owned_library_lane(true, "harness-a", direct), None);
        assert_eq!(
            owned_library_lane(true, "libraries-docs", Some(fail.wire().0)),
            None
        );
        assert_eq!(MacRoleFailure::decode(Some(fail.wire().0)), Some(fail));
    }
    assert_eq!(owned_library_lane(true, "libraries-docs", None), None);

    let dispatch =
        role_dispatch_outcome(Err("synthetic missing role process".into()), false).unwrap_err();
    assert_eq!(dispatch.0, Some(MacRoleStep::Dispatch));
    for code in [1, 101, 172, 185] {
        let rejected = role_dispatch_outcome(Ok(code), true).unwrap_err();
        assert_eq!(rejected.0, Some(MacRoleStep::ChildNonzero));
        assert_eq!(
            rejected.1.to_string(),
            format!("Mac workflow-owned phase failed: {code}")
        );
    }
    assert!(role_dispatch_outcome(Ok(0), true).is_ok());
    assert_eq!(role_dispatch_outcome(Ok(143), false).unwrap_err().0, None);
    for lane in MacLibraryLane::ALL {
        for step in MacLibraryLaneStep::ALL {
            let owned = MacLibraryFailure(lane, step);
            let direct = Some(owned.direct_role_status());
            let observed = MacRoleFailure::LibraryLane(owned);
            assert_eq!(
                owned_library_lane(true, "libraries-docs", direct),
                Some(observed)
            );
            assert_eq!(owned_library_lane(false, "libraries-docs", direct), None);
            assert_eq!(owned_library_lane(true, "harness-a", direct), None);
            assert_eq!(
                owned_library_lane(true, "libraries-docs", Some(observed.wire().0)),
                None
            );
            assert_eq!(MacRoleFailure::decode(direct), None);
            assert_eq!(
                MacRoleFailure::decode(Some(observed.wire().0)),
                Some(observed)
            );
        }
    }
    for direct in [None, Some(0), Some(101), Some(143), Some(192), Some(255)] {
        assert_eq!(owned_library_lane(true, "libraries-docs", direct), None);
    }
    for (scope, phase) in [
        (
            Some(MacRoleFailure::LibraryLane(MacLibraryFailure(
                MacLibraryLane::Rustdoc,
                MacLibraryLaneStep::PlanCopy,
            ))),
            MacPhase::Roles,
        ),
        (
            Some(MacRoleFailure::LibraryLane(MacLibraryFailure(
                MacLibraryLane::Libraries,
                MacLibraryLaneStep::ObserverNonzero,
            ))),
            MacPhase::Scanner,
        ),
        (Some(MacRoleFailure::Setup), MacPhase::Roles),
        (Some(MacRoleFailure::Cleanup), MacPhase::Roles),
        (
            Some(MacRoleFailure::Role(
                MacRole::HarnessA,
                MacRoleStep::ChildNonzero,
            )),
            MacPhase::Roles,
        ),
        (
            Some(MacRoleFailure::Role(
                MacRole::HarnessB,
                MacRoleStep::Promote,
            )),
            MacPhase::Scanner,
        ),
        (None, MacPhase::Roles),
    ] {
        for diagnostic in [false, true] {
            let visited = std::cell::RefCell::new(Vec::new());
            let code = run_test_only_mac_sequence(
                || Ok(()),
                |seen| {
                    visited.borrow_mut().push(seen);
                    if seen == phase {
                        return Err(roles_error(diagnostic, scope, "synthetic failure".into()));
                    }
                    Ok(0)
                },
                || panic!("typed local roles error must not enter finish"),
            )
            .unwrap();
            assert_eq!(visited.borrow().last(), Some(&phase));
            assert_eq!(
                MacRoleFailure::decode(Some(code)),
                scope.filter(|_| diagnostic && phase == MacPhase::Roles),
            );
        }
    }
}

#[cfg(test)]
#[test]
fn test_only_mac_sequence_rejects_each_partial_terminal_and_never_aggregates_it() {
    use std::cell::RefCell;
    let expected = [
        "precompile",
        "plan",
        "scanner",
        "roles",
        "cleanup",
        "aggregate",
    ];
    for (index, expected_phase) in expected.into_iter().enumerate() {
        for (kind, nested) in [
            (MacPhaseFailure::ReturnedNonzero, Ok(160 + index as i32)),
            (MacPhaseFailure::PhaseError, Err("synthetic phase error")),
        ] {
            let visited = RefCell::new(Vec::new());
            let code = run_test_only_mac_sequence(
                || Ok(()),
                |phase| {
                    visited.borrow_mut().push(phase.name());
                    if phase.name() != expected_phase {
                        return Ok(0);
                    }
                    nested.map_err(Into::into)
                },
                || {
                    visited.borrow_mut().push("final");
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(
                decode_mac_phase_status(Some(code)),
                Some((MAC_PHASES[index], kind))
            );
            let mut expected_visited = expected[..=index].to_vec();
            if kind == MacPhaseFailure::ReturnedNonzero {
                expected_visited.push("final");
            }
            assert_eq!(*visited.borrow(), expected_visited);
            assert_eq!(
                mac_test_only_success_line(code, "candidate", "tree", "host"),
                None
            );
        }
    }
    let visited = RefCell::new(Vec::new());
    assert_eq!(
        run_test_only_mac_sequence(
            || Ok(()),
            |phase| {
                visited.borrow_mut().push(phase.name());
                Ok(0)
            },
            || {
                visited.borrow_mut().push("final");
                Ok(())
            },
        )
        .unwrap(),
        0
    );
    assert_eq!(
        *visited.borrow(),
        [expected.as_slice(), &["final"]].concat()
    );

    assert_eq!(
        mac_test_only_success_line(0, "candidate", "tree", "host").as_deref(),
        Some(
            "mac_native_test_only class=local_phase_observation candidate=candidate tree=tree target=host phases=6 formal_receipt=false"
        )
    );
    for fail_pre in [false, true] {
        let result = run_test_only_mac_sequence(
            || {
                if fail_pre {
                    Err("pre fence".into())
                } else {
                    Ok(())
                }
            },
            |_| {
                assert!(!fail_pre);
                Ok(0)
            },
            || Err("final fence".into()),
        );
        assert_eq!(
            result.unwrap_err().to_string(),
            if fail_pre { "pre fence" } else { "final fence" }
        );
    }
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

fn mac_phase_failure_status(phase: MacPhase, failure: MacPhaseFailure) -> Result<i32> {
    let mut statuses = MAC_PHASE_FAILURE_STATUSES;
    statuses
        .find(|status| decode_mac_phase_status(Some(*status)) == Some((phase, failure)))
        .ok_or_else(|| "unmapped native Mac phase failure".into())
}

fn run_test_only_mac_sequence(
    mut before_phase: impl FnMut() -> Result<()>,
    mut phase: impl FnMut(MacPhase) -> Result<i32>,
    finish: impl FnOnce() -> Result<()>,
) -> Result<i32> {
    for name in MAC_PHASES {
        before_phase()?;
        match phase(name) {
            Ok(0) => {}
            Ok(_) => {
                finish()?;
                return mac_phase_failure_status(name, MacPhaseFailure::ReturnedNonzero);
            }
            Err(error) => {
                eprintln!("{error}");
                return match (name, error.downcast_ref::<RolesFailure>()) {
                    (MacPhase::Roles, Some(owned))
                        if MacRoleFailure::decode(Some(owned.context.wire().0))
                            == Some(owned.context) =>
                    {
                        Ok(owned.context.wire().0)
                    }
                    _ => mac_phase_failure_status(name, MacPhaseFailure::PhaseError),
                };
            }
        }
    }
    finish()?;
    Ok(0)
}

const C8_LIBRARIES_DIARY: bool = cfg!(cockpit_c8_libraries_diary);

fn write_new_c8_diary(path: &Path, body: &str) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    if mac_phase_status::c8_diary_line(body).is_none() {
        return Err(io::Error::other("unrecognized Mac diary record"));
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(body.as_bytes())
}

#[cfg(test)]
#[test]
fn isolated_c8_diary_never_reuses_a_preexisting_report() {
    let root = create_short_root(Path::new("/tmp")).unwrap();
    let path = root.join("diary");
    let body = format!("exit_nonzero 2 {}\n", "a".repeat(64));
    write_new_c8_diary(&path, &body).unwrap();
    let later = format!("signal 3 {}\n", "b".repeat(64));
    assert!(write_new_c8_diary(&path, &later).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), body);
    assert!(write_new_c8_diary(&root.join("unknown"), "untrusted").is_err());
    fs::remove_dir_all(root).unwrap();
}

#[cfg(test)]
#[test]
fn isolated_c8_diary_wire_has_no_raw_or_ambiguous_attribution() {
    let digest = "a".repeat(64);
    for terminal in ["exit_nonzero", "signal"] {
        let body = format!("{terminal} 2 {digest}\n");
        assert_eq!(
            mac_phase_status::c8_diary_line(&body),
            Some((terminal, "2", digest.as_str()))
        );
    }
    let body = format!("malformed unbound {digest}\n");
    assert_eq!(
        mac_phase_status::c8_diary_line(&body),
        Some(("malformed", "unbound", digest.as_str()))
    );
    for bad in [
        "exit_nonzero 02",
        "exit_nonzero 0",
        "exit_nonzero 4097",
        "signal unbound",
        "malformed 2",
        "raw_error 2",
        "signal  2",
    ] {
        assert!(mac_phase_status::c8_diary_line(&format!("{bad} {digest}\n")).is_none());
    }
    assert!(
        mac_phase_status::c8_diary_line(&format!("signal 2 {digest}\nsignal 2 {digest}\n"))
            .is_none()
    );
}

pub(super) fn test_only_workspace(candidate: &str, tree: &str, target: &str) -> Result<i32> {
    let exact_oid = |value: &str| {
        value.len() == 40
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && value.bytes().any(|b| b != b'0')
    };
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
    if C8_LIBRARIES_DIARY {
        use std::io::Read;
        if !mac_phase_status::c8_diary_subject(candidate, tree, target) {
            return Err("wrong immutable C8 diary subject or host".into());
        }
        let diary = scratch.join("mac-c8-libraries-owner.diary");
        if !fs::symlink_metadata(&diary).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        {
            return Err("C8 diary output was not fresh".into());
        }
        for (phase, run) in [
            (
                MacPhase::Precompile,
                mac_precompile_inner as fn(Option<&str>) -> Result<i32>,
            ),
            (MacPhase::Plan, authority_inner),
        ] {
            verify()?;
            match run(Some(candidate)) {
                Ok(0) => {}
                Ok(_) => return mac_phase_failure_status(phase, MacPhaseFailure::ReturnedNonzero),
                Err(_) => return mac_phase_failure_status(phase, MacPhaseFailure::PhaseError),
            }
        }
        if option_env!("COCKPIT_C8_POSITION_ONLY") == Some("1") {
            verify()?;
            let status = Command::new(path("CI_MAC_WARNING_RUNNER")?)
                .current_dir(&checkout)
                .arg("map-c8-library-position-only")
                .arg(scratch.join("mac-local-plan"))
                .arg(path("CI_MAC_CHILD_OBSERVER")?)
                .status()?;
            verify()?;
            if status.success() {
                return Ok(236);
            }
            return mac_phase_failure_status(MacPhase::Plan, MacPhaseFailure::PhaseError);
        }
        verify()?;
        let owned = local_roles_inner(true);
        verify()?;
        if let Err(error) = owned {
            if let Some(RolesFailure { context, .. }) = error.downcast_ref::<RolesFailure>() {
                if *context == MacRoleFailure::LibraryObserver(MacObserverCheckpoint::DiaryWritten)
                {
                    let record = scratch.join(
                        "mac-role-work/libraries-docs/mac-role-result/libraries.c8-isolated.diary",
                    );
                    if fs::symlink_metadata(&record)
                        .is_ok_and(|meta| meta.is_file() && meta.len() <= 200)
                    {
                        let mut body = String::new();
                        if fs::File::open(record)
                            .and_then(|file| file.take(201).read_to_string(&mut body))
                            .is_ok()
                            && write_new_c8_diary(&diary, &body).is_ok()
                        {
                            return Ok(context.wire().0);
                        }
                    }
                    return Ok(MacRoleFailure::LibraryObserver(
                        MacObserverCheckpoint::ObservedChildTerminal,
                    )
                    .wire()
                    .0);
                }
                return Ok(context.wire().0);
            }
        }
        return mac_phase_failure_status(MacPhase::Roles, MacPhaseFailure::PhaseError);
    }
    let code = run_test_only_mac_sequence(
        &verify,
        |phase| {
            let code = match phase {
                MacPhase::Precompile => mac_precompile_inner(Some(candidate)),
                MacPhase::Plan => authority_inner(Some(candidate)),
                MacPhase::Scanner => scanner(),
                MacPhase::Roles => local_roles_inner(true),
                MacPhase::Cleanup => mac_cleanup_inner(Some(candidate)),
                MacPhase::Aggregate => aggregate_inner(Some(candidate)),
            }?;
            println!("mac_native_test_only phase={} exit={code}", phase.name());
            Ok(code)
        },
        &verify,
    )?;
    if let Some(line) = mac_test_only_success_line(code, candidate, tree, target) {
        println!("{line}");
    }
    Ok(code)
}

fn mac_test_only_success_line(
    code: i32,
    candidate: &str,
    tree: &str,
    target: &str,
) -> Option<String> {
    (code == 0).then(|| format!(
        "mac_native_test_only class=local_phase_observation candidate={candidate} tree={tree} target={target} phases=6 formal_receipt=false"
    ))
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
    role_inner(false)
}

pub(super) fn diagnostic_library_role() -> Result<i32> {
    role_inner(true)
}

fn role_inner(library_diagnostic: bool) -> Result<i32> {
    let role = env::var("MAC_ROLE")?;
    if library_diagnostic && role != MacRole::LibrariesDocs.name() {
        return Err("diagnostic library role does not match its dispatched role".into());
    }
    let roles: &[&str] = match role.as_str() {
        "libraries-docs" if C8_LIBRARIES_DIARY && library_diagnostic => &["libraries"],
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
        let result = if C8_LIBRARIES_DIARY && library_diagnostic && *lane == "libraries" {
            receipt.join("libraries.c8-isolated.json")
        } else {
            receipt.join(format!("{lane}.receipt.json"))
        };
        let mut command = Command::new(path("CI_MAC_WARNING_RUNNER")?);
        command
            .current_dir(&source)
            .arg(if library_diagnostic && *lane == "libraries" {
                "observe-diagnostic-macos-libraries"
            } else {
                "observe-macos-cargo-plan"
            })
            .arg(&original)
            .arg(path("CI_MAC_CHILD_OBSERVER")?)
            .arg(lane)
            .arg(local.join("inventory.json"))
            .arg(&result);
        let copied = receipt.join(format!("{lane}.plan.json"));
        if !library_diagnostic {
            let code = status(&mut command)?;
            if code != 0 {
                return Ok(code);
            }
            fs::copy(original, copied)?;
            continue;
        }
        let lane = MacLibraryLane::ALL
            .into_iter()
            .find(|entry| entry.name() == *lane)
            .ok_or("unmapped diagnostic Mac library lane")?;
        let failure = |step| MacLibraryFailure(lane, step).direct_role_status();
        match command.status() {
            Err(error) => {
                eprintln!("{error}");
                return Ok(failure(MacLibraryLaneStep::ObserverDispatch));
            }
            Ok(terminal) if !terminal.success() => {
                if terminal.code().is_none() {
                    let stopped = exit_code(terminal);
                    return Ok(
                        if MacLibraryFailure::decode_direct_role_status(Some(stopped)).is_some()
                            || MacObserverCheckpoint::direct(Some(stopped)).is_some()
                        {
                            1
                        } else {
                            stopped
                        },
                    );
                }
                if lane == MacLibraryLane::Libraries
                    && let Some(checkpoint) = MacObserverCheckpoint::direct(terminal.code())
                {
                    return Ok(checkpoint.direct_code());
                }
                return Ok(failure(MacLibraryLaneStep::ObserverNonzero));
            }
            Ok(_) => {}
        }
        if let Err(error) = fs::copy(original, copied) {
            eprintln!("{error}");
            return Ok(failure(MacLibraryLaneStep::PlanCopy));
        }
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
    role_command_mode(workflow, work, tmp, sealed, role, jobs, false)
}

fn role_command_mode(
    workflow: &Path,
    work: &Path,
    tmp: &Path,
    sealed: &Path,
    role: &str,
    jobs: &str,
    diagnostics: bool,
) -> Command {
    let mut command = Command::new(workflow);
    command
        .arg(if diagnostics {
            "mac-diagnostic-libraries-docs-role"
        } else {
            "mac-run-role"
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

#[derive(Debug)]
struct RolesFailure {
    context: MacRoleFailure,
    message: String,
}

impl std::fmt::Display for RolesFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RolesFailure {}

fn roles_error(
    diagnostic: bool,
    context: Option<MacRoleFailure>,
    error: Box<dyn std::error::Error>,
) -> Box<dyn std::error::Error> {
    match (diagnostic, context) {
        (true, Some(context)) => Box::new(RolesFailure {
            context,
            message: error.to_string(),
        }),
        _ => error,
    }
}

fn role_dispatch_outcome(
    result: Result<i32>,
    direct_code_known: bool,
) -> std::result::Result<(), (Option<MacRoleStep>, Box<dyn std::error::Error>)> {
    match result {
        Ok(0) => Ok(()),
        Ok(code) => Err((
            direct_code_known.then_some(MacRoleStep::ChildNonzero),
            format!("Mac workflow-owned phase failed: {code}").into(),
        )),
        Err(error) => Err((Some(MacRoleStep::Dispatch), error)),
    }
}

pub(super) fn local_roles() -> Result<i32> {
    local_roles_inner(false)
}

fn owned_library_lane(diagnostic: bool, role: &str, code: Option<i32>) -> Option<MacRoleFailure> {
    (diagnostic && role == MacRole::LibrariesDocs.name())
        .then(|| {
            MacObserverCheckpoint::direct(code)
                .map(MacRoleFailure::LibraryObserver)
                .or_else(|| {
                    MacLibraryFailure::decode_direct_role_status(code)
                        .map(MacRoleFailure::LibraryLane)
                })
        })
        .flatten()
}

fn local_roles_inner(diagnostic: bool) -> Result<i32> {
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
    let setup_error = |error| roles_error(diagnostic, Some(MacRoleFailure::Setup), error);
    let short_root = create_short_root(Path::new("/tmp")).map_err(setup_error)?;
    fs::create_dir(&scratch).map_err(|error| setup_error(error.into()))?;
    let run_role = |role: &&str| {
        let map_role = |step| {
            MacRole::ALL
                .into_iter()
                .find(|entry| entry.name() == *role)
                .map(|role| MacRoleFailure::Role(role, step))
        };
        let run =
            || -> std::result::Result<(), (Option<MacRoleFailure>, Box<dyn std::error::Error>)> {
                let work = scratch.join(role);
                fs::create_dir(&work)
                    .map_err(|error| (map_role(MacRoleStep::Prepare), error.into()))?;
                let tmp = short_root.join(role);
                fs::create_dir(&tmp)
                    .map_err(|error| (map_role(MacRoleStep::Prepare), error.into()))?;
                let terminal = if diagnostic && *role == MacRole::LibrariesDocs.name() {
                    role_command_mode(&workflow, &work, &tmp, &sealed, role, &jobs, true)
                } else {
                    role_command(&workflow, &work, &tmp, &sealed, role, &jobs)
                }
                .status();
                let direct = terminal
                    .as_ref()
                    .ok()
                    .and_then(std::process::ExitStatus::code);
                if let Some(failure) = owned_library_lane(diagnostic, role, direct) {
                    let detail = match failure {
                        MacRoleFailure::LibraryLane(lane) => {
                            format!("{} {}", lane.0.name(), lane.1.name())
                        }
                        MacRoleFailure::LibraryObserver(checkpoint) => {
                            format!("libraries {}", checkpoint.name())
                        }
                        _ => return Err((None, "untyped Mac library-role failure".into())),
                    };
                    return Err((
                        Some(failure),
                        format!("Mac workflow-owned role reported {detail}").into(),
                    ));
                }
                role_dispatch_outcome(
                    terminal.map(exit_code).map_err(Into::into),
                    direct.is_some(),
                )
                .map_err(|(step, error)| (step.and_then(map_role), error))?;
                fs::rename(
                    work.join("mac-role-result"),
                    root.join(format!("mac-role-{role}")),
                )
                .map_err(|error| (map_role(MacRoleStep::Promote), error.into()))?;
                Ok(())
            };
        let started = Instant::now();
        println!("Mac local role {role} started");
        let result = run();
        println!(
            "Mac local role {role} finished: elapsed_ms={} passed={}",
            started.elapsed().as_millis(),
            result.is_ok()
        );
        result
            .err()
            .map(|(failure, error)| (failure, format!("{role}: {error}")))
    };
    let roles = if C8_LIBRARIES_DIARY && diagnostic {
        &LOCAL_ROLES[..1]
    } else {
        &LOCAL_ROLES[..]
    };
    let failed = local_role_batch::run_roles(roles, slots, run_role)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    fs::remove_dir_all(&short_root)
        .map_err(|error| roles_error(diagnostic, Some(MacRoleFailure::Cleanup), error.into()))?;
    if failed.is_empty() {
        Ok(0)
    } else {
        let first = failed[0].0;
        let details = failed
            .into_iter()
            .map(|(_, error)| error)
            .collect::<Vec<_>>();
        Err(roles_error(diagnostic, first, details.join("; ").into()))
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
        let legacy = role_command(
            workflow,
            Path::new("/work/libs"),
            Path::new("/tmp/libs"),
            sealed,
            "libraries-docs",
            "1",
        );
        let diagnostic = role_command_mode(
            workflow,
            Path::new("/work/libs"),
            Path::new("/tmp/libs"),
            sealed,
            "libraries-docs",
            "1",
            true,
        );
        assert!(legacy.get_args().eq(["mac-run-role"]));
        assert!(
            diagnostic
                .get_args()
                .eq(["mac-diagnostic-libraries-docs-role"])
        );
        assert_eq!(legacy.get_program(), diagnostic.get_program());
        assert!(legacy.get_envs().eq(diagnostic.get_envs()));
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
