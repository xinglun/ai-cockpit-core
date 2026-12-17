use super::*;
use crate::native_gate_execution::mixed_governance_paired_gate as paired;
use cockpit_cli::cross_wi_acceptance;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Role {
    Paired(paired::Profile),
    CrossWorkItem,
}

pub(super) fn selected(gate: &GateDefinition) -> Result<Option<Role>> {
    if let Some(profile) = paired::selected(&gate.id, &gate.command)? {
        return Ok(Some(Role::Paired(profile)));
    }
    let same_id = gate.id == cross_wi_acceptance::GATE_ID;
    let same_argv = gate
        .command
        .iter()
        .map(String::as_str)
        .eq(cross_wi_acceptance::COMMAND);
    ensure!(
        same_id == same_argv,
        "cross-work-item Gate registration differs"
    );
    Ok(same_id.then_some(Role::CrossWorkItem))
}

fn digest_runtime(
    runtime: &Path,
    request: &ParentBinding,
    invocation_scratch: &Path,
) -> Result<Digest> {
    ensure!(
        runtime.is_absolute()
            && runtime.canonicalize()? == runtime
            && fs::symlink_metadata(runtime)?.is_file()
            && !runtime.starts_with(&request.repo)
            && !runtime.starts_with(invocation_scratch),
        "coordination evidence requires the owned candidate Runtime outside the test checkout"
    );
    format!(
        "sha256:{}",
        cockpit_release::manifest::sha256_file(runtime)?
    )
    .parse()
    .context("bind the exact candidate Runtime digest")
}

fn scoped_environment(request: &ParentBinding, path: &OsString, scratch: &Path) -> Command {
    let mut command = Command::new(&request.cargo);
    isolated_environment(&mut command, request, path, scratch);
    command
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

#[derive(Debug)]
pub(super) struct UnconfirmedSpecializedCleanup;

impl std::fmt::Display for UnconfirmedSpecializedCleanup {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("specialized diagnostic process cleanup is unconfirmed")
    }
}

impl std::error::Error for UnconfirmedSpecializedCleanup {}

#[derive(Default)]
pub(super) struct PairedTargets {
    owned: Option<tempfile::TempDir>,
}

impl PairedTargets {
    fn checkout(&mut self) -> Result<PathBuf> {
        if self.owned.is_none() {
            let owner = tempfile::Builder::new()
                .prefix("cockpit-common-paired-build-")
                .tempdir_in("/tmp")?;
            fs::create_dir(owner.path().join("target"))?;
            self.owned = Some(owner);
        }
        Ok(self
            .owned
            .as_ref()
            .context("paired target owner is missing")?
            .path()
            .canonicalize()?)
    }

    fn retain(&mut self) {
        if let Some(owner) = self.owned.take() {
            let _retained_uncertain_target = owner.keep();
        }
    }
}

fn observe_pair(
    request: &ParentBinding,
    gate: &GateDefinition,
    path: &OsString,
    scratch: &Path,
    deadline: Instant,
    profile: paired::Profile,
) -> Result<Value> {
    let target = scratch
        .parent()
        .context("paired capture has no owner directory")?
        .join("target");
    let mut shell = scoped_environment(request, path, scratch);
    shell.env("CARGO_TARGET_DIR", &target);
    let environment = shell
        .get_envs()
        .map(|(key, value)| {
            Ok((
                key.to_owned(),
                value
                    .context("specialized environment unexpectedly clears a named variable")?
                    .to_owned(),
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let result = paired::run_isolated_until(
        profile,
        &request.repo,
        scratch,
        super::super::VERIFICATION_NODE_TIMEOUT,
        deadline,
        &request.cargo,
        paired::IsolatedPaired {
            target: &target,
            environment,
        },
    );
    let receipt = match result {
        Ok(receipt) => receipt,
        Err(error)
            if error
                .downcast_ref::<paired::PhaseStop>()
                .is_some_and(|stop| stop.cleanup_uncertain) =>
        {
            return Err(error.context(UnconfirmedSpecializedCleanup));
        }
        Err(error) => return Err(error),
    };
    let (stdout, stderr) = paired::checked_output(&receipt, scratch, profile.id())?;
    crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, &stdout)?;
    Ok(json!({
        "id":gate.id,"state":"observed","exitCode":0,
        "role":"registered_paired_native_terminal",
        "stdoutDigest":Digest::sha256_bytes(stdout.as_bytes()).as_str(),
        "stderrDigest":Digest::sha256_bytes(stderr.as_bytes()).as_str(),
    }))
}

fn observe_cross_work_item(
    request: &ParentBinding,
    gate: &GateDefinition,
    path: &OsString,
    scratch: &Path,
    deadline: Instant,
) -> Result<Value> {
    let runtime = std::env::current_exe()?.canonicalize()?;
    let digest = digest_runtime(&runtime, request, scratch)?;
    let bound = cross_wi_acceptance::bind_registered_runtime(&gate.command, &runtime)?;
    let mut command = scoped_environment(request, path, scratch);
    command.args(&bound[1..]);
    configure_registered_test_environment(&mut command, gate)?;
    let limit = NonZeroUsize::new(usize::try_from(
        cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES,
    )?)
    .context("specialized capture quota is empty")?;
    let capture = session::capture_bounded_until(
        &mut command,
        Some(super::super::VERIFICATION_NODE_TIMEOUT),
        deadline,
        limit,
    )
    .context(UnconfirmedSpecializedCleanup)?;
    let observed = observe_registered_child_terminal(&gate.id, Ok(capture), Some(deadline))?;
    ensure!(
        observed.exit_code == Some(0)
            && !observed.timed_out
            && !observed.interrupted
            && !observed.cleanup_uncertain
            && crate::repository_gate_report::diagnostic::bounded_acceptance_evidence(
                &observed.stdout
            )
            && crate::no_warnings::warning_diagnostics(&observed.stdout).is_empty()
            && crate::no_warnings::warning_diagnostics(&observed.stderr).is_empty(),
        "cross-work-item diagnostic lacks a bounded successful typed terminal"
    );
    cross_wi_acceptance::parse_runtime_evidence(&observed.stdout, &digest)?;
    ensure!(
        digest_runtime(&runtime, request, scratch)? == digest,
        "candidate Runtime changed during cross-work-item observation"
    );
    Ok(json!({
        "id":gate.id,"state":"observed","exitCode":0,
        "role":"registered_cross_work_item_terminal","runtimeDigest":digest.as_str(),
        "stdoutDigest":Digest::sha256_bytes(observed.stdout.as_bytes()).as_str(),
        "stderrDigest":Digest::sha256_bytes(observed.stderr.as_bytes()).as_str(),
    }))
}

pub(super) fn observe(
    role: Role,
    request: &ParentBinding,
    expected: &SourceBinding,
    gate: &GateDefinition,
    path: &OsString,
    deadline: Instant,
    targets: &mut PairedTargets,
) -> Result<Value> {
    ensure!(
        gate.native_evidence.is_empty()
            && selected(gate)? == Some(role)
            && read_source(request, deadline)? == *expected
            && executable_paths(request)? == *path,
        "specialized source Gate differs from its candidate owner and enrollment"
    );
    let base = match role {
        Role::Paired(_) => targets.checkout()?,
        Role::CrossWorkItem => PathBuf::from("/tmp"),
    };
    let scratch = tempfile::Builder::new()
        .prefix("cockpit-common-special-")
        .tempdir_in(base)?;
    let root = scratch.path().canonicalize()?;
    ensure!(
        !root.starts_with(&request.repo) && !request.repo.starts_with(&root),
        "specialized scratch aliases the candidate"
    );
    cargo_configuration::audit_invocation_scope(&request.repo, &root, &gate.command)?;
    let result = match role {
        Role::Paired(profile) => observe_pair(request, gate, path, &root, deadline, profile),
        Role::CrossWorkItem => observe_cross_work_item(request, gate, path, &root, deadline),
    };
    if result.as_ref().err().is_some_and(|error| {
        error
            .downcast_ref::<UnconfirmedSpecializedCleanup>()
            .is_some()
    }) {
        let _retained_uncertain_process_scratch = scratch.keep();
        if matches!(role, Role::Paired(_)) {
            targets.retain();
        }
        return result;
    }
    let value = result?;
    cargo_configuration::audit_invocation_scope(&request.repo, &root, &gate.command)?;
    ensure!(
        read_source(request, deadline)? == *expected && executable_paths(request)? == *path,
        "specialized observation rebound a different candidate or Cargo"
    );
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specialized_source_enrollment_refuses_renamed_rows_changed_argv_and_generic_commands() {
        let manifest = crate::repository_gate_inventory::parse_manifest(
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        )
        .unwrap();
        let mut observed = BTreeSet::new();
        for gate in &manifest.gates {
            if selected(gate).unwrap().is_none() {
                continue;
            }
            assert!(gate.native_evidence.is_empty());
            assert!(observed.insert(gate.id.as_str()));
            let mut changed = gate.clone();
            changed.command.push("--unexpected".into());
            assert!(selected(&changed).is_err());
            changed = gate.clone();
            changed.id.push_str("_alias");
            assert!(selected(&changed).is_err());
        }
        assert_eq!(
            observed,
            BTreeSet::from([
                paired::Profile::ArchiveOutput.id(),
                paired::Profile::Mixed.id(),
                cross_wi_acceptance::GATE_ID,
            ])
        );
    }
}
