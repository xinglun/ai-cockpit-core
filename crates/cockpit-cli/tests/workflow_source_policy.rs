use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct SourcePolicyFixture {
    directory: tempfile::TempDir,
    workflow: PathBuf,
}

impl SourcePolicyFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("create a workflow fixture");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for relative in [
            ".github/workflows/release.yml",
            "tests/ci/repository_gate_manifest.json",
            "crates/cockpit-cli/src/release_plan_resolution.rs",
            "crates/cockpit-cli/src/work_item_selection/release.rs",
            "crates/cockpit-cli/src/bin/cockpit-release/ci_aggregate.rs",
            "crates/cockpit-cli/src/bin/cockpit-release/homebrew_smoke.rs",
            "crates/cockpit-cli/src/bin/cockpit-release/staged_attempt_artifact.rs",
            "tests/ci/gate-plan-artifact/src/release_close/public.rs",
            "tests/ci/gate-plan-artifact/src/release_handoff.rs",
            "tests/ci/gate-plan-artifact/src/release_preflight.rs",
            "tests/ci/gate-plan-artifact/src/stage_release_source.rs",
            "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
        ] {
            let destination = directory.path().join(relative);
            fs::create_dir_all(destination.parent().expect("fixture file parent"))
                .expect("create a fixture directory");
            fs::copy(source.join(relative), destination).expect("copy a policy input");
        }
        let workflow = directory.path().join(".github/workflows/release.yml");
        Self {
            directory,
            workflow,
        }
    }

    fn change(&self, mutate: impl FnOnce(String) -> String) {
        let baseline = fs::read_to_string(&self.workflow).expect("read workflow input");
        fs::write(&self.workflow, mutate(baseline)).expect("write workflow input");
    }

    fn run(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .current_dir(self.directory.path())
            .env("PATH", self.directory.path().join("no-external-tools"))
            .args([
                "workflow-source-policy",
                "--workflow",
                ".github/workflows/release.yml",
            ])
            .output()
            .expect("run the hidden source policy command")
    }

    fn failure(&self) -> String {
        let result = self.run();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        String::from_utf8(result.stderr).expect("policy diagnostic")
    }
}

#[test]
fn canonical_workflow_is_only_read_and_policy_reports_the_input_path() {
    let fixture = SourcePolicyFixture::new();
    let before = fs::read(&fixture.workflow).expect("read before policy");
    let result = fixture.run();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    assert_eq!(
        result.stdout,
        b"workflow policy passed: .github/workflows/release.yml\n"
    );
    assert_eq!(
        fs::read(&fixture.workflow).expect("read after policy"),
        before
    );
}

#[test]
fn a_forbidden_line_precedes_later_missing_requirements_and_is_reported() {
    let fixture = SourcePolicyFixture::new();
    fixture.change(|text| {
        format!(
            "# ubuntu-latest\n{}",
            text.replace("INPUT_REUSE_RUN_ID", "")
        )
    });
    assert_eq!(
        fixture.failure(),
        "policy failure: moving runner aliases are not allowed\n1:# ubuntu-latest\n",
    );
}

#[test]
fn close_mode_policy_requires_the_typed_mode_check() {
    let fixture = SourcePolicyFixture::new();
    let adapter = fixture
        .directory
        .path()
        .join("crates/cockpit-cli/src/release_plan_resolution.rs");
    let original = fs::read_to_string(&adapter).unwrap();
    let changed = original.replace(
        "boolean(request.mode == ReleaseMode::CloseOnly)",
        "boolean(false)",
    );
    assert_ne!(original, changed);
    fs::write(adapter, changed).unwrap();
    assert_eq!(
        fixture.failure(),
        "policy failure: close_only output must come from the typed ReleasePlan exporter\n",
    );
}

#[test]
fn archived_provider_check_requires_trusted_build_order_and_digest() {
    let fixture = SourcePolicyFixture::new();
    let baseline = fs::read_to_string(&fixture.workflow).unwrap();
    let provider = "name: Verify archived release provider binding";
    let selection = "name: Resolve release Work Item and source identity";
    fixture.change(|text| {
        text.replacen(provider, selection, 1)
            .replacen(selection, provider, 1)
    });
    assert!(
        fixture
            .failure()
            .contains("build, selection and provider check in order")
    );
    fs::write(&fixture.workflow, &baseline).unwrap();
    fixture.change(|text| {
        text.replacen(
            "--bin cockpit-ci-verify-release-helper -- resolve-release-work-item",
            "--bin cockpit-ci-verify-release-helper -- unbound-work-item",
            1,
        )
    });
    assert!(
        fixture
            .failure()
            .contains("must use the digest-bound Rust verifier")
    );
}

#[test]
fn forbidden_lines_keep_original_bytes_and_one_based_locations() {
    let fixture = SourcePolicyFixture::new();
    fixture.change(|text| format!("# ubuntu-latest\r\n# plain\n{text}\n# windows-latest"));
    let source = fs::read_to_string(&fixture.workflow).unwrap();
    let last = source.split_terminator('\n').count();
    assert_eq!(
        fixture.failure(),
        format!(
            "policy failure: moving runner aliases are not allowed\n1:# ubuntu-latest\r\n{last}:# windows-latest\n"
        ),
    );
}

#[test]
fn action_pinning_keeps_scalar_and_sequence_diagnostics_distinct() {
    let fixture = SourcePolicyFixture::new();
    let baseline = fs::read_to_string(&fixture.workflow).unwrap();
    let original = "uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
    let invalid = "uses: actions/checkout@short";
    fixture.change(|text| text.replacen(original, invalid, 1));
    assert_eq!(
        fixture.failure(),
        "policy failure: action reference is not a full lowercase commit SHA: short\n",
    );

    fs::write(&fixture.workflow, baseline).unwrap();
    let original = format!("        {original}");
    let invalid = "        uses: actions/checkout@v4";
    fixture.change(|text| text.replacen(&original, invalid, 1));
    let changed = fs::read_to_string(&fixture.workflow).unwrap();
    let index = changed.lines().position(|line| line == invalid).unwrap() + 1;
    assert_eq!(
        fixture.failure(),
        format!("policy failure: actions must be pinned to full commit SHAs\n{index}:{invalid}\n"),
    );
}
