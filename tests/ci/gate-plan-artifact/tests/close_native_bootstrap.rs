const WORKFLOW: &str = include_str!("../../../../.github/workflows/release.yml");
const SHA_OUTPUT: &str = "${{ needs.release_input_preflight.outputs.close_writer_sha256 }}";
const CHECKER: &str = r#"/usr/bin/sha256sum --strict --check "{0}""#;
const CHECK_SOURCE: &str =
    "${{ runner.temp }}/release-close-writer-download/cockpit-ci-release-close";
const CHECK_STAGED: &str =
    "${{ runner.temp }}/release-close-writer/release/.cockpit-ci-release-close.staged";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    SourceMode,
    SourceChecksum,
    Install,
    StagedMode,
    StagedChecksum,
    Probe,
    Activate,
}

impl Step {
    const ORDER: [Self; 7] = [
        Self::SourceMode,
        Self::SourceChecksum,
        Self::Install,
        Self::StagedMode,
        Self::StagedChecksum,
        Self::Probe,
        Self::Activate,
    ];
    fn id(self) -> &'static str {
        match self {
            Self::SourceMode => "close_writer_source_mode",
            Self::SourceChecksum => "close_writer_source_checksum",
            Self::Install => "close_writer_staged",
            Self::StagedMode => "close_writer_staged_mode",
            Self::StagedChecksum => "close_writer_staged_checksum",
            Self::Probe => "close_writer_probed",
            Self::Activate => "close_writer_restored",
        }
    }
    fn checksum(self) -> Option<&'static str> {
        match self {
            Self::SourceChecksum => Some(CHECK_SOURCE),
            Self::StagedChecksum => Some(CHECK_STAGED),
            _ => None,
        }
    }
}

fn job() -> &'static str {
    WORKFLOW.split_once("\n  release_close:\n").unwrap().1
}

fn body(id: &str) -> &'static str {
    job()
        .split("\n      - ")
        .find(|step| step.lines().any(|line| line.trim() == format!("id: {id}")))
        .unwrap_or_else(|| panic!("missing workflow step {id}"))
}

fn field<'a>(body: &'a str, key: &str) -> &'a str {
    body.lines()
        .find_map(|line| line.trim().strip_prefix(&format!("{key}: ")))
        .unwrap_or_else(|| panic!("missing workflow field {key}: {body}"))
}

fn direct(step: Step) -> &'static str {
    field(body(step.id()), "run").trim_matches('\'')
}

fn record(step: Step) -> &'static str {
    let text = body(step.id()).split_once("        run: |\n").unwrap().1;
    assert_eq!(
        text.lines().count(),
        1,
        "checksum must be literal one-record data"
    );
    text.trim()
}

#[test]
fn workflow_native_path_binds_both_checksums_and_is_eligible_before_rust() {
    let workflow = job();
    let download = body("close_writer_download");
    let producer = WORKFLOW
        .split_once("\n  release_input_preflight:\n")
        .unwrap()
        .1
        .split("\n  release_preflight:\n")
        .next()
        .unwrap();
    assert!(
        producer
            .contains("close_writer_attempt: ${{ steps.close_writer_identity.outputs.attempt }}")
    );
    assert!(
        producer.contains("close_writer_sha256: ${{ steps.close_writer_identity.outputs.sha256 }}")
    );
    assert!(producer.contains(
        "name: release-close-writer-${{ github.run_id }}-${{ steps.close_writer_identity.outputs.attempt }}"
    ));
    assert!(!download.contains("github.run_attempt"));
    assert!(download.contains("name: release-close-writer-${{ github.run_id }}-${{ needs.release_input_preflight.outputs.close_writer_attempt }}"));
    assert!(download.contains("outputs.close_writer_sha256 != ''"));
    assert!(download.contains("outputs.close_writer_attempt != ''"));
    assert!(workflow.contains("permissions:\n      contents: read\n      actions: read\n"));
    let mut previous = "close_writer_download";
    let mut offset = workflow.find(previous).unwrap();
    for step in Step::ORDER {
        let step_body = body(step.id());
        let at = workflow.find(&format!("id: {}", step.id())).unwrap();
        assert!(at > offset);
        assert_eq!(
            field(step_body, "if"),
            format!("success() && !cancelled() && steps.{previous}.outcome == 'success'")
        );
        assert_eq!(field(step_body, "continue-on-error"), "true");
        if let Some(path) = step.checksum() {
            assert_eq!(field(step_body, "shell").trim_matches('\''), CHECKER);
            assert_eq!(record(step), format!("{SHA_OUTPUT}  {path}"));
        } else {
            let command = direct(step);
            assert!(!command.contains(['|', ';', '&', '=', '`']), "{command}");
            assert!(!command.contains("$("));
            assert!(!step_body.contains("run: |"));
        }
        previous = step.id();
        offset = at;
    }
    assert!(offset < workflow.find("id: close_rust").unwrap());
    assert_eq!(field(body("close_rust"), "continue-on-error"), "true");
    let receipt = workflow
        .split_once("name: Write release close evidence with Rust")
        .unwrap()
        .1;
    let receipt = receipt.split("\n      - ").next().unwrap();
    let receipt_condition = field(receipt, "if");
    assert!(receipt_condition.contains("steps.close_writer_restored.outcome == 'success'"));
    assert!(!receipt_condition.contains("close_rust"));

    assert!(
        field(body("close_writer_local_source"), "if")
            .contains("steps.close_writer_restored.outcome != 'success'")
    );
    assert!(
        field(body("close_writer"), "if")
            .contains("steps.close_writer_local_source.outcome == 'success'")
    );
}

#[test]
fn all_three_close_deadlines_use_the_checked_out_rust_launcher() {
    for (id, launcher, operation) in [
        (
            "close_writer_identity",
            "$RUNNER_TEMP/release-close-deadline-preflight/release/cockpit-ci-release-close-deadline",
            "--bin cockpit-ci-release-close -- export-writer-identity",
        ),
        (
            "close_writer",
            "$RUNNER_TEMP/release-close-deadline-fallback/release/cockpit-ci-release-close-deadline",
            "--bin cockpit-ci-release-close -- probe-writer",
        ),
        (
            "close_validator",
            "$RELEASE_CLOSE_DEADLINE",
            "--package cockpit-cli --bin cockpit-release",
        ),
    ] {
        let step = WORKFLOW
            .split("\n      - ")
            .find(|step| step.lines().any(|line| line.trim() == format!("id: {id}")))
            .unwrap();
        let command = field(step, "run").trim_matches('\'');
        assert!(
            command.starts_with(&format!(r#"exec "{launcher}" 900 -- cargo "#)),
            "{command}"
        );
        assert!(command.ends_with(operation), "{command}");
        assert_eq!(field(step, "continue-on-error"), "true");
        assert!(!step.contains("timeout 900 cargo"), "{id}");
    }
    let preflight = WORKFLOW
        .split("\n      - ")
        .find(|step| {
            step.lines()
                .any(|line| line.trim() == "id: close_writer_preflight_deadline")
        })
        .unwrap();
    assert!(
        preflight.contains(
            "target/release-close-writer-source/tests/ci/release-close-deadline/Cargo.toml"
        )
    );
    assert!(field(preflight, "if").contains("steps.close_writer_source.outcome == 'success'"));
    let fallback = body("close_writer_fallback_deadline");
    assert!(fallback.contains(
        "target/release-close-writer-local-source/tests/ci/release-close-deadline/Cargo.toml"
    ));
    assert!(field(fallback, "if").contains("steps.close_writer_local_source.outcome == 'success'"));
    let validator = body("close_validator_deadline");
    assert!(field(validator, "if").contains("steps.close_rust.outcome == 'success'"));
    assert!(
        field(validator, "if")
            .contains("steps.close_writer_fallback_deadline.outcome != 'success'")
    );
    assert!(
        body("close_validator")
            .contains("steps.close_writer_fallback_deadline.outcome == 'success'")
    );
    for step in [preflight, fallback, validator] {
        assert_eq!(field(step, "timeout-minutes"), "15");
        assert!(field(step, "run").contains("--bin cockpit-ci-release-close-deadline"));
    }
}

#[cfg(unix)]
mod execution {
    use super::*;
    use std::{
        env, fs,
        os::unix::fs::{PermissionsExt, symlink},
        path::{Path, PathBuf},
        process::{Command, Output},
        sync::atomic::{AtomicUsize, Ordering},
    };

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = env::temp_dir().join(format!(
                "close bootstrap {} {}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            fs::create_dir(root.join("release-close-writer-download")).unwrap();
            Self(root)
        }
        fn download(&self) -> PathBuf {
            self.0
                .join("release-close-writer-download/cockpit-ci-release-close")
        }
        fn staged(&self) -> PathBuf {
            self.0
                .join("release-close-writer/release/.cockpit-ci-release-close.staged")
        }
        fn restored(&self) -> PathBuf {
            self.0
                .join("release-close-writer/release/cockpit-ci-release-close")
        }
        fn digest(&self, file: &Path) -> String {
            let result = Command::new(native("/usr/bin/sha256sum"))
                .arg(file)
                .env_clear()
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            String::from_utf8(result.stdout)
                .unwrap()
                .split_ascii_whitespace()
                .next()
                .unwrap()
                .into()
        }
        fn check(&self, step: Step, digest: &str) -> Output {
            let root = self.0.to_str().unwrap();
            let mut command = if step.checksum().is_some() {
                let data = record(step)
                    .replace(SHA_OUTPUT, digest)
                    .replace("${{ runner.temp }}", root);
                let checksum_file = self.0.join("runner literal checksum data");
                fs::write(&checksum_file, data + "\n").unwrap();
                let mut arguments = CHECKER.split_ascii_whitespace();
                let mut verifier = Command::new(native(arguments.next().unwrap()));
                for arg in arguments {
                    if arg == "\"{0}\"" {
                        verifier.arg(&checksum_file);
                    } else {
                        verifier.arg(arg);
                    }
                }
                verifier
            } else {
                let mut kept_args = direct(step)
                    .split_ascii_whitespace()
                    .map(|word| word.trim_matches('"').replace("$RUNNER_TEMP", root));
                let mut runner = Command::new(native(&kept_args.next().unwrap()));
                runner.args(kept_args);
                runner
            };
            command
                .env_clear()
                .env("RUNNER_TEMP", &self.0)
                .env("PATH", "/unavailable-toolchain-fixture")
                .output()
                .unwrap()
        }
        fn run(&self, digest: &str, before: impl Fn(Step)) -> Vec<Step> {
            let mut attempted = Vec::new();
            for step in Step::ORDER {
                before(step);
                attempted.push(step);
                if !self.check(step, digest).status.success() {
                    break;
                }
            }
            attempted
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn native(program: &str) -> PathBuf {
        if !cfg!(target_os = "linux")
            && let Some(short) = program.strip_prefix("/usr/bin/")
        {
            return PathBuf::from(
                env::var_os("COCKPIT_GNU_COREUTILS_BIN").expect("set GNU coreutils fixture path"),
            )
            .join(format!("g{short}"));
        }
        program.into()
    }

    #[test]
    #[cfg_attr(
        not(target_os = "linux"),
        ignore = "set COCKPIT_GNU_COREUTILS_BIN for a non-Linux probe"
    )]
    fn valid_writer_activates_with_no_toolchain_in_path() {
        let fixture = Fixture::new();
        let binary =
            option_env!("CARGO_BIN_EXE_cockpit-ci-release-close").unwrap_or("/usr/bin/true");
        fs::copy(binary, fixture.download()).unwrap();
        fs::set_permissions(fixture.download(), fs::Permissions::from_mode(0o644)).unwrap();
        let expected = fixture.digest(&fixture.download());
        let steps = fixture.run(&expected, |_| assert!(!fixture.restored().exists()));
        assert_eq!(steps, Step::ORDER);
        assert_eq!(fixture.digest(&fixture.restored()), expected);
        assert_eq!(
            fs::metadata(fixture.restored())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert!(!fixture.staged().exists());
    }

    #[test]
    #[cfg_attr(
        not(target_os = "linux"),
        ignore = "set COCKPIT_GNU_COREUTILS_BIN for a non-Linux probe"
    )]
    fn mismatched_or_symlink_download_never_reaches_the_probe() {
        let fixture = Fixture::new();
        fs::copy("/usr/bin/true", fixture.download()).unwrap();
        let actual = fixture.digest(&fixture.download());
        assert_eq!(
            fixture.run(&"0".repeat(64), |_| {}),
            [Step::SourceMode, Step::SourceChecksum]
        );
        assert!(!fixture.staged().exists());
        fs::remove_file(fixture.download()).unwrap();
        symlink("/usr/bin/true", fixture.download()).unwrap();
        assert_eq!(fixture.run(&actual, |_| {}), [Step::SourceMode]);
        assert!(!fixture.restored().exists());
    }

    #[test]
    #[cfg_attr(
        not(target_os = "linux"),
        ignore = "set COCKPIT_GNU_COREUTILS_BIN for a non-Linux probe"
    )]
    fn staged_rehash_and_failed_probe_keep_canonical_writer_absent() {
        let fixture = Fixture::new();
        fs::copy("/usr/bin/true", fixture.download()).unwrap();
        let expected = fixture.digest(&fixture.download());
        let attempts = fixture.run(&expected, |step| {
            if step == Step::StagedChecksum {
                fs::write(fixture.staged(), b"changed copy").unwrap();
            }
        });
        assert_eq!(attempts, Step::ORDER[..5]);
        assert!(!fixture.restored().exists());

        fs::copy("/usr/bin/false", fixture.download()).unwrap();
        let expected = fixture.digest(&fixture.download());
        assert_eq!(fixture.run(&expected, |_| {}), Step::ORDER[..6]);
        assert!(!fixture.restored().exists());
    }
}
