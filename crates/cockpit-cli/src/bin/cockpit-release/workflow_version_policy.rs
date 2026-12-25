mod acceptance_requirements;
mod full_source_policy;
mod job_sources;
mod prerelease_requirements;
mod release_gate_regression;

#[cfg(test)]
fn release_workflow_fixture() -> &'static str {
    static SOURCE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        include_str!("../../../../../.github/workflows/release.yml").replace("\r\n", "\n")
    });
    SOURCE.as_str()
}

use std::{fs, io, path::Path, process::ExitCode};

use clap::ValueEnum;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum VersionCheck {
    LockedMetadata,
    PublicVersion,
    HomebrewSmoke,
    OfficialTargets,
    PreflightOwner,
    TargetBuild,
    CheapPreflightOrder,
    TrustedTransition,
    SourceStaging,
    SourceAndRetry,
    AcceptanceRecovery,
    ManualAcceptance,
    BuildPrerequisites,
    BuildOutput,
    PreflightInputs,
    PreflightReport,
    LifecycleHandoff,
    PackagedArtifacts,
    PrereleaseJobs,
    StagedSourcePlan,
    SourceQualityRoute,
    ReleaseSourceIdentity,
}

impl VersionCheck {
    fn first_failure(self, workflow: &[u8]) -> Option<String> {
        match self {
            Self::BuildPrerequisites => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::BUILD_PREREQUISITES,
            ),
            Self::BuildOutput => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::BUILD_OUTPUT,
            ),
            Self::PreflightInputs => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::PREFLIGHT_INPUTS,
            ),
            Self::PreflightReport => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::PREFLIGHT_REPORT,
            ),
            Self::LifecycleHandoff => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::LIFECYCLE_HANDOFF,
            ),
            Self::PackagedArtifacts => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::PACKAGED_ARTIFACTS,
            ),
            Self::PrereleaseJobs => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::PRERELEASE_JOBS,
            ),
            Self::StagedSourcePlan => {
                use cockpit_verification::workflow_structure::RepositoryGateDispatch;
                acceptance_requirements::first_missing(
                    workflow,
                    prerelease_requirements::STAGED_SOURCE_PLAN_JOBS,
                )
                .or_else(|| {
                    (!str::from_utf8(workflow).is_ok_and(|workflow| {
                        RepositoryGateDispatch::Release
                            .check_workflow(workflow)
                            .is_ok()
                    }))
                    .then(|| {
                        "source quality must run the canonical repository gate manifest".to_owned()
                    })
                })
                .or_else(|| {
                    acceptance_requirements::first_missing(
                        workflow,
                        prerelease_requirements::STAGED_SOURCE_PLAN_ROUTE,
                    )
                })
            }
            Self::SourceQualityRoute => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::SOURCE_QUALITY_ROUTE,
            ),
            Self::ReleaseSourceIdentity => acceptance_requirements::first_missing(
                workflow,
                prerelease_requirements::RELEASE_SOURCE_IDENTITY,
            ),
            Self::LockedMetadata => missing(
                workflow,
                "cargo metadata --locked",
                "source quality must gate workspace metadata",
            ),
            Self::PublicVersion => missing(
                workflow,
                "cargo run --quiet --locked --package cockpit-cli --bin cockpit-release -- public-version-consistency",
                "release workflow must run the native public version consistency gate",
            ),
            Self::HomebrewSmoke => check_targets(
                workflow,
                cockpit_release::workflow_targets::check_homebrew_smoke,
            ),
            Self::CheapPreflightOrder => cheap_preflight_order_failure(workflow).map(str::to_owned),
            Self::TrustedTransition => trusted_transition_failure(workflow).map(str::to_owned),
            Self::AcceptanceRecovery => acceptance_requirements::recovery_failure(workflow),
            Self::ManualAcceptance => acceptance_requirements::manual_failure(workflow),
            Self::SourceStaging => job_sources::staging_failure(workflow),
            Self::SourceAndRetry => job_sources::source_and_retry_failure(workflow),
            Self::PreflightOwner => preflight_owner_failure(workflow),
            Self::TargetBuild => target_build_failure(workflow).map(str::to_owned),
            Self::OfficialTargets => check_targets(
                workflow,
                cockpit_release::workflow_targets::check_official_targets,
            ),
        }
    }

    pub(crate) fn run(self, workflow_path: &Path) -> io::Result<ExitCode> {
        let workflow = fs::read(workflow_path).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{}: {error}", workflow_path.display()),
            )
        })?;
        match self.first_failure(&workflow) {
            Some(failure) => {
                eprintln!("policy failure: {failure}");
                Ok(ExitCode::FAILURE)
            }
            None => Ok(ExitCode::SUCCESS),
        }
    }
}

fn contains(input: &[u8], marker: &str) -> bool {
    input
        .windows(marker.len())
        .any(|part| part == marker.as_bytes())
}

fn missing(workflow: &[u8], marker: &str, failure: &str) -> Option<String> {
    (!contains(workflow, marker)).then(|| failure.to_owned())
}

fn job_name(line: &[u8]) -> Option<&[u8]> {
    let name_and_body = line.strip_prefix(b"  ")?;
    let name_len = name_and_body
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        .count();
    (name_len > 0 && name_and_body.get(name_len) == Some(&b':')).then(|| &name_and_body[..name_len])
}

fn workflow_lines(workflow: &[u8]) -> impl Iterator<Item = &[u8]> + Clone {
    workflow.split(|byte| *byte == b'\n')
}

fn first_job_body<'a>(
    workflow: &'a [u8],
    header: &'static [u8],
) -> impl Iterator<Item = &'a [u8]> + Clone {
    workflow_lines(workflow)
        .skip_while(move |line| !line.starts_with(header))
        .filter(move |line| !line.starts_with(header))
        .take_while(|line| job_name(line).is_none())
}

fn job_sections<'a>(
    workflow: &'a [u8],
    wanted: &'static [u8],
) -> impl Iterator<Item = &'a [u8]> + Clone {
    workflow_lines(workflow)
        .scan(false, move |matched, line| {
            if let Some(name) = job_name(line) {
                *matched = name == wanted;
            }
            Some(matched.then_some(line))
        })
        .flatten()
}

fn check_targets(workflow: &[u8], check: fn(&str) -> Result<(), String>) -> Option<String> {
    match std::str::from_utf8(workflow) {
        Ok(source) => check(source).err(),
        Err(error) => Some(format!("release workflow is not UTF-8: {error}")),
    }
}

fn cheap_preflight_order_failure(workflow: &[u8]) -> Option<&'static str> {
    let markers = [
        "name: Validate cheap release input and resource identity",
        "name: Build the shared Rust ReleasePlan resolver",
        "name: Resolve release identity with the typed ReleasePlan",
    ];
    let mut first_positions = [None; 3];
    for (line_number, line) in workflow_lines(workflow).enumerate() {
        for (position, marker) in first_positions.iter_mut().zip(markers) {
            if position.is_none() && contains(line, marker) {
                *position = Some(line_number);
            }
        }
        if first_positions.iter().all(Option::is_some) {
            break;
        }
    }
    (!matches!(first_positions, [Some(cheap), Some(build), Some(resolve)] if cheap < build && build < resolve))
        .then_some("cheap input/resource checks must precede compilation, and typed ReleasePlan resolution must follow it")
}

fn trusted_transition_failure(workflow: &[u8]) -> Option<&'static str> {
    let job = first_job_body(workflow, b"  release_input_preflight:");
    let ordered = [
        "ref: ${{ github.sha }}",
        "name: Validate cheap release input and resource identity",
        "name: Run canonical cheap workflow prechecks before shared compilation",
        "--bin cockpit-ci-verify-release-helper -- seal-release-resolver",
        "name: Resolve release Work Item and source identity",
        "name: Verify archived release provider binding",
        "name: Resolve release identity with the typed ReleasePlan",
    ];
    let mut lines = job.clone();
    if ordered
        .iter()
        .any(|marker| !lines.any(|line| contains(line, marker)))
    {
        return Some(
            "release transition requires trusted workflow checkout, cheap checks, build, selection and provider check in order",
        );
    }
    let required = [
        "--bin cockpit-ci-verify-release-helper -- resolve-release-work-item",
        "RESOLVER_SHA256: ${{ steps.release_resolver.outputs.sha256 }}",
        "--bin cockpit-ci-verify-release-helper -- verify-release-provider",
        "--bin cockpit-ci-verify-release-helper -- resolve-release-plan",
    ];
    required
        .iter()
        .any(|marker| !job.clone().any(|line| contains(line, marker)))
        .then_some("release transition must use the digest-bound Rust verifier and retain provider evidence inputs")
}

fn preflight_owner_failure(workflow: &[u8]) -> Option<String> {
    let job = first_job_body(workflow, b"  release_preflight:");
    for gate in [
        "cockpit-action-runtime-policy",
        "__repository-precheck-version-consistency",
        "release_version_consistency_policy",
        "tests/release/workflow_policy.sh",
        "__governance-integrity-source-only",
        "workflow-source-policy",
    ] {
        if job.clone().any(|line| contains(line, gate)) {
            return Some(format!(
                "release_preflight duplicates canonical gate {gate}; source_quality is its sole execution owner"
            ));
        }
    }
    (!job
        .clone()
        .any(|line| contains(line, "Build the shared Rust route tool once")))
    .then(|| "release_preflight must be limited to route/tool preparation".to_owned())
}

fn target_build_failure(workflow: &[u8]) -> Option<&'static str> {
    if !contains(workflow, "name: Build the target binary") {
        return Some("release build must retain the target binary step");
    }
    let job = job_sections(workflow, b"build");
    if !job
        .clone()
        .any(|line| contains(line, "CARGO_INCREMENTAL: 0"))
    {
        return Some(
            "release build must configure no-incremental compilation through the step environment for every shell",
        );
    }
    if job
        .clone()
        .any(|line| contains(line, "run: CARGO_INCREMENTAL=0 cargo build"))
    {
        return Some(
            "release build must not use Unix inline environment assignment because Windows uses PowerShell",
        );
    }
    None
}

pub(crate) use full_source_policy::run as run_full_source_policy;

pub(crate) use release_gate_regression::run as run_release_gate_regression;

#[cfg(test)]
mod tests {
    use super::VersionCheck;

    #[test]
    fn cheap_preflight_compares_first_matching_line_for_all_three_steps() {
        let check = VersionCheck::CheapPreflightOrder;
        let cheap = "name: Validate cheap release input and resource identity";
        let build = "name: Build the shared Rust ReleasePlan resolver";
        let plan = "name: Resolve release identity with the typed ReleasePlan";
        let ordered = format!("{cheap}\n{build}\n{plan}\n{build}\n");
        assert_eq!(check.first_failure(ordered.as_bytes()), None);
        for workflow in [
            format!("{build}\n{cheap}\n{build}\n{plan}\n"),
            format!("{cheap}\n{build} {plan}\n"),
            format!("{cheap}\n{plan}\n{build}\n"),
            format!("{cheap}\n{build}\n"),
        ] {
            assert_eq!(
                check.first_failure(workflow.as_bytes()).as_deref(),
                Some(
                    "cheap input/resource checks must precede compilation, and typed ReleasePlan resolution must follow it"
                ),
                "{workflow:?}",
            );
        }
    }

    #[test]
    fn preflight_requires_the_route_tool_and_reports_duplicates_in_policy_order() {
        let check = VersionCheck::PreflightOwner;
        let workflow = b"  release_preflight:\n    Build the shared Rust route tool once\n  source_quality:\n    tests/release/workflow_policy.sh\n";
        assert_eq!(check.first_failure(workflow), None);
        let workflow = b"  release_preflight:\n    tests/release/workflow_policy.sh\n    __repository-precheck-version-consistency\n  source_quality:\n    Build the shared Rust route tool once\n";
        assert_eq!(
            check.first_failure(workflow).as_deref(),
            Some(
                "release_preflight duplicates canonical gate __repository-precheck-version-consistency; source_quality is its sole execution owner"
            ),
        );
        let workflow =
            b"  release_preflight:\n  source_quality:\n    Build the shared Rust route tool once\n";
        assert_eq!(
            check.first_failure(workflow).as_deref(),
            Some("release_preflight must be limited to route/tool preparation"),
        );
    }

    #[test]
    fn target_build_reports_step_environment_and_then_shell_syntax() {
        let check = VersionCheck::TargetBuild;
        let workflow = b"  build:\n    run: CARGO_INCREMENTAL=0 cargo build\n  aggregate:\n    CARGO_INCREMENTAL: 0\n";
        assert_eq!(
            check.first_failure(workflow).as_deref(),
            Some("release build must retain the target binary step"),
        );
        let workflow = b"  build:\n    name: Build the target binary\n    run: CARGO_INCREMENTAL=0 cargo build\n  aggregate:\n    CARGO_INCREMENTAL: 0\n";
        assert_eq!(
            check.first_failure(workflow).as_deref(),
            Some(
                "release build must configure no-incremental compilation through the step environment for every shell"
            ),
        );
        let workflow = b"  build:\n    name: Build the target binary\n    CARGO_INCREMENTAL: 0\n    run: CARGO_INCREMENTAL=0 cargo build\n";
        assert_eq!(
            check.first_failure(workflow).as_deref(),
            Some(
                "release build must not use Unix inline environment assignment because Windows uses PowerShell"
            ),
        );
        let workflow = b"  build:\n    name: Build the target binary\n    CARGO_INCREMENTAL: 0\n  aggregate:\n    run: CARGO_INCREMENTAL=0 cargo build\n";
        assert_eq!(check.first_failure(workflow), None);
    }

    #[test]
    fn acceptance_recovery_requires_native_entry_in_the_public_install_job() {
        let check = VersionCheck::AcceptanceRecovery;
        assert_eq!(
            check.first_failure(super::release_workflow_fixture().as_bytes()),
            None
        );
        let header = "  adopter_acceptance:";
        let (before, public) = super::release_workflow_fixture()
            .split_once(header)
            .unwrap();
        let native = r#"cockpit-ci-verify-release-helper" run-public-pair"#;
        assert!(
            public
                .split_once("  release_close:")
                .unwrap()
                .0
                .contains(native)
        );
        let without_install = public.replacen(native, "unrelated reporting step", 1);
        let workflow = format!("{before}{header}{without_install}");
        assert_eq!(
            check.first_failure(workflow.as_bytes()).as_deref(),
            Some("post-release job must invoke the adopter acceptance harness")
        );
    }

    #[test]
    fn homebrew_smoke_requires_matching_intel_and_apple_silicon_lanes() {
        let check = VersionCheck::HomebrewSmoke;
        assert_eq!(
            check.first_failure(super::release_workflow_fixture().as_bytes()),
            None
        );
        let (before, smoke) = super::release_workflow_fixture()
            .split_once("  smoke_homebrew:")
            .unwrap();
        let mismatched = format!(
            "{before}  smoke_homebrew:{}",
            smoke.replacen(
                "helper_artifact: macos-x86_64",
                "helper_artifact: macos-arm64",
                1
            )
        );
        assert_eq!(
            check.first_failure(mismatched.as_bytes()).as_deref(),
            Some(
                format!(
                    "smoke_homebrew must bind one aarch64-apple-darwin lane to {} and macos-arm64",
                    cockpit_verification::workflow_structure::workflow_profile::PROFILE
                        .platform("aarch64-apple-darwin")
                        .runner_image
                )
                .as_str()
            )
        );
    }

    #[test]
    fn homebrew_steps_must_consume_the_target_from_their_own_matrix_lane() {
        let check = VersionCheck::HomebrewSmoke;
        let binding = "          TARGET: ${{ matrix.target }}";
        for step in [
            "Verify the prebuilt platform helper",
            "Install and uninstall the staged Formula",
        ] {
            let (before, smoke) = super::release_workflow_fixture()
                .split_once("  smoke_homebrew:\n")
                .unwrap();
            let header = format!("      - name: {step}\n");
            let (other_steps, following) = smoke.split_once(&header).unwrap();
            let position = following.find(binding).unwrap();
            assert!(!following[..position].contains("\n      - "), "{step}");
            for replacement in [
                "          TARGET: x86_64-apple-darwin".to_owned(),
                format!("{binding}\n          TARGET: x86_64-apple-darwin"),
            ] {
                let changed = following.replacen(binding, &replacement, 1);
                let workflow = format!("{before}  smoke_homebrew:\n{other_steps}{header}{changed}");
                assert_eq!(
                    check.first_failure(workflow.as_bytes()),
                    Some(format!(
                        "smoke_homebrew step {step} must use exactly one matrix target binding"
                    )),
                    "{step}"
                );
            }
        }
    }

    #[test]
    fn release_jobs_have_timeouts_and_source_diagnostics_remain_collectable() {
        use cockpit_verification::workflow_structure::check_release_timeouts;

        assert_eq!(
            check_release_timeouts(super::release_workflow_fixture()),
            Ok(())
        );
        let missing =
            super::release_workflow_fixture().replacen("    timeout-minutes: 45\n", "", 1);
        assert!(check_release_timeouts(&missing).is_err());
        assert!(super::release_workflow_fixture().contains(
            "name: Upload release source gate diagnostics\n        if: always() && hashFiles"
        ));
    }

    #[test]
    fn official_targets_require_each_target_in_the_build_job() {
        let check = VersionCheck::OfficialTargets;
        assert_eq!(
            check.first_failure(super::release_workflow_fixture().as_bytes()),
            None
        );
        let missing = super::release_workflow_fixture().replacen(
            "target: aarch64-unknown-linux-gnu",
            "target: placeholder",
            1,
        );
        assert_eq!(
            check.first_failure(missing.as_bytes()).as_deref(),
            Some(
                "official release matrix must include exactly one target: aarch64-unknown-linux-gnu"
            )
        );
    }

    #[test]
    fn platform_lanes_must_run_the_locked_verifier_from_immutable_workflow_source() {
        for (job, check) in [
            ("build", VersionCheck::OfficialTargets),
            ("smoke_homebrew", VersionCheck::HomebrewSmoke),
            ("smoke_linux", VersionCheck::OfficialTargets),
            ("smoke_windows", VersionCheck::OfficialTargets),
        ] {
            let header = format!("  {job}:\n");
            let (before, body) = super::release_workflow_fixture()
                .split_once(&header)
                .unwrap();
            assert!(
                check
                    .first_failure(super::release_workflow_fixture().as_bytes())
                    .is_none()
            );
            for (from, to) in [
                ("ref: ${{ github.workflow_sha }}", "ref: ${{ github.ref }}"),
                ("platform-verifier/Cargo.toml", "Cargo.toml"),
                (
                    "cargo run --quiet --locked --manifest-path",
                    "cargo run --quiet --manifest-path",
                ),
                (
                    "      - name: Verify the prebuilt platform helper\n",
                    "      - name: Verify the prebuilt platform helper\n        if: false\n",
                ),
            ] {
                let bad = format!("{before}{header}{}", body.replacen(from, to, 1));
                assert_eq!(
                    check.first_failure(bad.as_bytes()),
                    Some(format!(
                        "{job} must verify the native helper from the immutable workflow source"
                    ))
                );
            }
        }
    }

    #[test]
    fn locked_metadata_requires_the_exact_marker() {
        let check = VersionCheck::LockedMetadata;
        assert!(
            check
                .first_failure(b"        run: cargo metadata --locked --format-version 1\n")
                .is_none()
        );
        assert!(
            check
                .first_failure(b"        run: cargo metadata --format-version 1\n")
                .is_some()
        );
        assert!(
            check
                .first_failure(b"        run: cargo metadata  --locked\n")
                .is_some()
        );
    }

    #[test]
    fn public_version_requires_the_exact_cargo_invocation() {
        let check = VersionCheck::PublicVersion;
        assert!(check.first_failure(
            b"        cargo run --quiet --locked --package cockpit-cli --bin cockpit-release -- public-version-consistency"
        ).is_none());
        assert!(
            check
                .first_failure(b"        cockpit-release -- public-version-consistency")
                .is_some()
        );
        assert!(check.first_failure(
            b"        cargo run --quiet --package cockpit-cli --bin cockpit-release -- public-version-consistency"
        ).is_some());
    }
}
