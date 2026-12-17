use super::*;
use std::process::{Command, Output};

struct Fixture {
    area: tempfile::TempDir,
    source: PathBuf,
    external_home: PathBuf,
    git: PathBuf,
    cargo: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let area = tempfile::tempdir().unwrap();
        let source = area.path().join("candidate source");
        let external_home = area.path().join("operator-fixture");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&external_home).unwrap();
        let source = source.canonicalize().unwrap();
        let finder = |name| {
            std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .map(|directory| directory.join(name))
                .find(|path| path.is_file())
                .unwrap()
                .canonicalize()
                .unwrap()
        };
        let fixture = Self {
            area,
            source,
            external_home,
            git: finder(if cfg!(windows) { "git.exe" } else { "git" }),
            cargo: PathBuf::from(env!("CARGO")).canonicalize().unwrap(),
        };
        fixture.git(&["init", "-q"]);
        fs::create_dir_all(fixture.source.join("src")).unwrap();
        fs::create_dir_all(fixture.source.join("tests/ci")).unwrap();
        fs::create_dir_all(fixture.source.join("docs/reference")).unwrap();
        fs::write(fixture.source.join("src/lib.rs"), "").unwrap();
        fs::write(
            fixture.source.join("Cargo.toml"),
            "[package]\nname='cockpit-cli'\nversion='2.0.0'\nedition='2024'\n",
        )
        .unwrap();
        for page in cockpit_verification::parity_inputs::PARITY_PAGES {
            fs::write(fixture.source.join(page), "# Fixture\n").unwrap();
        }
        fs::write(fixture.source.join(MANIFEST), b"{}\n").unwrap();
        fs::write(
            fixture.source.join(LOCK),
            b"version = 4\n\n[[package]]\nname = \"cockpit-cli\"\nversion = \"2.0.0\"\n",
        )
        .unwrap();
        fixture.git(&["add", "."]);
        fixture.git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "synthetic local checkout",
        ]);
        fixture
    }

    fn command(&self, tool: &Path) -> Command {
        let mut command = Command::new(tool);
        command.current_dir(&self.source).env_clear();
        command
            .env("HOME", &self.external_home)
            .env("USERPROFILE", &self.external_home)
            .env("CARGO_HOME", self.external_home.join("cargo"))
            .env("RUSTUP_AUTO_INSTALL", "0")
            .env("RUSTUP_TOOLCHAIN", "1.100.1")
            .env("CARGO_NET_OFFLINE", "true")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_NO_REPLACE_OBJECTS", "1");
        for key in [
            "PATH",
            "RUSTUP_HOME",
            "RUSTC",
            "SYSTEMROOT",
            "WINDIR",
            "TEMP",
            "TMPDIR",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        if std::env::var_os("RUSTUP_HOME").is_none()
            && let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        {
            command.env("RUSTUP_HOME", PathBuf::from(home).join(".rustup"));
        }
        command
    }

    fn git(&self, argv: &[&str]) -> String {
        let observed = self.command(&self.git).args(argv).output().unwrap();
        assert!(
            observed.status.success(),
            "{}",
            String::from_utf8_lossy(&observed.stderr)
        );
        String::from_utf8(observed.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    fn candidate(&self) -> CandidateView<'_> {
        CandidateView {
            root: &self.source,
            branch: "refs/heads/fixture-release-candidate",
            repository_id: 41,
            run_id: 72,
            attempt: 2,
            head: self.git(&["rev-parse", "HEAD^{commit}"]),
            tree: self.git(&["rev-parse", "HEAD^{tree}"]),
            manifest_digest: digest(&fs::read(self.source.join(MANIFEST)).unwrap()),
            lock_digest: digest(&fs::read(self.source.join(LOCK)).unwrap()),
        }
    }
}

struct HarmlessFixtureCommands<'a> {
    fixture: &'a Fixture,
    commands: Vec<Probe>,
    dirty_after_metadata: bool,
}

impl ProbeSession for HarmlessFixtureCommands<'_> {
    fn require_expected_source(&mut self, candidate: &CandidateView<'_>) -> Result<()> {
        ensure!(
            candidate.root == self.fixture.source
                && candidate.branch == "refs/heads/fixture-release-candidate"
                && candidate.repository_id == 41
                && candidate.run_id == 72
                && candidate.attempt == 2,
            "fixture refuses other source or run bindings"
        );
        Ok(())
    }

    fn observe(&mut self, request: Probe, root: &Path) -> Result<Output> {
        ensure!(
            root == self.fixture.source
                && root.starts_with(self.fixture.area.path().canonicalize()?),
            "fixture must stay local"
        );
        self.commands.push(request);
        let tool = if request == Probe::CargoMetadata {
            &self.fixture.cargo
        } else {
            &self.fixture.git
        };
        let output = self
            .fixture
            .command(tool)
            .args(request.arguments())
            .output()?;
        if self.dirty_after_metadata && request == Probe::CargoMetadata {
            fs::write(root.join(LOCK), b"after-capture modification\n")?;
        }
        Ok(output)
    }
}

impl<'a> HarmlessFixtureCommands<'a> {
    fn new(fixture: &'a Fixture) -> Self {
        Self {
            fixture,
            commands: Vec::new(),
            dirty_after_metadata: false,
        }
    }
}

#[test]
fn actual_local_cargo_and_git_observations_are_bound_and_checked_twice() {
    let fixture = Fixture::new();
    let mut runner = HarmlessFixtureCommands::new(&fixture);
    let candidate = fixture.candidate();
    let facts = observe_source(&candidate, &mut runner).unwrap();
    assert_eq!(facts.branch, candidate.branch);
    assert_eq!(facts.repository_id, 41);
    assert_eq!(facts.run_id, 72);
    assert_eq!(facts.attempt, 2);
    assert_eq!(facts.head, candidate.head);
    assert_eq!(facts.tree, candidate.tree);
    assert_eq!(facts.version.version, "2.0.0");
    assert_eq!(facts.version.package_count, 1);
    assert!(facts.findings.is_empty(), "{:?}", facts.findings);
    assert_eq!(facts.manifest_digest, candidate.manifest_digest);
    assert_eq!(facts.lock_digest, candidate.lock_digest);
    assert_eq!(
        runner
            .commands
            .iter()
            .filter(|command| **command == Probe::CargoMetadata)
            .count(),
        1
    );
    assert_eq!(
        runner
            .commands
            .iter()
            .filter(|command| **command == Probe::GitHead)
            .count(),
        2
    );
    assert_eq!(runner.commands.last(), Some(&Probe::GitStatus));
}

#[test]
fn candidate_metadata_fixture_and_wrong_commit_do_not_execute_cargo() {
    let fixture = Fixture::new();
    let mut candidate = fixture.candidate();
    let mut runner = HarmlessFixtureCommands::new(&fixture);
    fs::write(
        fixture.source.join("cargo-metadata.json"),
        r#"{"packages":[{"version":"9.9.9"}]}"#,
    )
    .unwrap();
    assert!(
        observe_source(&candidate, &mut runner)
            .unwrap_err()
            .to_string()
            .contains("fixture")
    );
    assert!(!runner.commands.contains(&Probe::CargoMetadata));
    fs::remove_file(fixture.source.join("cargo-metadata.json")).unwrap();
    candidate.head = "1".repeat(40);
    assert!(
        observe_source(&candidate, &mut runner)
            .unwrap_err()
            .to_string()
            .contains("HEAD")
    );
    assert!(!runner.commands.contains(&Probe::CargoMetadata));
}

#[test]
fn post_command_workspace_mutation_cannot_produce_source_facts() {
    let fixture = Fixture::new();
    let mut runner = HarmlessFixtureCommands::new(&fixture);
    runner.dirty_after_metadata = true;
    assert!(observe_source(&fixture.candidate(), &mut runner).is_err());
    assert!(runner.commands.contains(&Probe::CargoMetadata));
}

#[test]
fn exact_command_enrollment_has_no_fixture_file_or_provider_command() {
    assert_eq!(
        Probe::CargoMetadata.arguments(),
        [
            "metadata",
            "--no-deps",
            "--locked",
            "--offline",
            "--format-version",
            "1"
        ]
    );
    assert!(Probe::GitStatus.arguments().contains(&"--ignored"));
    assert!(
        !Probe::CargoMetadata
            .arguments()
            .contains(&"cargo-metadata.json")
    );
}

#[test]
fn wrong_run_attempt_is_rejected_before_any_observation() {
    let fixture = Fixture::new();
    let mut runner = HarmlessFixtureCommands::new(&fixture);
    let mut candidate = fixture.candidate();
    candidate.attempt += 1;
    assert!(
        observe_source(&candidate, &mut runner)
            .unwrap_err()
            .to_string()
            .contains("run bindings")
    );
    assert!(runner.commands.is_empty());
}

#[cfg(target_os = "linux")]
fn enroll_governance_and_its_registered_dependencies(fixture: &Fixture, include_governance: bool) {
    use cockpit_verification::gate_plan::{
        REGISTERED_REPOSITORY_GATE_MANIFEST, SOURCE_GOVERNANCE_GATE_ID,
    };
    let mut manifest: Value = serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let enrolled = manifest["gates"].as_array().unwrap();
    let governance = enrolled
        .iter()
        .find(|gate| gate["id"] == SOURCE_GOVERNANCE_GATE_ID)
        .unwrap();
    let mut wanted = Vec::new();
    if include_governance {
        wanted.push(SOURCE_GOVERNANCE_GATE_ID);
    }
    let mut pending = governance["dependsOn"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        if wanted.contains(&id) {
            continue;
        }
        wanted.push(id);
        let row = enrolled.iter().find(|gate| gate["id"] == id).unwrap();
        if let Some(dependencies) = row["dependsOn"].as_array() {
            pending.extend(
                dependencies
                    .iter()
                    .map(|dependency| dependency.as_str().unwrap()),
            );
        }
    }
    let selected = enrolled
        .iter()
        .filter(|gate| wanted.contains(&gate["id"].as_str().unwrap()))
        .cloned()
        .collect::<Vec<_>>();
    manifest = serde_json::json!({
        "schemaVersion": manifest["schemaVersion"], "gates": selected,
    });
    fs::write(
        fixture.source.join(MANIFEST),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    commit_source_role_fixture(fixture);
}

#[cfg(target_os = "linux")]
fn commit_source_role_fixture(fixture: &Fixture) {
    fixture.git(&["add", "."]);
    fixture.git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "bind registered source governance fixture",
    ]);
}

#[cfg(target_os = "linux")]
#[test]
fn actual_registered_governance_source_role_is_only_a_component_observation() {
    let fixture = Fixture::new();
    enroll_governance_and_its_registered_dependencies(&fixture, true);
    let candidate = fixture.candidate();
    let mut runner = HarmlessFixtureCommands::new(&fixture);
    let observed = observe_registered_source_role(&candidate, &mut runner).unwrap();
    assert_eq!(
        observed.gate_id,
        cockpit_verification::gate_plan::SOURCE_GOVERNANCE_GATE_ID
    );
    assert_eq!(observed.facts.manifest_digest, candidate.manifest_digest);
    assert_eq!(observed.facts.head, candidate.head);
    assert_eq!(observed.facts.run_id, candidate.run_id);
    assert_eq!(observed.facts.attempt, candidate.attempt);
    assert_eq!(observed.facts.version.version, "2.0.0");
    assert!(observed.facts.findings.is_empty());
    assert_eq!(
        runner
            .commands
            .iter()
            .filter(|probe| **probe == Probe::CargoMetadata)
            .count(),
        1
    );
    assert!(
        !fixture
            .source
            .join("target/governance-integrity-report.json")
            .exists()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn source_role_missing_dirty_foreign_or_attached_never_runs_cargo() {
    for variant in ["missing", "dirty", "wrong-attempt", "attached"] {
        let fixture = Fixture::new();
        enroll_governance_and_its_registered_dependencies(&fixture, variant != "missing");
        if variant == "attached" {
            let path = fixture.source.join(".ai/work-items");
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("fixture-input.md"), "# Attached fixture\n").unwrap();
            commit_source_role_fixture(&fixture);
        }
        let mut candidate = fixture.candidate();
        if variant == "dirty" {
            fs::write(fixture.source.join("untracked-fixture.txt"), "untracked\n").unwrap();
        }
        if variant == "wrong-attempt" {
            candidate.attempt += 1;
        }
        let mut runner = HarmlessFixtureCommands::new(&fixture);
        let error = observe_registered_source_role(&candidate, &mut runner)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(match variant {
                "missing" => "registered source-governance",
                "dirty" => "checkout has tracked",
                "wrong-attempt" => "run bindings",
                "attached" => "unattached repository",
                _ => unreachable!(),
            }),
            "{variant}: {error}"
        );
        assert!(
            !runner.commands.contains(&Probe::CargoMetadata),
            "{variant}"
        );
        assert!(
            !fixture
                .source
                .join("target/governance-integrity-report.json")
                .exists(),
            "{variant}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn actual_blocking_governance_or_post_probe_mutation_issues_no_component() {
    for variant in ["blocking-registry", "post-probe-mutation"] {
        let fixture = Fixture::new();
        enroll_governance_and_its_registered_dependencies(&fixture, true);
        if variant == "blocking-registry" {
            fs::write(
                fixture
                    .source
                    .join("docs/reference/pending-parity-registry.json"),
                b"{",
            )
            .unwrap();
            commit_source_role_fixture(&fixture);
        }
        let mut runner = HarmlessFixtureCommands::new(&fixture);
        runner.dirty_after_metadata = variant == "post-probe-mutation";
        let error = observe_registered_source_role(&fixture.candidate(), &mut runner)
            .unwrap_err()
            .to_string();
        assert!(error.contains(if variant == "blocking-registry" {
            "blocking findings"
        } else {
            "Cargo.lock digest changed"
        }));
        assert!(runner.commands.contains(&Probe::CargoMetadata));
        assert!(
            !fixture
                .source
                .join("target/governance-integrity-report.json")
                .exists()
        );
    }
}
