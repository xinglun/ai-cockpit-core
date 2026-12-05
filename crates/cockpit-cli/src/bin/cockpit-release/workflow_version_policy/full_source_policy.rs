use std::{
    env, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, Output, Stdio},
    thread,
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
    Require(&'static str, &'static str),
    Forbid(&'static str, &'static str),
    RequireLiteral(RepositoryInput, &'static str, &'static str),
    ForbidLiteral(RepositoryInput, &'static str, &'static str),
    Fact(VersionCheck),
    ActionReferences,
    ContentsPermission,
    AttestationPermission,
    CloseMode,
    CloseSyntax,
    HandoffJobs,
}

#[derive(Clone, Copy)]
enum Search {
    Ripgrep,
    GnuGrep,
}

impl Search {
    fn current() -> Self {
        if env::var_os("PATH").is_some_and(|path| {
            env::split_paths(&path).any(|directory| is_executable(&directory.join("rg")))
        }) {
            Self::Ripgrep
        } else {
            Self::GnuGrep
        }
    }

    fn run(self, path: &Path, pattern: &str, mode: SearchMode) -> io::Result<Output> {
        let (program, args): (_, &[_]) = match (self, mode) {
            (Self::Ripgrep, SearchMode::Lines) => ("rg", &["-n", "--pcre2", "--"]),
            (Self::GnuGrep, SearchMode::Lines) => ("grep", &["-nP", "--"]),
            (Self::Ripgrep, SearchMode::Extract) => ("rg", &["-oP"]),
            (Self::GnuGrep, SearchMode::Extract) => ("grep", &["-oP"]),
        };
        Command::new(program)
            .args(args)
            .arg(pattern)
            .arg(path)
            .output()
    }
}

#[derive(Clone, Copy)]
enum SearchMode {
    Lines,
    Extract,
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file() || path.with_extension("exe").is_file()
}

enum Failure {
    Diagnostic(String),
    Reported,
}

struct Policy<'a> {
    workflow: &'a Path,
    root: PathBuf,
    search: Search,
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
            search: Search::current(),
        })
    }

    fn check(&self, check: &Check) -> io::Result<Option<Failure>> {
        let result = match *check {
            Check::Require(pattern, message) => {
                Ok((!self.search_matches(pattern)?).then(|| message.to_owned()))
            }
            Check::Forbid(pattern, message) => {
                if self.search_matches(pattern)? {
                    let err = io::stderr();
                    let mut err = err.lock();
                    writeln!(err, "policy failure: {message}")?;
                    let repeated = self.search.run(self.workflow, pattern, SearchMode::Lines)?;
                    err.write_all(&repeated.stdout)?;
                    err.write_all(&repeated.stderr)?;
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
            Check::Fact(fact) => Ok(fact.first_failure(&fs::read(self.workflow)?)),
            Check::ActionReferences => self.action_references(),
            Check::ContentsPermission => Ok(contents_write_outside_publish(&fs::read_to_string(
                self.workflow,
            )?)
            .then(|| "only general publication and guarded scoped Intel publication may receive contents write".to_owned())),
            Check::AttestationPermission => Ok(build_has_attest_permission(&fs::read_to_string(
                self.workflow,
            )?)
            .then(|| "build jobs must not receive attestation write permissions".to_owned())),
            Check::CloseMode => self.close_mode(),
            Check::CloseSyntax => self.close_syntax(),
            Check::HandoffJobs => self.handoff_jobs(),
        }?;
        Ok(result.map(Failure::Diagnostic))
    }

    fn search_matches(&self, pattern: &str) -> io::Result<bool> {
        let result = self.search.run(self.workflow, pattern, SearchMode::Lines)?;
        io::stderr().write_all(&result.stderr)?;
        Ok(result.status.success())
    }

    fn fixed_matches(&self, input: RepositoryInput, marker: &str) -> io::Result<bool> {
        let result = Command::new("grep")
            .args(["-Fq", "--", marker])
            .arg(input.path(self.workflow, &self.root))
            .output()?;
        io::stderr().write_all(&result.stderr)?;
        Ok(result.status.success())
    }

    fn action_references(&self) -> io::Result<Option<String>> {
        let output = self.search.run(
            self.workflow,
            r"^\s*-\s*uses:\s*[^@]+@\K[^[:space:]]+",
            SearchMode::Extract,
        )?;
        io::stderr().write_all(&output.stderr)?;
        for reference in output.stdout.split_inclusive(|byte| *byte == b'\n') {
            let Some(reference) = reference.strip_suffix(b"\n") else {
                continue;
            };
            if reference.len() != 40
                || !reference
                    .iter()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
            {
                return Ok(Some(format!(
                    "action reference is not a full lowercase commit SHA: {}",
                    String::from_utf8_lossy(reference),
                )));
            }
        }
        Ok(None)
    }

    fn close_mode(&self) -> io::Result<Option<String>> {
        let workflow = fs::read_to_string(self.workflow)?;
        let exports = workflow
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

    fn close_syntax(&self) -> io::Result<Option<String>> {
        let workflow = fs::read_to_string(self.workflow)?;
        if let Some(message) = release_close_shell_exception_violation(&workflow) {
            return Ok(Some(message));
        }
        let Some(script) = extract_close_shell(&workflow) else {
            return Ok(Some(
                "release close embedded Bash is not syntactically valid".to_owned(),
            ));
        };
        let mut parser = Command::new("bash")
            .args(["-n", "/dev/fd/0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let input = parser
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("Bash parser input pipe was not created"))?;
        let output = thread::scope(|scope| {
            let writer = scope.spawn(move || {
                let mut input = input;
                match input.write_all(script.as_bytes()) {
                    Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
                    result => result,
                }
            });
            let parsed = parser.wait_with_output();
            writer
                .join()
                .map_err(|_| io::Error::other("Bash parser input writer panicked"))??;
            parsed
        })?;
        io::stdout().write_all(&output.stdout)?;
        let err = io::stderr();
        let mut err = err.lock();
        for line in output.stderr.split_inclusive(|byte| *byte == b'\n') {
            if let Some(body) = line.strip_prefix(b"/dev/fd/0:") {
                err.write_all(b"/dev/fd/63:")?;
                err.write_all(body)?;
            } else {
                err.write_all(line)?;
            }
        }
        Ok((!output.status.success())
            .then(|| "release close embedded Bash is not syntactically valid".to_owned()))
    }

    fn handoff_jobs(&self) -> io::Result<Option<String>> {
        let workflow = fs::read_to_string(self.workflow)?;
        let jobs = handoff_jobs(&workflow);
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
        cockpit_release::workflow_targets::check_release_timeouts(&fs::read_to_string(workflow)?)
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

fn release_close_shell_exception_violation(workflow: &str) -> Option<String> {
    use sha2::{Digest, Sha256};

    const BOTH_FAILED: &str = "steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'";
    const EXCEPTIONS: [(&str, &str, &str); 4] = [
        (
            "Restore close inputs from a completed acceptance run",
            "needs.release_input_preflight.outputs.plan_mode == 'close_only' && steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'",
            "ae46d0c024412f21ab9cb076743617d4889201921c23781bad9bc5c097a610dd",
        ),
        (
            "Restore missing close inputs on rerun",
            "github.run_attempt > 1 && steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'",
            "2c2be69bd24b13f6e705a19be470745f2ef4d9a02e0393ef8e612b57b269d51a",
        ),
        (
            "Write release close receipt",
            "steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'",
            "766bc928d6b6448d85a103b9ef339a76a866d5871d10c405b154321001d5b000",
        ),
        (
            "Fail when the close receipt is not passed",
            "always() && steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'",
            "8dc22311e9a83df6a1c5679586170bc441b2feea85cc3c58beeebea395b97da1",
        ),
    ];
    const PREPARATION: [(&str, &str); 2] = [
        (
            "Verify the producer-bound close evidence writer",
            "38ee401f952235c51e5cf39d58ee3e7ca86050df0d2cda5341a3bd3067bfca49",
        ),
        (
            "Build the release close validator",
            "b678acc17aef716f91f152b367cf2a2fdc152206f77e18c0d89904255a7a9aba",
        ),
    ];
    const NATIVE: [(&str, &str); 5] = [
        (
            "Build and probe the independent release close evidence writer",
            "timeout 900 cargo run --locked --release --manifest-path target/release-close-writer-local-source/tests/ci/gate-plan-artifact/Cargo.toml --bin cockpit-ci-release-close -- probe-writer",
        ),
        (
            "Restore completed acceptance evidence with Rust",
            "'\"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close\" restore-recovery'",
        ),
        (
            "Restore previous-attempt close evidence with Rust",
            "'\"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close\" restore-rerun'",
        ),
        (
            "Write release close evidence with Rust",
            "'\"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close\" write'",
        ),
        (
            "Check the persisted release close evidence with Rust",
            "'\"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close\" require-passed'",
        ),
    ];

    const WRITER_ROUTES: [(&str, &str, Option<&str>); 9] = [
        (
            "Download the same-run release close evidence writer",
            "needs.release_input_preflight.outputs.close_writer_sha256 != '' && needs.release_input_preflight.outputs.close_writer_attempt != ''",
            Some("close_writer_download"),
        ),
        (
            "Verify the producer-bound close evidence writer",
            "steps.close_writer_download.outcome == 'success'",
            Some("close_writer_restored"),
        ),
        (
            "Checkout immutable workflow source for the local close writer",
            "steps.close_rust.outcome == 'success' && steps.close_writer_restored.outcome != 'success'",
            Some("close_writer_local_source"),
        ),
        (
            "Build and probe the independent release close evidence writer",
            "steps.close_writer_local_source.outcome == 'success'",
            Some("close_writer"),
        ),
        (
            "Restore completed acceptance evidence with Rust",
            "needs.release_input_preflight.outputs.plan_mode == 'close_only' && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')",
            None,
        ),
        (
            "Restore previous-attempt close evidence with Rust",
            "github.run_attempt > 1 && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')",
            None,
        ),
        (
            "Build the release close validator",
            "steps.close_rust.outcome == 'success'",
            Some("close_validator"),
        ),
        (
            "Write release close evidence with Rust",
            "(steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')",
            None,
        ),
        (
            "Check the persisted release close evidence with Rust",
            "always() && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')",
            None,
        ),
    ];

    let mut steps = Vec::<(&str, &str, Vec<&str>)>::new();
    for (job, line) in workflow_job_lines(workflow) {
        if let Some(header) = line.strip_prefix("      - ") {
            steps.push((job, header, Vec::new()));
        } else if let Some((step_job, _, fields)) = steps.last_mut()
            && *step_job == job
            && (line.is_empty() || line.starts_with("        "))
        {
            fields.push(line);
        }
    }

    let mut restored_writer_seen = false;
    let mut local_writer_seen = false;
    let mut route_counts = [0; 9];
    let mut counts = [0; 4];
    let mut native_counts = [0; 5];
    let mut preparation_counts = [0; 2];
    for (job, header, fields) in steps {
        let name = header.strip_prefix("name: ").unwrap_or("");
        let mut runs = header.strip_prefix("run: ").into_iter().chain(
            fields
                .iter()
                .filter_map(|line| line.strip_prefix("        run: ")),
        );
        let run = runs.next();
        let duplicate_run = runs.next().is_some();
        let mut guards = fields
            .iter()
            .filter_map(|line| line.strip_prefix("        if: "));
        let guard = guards.next();
        let duplicate_guard = guards.next().is_some();
        let digest = || {
            let script = fields
                .iter()
                .skip_while(|line| **line != "        run: |")
                .skip(1)
                .take_while(|line| line.is_empty() || line.starts_with("          "))
                .map(|line| line.strip_prefix("          ").unwrap_or(line))
                .collect::<Vec<_>>()
                .join("\n");
            let script = script.trim_end_matches('\n');
            format!("{:x}", Sha256::digest(script.as_bytes()))
        };
        let failure =
            || format!("release close shell exception outside its approved scope: {job}/{header}");
        if job == "release_close"
            && (name.is_empty() && !header.starts_with("uses: ")
                || fields.iter().any(|line| {
                    line.strip_prefix("        ")
                        .filter(|field| !field.starts_with(char::is_whitespace))
                        .and_then(|field| field.split_once(':'))
                        .is_some_and(|(key, _)| {
                            ![
                                "id",
                                "if",
                                "continue-on-error",
                                "uses",
                                "with",
                                "shell",
                                "env",
                                "run",
                            ]
                            .contains(&key)
                        })
                }))
        {
            return Some(failure());
        }
        if job == "release_close"
            && let Some(index) = WRITER_ROUTES.iter().position(|entry| entry.0 == name)
        {
            let (_, expected_guard, identity) = WRITER_ROUTES[index];
            let identities = fields
                .iter()
                .filter_map(|line| line.strip_prefix("        id: "));
            if guard != Some(expected_guard) || duplicate_guard || !identities.eq(identity) {
                return Some(failure());
            }
            route_counts[index] += 1;
            restored_writer_seen |= identity == Some("close_writer_restored");
            local_writer_seen |= identity == Some("close_writer");
        }
        if let Some(index) = EXCEPTIONS.iter().position(|entry| entry.0 == name) {
            let (_, expected_guard, expected_body) = EXCEPTIONS[index];
            let shell = fields
                .iter()
                .filter_map(|line| line.strip_prefix("        shell: "));
            if job != "release_close"
                || !restored_writer_seen
                || !local_writer_seen
                || guard != Some(expected_guard)
                || duplicate_guard
                || run != Some("|")
                || duplicate_run
                || !shell.eq(["bash"])
                || digest() != expected_body
            {
                return Some(failure());
            }
            counts[index] += 1;
        } else if (guard.is_some_and(|value| value.contains(BOTH_FAILED)))
            || (job != "release_close"
                && run == Some("|")
                && EXCEPTIONS.iter().any(|entry| entry.2 == digest()))
        {
            return Some(failure());
        } else if job == "release_close" && run.is_some() {
            if let Some(index) = PREPARATION.iter().position(|entry| entry.0 == name) {
                if run != Some("|") || duplicate_run || digest() != PREPARATION[index].1 {
                    return Some(failure());
                }
                preparation_counts[index] += 1;
            } else if let Some(index) = NATIVE
                .iter()
                .position(|entry| name == entry.0 && run == Some(entry.1))
            {
                if duplicate_run || fields.iter().any(|line| line.starts_with("        shell:")) {
                    return Some(failure());
                }
                native_counts[index] += 1;
            } else {
                return Some(failure());
            }
        }
    }

    (counts != [1; 4] || preparation_counts != [1; 2] || native_counts != [1; 5]
        || route_counts != [1; 9])
        .then(|| "release close shell exception requires the exact four guarded steps and their Rust paths".into())
}

fn extract_close_shell(workflow: &str) -> Option<String> {
    let mut lines = workflow
        .lines()
        .skip_while(|line| *line != "      - name: Write release close receipt")
        .skip(1)
        .take_while(|line| !line.starts_with("      - "))
        .skip_while(|line| *line != "        run: |")
        .skip(1)
        .take_while(|line| !line.starts_with("      - name:"))
        .map(|line| line.strip_prefix("          ").unwrap_or(line))
        .peekable();
    lines.peek()?;
    let mut shell = lines.collect::<Vec<_>>().join("\n");
    shell.push('\n');
    Some(shell)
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
        "ubuntu-latest|windows-latest",
        "moving runner aliases are not allowed",
    ),
    Check::Forbid("macos-13", "retired macOS 13 runners are not allowed"),
    Check::Forbid("macos-14", "macOS 14 runner is in the deprecation window"),
    Check::Forbid(
        "^\\s*uses:\\s*[^#]+@(v[0-9]|stable|main|master)(?:\\s|$)",
        "actions must be pinned to full commit SHAs",
    ),
    Check::Forbid(
        "^permissions:\\s*$",
        "workflow-wide permissions are not allowed",
    ),
    Check::Forbid(
        "curl\\s+[^|]+\\|\\s*(sh|bash)",
        "shell bootstrap installers are not part of release",
    ),
    Check::Forbid(
        "homebrew-tap.*(git push|contents: write)",
        "release workflow must not mutate the external tap",
    ),
    Check::Forbid(
        "files:\\s*dist/\\*\\s*$",
        "publication must use an explicit asset allowlist",
    ),
    Check::Forbid(
        "dist/\\*\\.spdx\\.json",
        "publication and attestation must use the target-bound SBOM allowlist",
    ),
    Check::ActionReferences,
    Check::ContentsPermission,
    Check::Require(
        "^\\s*workflow_dispatch:",
        "manual verification trigger is required",
    ),
    Check::Forbid(
        "^\\s*push:\\s*$",
        "implicit tag triggers are not allowed; publication requires explicit workflow dispatch",
    ),
    Check::Forbid(
        "github\\.event_name == 'push'|startsWith\\(github\\.ref, 'refs/tags/'\\)",
        "release jobs must not retain an implicit tag-event publication route",
    ),
    Check::Fact(VersionCheck::BuildPrerequisites),
    Check::Require(
        "artifact:[[:space:]]*macos-arm64",
        "macOS ARM release jobs must consume a prebuilt platform helper",
    ),
    Check::Require(
        "artifact:[[:space:]]*windows-x86_64",
        "Windows release jobs must consume a prebuilt platform helper",
    ),
    Check::Forbid(
        "cargo run (--locked --package cockpit-release|.*--bin cockpit-release)",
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
        "upload-artifact:[[:space:]]*false",
        "SBOM action must not upload an orphan default artifact",
    ),
    Check::Require(
        "upload-release-assets:[[:space:]]*false",
        "SBOM action must not publish an orphan default SBOM",
    ),
    Check::Require(
        "(cockpit-release -- bind-sbom|tools/\\$\\{\\{ matrix\\.helper_binary \\}\\} bind-build-sbom)",
        "each target SBOM must be bound to its packaged archive and executable",
    ),
    Check::Require(
        "(cockpit-release -- checksums|COCKPIT_RELEASE_BIN.* aggregate|tools/cockpit-release ci-aggregate --dist dist)",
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
        "temporary_release_exception|temporaryReleaseException|temporary-direct-release",
        "version-specific temporary release exception must be absent",
    ),
    Check::Fact(VersionCheck::StagedSourcePlan),
    Check::Fact(VersionCheck::OfficialTargets),
    Check::Fact(VersionCheck::PreflightOwner),
    Check::Forbid(
        "python3 tests/ci/quality_route\\.py",
        "release must not run the compatibility Python route",
    ),
    Check::Fact(VersionCheck::SourceQualityRoute),
    Check::Require(
        "--bin cockpit-ci-verify-release-helper -- bind-release-source",
        "release preflight must use the canonical immutable source identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        "--publish-handoff",
        "public acceptance must bind the publication handoff",
    ),
    Check::Require(
        "release-governance-binding.json",
        "release must retain the governance identity alongside the source route",
    ),
    Check::Forbid(
        "--command",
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
    Check::Require(
        "__release-source-quality-preflight workspace-versions",
        "source quality must call the selected workspace metadata check",
    ),
    Check::RequireLiteral(
        RepositoryInput::PlanAdapter,
        r#".args(["metadata", "--locked", "--format-version", "1"])"#,
        "source quality must gate locked workspace metadata",
    ),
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
    Check::Forbid(
        "github\\\\.event\\\\.inputs\\\\.(publish_existing_tag|post_release_acceptance|close_only).*needs\\\\.",
        "downstream release jobs must not re-infer mode from raw dispatch flags",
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
        "provider-release-state",
        "provider Release identity must be persisted for publish recovery",
    ),
    Check::Require(
        "if: steps.release_identity.outputs.state == 'new'",
        "publish must skip creation when the existing Release identity is reusable",
    ),
    Check::Require(
        "^          tag_name: \\$\\{\\{ github\\.event\\.inputs\\.to_tag \\|\\| github\\.ref_name \\}\\}$",
        "publish must bind GitHub Release creation to the explicit recovery tag instead of the workflow ref",
    ),
    Check::RequireLiteral(
        RepositoryInput::HandoffDriver,
        "--provider-release-id",
        "handoff must bind the provider Release identity",
    ),
    Check::Require(
        "actions/attest-build-provenance@",
        "final candidate/handoff attestation must be defined",
    ),
    Check::Require(
        "dist/release-manifest\\.json",
        "published assets must include the canonical manifest",
    ),
    Check::Require(
        "dist/Formula/ai-cockpit\\.rb",
        "published assets must include the Formula",
    ),
    Check::Require(
        "needs: \\[build, aggregate, source_quality, release_policy, verify, smoke_homebrew, smoke_linux, smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight\\]",
        "publish must depend on every final gate, including typed preflight",
    ),
    Check::Require(
        "^  publish_handoff:",
        "handoff must be a separate post-publication job",
    ),
    Check::Require(
        "publish_handoff:[[:space:]]*$",
        "post-publication handoff job must be addressable",
    ),
    Check::Require(
        "adopter_acceptance:[[:space:]]*$",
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
        "helper restoration must use the requested prior run",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#"artifact["expired"] == false && artifact["name"] == ARTIFACT"#,
        "helper restoration must require the exact live artifact",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""workflowName""#,
        "reused helper must be bound to the release workflow",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""headSha""#,
        "reused helper must retain workflow revision identity",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#""releaseToolJob": job"#,
        "reused helper receipt must bind the successful build job",
    ),
    Check::RequireLiteral(
        RepositoryInput::HelperVerifier,
        r#".args(["handoff", "--output"])"#,
        "compatibility must exercise the restored helper handoff",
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
        r#""buildCount": u32::from(repair_applied)"#,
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
    Check::Require(
        r#"cockpit-ci-release-close" verify-version"#,
        "public version consistency must call the native verified workflow driver",
    ),
    Check::Require(
        "tests/ci/repository_gate_manifest\\.json",
        "release workflow must bind all repository policy gates",
    ),
    Check::Forbid(
        "github\\.event_name == 'push'|startsWith\\(github\\.ref, 'refs/tags/'\\)",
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
    Check::CloseSyntax,
    Check::AttestationPermission,
    Check::HandoffJobs,
    Check::Forbid(
        "github\\.event_name == 'push'|startsWith\\(github\\.ref, 'refs/tags/'\\)",
        "publish must not retain an implicit tag-triggered path",
    ),
    Check::Require(
        "PUBLISH_EXISTING_TAG: 'false'",
        "the retired historical release request must stay disabled",
    ),
    Check::Forbid(
        "publish_existing_tag:",
        "the workflow must not expose a retired historical release input",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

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
        let workflow = include_str!("../../../../../../.github/workflows/release.yml");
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
            "cargo build --locked --release --package cockpit-cli --bin ai-cockpit --target \"$RELEASE_ACCEPTANCE_TARGET\"",
            "sbom-spdx-${{ needs.release_input_preflight.outputs.publish_target }}.json",
            "--target-build-source release-source --output dist",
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
        let workflow = include_str!("../../../../../../.github/workflows/release.yml");
        assert!(!contents_write_outside_publish(workflow));
        let unguarded = workflow.replace(
            "      needs.release_input_preflight.outputs.allows_publish == 'true'\n    needs: [release_input_preflight, staged_intel_candidate, attest_intel_candidate]",
            "      true\n    needs: [release_input_preflight, staged_intel_candidate, attest_intel_candidate]",
        );
        assert_ne!(workflow, unguarded);
        assert!(contents_write_outside_publish(&unguarded));
        let non_publication = workflow.replace(
            "    needs: [aggregate, verify, release_input_preflight, release_tools]\n    runs-on: windows-2025\n    permissions:\n      contents: read",
            "    needs: [aggregate, verify, release_input_preflight, release_tools]\n    runs-on: windows-2025\n    permissions:\n      contents: write",
        );
        assert_ne!(workflow, non_publication);
        assert!(contents_write_outside_publish(&non_publication));
    }

    #[test]
    fn release_close_shell_is_allowed_only_in_the_four_guarded_steps() {
        let workflow = include_str!("../../../../../../.github/workflows/release.yml");
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join(".github/workflows/release.yml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let check = |source: &str| {
            fs::write(&path, source).unwrap();
            Policy::new(&path).unwrap().close_syntax().unwrap()
        };
        assert_eq!(check(workflow), None);
        let first = workflow
            .find("      - name: Restore close inputs from a completed acceptance run\n")
            .unwrap();
        let end = first + workflow[first..].find("\n      - uses:").unwrap() + 1;
        let before_writers = workflow
            .find("      - name: Verify the producer-bound close evidence writer\n")
            .unwrap();
        let reordered = format!(
            "{}{}{}{}",
            &workflow[..before_writers],
            &workflow[first..end],
            &workflow[before_writers..first],
            &workflow[end..]
        );
        assert!(check(&reordered).is_some_and(|message| message.contains("shell exception")));
        for (from, to) in [
            (
                "      - name: Restore missing close inputs on rerun\n",
                "      - run: printf extra\n      - name: Restore missing close inputs on rerun\n",
            ),
            (
                "      - name: Restore missing close inputs on rerun\n",
                "      - {name: extra, run: printf extra}\n      - name: Restore missing close inputs on rerun\n",
            ),
            (
                "github.run_attempt > 1 && steps.close_writer.outcome != 'success'",
                "steps.close_writer.outcome != 'success'",
            ),
            (
                "plan_mode == 'close_only' && steps.close_writer.outcome != 'success'",
                "steps.close_writer.outcome != 'success'",
            ),
            ("  release_close:\n", "  misplaced_close:\n"),
            (
                "            echo 'release close recorded failure; dependent acceptance was not executed' >&2",
                "            echo extra >&2",
            ),
        ] {
            let changed = workflow.replacen(from, to, 1);
            assert_ne!(changed, workflow);
            assert!(
                check(&changed).is_some_and(|message| message.contains("shell exception")),
                "source policy must reject: {to}"
            );
        }
    }

    #[test]
    fn extracts_the_fallback_close_receipt_step_from_workflow_source() {
        let step = "      - name: Write release close receipt\n        run: |\n          printf receipt\n      - name: another\n";
        assert_eq!(
            extract_close_shell(step).as_deref(),
            Some("printf receipt\n")
        );
        assert!(extract_close_shell("      - name: another\n").is_none());
    }
}
