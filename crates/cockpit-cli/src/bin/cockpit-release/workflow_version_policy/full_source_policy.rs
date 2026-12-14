use std::{
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

use super::VersionCheck;

#[derive(Clone, Copy)]
enum RepositoryInput {
    GateManifest,
    PlanAdapter,
    HandoffDriver,
    HelperVerifier,
    ReleasePreflight,
    PublicDriver,
    SourceStager,
    Aggregate,
    StagedAcceptance,
    HomebrewSmoke,
    WorkItemResolver,
    Workflow,
}

impl RepositoryInput {
    fn path(self, workflow: &Path, root: &Path) -> PathBuf {
        root.join(match self {
            Self::GateManifest => "tests/ci/repository_gate_manifest.json",
            Self::PlanAdapter => "crates/cockpit-cli/src/release_plan_resolution.rs",
            Self::HomebrewSmoke => "crates/cockpit-cli/src/bin/cockpit-release/homebrew_smoke.rs",
            Self::PublicDriver => "tests/ci/gate-plan-artifact/src/release_close/public.rs",
            Self::SourceStager => "tests/ci/gate-plan-artifact/src/stage_release_source.rs",
            Self::Aggregate => "crates/cockpit-cli/src/bin/cockpit-release/ci_aggregate.rs",
            Self::StagedAcceptance => {
                "crates/cockpit-cli/src/bin/cockpit-release/staged_attempt_artifact.rs"
            }
            Self::ReleasePreflight => "tests/ci/gate-plan-artifact/src/release_preflight.rs",
            Self::HelperVerifier => "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
            Self::HandoffDriver => "tests/ci/gate-plan-artifact/src/release_handoff.rs",
            Self::WorkItemResolver => "crates/cockpit-cli/src/work_item_selection/release.rs",
            Self::Workflow => return workflow.to_owned(),
        })
    }
}

enum Check {
    Require(LinePattern, &'static str),
    Forbid(LinePattern, &'static str),
    RequireLiteral(RepositoryInput, &'static str, &'static str),
    ForbidLiteral(RepositoryInput, &'static str, &'static str),
    Fact(VersionCheck),
    ActionReferences,
    ContentsPermission,
    AttestationPermission,
    DispatchRouting,
    CloseMode,
    CloseWriterBoundary,
    ReleaseManifestWire,
    ReleaseVersionRoute,
    HandoffJobs,
}

#[path = "source_lines.rs"]
mod source_lines;

use source_lines::{LinePattern, source_lines};

enum Failure {
    Diagnostic(String),
    Reported,
}

struct Policy<'a> {
    workflow: &'a Path,
    root: PathBuf,
    source: String,
}

fn repository_root(workflow: &Path) -> io::Result<PathBuf> {
    let directory = workflow
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::metadata(directory)?;
    let absolute = std::path::absolute(directory.join("../.."))?;
    let mut lexical = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                lexical.pop();
            }
            Component::CurDir => {}
            other => lexical.push(other.as_os_str()),
        }
    }
    fs::canonicalize(lexical)
}

impl<'a> Policy<'a> {
    fn new(workflow: &'a Path) -> io::Result<Self> {
        Ok(Self {
            workflow,
            root: repository_root(workflow)?,
            source: fs::read_to_string(workflow)?,
        })
    }

    fn check(&self, check: &Check) -> io::Result<Option<Failure>> {
        let result = match *check {
            Check::Require(pattern, message) => {
                Ok((!source_lines(&self.source).any(|line| pattern.matches(line)))
                    .then(|| message.to_owned()))
            }
            Check::Forbid(pattern, message) => {
                let mut lines = source_lines(&self.source)
                    .enumerate()
                    .filter(|(_, line)| pattern.matches(line))
                    .peekable();
                if lines.peek().is_some() {
                    let stderr = io::stderr();
                    let mut stderr = stderr.lock();
                    writeln!(stderr, "policy failure: {message}")?;
                    for (index, line) in lines {
                        writeln!(stderr, "{}:{line}", index + 1)?;
                    }
                    return Ok(Some(Failure::Reported));
                }
                Ok(None)
            }
            Check::RequireLiteral(input, text, message) => {
                Ok((!self.fixed_matches(input, text)?).then(|| message.to_owned()))
            }
            Check::ForbidLiteral(input, text, message) => {
                Ok(self.fixed_matches(input, text)?.then(|| message.to_owned()))
            }
            Check::Fact(fact) => Ok(fact.first_failure(self.source.as_bytes())),
            Check::ActionReferences => Ok(
                cockpit_verification::workflow_structure::validate_release_action_references(&self.source).err()
            ),
            Check::ContentsPermission => Ok(contents_write_outside_publish(&self.source)
            .then(|| "only general publication and guarded scoped Intel publication may receive contents write".to_owned())),
            Check::AttestationPermission => Ok(build_has_attest_permission(&self.source)
            .then(|| "build jobs must not receive attestation write permissions".to_owned())),
            Check::DispatchRouting => Ok(cockpit_verification::workflow_structure::validate_release_dispatch_routing(&self.source).err()),
            Check::CloseMode => self.close_mode(),
            Check::CloseWriterBoundary => self.close_writer_boundary(),
            Check::ReleaseManifestWire => Ok(cockpit_verification::workflow_structure::validate_release_manifest_wiring(&self.source).err()),
            Check::ReleaseVersionRoute => Ok(cockpit_verification::workflow_structure::validate_release_version_route(&self.source).err()),
            Check::HandoffJobs => self.handoff_jobs(),
        }?;
        Ok(result.map(Failure::Diagnostic))
    }

    fn fixed_matches(&self, input: RepositoryInput, marker: &str) -> io::Result<bool> {
        let other;
        let bytes = match input {
            RepositoryInput::Workflow => self.source.as_bytes(),
            _ => {
                let path = input.path(self.workflow, &self.root);
                other = fs::read(&path).map_err(|error| {
                    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
                })?;
                &other
            }
        };
        Ok(bytes
            .windows(marker.len())
            .any(|window| window == marker.as_bytes()))
    }

    fn close_mode(&self) -> io::Result<Option<String>> {
        let exports = self
            .source
            .lines()
            .filter(|line| {
                line.trim()
                    .strip_prefix("run: cargo run ")
                    .is_some_and(|command| {
                        command.ends_with(
                            "--bin cockpit-ci-verify-release-helper -- resolve-release-plan",
                        )
                    })
            })
            .count();
        let bound = self.fixed_matches(
            RepositoryInput::PlanAdapter,
            "boolean(request.mode == ReleaseMode::CloseOnly)",
        )?;
        let wired = self.fixed_matches(
            RepositoryInput::ReleasePreflight,
            r#"resolver(root, "__export-workflow-release-plan")?"#,
        )?;
        Ok((exports != 1 || !bound || !wired)
            .then(|| "close_only output must come from the typed ReleasePlan exporter".to_owned()))
    }

    fn close_writer_boundary(&self) -> io::Result<Option<String>> {
        Ok(
            cockpit_verification::workflow_structure::validate_release_close_writer(&self.source)
                .err()
                .map(|error| format!("release close writer boundary violation: {error}")),
        )
    }

    fn handoff_jobs(&self) -> io::Result<Option<String>> {
        let jobs = handoff_jobs(&self.source);
        if jobs == ["publish_handoff"] {
            Ok(None)
        } else {
            let jobs = if jobs.is_empty() {
                "none".to_owned()
            } else {
                jobs.join("\n")
            };
            Ok(Some(format!(
                "handoff generation must occur only after publication (jobs: {jobs})"
            )))
        }
    }
}

pub(crate) fn run(workflow: &Path) -> io::Result<ExitCode> {
    let policy = Policy::new(workflow)?;
    if let Err(message) =
        cockpit_verification::workflow_structure::check_release_timeouts(&policy.source)
    {
        eprintln!("policy failure: {message}");
        return Ok(ExitCode::FAILURE);
    }
    for check in CHECKS {
        match policy.check(check)? {
            None => {}
            Some(Failure::Reported) => return Ok(ExitCode::FAILURE),
            Some(Failure::Diagnostic(message)) => {
                eprintln!("policy failure: {message}");
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    if let Err(message) =
        cockpit_verification::workflow_structure::validate_macos_release_strip_tooling(
            &policy.source,
        )
    {
        eprintln!("policy failure: {message}");
        return Ok(ExitCode::FAILURE);
    }
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    stdout.write_all(b"workflow policy passed: ")?;
    stdout.write_all(workflow.as_os_str().as_encoded_bytes())?;
    stdout.write_all(b"\n")?;
    Ok(ExitCode::SUCCESS)
}

fn workflow_job_lines(workflow: &str) -> impl Iterator<Item = (&str, &str)> {
    workflow.lines().scan("", |job, line| {
        if let Some((name, _)) = line
            .strip_prefix("  ")
            .and_then(|value| value.split_once(':'))
            && !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
        {
            *job = name;
        }
        Some((*job, line))
    })
}

fn contents_write_outside_publish(workflow: &str) -> bool {
    workflow_job_lines(workflow).any(|(job, line)| {
        let trimmed = line.trim_start();
        trimmed.len() < line.len()
            && trimmed.strip_prefix("contents:").is_some_and(|value| {
                value.starts_with(char::is_whitespace) && value.trim() == "write"
            })
            && match job {
                "publish" => false,
                "publish_intel_release" => !guarded_intel_publication(workflow),
                _ => true,
            }
    })
}

fn guarded_intel_publication(workflow: &str) -> bool {
    const JOB: &str = "  publish_intel_release:";
    const GUARDS: [&str; 6] = [
        "    if: >-",
        "      needs.release_input_preflight.outputs.publish_target == 'x86_64-apple-darwin' &&",
        "      needs.release_input_preflight.outputs.allows_publish == 'true'",
        "    needs: [release_input_preflight, staged_intel_candidate, attest_intel_candidate]",
        "    runs-on: ubuntu-24.04",
        "    permissions:",
    ];
    let mut job = workflow_job_lines(workflow)
        .skip_while(|(_, line)| *line != JOB)
        .skip(1)
        .take_while(|(name, _)| *name == "publish_intel_release")
        .map(|(_, line)| line);
    if !GUARDS.into_iter().eq(job.by_ref().take(GUARDS.len()))
        || job.next() != Some("      contents: write")
        || !job
            .next()
            .and_then(|line| line.strip_prefix("    timeout-minutes: "))
            .and_then(|value| value.parse::<u16>().ok())
            .is_some_and(|minutes| minutes > 0)
        || job.next() != Some("    steps:")
    {
        return false;
    }
    const DRIVER: &str = r#"cargo run --quiet --locked --release --manifest-path target/release-intel-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/release-intel-driver" --bin cockpit-ci-release-close"#;
    const PUBLICATION: &str = r#"target/release/cockpit-release create-staged-intel-release --dist dist --preflight "$RUNNER_TEMP/intel-publication-preflight.json" --repository "$GITHUB_REPOSITORY""#;
    const PINNED_SOURCE: [&str; 3] = [
        "          ref: ${{ github.workflow_sha }}",
        "          path: target/release-intel-driver-source",
        "          persist-credentials: false",
    ];
    let body: Vec<_> = job.collect();
    if !body
        .windows(PINNED_SOURCE.len())
        .any(|lines| lines == PINNED_SOURCE)
    {
        return false;
    }
    let mut commands = body
        .iter()
        .filter_map(|line| line.strip_prefix("        run: "));
    commands.next()
        == Some("cargo build --locked --release --package cockpit-cli --bin cockpit-release")
        && commands
            .next()
            .and_then(|command| command.strip_prefix(DRIVER))
            == Some(" -- intel-publish-preflight")
        && commands.next() == Some(PUBLICATION)
        && commands
            .next()
            .and_then(|command| command.strip_prefix(DRIVER))
            == Some(" -- intel-publish-handoff")
        && commands.next().is_none()
}

fn build_has_attest_permission(workflow: &str) -> bool {
    workflow_job_lines(workflow).any(|(job, line)| {
        job == "build"
            && ["id-token:", "attestations:"].into_iter().any(|key| {
                line.match_indices(key).any(|(index, _)| {
                    let value = &line[index + key.len()..];
                    value.starts_with(char::is_whitespace)
                        && value.trim_start().starts_with("write")
                })
            })
    })
}

fn handoff_jobs(workflow: &str) -> Vec<&str> {
    workflow_job_lines(workflow)
        .filter_map(|(job, line)| {
            (job != "post_release_helper"
                && (line.contains(r#"cockpit-ci-verify-release-helper" write-public-handoff"#)
                    || line.contains("tools/cockpit-release handoff")
                    || line
                        .split_once("cargo run ")
                        .is_some_and(|(_, suffix)| suffix.contains("-- handoff"))))
            .then_some(job)
        })
        .collect()
}

const CHECKS: &[Check] = &[
    Check::Forbid(
        LinePattern::Any(&["ubuntu-latest", "windows-latest"]),
        "moving runner aliases are not allowed",
    ),
    Check::Forbid(
        LinePattern::Contains("macos-13"),
        "retired macOS 13 runners are not allowed",
    ),
    Check::Forbid(
        LinePattern::Contains("macos-14"),
        "macOS 14 runner is in the deprecation window",
    ),
    Check::Forbid(
        LinePattern::PrefixThenSpace("permissions:"),
        "workflow-wide permissions are not allowed",
    ),
    Check::Forbid(
        LinePattern::ShellBootstrap,
        "shell bootstrap installers are not part of release",
    ),
    Check::Forbid(
        LinePattern::Ordered("homebrew-tap", &["git push", "contents: write"]),
        "release workflow must not mutate the external tap",
    ),
    Check::Forbid(
        LinePattern::ValueThenSpace("files:", "dist/*"),
        "publication must use an explicit asset allowlist",
    ),
    Check::Forbid(
        LinePattern::Contains("dist/*.spdx.json"),
        "publication and attestation must use the target-bound SBOM allowlist",
    ),
    Check::ActionReferences,
    Check::ContentsPermission,
    Check::Require(
        LinePattern::TrimmedPrefix("workflow_dispatch:"),
        "manual verification trigger is required",
    ),
    Check::Forbid(
        LinePattern::TrimmedExact("push:"),
        "implicit tag triggers are not allowed; publication requires explicit workflow dispatch",
    ),
    Check::Forbid(
        LinePattern::Any(&[
            "github.event_name == 'push'",
            "startsWith(github.ref, 'refs/tags/')",
        ]),
        "release jobs must not retain an implicit tag-event publication route",
    ),
    Check::Fact(VersionCheck::BuildPrerequisites),
    Check::Require(
        LinePattern::Value("artifact:", "macos-arm64"),
        "macOS ARM release jobs must consume a prebuilt platform helper",
    ),
    Check::Require(
        LinePattern::Value("artifact:", "windows-x86_64"),
        "Windows release jobs must consume a prebuilt platform helper",
    ),
    Check::Forbid(
        LinePattern::HelperRebuild,
        "release jobs must not implicitly rebuild the release helper",
    ),
    Check::Fact(VersionCheck::BuildOutput),
    Check::Fact(VersionCheck::CheapPreflightOrder),
    Check::Fact(VersionCheck::TrustedTransition),
    Check::Fact(VersionCheck::PreflightInputs),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "ReleasePlan::resolve_input",
        "typed adapter must invoke the shared Rust ReleasePlan implementation",
    ),
    Check::Fact(VersionCheck::PreflightReport),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "contract_not_regular",
        "typed adapter must reject non-regular Contracts",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "work_item_id_required",
        "recovery must fail without an explicit Work Item identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "source_work_item_id",
        "resolver must accept an explicit source-verification Work Item identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "source_work_item_id_mismatch",
        "source and governance identities must not be conflated",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "source_contract_repository_mismatch",
        "source identity must remain repository-bound",
    ),
    Check::RequireLiteral(
        RepositoryInput::WorkItemResolver,
        "release_resource_context_missing",
        "publication must reject an unbound resource Work Item before expensive jobs",
    ),
    Check::Fact(VersionCheck::LifecycleHandoff),
    Check::Require(
        LinePattern::Value("upload-artifact:", "false"),
        "SBOM action must not upload an orphan default artifact",
    ),
    Check::Require(
        LinePattern::Value("upload-release-assets:", "false"),
        "SBOM action must not publish an orphan default SBOM",
    ),
    Check::Require(
        LinePattern::Any(&[
            "cockpit-release -- bind-sbom",
            "tools/${{ matrix.helper_binary }} bind-build-sbom",
        ]),
        "each target SBOM must be bound to its packaged archive and executable",
    ),
    Check::Require(
        LinePattern::Aggregate,
        "checksums must be generated after all public assets exist",
    ),
    Check::Fact(VersionCheck::PackagedArtifacts),
    Check::RequireLiteral(
        RepositoryInput::HomebrewSmoke,
        r#"Command::new("brew").args(["test", FORMULA])"#,
        "Homebrew fixture test must be defined",
    ),
    Check::RequireLiteral(
        RepositoryInput::HomebrewSmoke,
        r#"Command::new(&installed).arg("--version")"#,
        "installed binary version smoke must be defined",
    ),
    Check::Fact(VersionCheck::HomebrewSmoke),
    Check::Fact(VersionCheck::PrereleaseJobs),
    Check::Forbid(
        LinePattern::Any(&[
            "temporary_release_exception",
            "temporaryReleaseException",
            "temporary-direct-release",
        ]),
        "version-specific temporary release exception must be absent",
    ),
    Check::Fact(VersionCheck::StagedSourcePlan),
    Check::Forbid(
        LinePattern::EscapedDispatchReinference,
        "downstream release jobs must not re-infer mode from raw dispatch flags",
    ),
    Check::DispatchRouting,
    Check::Fact(VersionCheck::OfficialTargets),
    Check::Fact(VersionCheck::PreflightOwner),
    Check::Forbid(
        LinePattern::Contains("python3 tests/ci/quality_route.py"),
        "release must not run the compatibility Python route",
    ),
    Check::Fact(VersionCheck::SourceQualityRoute),
    Check::Require(
        LinePattern::Contains("--bin cockpit-ci-verify-release-helper -- bind-release-source"),
        "release preflight must use the canonical immutable source identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        "--publish-handoff",
        "public acceptance must bind the publication handoff",
    ),
    Check::Require(
        LinePattern::GovernanceBinding,
        "release must retain the governance identity alongside the source route",
    ),
    Check::Forbid(
        LinePattern::Contains("--command"),
        "release workflow must not substitute an arbitrary verification command for canonical gates",
    ),
    Check::RequireLiteral(
        RepositoryInput::GateManifest,
        "\"workspace_format\"",
        "canonical repository manifest must retain rustfmt",
    ),
    Check::RequireLiteral(
        RepositoryInput::GateManifest,
        "\"workspace_clippy\"",
        "canonical repository manifest must retain Clippy",
    ),
    Check::RequireLiteral(
        RepositoryInput::GateManifest,
        "__workspace-package-tests",
        "canonical repository manifest must derive workspace package tests from cargo metadata",
    ),
    Check::ReleaseVersionRoute,
    Check::Fact(VersionCheck::ReleaseSourceIdentity),
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        r#"manifest["cargoLockSha256"] == sha256(&root.join("Cargo.lock"))?"#,
        "release identity must verify the actual Cargo.lock digest",
    ),
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        r#"manifest["commit"] == peeled"#,
        "release identity must verify the immutable tag commit",
    ),
    Check::CloseMode,
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        "repos/{repository}/releases/tags/{tag}",
        "release policy must inspect an existing provider Release",
    ),
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        "verify-provider-release",
        "existing provider Releases must be checked by the shared Rust identity verifier",
    ),
    Check::Require(
        LinePattern::Contains("provider-release-state"),
        "provider Release identity must be persisted for publish recovery",
    ),
    Check::Require(
        LinePattern::Contains("if: steps.release_identity.outputs.state == 'new'"),
        "publish must skip creation when the existing Release identity is reusable",
    ),
    Check::Require(
        LinePattern::Exact(
            "          tag_name: ${{ github.event.inputs.to_tag || github.ref_name }}",
        ),
        "publish must bind GitHub Release creation to the explicit recovery tag instead of the workflow ref",
    ),
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        "--provider-release-id",
        "handoff must bind the provider Release identity",
    ),
    Check::Require(
        LinePattern::Contains("actions/attest-build-provenance@"),
        "final candidate/handoff attestation must be defined",
    ),
    Check::Require(
        LinePattern::Contains("dist/release-manifest.json"),
        "published assets must include the canonical manifest",
    ),
    Check::Require(
        LinePattern::Contains("dist/Formula/ai-cockpit.rb"),
        "published assets must include the Formula",
    ),
    Check::Require(
        LinePattern::Contains(
            "needs: [build, aggregate, source_quality, release_policy, verify, smoke_homebrew, smoke_linux, smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight]",
        ),
        "publish must depend on every final gate, including typed preflight",
    ),
    Check::Require(
        LinePattern::Prefix("  publish_handoff:"),
        "handoff must be a separate post-publication job",
    ),
    Check::Require(
        LinePattern::SuffixThenSpace("publish_handoff:"),
        "post-publication handoff job must be addressable",
    ),
    Check::Require(
        LinePattern::SuffixThenSpace("adopter_acceptance:"),
        "post-release adopter acceptance job must be addressable",
    ),
    Check::Fact(VersionCheck::AcceptanceRecovery),
    Check::RequireLiteral(
        RepositoryInput::ReleasePreflight,
        r#""--post-release-acceptance""#,
        "resolver must receive the explicit post-release mode",
    ),
    Check::RequireLiteral(
        RepositoryInput::ReleasePreflight,
        r#""--reuse-run-id""#,
        "resolver must receive the reusable-run identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::ReleasePreflight,
        r#"if !value.is_empty()"#,
        "resolver must omit empty optional Contract and handoff values",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#"&run_id"#,
        "helper recovery must inspect the requested prior run",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        "name == expected_name",
        "helper recovery must require the exact prior-run artifact inventory",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        "helper_producer_identity_unavailable",
        "helper recovery must distinguish missing producer proof from unavailable bytes",
    ),
    Check::ForbidLiteral(
        RepositoryInput::HelperVerifier,
        r#""download""#,
        "helper recovery cannot fetch an executable without authenticated older producer proof",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""workflowName""#,
        "reused helper must be bound to the release workflow",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""headSha""#,
        "prior helper observation must retain the workflow run head",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""releaseToolJob": job"#,
        "prior helper observation must bind the successful build job",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#".args(["handoff", "--output"])"#,
        "compatibility must exercise the rebuilt helper handoff",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#"if workflow_sha == format!"#,
        "compatibility must use a distinct synthetic release commit",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#"post-release-helper-compatibility.json"#,
        "compatibility result must be persisted",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#"helper_handoff_protocol_incompatible"#,
        "compatibility failure must report the structured failure",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""remoteWrites": false"#,
        "compatibility result must declare no remote writes",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#".args(["--package", "cockpit-cli", "--bin", "cockpit-release"])"#,
        "helper repair must select only the release helper",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#"post-release-helper-repair.json"#,
        "helper repair result must be persisted",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""buildCount": 1"#,
        "helper repair result must record its build count",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""productPackagesRebuilt": false"#,
        "helper repair must not rebuild product packages",
    ),
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        r#"/releases/download/{tag}/"#,
        "public recovery must use immutable release asset URLs",
    ),
    Check::RequireLiteral(
        RepositoryInput::PublicDriver,
        r#""public-version-consistency","#,
        "native version driver must call the selected source version check",
    ),
    Check::RequireLiteral(
        RepositoryInput::PublicDriver,
        r#"fn restore_selected_handoff()"#,
        "manual public acceptance must restore the selected handoff",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#".arg(root.join("release-source"))"#,
        "public acceptance must use the selected immutable checkout",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""adopterAcceptance": "not_applicable""#,
        "first-release N-1 applicability must be explicit",
    ),
    Check::RequireLiteral(
        RepositoryInput::SourceStager,
        r#"publish(&mut runtime, &output, RUNTIME, true)?"#,
        "staging must restore the verified executable in the immutable checkout",
    ),
    Check::RequireLiteral(
        RepositoryInput::Aggregate,
        r#"workflow_head == github_sha"#,
        "aggregation must preserve workflow execution identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::Aggregate,
        r#"observed == release_source"#,
        "normal aggregation must bind the selected immutable source",
    ),
    Check::RequireLiteral(
        RepositoryInput::StagedAcceptance,
        r#"resume: matches!(env::var("RESUME_ACCEPTANCE").as_deref(), Ok("true"))"#,
        "staged acceptance must resume only from the validated restore decision",
    ),
    Check::ReleaseManifestWire,
    Check::Forbid(
        LinePattern::Any(&[
            "github.event_name == 'push'",
            "startsWith(github.ref, 'refs/tags/')",
        ]),
        "adopter acceptance must not retain an implicit tag-triggered post-publication path",
    ),
    Check::Fact(VersionCheck::ManualAcceptance),
    Check::Fact(VersionCheck::SourceStaging),
    Check::Fact(VersionCheck::TargetBuild),
    Check::Fact(VersionCheck::SourceAndRetry),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "release_source_revision",
        "immutable-tag recovery must validate the tag separately and plan governance against the current orchestration revision",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "head_revision",
        "immutable-tag recovery must validate the tag separately and plan governance against the current orchestration revision",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        "recovery_evidence_required",
        "immutable-tag recovery must validate the tag separately and plan governance against the current orchestration revision",
    ),
    Check::ForbidLiteral(
        RepositoryInput::Workflow,
        "\\\"cockpit-release\\\"",
        "release helper checksum extraction must not contain escaped quotes in Bash awk source",
    ),
    Check::CloseWriterBoundary,
    Check::AttestationPermission,
    Check::HandoffJobs,
    Check::Forbid(
        LinePattern::Any(&[
            "github.event_name == 'push'",
            "startsWith(github.ref, 'refs/tags/')",
        ]),
        "publish must not retain an implicit tag-triggered path",
    ),
    Check::Require(
        LinePattern::Contains("PUBLISH_EXISTING_TAG: 'false'"),
        "the retired historical release request must stay disabled",
    ),
    Check::Forbid(
        LinePattern::Contains("publish_existing_tag:"),
        "the workflow must not expose a retired historical release input",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_line_checks_preserve_the_legacy_pattern_boundaries() {
        use std::collections::BTreeMap;
        let fixtures: &[(&str, &[&str], &[&str])] = &[
            (
                "moving runner aliases are not allowed",
                &["# ubuntu-latest", "# windows-latest"],
                &["ubuntu-24.04"],
            ),
            (
                "retired macOS 13 runners are not allowed",
                &["macos-13-x64"],
                &["macos-15"],
            ),
            (
                "macOS 14 runner is in the deprecation window",
                &["macos-14"],
                &["macos-15"],
            ),
            (
                "workflow-wide permissions are not allowed",
                &["permissions:\t", "permissions: "],
                &[" permissions:", "permissions: read"],
            ),
            (
                "shell bootstrap installers are not part of release",
                &[
                    "run: curl x | sh",
                    "run: curl  |bash",
                    "run: curl a| bashful",
                ],
                &[
                    "curl | sh",
                    "curl x | env bash",
                    "curl x | tee | bash",
                    "curl|bash",
                ],
            ),
            (
                "release workflow must not mutate the external tap",
                &["homebrew-tap git push", "homebrew-tap contents: write"],
                &["git push homebrew-tap", "homebrew-tap git  push"],
            ),
            (
                "publication must use an explicit asset allowlist",
                &["files:dist/*", "files: \tdist/*\r", "files: b files:dist/*"],
                &["files: dist/*/other", "files: dist/* # note"],
            ),
            (
                "publication and attestation must use the target-bound SBOM allowlist",
                &["dist/*.spdx.json"],
                &["dist/*Xspdx.json", "dist/*.spdxXjson"],
            ),
            (
                "manual verification trigger is required",
                &["\tworkflow_dispatch: {}"],
                &["on: workflow_dispatch:"],
            ),
            (
                "implicit tag triggers are not allowed; publication requires explicit workflow dispatch",
                &["  push:\t"],
                &["  push: {}"],
            ),
            (
                "release jobs must not retain an implicit tag-event publication route",
                &[
                    "github.event_name == 'push'",
                    "startsWith(github.ref, 'refs/tags/')",
                ],
                &[
                    "githubXevent_name == 'push'",
                    "startsWith(github.ref,'refs/tags/')",
                ],
            ),
            (
                "macOS ARM release jobs must consume a prebuilt platform helper",
                &[
                    "artifact:macos-arm64",
                    "artifact: macos-arm64-x",
                    "artifact:\u{b}macos-arm64",
                ],
                &["artifact: macos-x64"],
            ),
            (
                "Windows release jobs must consume a prebuilt platform helper",
                &["artifact:\twindows-x86_64"],
                &["artifact: windows-arm64"],
            ),
            (
                "release jobs must not implicitly rebuild the release helper",
                &[
                    "cargo run --locked --package cockpit-release",
                    "cargo run --bin cockpit-release",
                    "cargo run --offline --bin cockpit-release",
                ],
                &[
                    "cargo run --offline --package cockpit-release",
                    "cargo run --bin= cockpit-release",
                ],
            ),
            (
                "SBOM action must not upload an orphan default artifact",
                &["upload-artifact: \tfalse", "upload-artifact:falsehood"],
                &["upload-artifact: true"],
            ),
            (
                "SBOM action must not publish an orphan default SBOM",
                &["upload-release-assets: false"],
                &["upload-release-assets: true"],
            ),
            (
                "each target SBOM must be bound to its packaged archive and executable",
                &[
                    "cockpit-release -- bind-sbom",
                    "tools/${{ matrix.helper_binary }} bind-build-sbom",
                ],
                &[
                    "cockpit-release -- bind-build-sbom",
                    "tools/${{ matrixXhelper_binary }} bind-build-sbom",
                ],
            ),
            (
                "checksums must be generated after all public assets exist",
                &[
                    "cockpit-release -- checksums",
                    "COCKPIT_RELEASE_BIN aggregate",
                    "COCKPIT_RELEASE_BIN\" --other aggregate",
                    "cockpit-ci-verify-release-helper\" aggregate-release-candidate",
                ],
                &[
                    "COCKPIT_RELEASE_BINaggregate",
                    "aggregate COCKPIT_RELEASE_BIN",
                    "cockpit-release -- checksum",
                ],
            ),
            (
                "version-specific temporary release exception must be absent",
                &[
                    "temporary_release_exception",
                    "temporaryReleaseException",
                    "temporary-direct-release",
                ],
                &["temporary_release-exception"],
            ),
            (
                "release must not run the compatibility Python route",
                &["python3 tests/ci/quality_route.py"],
                &["python3 tests/ci/quality_routeXpy"],
            ),
            (
                "release preflight must use the canonical immutable source identity",
                &["--bin cockpit-ci-verify-release-helper -- bind-release-source"],
                &["--bin cockpit-ci-verify-release-helper -- unbind-release-source"],
            ),
            (
                "release must retain the governance identity alongside the source route",
                &[
                    "release-governance-binding.json",
                    "release-governance-binding💡json",
                ],
                &[
                    "release-governance-bindingjson",
                    "release-governance-binding..json",
                ],
            ),
            (
                "release workflow must not substitute an arbitrary verification command for canonical gates",
                &["--command-line"],
                &["-- command"],
            ),
            (
                "downstream release jobs must not re-infer mode from raw dispatch flags",
                &[
                    "github\\.event\\.inputs\\.close_only needs\\.job",
                    "github\\Xevent\\Yinputs\\Zpost_release_acceptance needs\\!",
                    "github\\.event\\.inputs\\.publish_existing_tag needs\\.",
                ],
                &[
                    "github.event.inputs.close_only needs.job",
                    "github\\.event\\.inputs\\.close_only needs\\",
                    "github\\.event\\.inputs\\.other needs\\.job",
                ],
            ),
            (
                "provider Release identity must be persisted for publish recovery",
                &["provider-release-state"],
                &["provider-release-status"],
            ),
            (
                "publish must skip creation when the existing Release identity is reusable",
                &["if: steps.release_identity.outputs.state == 'new'"],
                &["if: steps.release_identity.outputs.state == 'old'"],
            ),
            (
                "publish must bind GitHub Release creation to the explicit recovery tag instead of the workflow ref",
                &["          tag_name: ${{ github.event.inputs.to_tag || github.ref_name }}"],
                &[
                    "         tag_name: ${{ github.event.inputs.to_tag || github.ref_name }}",
                    "          tag_name: ${{ github.event.inputs.to_tag || github.ref_name }}\r",
                ],
            ),
            (
                "final candidate/handoff attestation must be defined",
                &["actions/attest-build-provenance@"],
                &["actions/attest-build-provenance/"],
            ),
            (
                "published assets must include the canonical manifest",
                &["dist/release-manifest.json"],
                &["dist/release-manifestXjson"],
            ),
            (
                "published assets must include the Formula",
                &["dist/Formula/ai-cockpit.rb"],
                &["dist/Formula/ai-cockpitXrb"],
            ),
            (
                "publish must depend on every final gate, including typed preflight",
                &[
                    "needs: [build, aggregate, source_quality, release_policy, verify, smoke_homebrew, smoke_linux, smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight]",
                ],
                &[
                    "needs: [build, aggregate, source_quality, release_policy, verify, smoke_homebrew, smoke_linux, smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest]",
                ],
            ),
            (
                "handoff must be a separate post-publication job",
                &["  publish_handoff: anything"],
                &["   publish_handoff: anything"],
            ),
            (
                "post-publication handoff job must be addressable",
                &["  publish_handoff: "],
                &["  publish_handoff: other"],
            ),
            (
                "post-release adopter acceptance job must be addressable",
                &["  adopter_acceptance:\t"],
                &["  adopter_acceptance: other"],
            ),
            (
                "adopter acceptance must not retain an implicit tag-triggered post-publication path",
                &[
                    "github.event_name == 'push'",
                    "startsWith(github.ref, 'refs/tags/')",
                ],
                &[
                    "githubXevent_name == 'push'",
                    "startsWith(github.ref,'refs/tags/')",
                ],
            ),
            (
                "publish must not retain an implicit tag-triggered path",
                &[
                    "github.event_name == 'push'",
                    "startsWith(github.ref, 'refs/tags/')",
                ],
                &[
                    "githubXevent_name == 'push'",
                    "startsWith(github.ref,'refs/tags/')",
                ],
            ),
            (
                "the retired historical release request must stay disabled",
                &["PUBLISH_EXISTING_TAG: 'false'"],
                &["PUBLISH_EXISTING_TAG: 'true'"],
            ),
            (
                "the workflow must not expose a retired historical release input",
                &["publish_existing_tag:"],
                &["publish_existing_tags:"],
            ),
        ];
        let mut by_check = BTreeMap::new();
        for &(message, matches, misses) in fixtures {
            assert!(
                by_check.insert(message, (matches, misses)).is_none(),
                "duplicate boundary fixtures for: {message}"
            );
        }
        for check in CHECKS {
            let (pattern, message) = match check {
                Check::Require(pattern, message) | Check::Forbid(pattern, message) => {
                    (pattern, *message)
                }
                _ => continue,
            };
            let (matches, misses) = by_check.remove(message).unwrap_or_else(|| {
                panic!("missing boundary fixtures or duplicate check: {message}")
            });
            assert!(!matches.is_empty() && !misses.is_empty(), "{message}");
            for line in matches {
                assert!(pattern.matches(line), "{message}: missing {line:?}");
            }
            for line in misses {
                assert!(!pattern.matches(line), "{message}: unexpected {line:?}");
            }
        }
        assert!(
            by_check.is_empty(),
            "orphan line fixtures: {:?}",
            by_check.keys()
        );
    }

    #[test]
    fn release_source_policy_dispatches_structural_action_pinning() {
        let mut actions = CHECKS
            .iter()
            .filter(|check| matches!(check, Check::ActionReferences));
        let action = actions.next().expect("registered structural action check");
        assert!(actions.next().is_none());
        let check = |source: &str| {
            Policy {
                workflow: Path::new("release.yml"),
                root: PathBuf::new(),
                source: source.into(),
            }
            .check(action)
            .unwrap()
        };
        const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
        let source = format!(
            "jobs:\n  reusable:\n    uses: owner/repo/.github/workflows/build.yml@{PIN} \n  build:\n    steps:\n      - name: check\n        uses: 'owner/action@{PIN}' # approved\n      - uses: ./.github/actions/local\n      - run: |\n          uses: owner/not-an-action@main\n"
        );
        assert!(check(&source).is_none());
        for (reference, location) in [
            ("owner/action", "release job build step 1"),
            (
                "owner/repo/.github/workflows/build.yml",
                "release job reusable",
            ),
        ] {
            let altered =
                source.replace(&format!("{reference}@{PIN}"), &format!("{reference}@main"));
            assert_ne!(altered, source);
            let Some(Failure::Diagnostic(failure)) = check(&altered) else {
                panic!("structural pinning did not reject the moving reference at {location}");
            };
            assert!(failure.contains(location), "{failure}");
            assert!(failure.contains("full lowercase commit SHA"), "{failure}");
        }
    }

    #[test]
    fn source_lines_preserve_line_endings_for_diagnostics() {
        assert_eq!(
            source_lines("\u{feff}one\r\n\nthree").collect::<Vec<_>>(),
            ["one\r", "", "three"]
        );
    }

    #[test]
    fn parses_the_normal_release_permissions_and_handoff_jobs() {
        let workflow = "jobs:\n  build:\n    permissions:\n      id-token: read\n  publish:\n    permissions:\n      contents: write\n  publish_handoff:\n    steps:\n      - run: tools/cockpit-release handoff\n  post_release_helper:\n    steps:\n      - run: tools/cockpit-release handoff\n";
        assert!(!contents_write_outside_publish(workflow));
        assert!(!build_has_attest_permission(workflow));
        assert_eq!(handoff_jobs(workflow), ["publish_handoff"]);
        assert!(contents_write_outside_publish(
            &workflow.replace("  publish:", "  another:")
        ));
        assert!(build_has_attest_permission(
            &workflow.replace("id-token: read", "id-token: write")
        ));
        assert_eq!(
            handoff_jobs(&workflow.replace("  publish_handoff:", "  earlier:")),
            ["earlier"]
        );
    }

    #[test]
    fn apple_silicon_uses_the_scoped_build_without_entering_publication() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        let staged = workflow
            .split_once("\n  staged_intel_candidate:\n")
            .unwrap()
            .1
            .split_once("\n  attest_intel_candidate:\n")
            .unwrap()
            .0;
        for anchor in [
            "publish_target == 'x86_64-apple-darwin'",
            "publish_target == 'aarch64-apple-darwin'",
            "allows_publish == 'false'",
            "'macos-15-intel' || 'macos-15'",
            "contents: read",
            "RELEASE_ACCEPTANCE_TARGET: ${{ needs.release_input_preflight.outputs.publish_target }}",
            concat!(
                "- name: Build and package the verified macOS source\n",
                "        timeout-minutes: 60\n",
                r#"        run: '"$RUNNER_TEMP/release-intel-driver/release/cockpit-ci-release-close" scoped-macos-build'"#,
            ),
            "sbom-spdx-${{ needs.release_input_preflight.outputs.publish_target }}.json",
            concat!(
                "- name: Stage and inspect the digest-bound macOS distribution\n",
                r#"        run: '"$RUNNER_TEMP/release-intel-driver/release/cockpit-ci-release-close" scoped-macos-stage'"#,
            ),
        ] {
            assert!(staged.contains(anchor), "{anchor}");
        }
        let arm_staging_only = "if: needs.release_input_preflight.outputs.publish_target == 'aarch64-apple-darwin' && needs.release_input_preflight.outputs.allows_publish == 'false'";
        let (before_delivery_check, delivery) = staged
            .split_once("- name: Verify Apple Silicon delivery evidence")
            .unwrap();
        assert!(before_delivery_check.contains("-- intel-seal-staged"));
        let (delivery_check, upload) = delivery
            .split_once("- name: Deliver the verified Apple Silicon candidate")
            .unwrap();
        assert!(delivery_check.contains(arm_staging_only));
        assert!(delivery_check.contains("-- apple-silicon-delivery"));
        assert!(upload.contains(arm_staging_only));
        assert!(upload.contains(
            "name: apple-silicon-delivery-${{ github.run_id }}-${{ github.run_attempt }}"
        ));
        assert!(!upload.contains("always()"));
        assert!(!staged.contains("contents: write"));
        let attestation = workflow
            .split_once("\n  attest_intel_candidate:\n")
            .unwrap()
            .1
            .split_once("\n  publish_intel_release:\n")
            .unwrap()
            .0;
        assert!(attestation.contains("publish_target == 'x86_64-apple-darwin'"));
        let all_platforms = workflow
            .split_once("\n  build:\n")
            .unwrap()
            .1
            .split_once("\n  source_quality:\n")
            .unwrap()
            .0;
        assert!(all_platforms.contains("publish_target == ''"));
    }

    #[test]
    fn scoped_publication_permission_requires_the_existing_intel_guard() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        assert!(!contents_write_outside_publish(workflow));
        let unguarded = workflow.replace(
            "      needs.release_input_preflight.outputs.allows_publish == 'true'\n    needs: [release_input_preflight, staged_intel_candidate, attest_intel_candidate]",
            "      true\n    needs: [release_input_preflight, staged_intel_candidate, attest_intel_candidate]",
        );
        assert_ne!(workflow, unguarded);
        assert!(contents_write_outside_publish(&unguarded));
        let (before_smoke, after_smoke) = workflow
            .split_once("\n  smoke_windows:\n")
            .expect("committed Release Windows smoke job");
        let (smoke, later) = after_smoke
            .split_once("\n  staged_adopter_acceptance:\n")
            .expect("next Release job");
        let permission = "    permissions:\n      contents: read";
        assert_eq!(smoke.matches(permission).count(), 1);
        let smoke = smoke.replacen(permission, "    permissions:\n      contents: write", 1);
        let non_publication = format!(
            "{before_smoke}\n  smoke_windows:\n{smoke}\n  staged_adopter_acceptance:\n{later}"
        );
        assert!(contents_write_outside_publish(&non_publication));
    }

    fn replace_close_step(workflow: &str, id: &str, old: &str, new: &str) -> String {
        let anchor = format!("\n        id: {id}\n");
        assert_eq!(
            workflow.matches(&anchor).count(),
            1,
            "unique close step {id}"
        );
        let (before, after) = workflow.split_once(&anchor).unwrap();
        let end = after
            .find("\n      - ")
            .map_or(after.len(), |index| index + 1);
        let (step, remaining) = after.split_at(end);
        assert_eq!(
            step.matches(old).count(),
            1,
            "mutation did not match {id}: {old}"
        );
        format!("{before}{anchor}{}{remaining}", step.replacen(old, new, 1))
    }

    #[test]
    fn release_close_rejects_alternate_writers_and_a_successful_pending_exit() {
        let workflow =
            include_str!("../../../../../../.github/workflows/release.yml").replace("\r\n", "\n");
        let fixture = tempfile::tempdir().unwrap();
        let root: &::std::path::Path = fixture.path();
        let path = root.join(".github/workflows/release.yml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let check = |source: &str| {
            fs::write(&path, source).unwrap();
            Policy::new(&path).unwrap().close_writer_boundary().unwrap()
        };
        assert_eq!(check(&workflow), None);
        let pending = "      - name: Close is pending without a Rust writer; rerun the close job\n";
        let substituted = workflow.replacen(
            pending,
            "      - name: Alternate receipt writer\n        run: printf placeholder\n      - name: Close is pending without a Rust writer; rerun the close job\n",
            1,
        );
        assert_ne!(substituted, workflow);
        assert!(check(&substituted).is_some());
        let success = replace_close_step(
            &workflow,
            "close_writer_unavailable",
            "        run: /usr/bin/false\n",
            "        run: /usr/bin/true\n",
        );
        assert_ne!(success, workflow);
        assert!(check(&success).is_some());
        let tolerated = workflow.replacen(
            pending,
            concat!(
                "      - name: Close is pending without a Rust writer; rerun the close job\n",
                "        continue-on-error: true\n",
            ),
            1,
        );
        assert_ne!(tolerated, workflow);
        assert!(check(&tolerated).is_some());
        let changed_restore = workflow.replacen(
            "github.run_attempt > 1 && (steps.close_writer.outcome == 'success'",
            "(steps.close_writer.outcome == 'success'",
            1,
        );
        assert_ne!(changed_restore, workflow);
        assert!(check(&changed_restore).is_some());
    }
    #[test]
    fn release_close_preserves_the_ordered_writer_and_validator_authority() {
        let workflow =
            include_str!("../../../../../../.github/workflows/release.yml").replace("\r\n", "\n");
        let validate = cockpit_verification::workflow_structure::validate_release_close_writer;
        assert_eq!(validate(&workflow), Ok(()));
        for (old, new) in [
            (
                "name: Verify the installed close writer bytes against the producer",
                "name: Verify staged native writer bytes",
            ),
            (
                "          path: ${{ runner.temp }}/release-close/\n          if-no-files-found: error\n          retention-days: 30",
                "          path: ${{ runner.temp }}/release-close/\n          if-no-files-found: error\n          retention-days: 14",
            ),
            ("id: close_writer_identity", "id: 'close_writer_identity'"),
            ("id: close_writer_probed", "'id': close_writer_probed"),
            ("run: /usr/bin/false", "run: '/usr/bin/false'"),
        ] {
            let equivalent = if old == "run: /usr/bin/false" {
                replace_close_step(&workflow, "close_writer_unavailable", old, new)
            } else {
                workflow.replacen(old, new, 1)
            };
            assert_ne!(equivalent, workflow);
            assert_eq!(validate(&equivalent), Ok(()), "{old}");
        }
        for (old, new) in [
            (
                "- name: Create the identity-bound release lifecycle handoff",
                "- name: Close is pending without a Rust writer; rerun the close job",
            ),
            (
                "- name: Create the identity-bound release lifecycle handoff",
                "- name: Create the identity-bound release lifecycle handoff\n        if: always() && steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'",
            ),
            (
                "governance_contract_digest: ${{ steps.resolve.outputs.contract_digest }}",
                "governance_contract_digest: ${{ steps.resolve.outputs.source_contract_digest }}",
            ),
            (
                "plan_mode: ${{ steps.resolve.outputs.plan_mode }}",
                "plan_mode: ${{ github.event.inputs.source_only_preview && 'normal_release' || steps.resolve.outputs.plan_mode }}",
            ),
            (
                "      plan_mode: ${{ steps.resolve.outputs.plan_mode }}\n",
                "",
            ),
            (
                "id: resolve\n        shell: bash",
                "id: resolve\n        continue-on-error: true\n        shell: bash",
            ),
            (
                "id: resolve\n        shell: bash",
                "id: resolve\n        if: success()\n        shell: bash",
            ),
            (
                "id: resolve\n        shell: bash",
                "id: resolve\n        shell: sh",
            ),
            (
                "          INPUT_SOURCE_ONLY_PREVIEW: ${{ github.event.inputs.source_only_preview || 'false' }}\n          INPUT_RECOVERY_EVIDENCE_PATH:",
                "          INPUT_SOURCE_ONLY_PREVIEW: 'false'\n          INPUT_RECOVERY_EVIDENCE_PATH:",
            ),
            (
                "close_writer_sha256: ${{ steps.close_writer_identity.outputs.sha256 }}",
                "close_writer_sha256: ${{ steps.resolve.outputs.sha256 }}",
            ),
            (
                "close_writer_attempt: ${{ steps.close_writer_identity.outputs.attempt }}",
                "close_writer_attempt: ${{ github.run_attempt }}",
            ),
            (
                "name: release-close-writer-${{ github.run_id }}-${{ needs.release_input_preflight.outputs.close_writer_attempt }}",
                "name: release-close-writer-${{ github.run_id }}-${{ github.run_attempt }}",
            ),
            (
                "ref: ${{ github.workflow_sha }}\n          path: target/release-close-writer-source",
                "ref: ${{ github.sha }}\n          path: target/release-close-writer-source",
            ),
            (
                "ref: ${{ github.workflow_sha }}\n          path: target/release-close-writer-local-source",
                "ref: ${{ github.sha }}\n          path: target/release-close-writer-local-source",
            ),
            (
                "deadline-preflight/release/cockpit-ci-release-close-deadline\" 900 --",
                "deadline-preflight/release/cockpit-ci-release-close-deadline\" 899 --",
            ),
            (
                "deadline-fallback/release/cockpit-ci-release-close-deadline\" 900 --",
                "deadline-fallback/release/cockpit-ci-release-close-deadline\" 901 --",
            ),
            (
                "exec \"$RELEASE_CLOSE_DEADLINE\" 900 --",
                "exec \"$RELEASE_CLOSE_DEADLINE\" 901 --",
            ),
            (
                "-a ! -L \"$RUNNER_TEMP/release-close-writer-download/cockpit-ci-release-close\"",
                "-a -f \"$RUNNER_TEMP/release-close-writer-download/cockpit-ci-release-close\"",
            ),
            (
                "-a ! -L \"$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged\"",
                "-a -f \"$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged\"",
            ),
            (
                "shell: '/usr/bin/sha256sum --strict --check \"{0}\"'",
                "shell: bash",
            ),
            (
                "${{ needs.release_input_preflight.outputs.close_writer_sha256 }}  ${{ runner.temp }}/release-close-writer/release/.cockpit-ci-release-close.staged",
                "${{ needs.release_input_preflight.outputs.close_writer_sha256 }}  ${{ runner.temp }}/release-close-writer-download/cockpit-ci-release-close",
            ),
            (
                "id: close_writer_probed\n        if: success() && !cancelled() && steps.close_writer_staged_checksum.outcome == 'success'",
                "id: close_writer_probed\n        if: success() && !cancelled() && steps.close_writer_staged_mode.outcome == 'success'",
            ),
            (
                "id: close_writer_restored\n        if: success() && !cancelled() && steps.close_writer_probed.outcome == 'success'",
                "id: close_writer_restored\n        if: success() && steps.close_writer_probed.outcome == 'success'",
            ),
            (
                "VALIDATOR_BUILD: ${{ steps.close_validator.outcome }}",
                "VALIDATOR_BUILD: success",
            ),
            (
                "id: close_writer_unavailable\n        if: always()",
                "id: close_writer_unavailable\n        if: success()",
            ),
            (
                "id: close_writer_unavailable",
                "id: close_writer_unavailable\n        'id': not_pending",
            ),
            (
                "id: close_writer_unavailable",
                "id: close_writer_unavailable\n        shell: bash",
            ),
            (
                "        run: /usr/bin/false\n",
                "        run: /usr/bin/false\n      - name: Unregistered close input\n        uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1\n",
            ),
            (
                "        run: /usr/bin/false\n",
                "        run: /usr/bin/false\n      - name: Unregistered close command\n        run: /usr/bin/true\n",
            ),
        ] {
            let changed = if old.contains("sha256sum --strict --check") {
                replace_close_step(&workflow, "close_writer_staged_checksum", old, new)
            } else if old.contains("run: /usr/bin/false") {
                replace_close_step(&workflow, "close_writer_unavailable", old, new)
            } else {
                workflow.replacen(old, new, 1)
            };
            assert_ne!(changed, workflow, "mutation did not match: {old}");
            assert!(validate(&changed).is_err(), "accepted invalid close: {old}");
        }
    }
}
