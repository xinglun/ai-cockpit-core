use super::*;
use crate::local_repository_gates::impact_handoff_rule::may_report_verified_candidate_evidence;

use cockpit_verification::gate_plan::{
    CandidatePreflightKind, GateDefinition, GateManifest, REGISTERED_REPOSITORY_GATE_MANIFEST,
    load_manifest,
};
use cockpit_verification::incremental_impact::{ChangeKind, ChangedPath};

mod behavior_evidence;
mod diagnostic;
mod native_evidence;
mod obligation_transition;
mod plan_only;

use crate::local_repository_gates::impact_handoff_rule::exact_native_eq;
use std::collections::BTreeSet;

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

#[derive(PartialEq, Eq)]
struct Source {
    base: String,
    head: String,
    changes: Vec<ChangedPath>,
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut command = cockpit_git::observation_command();
    command
        .arg("-C")
        .arg(root)
        .arg("--no-replace-objects")
        .args(args);
    let output = cockpit_git::observation_output(command)?;
    ensure!(
        output.success,
        "candidate Git identity or impact is unavailable"
    );
    Ok(output.stdout)
}

fn source(root: &Path, base: &str, head: &str) -> Result<Source> {
    for id in [base, head] {
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "candidate base and HEAD must be full commit object IDs"
        );
    }
    cockpit_git::with_observation_deadline(
        std::time::Instant::now() + std::time::Duration::from_secs(30),
        || {
            let actual = String::from_utf8(git(root, &["rev-parse", "HEAD"])?)?;
            ensure!(actual.trim() == head, "candidate HEAD changed");
            git(root, &["merge-base", "--is-ancestor", base, head])?;
            ensure!(
                git(
                    root,
                    &["status", "--porcelain=v1", "-z", "--untracked-files=all"]
                )?
                .is_empty(),
                "candidate pre-CI requires a clean committed checkout"
            );
            for path in cockpit_core::core_source_file_budget::IDENTITY_PATHS {
                let entry = format!("{head}:{path}");
                ensure!(
                    git(root, &["cat-file", "-t", &entry])? == b"blob\n",
                    "candidate source checks apply only to AI Cockpit Core"
                );
            }
            let changes = git(
                root,
                &[
                    "diff",
                    "--name-status",
                    "-z",
                    "--no-renames",
                    base,
                    head,
                    "--",
                ],
            )?;
            Ok(Source {
                base: base.into(),
                head: head.into(),
                changes: parse_changes(&changes)?,
            })
        },
    )
}

fn parse_changes(bytes: &[u8]) -> Result<Vec<ChangedPath>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut fields = bytes
        .strip_suffix(b"\0")
        .context("unterminated candidate Git change list")?
        .split(|byte| *byte == 0);
    let mut changes = Vec::new();
    while let Some(status) = fields.next() {
        let path = fields.next().context("missing candidate Git change path")?;
        ensure!(!path.is_empty(), "empty candidate Git change path");
        let kind = match status {
            b"A" => ChangeKind::Added,
            b"M" => ChangeKind::Modified,
            b"D" => ChangeKind::Deleted,
            b"T" => ChangeKind::Unknown,
            _ => bail!("unexpected candidate Git change type"),
        };
        changes.push(ChangedPath {
            path: std::str::from_utf8(path)?.into(),
            kind,
        });
    }
    Ok(changes)
}

fn registered<'a>(manifest: &'a GateManifest, id: &str) -> Result<&'a GateDefinition> {
    manifest
        .gates
        .iter()
        .find(|gate| gate.id == id)
        .with_context(|| format!("required Core candidate gate {id} is missing"))
}

fn selected<'a>(
    canonical: &'a GateManifest,
    candidate: &GateManifest,
    paths: &[String],
) -> Result<Vec<&'a GateDefinition>> {
    let mut gates = Vec::new();
    for gate in canonical
        .gates
        .iter()
        .filter(|gate| gate.candidate_preflight.is_some())
    {
        ensure!(
            registered(candidate, &gate.id)? == gate,
            "candidate gate {} differs from its trusted registration",
            gate.id
        );
        if paths
            .iter()
            .any(|path| path == MANIFEST || gate.matches_impact_input(path))
        {
            gates.push(gate);
        }
    }
    gates.sort_by_key(|gate| gate.candidate_preflight);
    Ok(gates)
}

fn execute<T>(
    checks: impl IntoIterator<Item = T>,
    mut run: impl FnMut(T) -> Result<()>,
) -> Result<()> {
    for check in checks {
        run(check)?;
    }
    Ok(())
}

struct CargoIdentity {
    path: PathBuf,
    digest: String,
    compiler: PathBuf,
    compiler_digest: String,
}

impl CargoIdentity {
    fn from_host_toolchain(path: &Path, repo: &Path) -> Result<Self> {
        ensure!(
            path.is_absolute(),
            "candidate Cargo executable must be absolute"
        );
        let path = path.canonicalize().context("resolve selected host Cargo")?;
        ensure!(path.is_file(), "candidate Cargo executable is unavailable");
        let digest = cockpit_release::manifest::sha256_file(&path)?;
        let pin: toml::Value =
            toml::from_str(&fs::read_to_string(repo.join("rust-toolchain.toml"))?)?;
        let expected = pin
            .get("toolchain")
            .and_then(|toolchain| toolchain.get("channel"))
            .and_then(toml::Value::as_str)
            .context("candidate has no pinned Rust toolchain channel")?;
        let compiler =
            crate::native_gate_execution::registered_test_environment::sibling_compiler(&path);
        let compiler_digest = cockpit_release::manifest::sha256_file(&compiler)?;
        for (name, executable) in [("cargo", &path), ("rustc", &compiler)] {
            let mut command = Command::new(executable);
            command.current_dir(repo).arg("--version");
            let output = cockpit_git::with_observation_deadline(
                std::time::Instant::now() + std::time::Duration::from_secs(15),
                || cockpit_git::observation_output(command),
            )?;
            let version = std::str::from_utf8(&output.stdout)?;
            let mut fields = version.split_ascii_whitespace();
            ensure!(
                output.success && fields.next() == Some(name) && fields.next() == Some(expected),
                "candidate {name} version does not match rust-toolchain.toml"
            );
        }
        let identity = Self {
            path,
            digest,
            compiler,
            compiler_digest,
        };
        identity.require_current()?;
        Ok(identity)
    }

    fn require_current(&self) -> Result<()> {
        ensure!(
            cockpit_release::manifest::sha256_file(&self.path)? == self.digest,
            "candidate Cargo executable changed"
        );
        ensure!(
            cockpit_release::manifest::sha256_file(&self.compiler)? == self.compiler_digest,
            "candidate Rust compiler executable changed"
        );
        Ok(())
    }
}

fn candidate_report(
    selection: native_evidence::BoundDiscovery<'_, '_>,
    behavior: behavior_evidence::Report<'_>,
) -> Result<String> {
    #[derive(serde::Serialize)]
    struct Report<'a, 'b> {
        #[serde(flatten)]
        selection: native_evidence::BoundDiscovery<'a, 'b>,
        #[serde(flatten)]
        behavior: behavior_evidence::Report<'a>,
    }
    Ok(serde_json::to_string(&Report {
        selection,
        behavior,
    })?)
}

fn candidate_command_arguments(
    id: &str,
    mut arguments: Vec<OsString>,
    behavior: bool,
    base: &str,
) -> Result<Vec<OsString>> {
    use cockpit_verification::{gate_plan::REPOSITORY_PRECHECK_COMMAND, retirement_policy};
    if behavior {
        return Ok(arguments);
    }
    if id == retirement_policy::GATE_ID {
        let logical = std::iter::once(std::ffi::OsStr::new("cargo"))
            .chain(arguments.iter().map(OsString::as_os_str));
        let pair =
            crate::native_gate_execution::retirement_base(logical, base).with_context(|| {
                format!("candidate command {id} differs from its registered authority")
            })?;
        arguments.extend(pair.map(OsString::from));
    } else if id == "ci_repository_prechecks" {
        ensure!(
            arguments
                .iter()
                .map(OsString::as_os_str)
                .eq(REPOSITORY_PRECHECK_COMMAND[1..]
                    .iter()
                    .map(std::ffi::OsStr::new)),
            "candidate command {id} differs from its registered authority"
        );
    }
    Ok(arguments)
}

#[derive(Clone, Copy)]
enum CandidateCheckKind {
    Command,
    SharedBehavior,
    LocalRegression,
}

fn run_candidate_check(
    root: &Path,
    before: &Source,
    cargo: Option<&CargoIdentity>,
    id: &str,
    args: Vec<OsString>,
    kind: CandidateCheckKind,
    diagnostic_mode: bool,
) -> Result<()> {
    ensure!(
        source(root, &before.base, &before.head)? == *before,
        "candidate impact changed before execution of {id}"
    );
    let governance = matches!(kind, CandidateCheckKind::Command)
        && id == cockpit_verification::gate_plan::SOURCE_GOVERNANCE_GATE_ID;
    let cargo = if governance {
        None
    } else {
        let cargo = cargo.context("required candidate check has no bound Cargo executable")?;
        cargo.require_current()?;
        Some(cargo)
    };
    let (executable, args) = match cargo {
        Some(cargo) => (
            cargo.path.as_os_str().to_owned(),
            candidate_command_arguments(
                id,
                args,
                !matches!(kind, CandidateCheckKind::Command),
                &before.base,
            )?,
        ),
        None => {
            let scope = crate::native_governance_integrity::local_scope(root)?;
            let args = crate::native_governance_integrity::registered_arguments(scope)
                .into_iter()
                .map(OsString::from)
                .collect();
            (std::env::current_exe()?.into_os_string(), args)
        }
    };
    use crate::repository_gate_inventory::preflight;
    let runner = match kind {
        CandidateCheckKind::SharedBehavior => {
            preflight::run_shared_cargo_test_check_with_executable
        }
        CandidateCheckKind::LocalRegression => preflight::run_cargo_test_check_with_executable,
        CandidateCheckKind::Command => preflight::run_check,
    };
    let (code, diagnostic) = runner(
        id,
        root,
        &executable,
        args,
        cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS,
    )?;
    if let Some(cargo) = cargo {
        cargo.require_current()?;
    }
    ensure!(
        code == 0,
        "required candidate check {id} did not pass: {diagnostic}"
    );
    if diagnostic_mode {
        println!("candidate diagnostic executed successfully: {id}");
    } else {
        println!("candidate gate passed: {id}");
    }
    Ok(())
}

const PLAN_FORMAL_DECISION: crate::repository_gate_inventory::FormalDecisionCoverage =
    crate::repository_gate_inventory::FormalDecisionCoverage {
        gates: &[
            (
                "candidate_behavior_evidence",
                "candidate_evidence_precheck::committed_source_policy_runs_before_candidate_selection_and_cargo",
            ),
            (
                "candidate_preflight_registration_growth",
                "repository_precheck::candidate_effects::tests::candidate_completion_distinguishes_local_from_pending_native_evidence",
            ),
            (
                "formal_root_route_custody",
                "proof_impact_regressions::proof_route_custody_tests::exact_formal_roots_preserve_quality_release_and_off_host_boundaries",
            ),
        ],
        family: "parallelCandidateImpactReport",
        root: "crates/cockpit-cli/tests/formal/parallel_candidate_impact_report.rs",
        source: "crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs",
        negative: "negativeDescriptiveCandidatePreflightHandoff",
        cfg: "cockpit_verus_short_candidate_preflight_negative",
        negative_spec: ("intake_ci_proofs", "SHORT_CANDIDATE_PREFLIGHT"),
        assertion: "assert(ready)",
        positive_fn: "parallel_candidate_impact_report::candidate_preflight_requires_full_execution_and_exact_complete_evidence",
        negative_fn: "parallel_candidate_impact_report::a_descriptive_plan_cannot_authorize_even_with_no_pending_checks",
    };

const HOSTED_PLAN_SCOPE_FORMAL_DECISION: crate::repository_gate_inventory::FormalDecisionCoverage =
    crate::repository_gate_inventory::FormalDecisionCoverage {
        gates: &[(
            "cli_legacy_preflight_native_linux_pre_push",
            "registered_hosted_runner_validates_manifest_and_preserves_diagnostics",
        )],
        negative: "negativeUnboundHostedCandidatePlan",
        cfg: "cockpit_verus_hosted_candidate_plan_scope_negative",
        negative_spec: ("intake_ci_proofs", "HOSTED_CANDIDATE_PLAN_SCOPE"),
        assertion: "assert(required)",
        positive_fn: "parallel_candidate_impact_report::hosted_candidate_plan_requires_a_bound_route",
        negative_fn: "parallel_candidate_impact_report::unrelated_nested_checkout_cannot_require_provider_candidate_plan",
        ..PLAN_FORMAL_DECISION
    };

#[cfg(target_os = "linux")]
pub(crate) fn validate_static_plan_root(root: &Path) -> Result<()> {
    let trusted = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)?;
    let candidate = load_manifest(&fs::read(root.join(MANIFEST))?)?;
    validate_plan_requirements(root, &trusted, &candidate)
}

const SHARED_BEHAVIOR_WARNING_DECISION: crate::repository_gate_inventory::FormalDecisionCoverage =
    crate::repository_gate_inventory::FormalDecisionCoverage {
        gates: &[(
            "candidate_preflight_registration_growth",
            "repository_gate_inventory::preflight::warning_parity_tests::shared_behavior_rejects_warning_output_after_successful_cargo_tests",
        )],
        negative: "negativeSharedBehaviorWarningCapture",
        cfg: "cockpit_verus_shared_behavior_warning_negative",
        negative_spec: ("intake_ci_proofs", "SHARED_BEHAVIOR_WARNING_CAPTURE"),
        assertion: "assert(missing || stdout_warning || stderr_warning)",
        positive_fn: "parallel_candidate_impact_report::shared_behavior_needs_complete_clean_capture",
        negative_fn: "parallel_candidate_impact_report::dirty_or_incomplete_capture_cannot_pass_shared_behavior",
        ..PLAN_FORMAL_DECISION
    };

fn validate_plan_requirements(
    root: &Path,
    trusted: &GateManifest,
    candidate: &GateManifest,
) -> Result<()> {
    crate::repository_gate_inventory::validate_formal_decision_coverage(
        root,
        candidate,
        &PLAN_FORMAL_DECISION,
    )?;
    crate::repository_gate_inventory::validate_formal_decision_coverage(
        root,
        candidate,
        &HOSTED_PLAN_SCOPE_FORMAL_DECISION,
    )?;
    crate::repository_gate_inventory::validate_formal_decision_coverage(
        root,
        candidate,
        &SHARED_BEHAVIOR_WARNING_DECISION,
    )?;
    ensure!(
        candidate == trusted,
        "candidate evidence inventory differs from its trusted registration"
    );
    cockpit_verification::workflow_structure::validate_workflow_execution_inventory(root, trusted)
        .map_err(anyhow::Error::msg)
}

pub(crate) fn hosted_candidate_static_plan(repo: &Path, base: &str, head: &str) -> Result<i32> {
    verify(repo, base, head, Path::new(""), None, Some(false), || {
        unreachable!("plan-only cannot run repository prechecks")
    })
}

pub(super) fn verify(
    repository: &Path,
    base: &str,
    head: &str,
    cargo_path: &Path,
    diagnose_from: Option<&str>,
    probe_plan: Option<bool>,
    run_prechecks: impl FnOnce() -> i32,
) -> Result<i32> {
    ensure!(
        diagnose_from.is_none() || std::env::var_os("GITHUB_ACTIONS").is_none(),
        "candidate diagnostic continuation is local only"
    );
    let root = source_precheck_root(repository)?;
    let before = source(&root, base, head)?;
    if probe_plan.is_none()
        && let Some(code) = super::candidate_warning_policy::reenter_if_needed(
            &root,
            base,
            head,
            cargo_path,
            diagnose_from,
        )?
    {
        return Ok(code);
    }

    let committed_policy_observation = if probe_plan.is_none() {
        crate::first_party_script_policy::enforce_committed_source_policy(
            &root,
            &before.base,
            &before.head,
        )
        .context("committed first-party source policy rejected or unavailable")?;
        println!(
            "candidate committed source policy passed: {}..{}",
            before.base, before.head
        );
        Some((&before.base, &before.head))
    } else {
        None
    };
    let expected = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)?;
    let candidate = load_manifest(&fs::read(root.join(MANIFEST))?)?;
    if probe_plan.is_some() && candidate != expected {
        validate_plan_requirements(&root, &expected, &candidate)?;
    }
    let changed_paths = before
        .changes
        .iter()
        .map(|change| change.path.clone())
        .collect::<Vec<_>>();
    let gates = selected(&expected, &candidate, &changed_paths)?;
    ensure!(
        candidate == expected,
        "candidate evidence inventory differs from its trusted registration"
    );
    let mut transition = obligation_transition::Transition::discover(
        &root,
        base,
        head,
        &candidate,
        &before.changes,
    )?;
    let gaps = native_evidence::discover(&expected, &before.changes, before.base == before.head);
    let behavior = behavior_evidence::Plan::discover(&expected, &gates, &changed_paths, MANIFEST);
    let mut verified_behavior = BTreeSet::new();
    let mut verified_gates = BTreeSet::new();
    let required_command_gate_ids = gates
        .iter()
        .filter(|gate| gate.candidate_preflight == Some(CandidatePreflightKind::Command))
        .map(|gate| gate.id.as_str())
        .collect::<BTreeSet<_>>();
    let initial = candidate_report(gaps.bind(base, head), behavior.report(&verified_behavior))?;
    if probe_plan.is_none() && diagnose_from.is_some() {
        println!("candidate diagnostic selected checks (not evidence): {initial}");
    } else if probe_plan.is_none() {
        println!("candidate pre-CI selected evidence: {initial}");
        if !gaps.required.is_empty() {
            println!("candidate pre-CI native evidence: {initial}");
        }
    }
    ensure!(
        behavior.unmapped().is_empty(),
        "candidate behavior evidence pending: map the affected inputs to a trusted executable regression: {}",
        behavior.unmapped().join(", ")
    );
    if probe_plan.is_some() {
        validate_plan_requirements(&root, &expected, &candidate)?;
    } else {
        cockpit_verification::workflow_structure::validate_workflow_execution_inventory(
            &root, &expected,
        )
        .map_err(anyhow::Error::msg)?;
    }
    let command_gates = gates
        .iter()
        .copied()
        .filter(|gate| gate.candidate_preflight == Some(CandidatePreflightKind::Command));
    let checks = command_gates
        .map(|gate| {
            (
                gate.id.as_str(),
                gate.command[1..]
                    .iter()
                    .map(OsString::from)
                    .collect::<Vec<_>>(),
                false,
            )
        })
        .chain(
            behavior
                .commands()
                .map(|(id, args)| (id, args.into_iter().map(OsString::from).collect(), true)),
        )
        .collect::<Vec<_>>();
    transition.require_assigned(
        checks
            .iter()
            .filter(|(_, _, is_behavior)| !is_behavior)
            .map(|(id, _, _)| {
                cockpit_verification::incremental_impact::ObligationId::Gate((*id).into())
            })
            .chain(behavior.assigned_obligations()),
    )?;
    transition.require_selected(behavior.commands().map(|(id, _)| id))?;
    if let Some(probe) = probe_plan {
        ensure!(
            !probe || !checks.is_empty() || behavior.awaiting_native_host(),
            "candidate plan selected no executable checks or declared native obligations"
        );
        let inventory = plan_only::inspect(&root, cargo_path, &checks, probe && !gaps.is_full())?;
        let source_after = source(&root, base, head)?;
        ensure!(
            source_after == before,
            "candidate impact changed during plan-only preflight"
        );
        let mut report: serde_json::Value = serde_json::from_str(&initial)?;
        report["authorizesHandoff"] = serde_json::json!(may_report_verified_candidate_evidence!(
            compare: exact_native_eq,
            plan: probe_plan, diagnostic: diagnose_from,
            source: source_after => before,
            policy: committed_policy_observation => (&before.base, &before.head),
            behavior: behavior.ready(&verified_behavior), commands: &required_command_gate_ids => &verified_gates,
            subset: |required: &BTreeSet<&str>, verified: &BTreeSet<&str>| required.is_subset(verified),
            awaiting_native: behavior.awaiting_native_host(), native_gaps: gaps.required.len(),
        ));
        report["twoTreeObligationDelta"] = transition.planned();
        report["selectorInventory"] = serde_json::to_value(inventory)?;
        println!("candidate pre-CI plan (not evidence): {report}");
        return Ok(0);
    }
    let start = diagnostic::start_index(diagnose_from, checks.iter().map(|(id, _, _)| *id))?;
    for (id, _, _) in &checks[..start] {
        println!("candidate diagnostic pending (not executed): {id}");
    }
    let requires_cargo = checks[start..].iter().any(|(id, _, behavior)| {
        *behavior || *id != cockpit_verification::gate_plan::SOURCE_GOVERNANCE_GATE_ID
    });
    let cargo = requires_cargo
        .then(|| CargoIdentity::from_host_toolchain(cargo_path, &root))
        .transpose()?;
    let execution = execute(checks.into_iter().skip(start), |(id, args, is_behavior)| {
        run_candidate_check(
            &root,
            &before,
            cargo.as_ref(),
            id,
            args.clone(),
            if !is_behavior {
                CandidateCheckKind::Command
            } else if behavior.is_shared_gate(id) {
                CandidateCheckKind::SharedBehavior
            } else {
                CandidateCheckKind::LocalRegression
            },
            diagnose_from.is_some(),
        )?;
        if is_behavior {
            behavior.reconcile_execution(&mut verified_behavior, id, &args)?;
            transition.record_success(head, id);
        } else {
            verified_gates.insert(id);
        }
        Ok(())
    });
    if let Err(error) = execution {
        let completed = verified_gates
            .iter()
            .copied()
            .chain(verified_behavior.iter().map(String::as_str))
            .collect::<Vec<_>>();
        let report = candidate_report(
            gaps.bind_local(base, head, &completed),
            behavior.report(&verified_behavior),
        )?;
        println!("candidate pre-CI interrupted evidence (not handoff): {report}");
        return Err(error);
    }
    if !crate::local_repository_gates::impact_handoff_rule::permits_authoritative_completion!(
        diagnose_from,
        start
    ) {
        ensure!(
            source(&root, base, head)? == before,
            "candidate impact changed during diagnostic pre-CI"
        );
        println!("candidate diagnostic suffix completed; full preflight pending; not push-ready");
        return Ok(2);
    }
    transition.require_complete(&candidate, head)?;
    let code = run_prechecks();
    if code != 0 {
        return Ok(code);
    }
    let source_after = source(&root, base, head)?;
    ensure!(
        source_after == before,
        "candidate impact changed during pre-CI"
    );
    let locally_verified = gates
        .iter()
        .map(|gate| gate.id.as_str())
        .filter(|id| verified_gates.contains(id) || verified_behavior.contains(*id))
        .collect::<Vec<_>>();
    let required_pending = !may_report_verified_candidate_evidence!(
            compare: exact_native_eq,
        plan: probe_plan, diagnostic: diagnose_from,
        source: source_after => before,
        policy: committed_policy_observation => (&before.base, &before.head),
        behavior: behavior.ready(&verified_behavior), commands: &required_command_gate_ids => &verified_gates,
            subset: |required: &BTreeSet<&str>, verified: &BTreeSet<&str>| required.is_subset(verified),
        awaiting_native: behavior.awaiting_native_host(), native_gaps: gaps.required.len(),
    );
    println!(
        "{} {}",
        completion_evidence_heading(required_pending),
        candidate_report(
            gaps.bind_local(base, head, &locally_verified),
            behavior.report(&verified_behavior)
        )?
    );
    ensure!(
        behavior.ready(&verified_behavior),
        "candidate behavior evidence is pending; do not hand off an incomplete local preflight"
    );
    if required_pending {
        println!(
            "candidate pre-CI local execution complete: {base}..{head}; required native evidence is pending"
        );
    } else {
        println!(
            "candidate pre-CI local checks passed: {base}..{head}; other impact-selected, hosted native and Release checks remain separate"
        );
    }
    Ok(0)
}

fn completion_evidence_heading(required_pending: bool) -> &'static str {
    if required_pending {
        "candidate pre-CI local evidence (required evidence pending):"
    } else {
        "candidate pre-CI verified evidence:"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::WORKSPACE_CLIPPY_ID;
    #[test]
    fn candidate_completion_distinguishes_local_from_pending_native_evidence() {
        for (full, exact, policy, executed, native, ready) in [
            (false, true, true, true, true, false),
            (true, false, true, true, true, false),
            (true, true, false, true, true, false),
            (true, true, true, false, true, false),
            (true, true, true, true, false, false),
            (true, true, true, true, true, true),
        ] {
            assert_eq!(
                may_report_verified_candidate_evidence!(
                compare: exact_native_eq,
                        plan: if full { None::<u8> } else { Some(1) }, diagnostic: None::<u8>,
                        source: if exact { 1 } else { 2 } => 1,
                        policy: if policy { Some((1, 2)) } else { None } => (1, 2),
                        behavior: executed, commands: &[1u8][..] => &[1u8][..],
                        subset: |required: &[u8], verified: &[u8]| required.iter().all(|id| verified.contains(id)),
                        awaiting_native: !native, native_gaps: 0,
                    ),
                ready
            );
        }
        assert!(!may_report_verified_candidate_evidence!(
            compare: exact_native_eq,
            plan: None::<u8>, diagnostic: Some(1),
            source: 1 => 1, policy: Some((1, 2)) => (1, 2),
            behavior: true, commands: &[1u8][..] => &[1u8][..],
                    subset: |required: &[u8], verified: &[u8]| required.iter().all(|id| verified.contains(id)), awaiting_native: false, native_gaps: 0,
        ));
        assert!(!may_report_verified_candidate_evidence!(
            compare: exact_native_eq,
            plan: None::<u8>, diagnostic: None::<u8>,
            source: 1 => 1, policy: Some((1, 3)) => (1, 2),
            behavior: true, commands: &[1u8][..] => &[1u8][..],
                    subset: |required: &[u8], verified: &[u8]| required.iter().all(|id| verified.contains(id)), awaiting_native: false, native_gaps: 0,
        ));
        assert!(!may_report_verified_candidate_evidence!(
            compare: exact_native_eq,
            plan: None::<u8>, diagnostic: None::<u8>,
            source: 1 => 1, policy: Some((1, 2)) => (1, 2),
            behavior: true, commands: &[1u8][..] => &[][..],
                    subset: |required: &[u8], verified: &[u8]| required.iter().all(|id| verified.contains(id)), awaiting_native: false, native_gaps: 0,
        ));
        assert!(!may_report_verified_candidate_evidence!(
            compare: exact_native_eq,
            plan: None::<u8>, diagnostic: None::<u8>,
            source: 1 => 1, policy: Some((1, 2)) => (1, 2),
            behavior: true, commands: &[1u8][..] => &[1u8][..],
                    subset: |required: &[u8], verified: &[u8]| required.iter().all(|id| verified.contains(id)), awaiting_native: false, native_gaps: 1,
        ));
        assert_eq!(
            completion_evidence_heading(true),
            "candidate pre-CI local evidence (required evidence pending):"
        );
        assert_eq!(
            completion_evidence_heading(false),
            "candidate pre-CI verified evidence:"
        );
    }

    const DEPENDENCY_DIRECTION: &str = "ci_dependency_direction";
    const CLI_REGISTRY: &str = "ci_hci_cli_workflow_shape";
    const WORKFLOW_ACCEPTANCE_WIRING: &str = "ci_workflow_acceptance_wiring_fixtures";

    #[test]
    fn affected_native_effects_declare_what_their_evidence_must_demonstrate() {
        let manifest: serde_json::Value =
            serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gates = manifest["gates"].as_array().unwrap();
        for (id, platform, missing) in [
            (
                "ci_hci_batch_authority_inheritance",
                "windows",
                "real Git publication, filesystem custody and read-back",
            ),
            (
                "ci_hci_composition_scope_handoff",
                "linux",
                "independent work proceeds after owner interruption",
            ),
        ] {
            let definition = gates.iter().find(|gate| gate["id"] == id).unwrap();
            let declared = definition["nativeEvidence"].as_array();
            assert!(
                declared.is_some_and(|evidence| evidence.iter().any(|item| {
                    item["platform"] == platform
                        && item["reason"]
                            .as_str()
                            .is_some_and(|reason| !reason.is_empty())
                })),
                "{id} cannot distinguish {platform} native evidence for {missing} from host compilation"
            );
        }
    }

    #[test]
    fn candidate_prechecks_bind_clean_exact_head_and_ancestral_base() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let g = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        g(&["init", "-q"]);
        g(&["config", "user.name", "Fixture"]);
        g(&["config", "user.email", "fixture@example.invalid"]);
        for path in cockpit_core::core_source_file_budget::IDENTITY_PATHS {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"fixture").unwrap();
        }
        g(&["add", "."]);
        g(&["-c", "commit.gpgsign=false", "commit", "-qm", "base"]);
        let base = g(&["rev-parse", "HEAD"]);
        fs::write(root.join("README.md"), b"fixture documentation").unwrap();
        g(&["add", "."]);
        g(&["-c", "commit.gpgsign=false", "commit", "-qm", "candidate"]);
        let head = g(&["rev-parse", "HEAD"]);
        assert_eq!(
            source(&root, &base, &head).unwrap().changes,
            [ChangedPath {
                path: "README.md".into(),
                kind: ChangeKind::Added
            }]
        );
        assert!(source(&root, &head, &base).is_err());
        assert!(source(&root, &"f".repeat(40), &head).is_err());
        fs::write(root.join("untracked"), b"fixture uncommitted bytes").unwrap();
        assert!(source(&root, &base, &head).is_err());
    }

    #[test]
    fn bound_candidate_prechecks_require_real_clippy_and_cli_registry_or_confirmed_docs_only() {
        let expected = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let paths =
            ["tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_ci_proofs.rs".into()];
        let gates = selected(&expected, &expected, &paths).unwrap();
        let gate_order = gates
            .iter()
            .map(|gate| gate.id.as_str())
            .collect::<Vec<_>>();
        let formatting = registered(&expected, "workspace_format").unwrap();
        assert_eq!(formatting.command[0], "cargo");
        assert_eq!(
            formatting.command.last().unwrap(),
            crate::workspace_format::COMMAND
        );
        assert!(
            crate::repository_gate_inventory::preflight::is_cargo_format_check(
                &formatting.id,
                &formatting.command[1..],
            )
        );
        assert_eq!(
            formatting.candidate_preflight,
            Some(CandidatePreflightKind::Command)
        );
        assert!(gates.contains(&formatting));
        assert_eq!(formatting.candidate_deferral(), None);
        for nested_input in [
            "tests/ci/gate-plan-artifact/platform-verifier/Cargo.toml",
            "tests/ci/gate-plan-artifact/platform-verifier/.rustfmt.toml",
            "tests/ci/gate-plan-artifact/platform-verifier/src/lib.rs",
        ] {
            assert!(
                formatting.matches_impact_input(nested_input),
                "{nested_input}"
            );
        }
        for status in ["A", "M", "D"] {
            let diff =
                format!("{status}\0tests/ci/gate-plan-artifact/platform-verifier/src/lib.rs\0");
            let paths = parse_changes(diff.as_bytes())
                .unwrap()
                .into_iter()
                .map(|change| change.path)
                .collect::<Vec<_>>();
            assert!(
                selected(&expected, &expected, &paths)
                    .unwrap()
                    .contains(&formatting),
                "nested source with Git change status {status} must select the format Gate"
            );
        }
        let mut unsafe_formatter: serde_json::Value =
            serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let formatter = unsafe_formatter["gates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|gate| gate["id"] == "workspace_format")
            .unwrap();
        formatter["command"] = serde_json::json!(["cargo", "fmt", "--all"]);
        assert!(load_manifest(&serde_json::to_vec(&unsafe_formatter).unwrap()).is_err());
        let required_order = [WORKSPACE_CLIPPY_ID, CLI_REGISTRY];
        let required_positions = required_order.map(|id| {
            gate_order
                .iter()
                .position(|selected| *selected == id)
                .expect("required gate missing")
        });
        assert!(required_positions[0] < required_positions[1]);
        let manifest_diff = selected(&expected, &expected, &[MANIFEST.into()]).unwrap();
        let (commands, behaviors): (Vec<_>, Vec<_>) = expected
            .gates
            .iter()
            .filter(|gate| gate.candidate_preflight.is_some())
            .partition(|gate| gate.candidate_preflight == Some(CandidatePreflightKind::Command));
        let required = commands.into_iter().chain(behaviors).collect::<Vec<_>>();
        assert_eq!(manifest_diff, required);
        let cargo_diff = selected(
            &expected,
            &expected,
            &["crates/cockpit-cli/Cargo.toml".into()],
        )
        .unwrap();
        let cargo_order = cargo_diff
            .iter()
            .map(|gate| gate.id.as_str())
            .collect::<Vec<_>>();
        let dependency = cargo_order
            .iter()
            .position(|id| *id == DEPENDENCY_DIRECTION)
            .expect("Cargo.toml dependency validation missing");
        let clippy = cargo_order
            .iter()
            .position(|id| *id == WORKSPACE_CLIPPY_ID)
            .expect("Cargo.toml Clippy validation missing");
        assert!(dependency < clippy);
        for (failed, position) in required_order.into_iter().zip(required_positions) {
            let reached = position + 1;
            let mut launched = Vec::new();
            assert!(
                execute(&gates, |gate| {
                    launched.push(gate.id.clone());
                    ensure!(
                        gate.id != failed,
                        "required candidate gate {failed} did not pass"
                    );
                    Ok(())
                })
                .unwrap_err()
                .to_string()
                .contains(failed)
            );
            assert_eq!(
                launched.iter().map(String::as_str).collect::<Vec<_>>(),
                gate_order[..reached]
            );
            let mut omitted = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
            omitted.gates.retain(|gate| gate.id != failed);
            assert!(selected(&expected, &omitted, &paths).is_err());
        }
        let docs = selected(
            &expected,
            &expected,
            &["docs/reference/getting-started.md".into()],
        )
        .unwrap();
        let governance = registered(&expected, "docs_governance_integrity").unwrap();
        assert_eq!(
            governance.candidate_preflight,
            Some(CandidatePreflightKind::Command)
        );
        assert_eq!(
            docs,
            vec![
                registered(&expected, "ci_repository_prechecks").unwrap(),
                registered(&expected, "ci_retired_feature_policy").unwrap(),
                governance,
            ]
        );
        let mut altered: serde_json::Value =
            serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let row = altered["gates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|gate| gate["id"] == "docs_governance_integrity")
            .unwrap();
        row["command"][5] = serde_json::json!("../unexpected-report.json");
        assert!(load_manifest(&serde_json::to_vec(&altered).unwrap()).is_err());
    }

    #[test]
    fn candidate_preflight_covers_the_workflow_v1_oracle() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let paths = [".github/workflows/ci.yml".to_owned()];
        let gates = selected(&manifest, &manifest, &paths).unwrap();
        let plan = behavior_evidence::Plan::discover(&manifest, &gates, &paths, MANIFEST);
        let selected = plan.commands().collect::<Vec<_>>();
        let oracle = selected
            .iter()
            .find(|(id, _)| *id == "v1_behavioral_corpus_pre_push")
            .expect("missing local v1 corpus registration");
        assert_eq!(
            oracle.1,
            [
                "test",
                "--locked",
                "-p",
                "cockpit-core",
                "--test",
                "conformance"
            ]
        );
        let reference = selected
            .iter()
            .find(|(id, _)| *id == "v1_reference_source_policy_pre_push")
            .expect("missing local v1 reference source registration");
        assert_eq!(
            reference.1,
            [
                "test",
                "--locked",
                "-p",
                "cockpit-cli",
                "--test",
                "reference_source_policy",
                "--",
                "--exact",
                "regression_command_preserves_existing_entry_output_and_exit_contract"
            ]
        );
        let workflow = include_str!("../../../../.github/workflows/ci.yml");
        assert!(
            workflow
                .contains("run: target/release/ai-cockpit __reference-source-policy-regression")
        );
        assert!(workflow.contains("run: target/release/ai-cockpit __no-warnings -- cargo test --locked -p cockpit-core --test conformance -- --test-threads=1"));
    }

    #[test]
    fn candidate_cleanup_budget_uses_the_exact_registered_test() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let id = "ci_hci_ordinary_cleanup_git_budget";
        let gate = registered(&manifest, id).unwrap();
        for input in gate.impact_inputs.as_ref().unwrap() {
            let paths = std::slice::from_ref(input);
            let gates = selected(&manifest, &manifest, paths).unwrap();
            let plan = behavior_evidence::Plan::discover(&manifest, &gates, paths, MANIFEST);
            let commands: Vec<_> = plan.commands().filter(|(check, _)| *check == id).collect();
            assert_eq!(commands, [(id, gate.command[1..].to_vec())], "{input}");
        }
    }

    #[test]
    fn source_checks_use_exact_local_command_and_bound_retirement_base() {
        use cockpit_verification::{gate_plan::REPOSITORY_PRECHECK_COMMAND, retirement_policy};
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let base = "1234567890abcdef1234567890abcdef12345678";
        let docs = selected(&manifest, &manifest, &["docs/README.md".into()]).unwrap();
        for (id, exact) in [
            ("ci_repository_prechecks", &REPOSITORY_PRECHECK_COMMAND[..]),
            (retirement_policy::GATE_ID, retirement_policy::GATE_COMMAND),
        ] {
            let gate = registered(&manifest, id).unwrap();
            assert!(docs.contains(&gate));
            assert_eq!(
                gate.candidate_preflight,
                Some(CandidatePreflightKind::Command)
            );
            let args = exact[1..].iter().map(OsString::from).collect::<Vec<_>>();
            let actual = candidate_command_arguments(id, args.clone(), false, base).unwrap();
            assert!(actual.starts_with(&args));
            if id == retirement_policy::GATE_ID {
                assert_eq!(
                    &actual[args.len()..],
                    [OsString::from("--base"), OsString::from(base)]
                );
            } else {
                assert_eq!(actual, args);
            }
            let mut drifted = args;
            drifted.push(OsString::from("wrong-argument"));
            assert!(candidate_command_arguments(id, drifted, false, base).is_err());
        }
    }

    #[test]
    fn candidate_dependency_direction_uses_the_registered_gate_and_stops_handoff() {
        let canonical = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let definition = registered(&canonical, DEPENDENCY_DIRECTION).unwrap();
        let path = "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs".into();
        let affected = selected(&canonical, &canonical, &[path]).unwrap();
        assert_eq!(affected.first(), Some(&definition));
        let mut executed = Vec::new();
        assert!(
            execute(&affected, |gate| {
                executed.push(gate.id.clone());
                bail!("required candidate gate {} did not pass", gate.id)
            })
            .unwrap_err()
            .to_string()
            .contains(DEPENDENCY_DIRECTION)
        );
        assert_eq!(executed, [DEPENDENCY_DIRECTION]);
        assert!(
            selected(&canonical, &canonical, &["docs/README.md".into()])
                .unwrap()
                .into_iter()
                .all(|gate| matches!(
                    gate.id.as_str(),
                    "docs_governance_integrity"
                        | "ci_repository_prechecks"
                        | "ci_retired_feature_policy"
                ))
        );
        assert!(selected(&canonical, &canonical, &[]).unwrap().is_empty());
    }

    #[test]
    fn candidate_workflow_acceptance_checks_use_the_same_exact_gate_and_impact() {
        let canonical = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let definition = registered(&canonical, WORKFLOW_ACCEPTANCE_WIRING).unwrap();
        for path in definition.impact_inputs.as_ref().unwrap() {
            let affected = selected(&canonical, &canonical, std::slice::from_ref(path)).unwrap();
            let matched = affected
                .iter()
                .filter(|gate| gate.id == WORKFLOW_ACCEPTANCE_WIRING)
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(matched, [definition], "{path}");
        }
        let paths = [".github/workflows/ci.yml".into()];
        let affected = selected(&canonical, &canonical, &paths).unwrap();
        assert!(affected.contains(&definition));
        let shard = registered(&canonical, "ci_hci_windows_repository_shard_receipt").unwrap();
        assert_eq!(
            shard.candidate_preflight,
            Some(CandidatePreflightKind::Behavior)
        );
        assert!(affected.contains(&shard));
        assert!(
            selected(&canonical, &canonical, &["docs/README.md".into()])
                .unwrap()
                .into_iter()
                .all(|gate| matches!(
                    gate.id.as_str(),
                    "docs_governance_integrity"
                        | "ci_repository_prechecks"
                        | "ci_retired_feature_policy"
                ))
        );
        let mut omitted = canonical.clone();
        omitted
            .gates
            .retain(|gate| gate.id != WORKFLOW_ACCEPTANCE_WIRING);
        assert!(
            selected(&canonical, &omitted, &paths)
                .unwrap_err()
                .to_string()
                .contains(WORKFLOW_ACCEPTANCE_WIRING)
        );
        let mut altered = canonical.clone();
        altered
            .gates
            .iter_mut()
            .find(|gate| gate.id == WORKFLOW_ACCEPTANCE_WIRING)
            .unwrap()
            .command
            .pop();
        assert!(
            selected(&canonical, &altered, &paths)
                .unwrap_err()
                .to_string()
                .contains(WORKFLOW_ACCEPTANCE_WIRING)
        );
    }
}
