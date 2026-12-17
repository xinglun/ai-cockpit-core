use super::*;
use cockpit_verification::gate_plan::{RUNTIME_SHADOW_GATE_COMMAND, RUNTIME_SHADOW_GATE_ID};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Creator {
    SourceGovernance,
    RegisteredShadow,
}

impl Creator {
    pub(super) fn unavailable_reason(
        self,
        source_checkout_present: bool,
        owned_shadow_pin_present: bool,
    ) -> Option<&'static str> {
        if self == Self::RegisteredShadow && !owned_shadow_pin_present {
            return Some(
                "registered Runtime shadow policy requires independently approved tool pins",
            );
        }
        if !source_checkout_present {
            return Some("registered source role requires its private same-candidate checkout");
        }
        None
    }
}

pub(super) fn selected(gate: &GateDefinition) -> Option<Creator> {
    if crate::native_governance_integrity::is_registered_gate(&gate.id, &gate.command) {
        Some(Creator::SourceGovernance)
    } else if gate.id == RUNTIME_SHADOW_GATE_ID && gate.command == RUNTIME_SHADOW_GATE_COMMAND {
        Some(Creator::RegisteredShadow)
    } else {
        None
    }
}

fn clean_checkout(
    request: &ParentBinding,
    expected: &SourceBinding,
    deadline: Instant,
) -> Result<ParentBinding> {
    let scope = request
        .source_role_checkout
        .as_ref()
        .context("source-governance and shadow require their private same-candidate checkout")?;
    ensure!(
        scope.is_absolute()
            && scope.canonicalize()? == *scope
            && !scope.starts_with(&request.repo)
            && !request.repo.starts_with(scope),
        "source-role checkout is not independent of the running candidate repository"
    );
    let mut protected = request.clone();
    protected.repo = scope.clone();
    protected.source_role_checkout = None;
    require_clean(&protected, expected, deadline)?;
    Ok(protected)
}

fn require_clean(
    request: &ParentBinding,
    expected: &SourceBinding,
    deadline: Instant,
) -> Result<()> {
    ensure!(
        read_source(request, deadline)? == *expected,
        "source-role checkout differs from the candidate owner"
    );
    let mut git = Command::new("/usr/bin/git");
    git.env_clear()
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .current_dir(&request.repo)
        .args([
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored",
            "--ignore-submodules=none",
        ])
        .stdin(Stdio::null());
    let status = bounded_child(&mut git, "source_role_clean_checkout", deadline)?;
    ensure!(
        status.stdout.is_empty() && status.stderr.is_empty(),
        "source-role checkout is not clean, including ignored files"
    );
    ensure!(
        matches!(fs::symlink_metadata(request.repo.join("cargo-metadata.json")), Err(error)
            if error.kind() == std::io::ErrorKind::NotFound),
        "source-role checkout contains a Cargo metadata substitute"
    );
    Ok(())
}

pub(super) fn observe(
    creator: Creator,
    request: &ParentBinding,
    expected: &SourceBinding,
    gate: &GateDefinition,
    path: &OsString,
    scratch: &Path,
    deadline: Instant,
) -> Result<Value> {
    ensure!(
        selected(gate) == Some(creator),
        "source-role Gate differs from registered command"
    );
    let clean = clean_checkout(request, expected, deadline)?;
    cargo_configuration::audit_invocation_scope(&clean.repo, scratch, &gate.command)?;
    let result = match creator {
        Creator::SourceGovernance => {
            let mut command = Command::new(&clean.cargo);
            command.args([
                "metadata",
                "--no-deps",
                "--locked",
                "--offline",
                "--format-version",
                "1",
            ]);
            isolated_environment(&mut command, &clean, path, scratch);
            let output = bounded_child(&mut command, &gate.id, deadline)?;
            ensure!(
                !output.stdout.is_empty() && output.stderr.is_empty(),
                "source-governance Cargo metadata did not produce a clean complete terminal"
            );
            let lock = crate::read_bounded_regular(&clean.repo, &clean.repo.join(LOCK))?;
            ensure!(
                Digest::sha256_bytes(&lock) == expected.lock,
                "source governance lock changed before observation"
            );
            let (version, packages, findings) =
                crate::native_governance_integrity::observed_source_only_locked_governance(
                    &clean.repo,
                    output.stdout.as_bytes(),
                    &lock,
                )?;
            ensure!(
                packages != 0,
                "source governance observed no workspace packages"
            );
            json!({
                "id":gate.id, "state":"observed", "exitCode":0,
                "role":"source_only_governance", "workspaceVersion":version, "packageCount":packages,
                "stdoutDigest":Digest::sha256_bytes(output.stdout.as_bytes()).as_str(),
                "findingsDigest":findings.as_str(),
            })
        }
        Creator::RegisteredShadow => {
            let pins = request.approved_shadow.as_ref().context(
                "registered Runtime shadow policy lacks independently approved tool pins",
            )?;
            let runtime = std::env::current_exe()?.canonicalize()?;
            role_tools::with_pinned_tools(
                &runtime,
                pins,
                &request.base,
                &request.head,
                &request.tree,
                |tools| {
                    ensure!(
                        !tools.runtime.starts_with(&clean.repo)
                            && !tools.shadow.starts_with(&clean.repo),
                        "registered shadow tools may not reside in the observed candidate checkout"
                    );
                    let [program, checkout] = crate::repository_gate_inventory::shadow_command(
                        &clean.repo,
                        &gate.command,
                        &tools.shadow,
                        &pins.shadow_sha,
                    )?;
                    let mut command = Command::new(program);
                    command.arg(checkout);
                    isolated_environment(&mut command, &clean, path, scratch);
                    let output = bounded_child(&mut command, &gate.id, deadline)?;
                    ensure!(
                        output
                            .stdout
                            .lines()
                            .any(|line| line == "Runtime shadow harness policy passed")
                            && output.stderr.is_empty()
                            && crate::no_warnings::warning_diagnostics(&output.stdout).is_empty(),
                        "registered Runtime shadow policy child has no successful complete terminal"
                    );
                    Ok(json!({
                        "id":gate.id, "state":"observed", "exitCode":0,
                        "role":"registered_runtime_shadow_policy", "runtimeSha256":pins.runtime_sha,
                        "shadowToolSha256":pins.shadow_sha,
                        "stdoutDigest":Digest::sha256_bytes(output.stdout.as_bytes()).as_str(),
                    }))
                },
            )?
        }
    };
    require_clean(&clean, expected, deadline)?;
    Ok(result)
}

#[test]
fn only_exact_source_governance_and_shadow_commands_get_registered_roles() {
    let manifest = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    for (id, expected) in [
        (
            cockpit_verification::gate_plan::SOURCE_GOVERNANCE_GATE_ID,
            Creator::SourceGovernance,
        ),
        (RUNTIME_SHADOW_GATE_ID, Creator::RegisteredShadow),
    ] {
        let gate = manifest.gates.iter().find(|row| row.id == id).unwrap();
        assert_eq!(selected(gate), Some(expected));
        let mut changed = gate.clone();
        changed.command.push("--execute".to_owned());
        assert_eq!(selected(&changed), None);
    }
}

#[test]
fn shadow_without_independent_pin_is_explicitly_not_runnable() {
    assert_eq!(
        Creator::RegisteredShadow.unavailable_reason(true, false),
        Some("registered Runtime shadow policy requires independently approved tool pins"),
    );
    assert!(
        Creator::RegisteredShadow
            .unavailable_reason(false, true)
            .is_some()
    );
    assert_eq!(
        Creator::RegisteredShadow.unavailable_reason(true, true),
        None
    );
    assert_eq!(
        Creator::SourceGovernance.unavailable_reason(true, false),
        None
    );
}
