use super::*;

use cockpit_verification::gate_plan::{
    GateDefinition, GateManifest, REGISTERED_REPOSITORY_GATE_MANIFEST, WORKSPACE_CLIPPY_ID,
    load_manifest,
};
use cockpit_verification::incremental_impact::{ChangeKind, ChangedPath};

mod native_evidence;

const DEPENDENCY_DIRECTION: &str = "ci_dependency_direction";
const CLI_REGISTRY: &str = "ci_hci_cli_workflow_shape";
const WORKFLOW_ACCEPTANCE_WIRING: &str = "ci_workflow_acceptance_wiring_fixtures";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const CHECKS: [&str; 4] = [
    DEPENDENCY_DIRECTION,
    WORKSPACE_CLIPPY_ID,
    CLI_REGISTRY,
    WORKFLOW_ACCEPTANCE_WIRING,
];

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
    for id in CHECKS {
        let gate = registered(canonical, id)?;
        ensure!(
            registered(candidate, id)? == gate,
            "candidate gate {id} differs from its trusted registration"
        );
        if paths.iter().any(|path| {
            gate.matches_impact_input(path)
                || (id == CLI_REGISTRY
                    && (path == MANIFEST
                        || path.starts_with(
                            "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/",
                        )))
        }) {
            gates.push(gate);
        }
    }
    Ok(gates)
}

fn execute(
    gates: &[&GateDefinition],
    mut run: impl FnMut(&GateDefinition) -> Result<i32>,
) -> Result<()> {
    for gate in gates {
        ensure!(
            run(gate)? == 0,
            "required candidate gate {} did not pass",
            gate.id
        );
    }
    Ok(())
}

struct CargoIdentity {
    path: PathBuf,
    digest: String,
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
        let mut command = Command::new(&path);
        command.current_dir(repo).arg("--version");
        let output = cockpit_git::with_observation_deadline(
            std::time::Instant::now() + std::time::Duration::from_secs(15),
            || cockpit_git::observation_output(command),
        )?;
        let version = std::str::from_utf8(&output.stdout)?;
        let mut fields = version.split_ascii_whitespace();
        ensure!(
            output.success && fields.next() == Some("cargo") && fields.next() == Some(expected),
            "candidate Cargo version does not match rust-toolchain.toml"
        );
        let identity = Self { path, digest };
        identity.require_current()?;
        Ok(identity)
    }

    fn require_current(&self) -> Result<()> {
        ensure!(
            cockpit_release::manifest::sha256_file(&self.path)? == self.digest,
            "candidate Cargo executable changed"
        );
        Ok(())
    }
}

pub(super) fn verify(
    repository: &Path,
    base: &str,
    head: &str,
    cargo_path: &Path,
    run_prechecks: impl FnOnce() -> i32,
) -> Result<i32> {
    let root = source_precheck_root(repository)?;
    let before = source(&root, base, head)?;
    let expected = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)?;
    let candidate = load_manifest(&fs::read(root.join(MANIFEST))?)?;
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
    let gaps = native_evidence::discover(&expected, &before.changes, before.base == before.head);
    println!(
        "candidate pre-CI selected evidence: {}",
        serde_json::to_string(&gaps.bind(base, head))?
    );
    if !gaps.required.is_empty() {
        println!(
            "candidate pre-CI native evidence: {}",
            serde_json::to_string(&gaps.bind(base, head))?
        );
    }
    let cargo = (!gates.is_empty())
        .then(|| CargoIdentity::from_host_toolchain(cargo_path, &root))
        .transpose()?;
    execute(&gates, |gate| {
        ensure!(
            source(&root, base, head)? == before,
            "candidate impact changed before gate execution"
        );
        let (program, args) = gate
            .command
            .split_first()
            .context("candidate gate has no command")?;
        ensure!(
            program == "cargo",
            "candidate gate must be a registered Cargo command"
        );
        let args = args.iter().map(OsString::from).collect();
        let deadline = cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS;
        let cargo = cargo
            .as_ref()
            .context("required candidate gate has no bound Cargo executable")?;
        cargo.require_current()?;
        let (code, _) = if matches!(gate.id.as_str(), CLI_REGISTRY | WORKFLOW_ACCEPTANCE_WIRING) {
            crate::repository_gate_inventory::preflight::run_cargo_test_check_with_executable(
                &gate.id,
                &root,
                cargo.path.as_os_str(),
                args,
                deadline,
            )?
        } else {
            crate::repository_gate_inventory::preflight::run_check(
                &gate.id,
                &root,
                cargo.path.as_os_str(),
                args,
                deadline,
            )?
        };
        cargo.require_current()?;
        if code == 0 {
            println!("candidate gate passed: {}", gate.id);
        }
        Ok(code)
    })?;
    let code = run_prechecks();
    if code != 0 {
        return Ok(code);
    }
    ensure!(
        source(&root, base, head)? == before,
        "candidate impact changed during pre-CI"
    );
    let locally_verified = gates
        .iter()
        .map(|gate| gate.id.as_str())
        .collect::<Vec<_>>();
    println!(
        "candidate pre-CI verified evidence: {}",
        serde_json::to_string(&gaps.bind_local(base, head, &locally_verified))?
    );
    println!(
        "candidate pre-CI focused checks passed: {base}..{head}; this does not attest other impact-selected gates, hosted CI, or Release"
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            gates
                .iter()
                .map(|gate| gate.id.as_str())
                .collect::<Vec<_>>(),
            [WORKSPACE_CLIPPY_ID, CLI_REGISTRY]
        );
        let manifest_diff = selected(&expected, &expected, &[MANIFEST.into()]).unwrap();
        assert_eq!(
            manifest_diff
                .iter()
                .map(|gate| gate.id.as_str())
                .collect::<Vec<_>>(),
            CHECKS
        );
        let cargo_diff = selected(
            &expected,
            &expected,
            &["crates/cockpit-cli/Cargo.toml".into()],
        )
        .unwrap();
        assert_eq!(
            cargo_diff
                .iter()
                .map(|gate| gate.id.as_str())
                .collect::<Vec<_>>(),
            [DEPENDENCY_DIRECTION, WORKSPACE_CLIPPY_ID]
        );
        for (failed, reached) in [(WORKSPACE_CLIPPY_ID, 1), (CLI_REGISTRY, 2)] {
            let mut launched = Vec::new();
            assert!(
                execute(&gates, |gate| {
                    launched.push(gate.id.clone());
                    Ok(i32::from(gate.id == failed))
                })
                .unwrap_err()
                .to_string()
                .contains(failed)
            );
            assert_eq!(launched.len(), reached);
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
        assert!(docs.is_empty());
        execute(&docs, |_| {
            panic!("unaffected documentation must not start a gate")
        })
        .unwrap();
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
                Ok(1)
            })
            .unwrap_err()
            .to_string()
            .contains(DEPENDENCY_DIRECTION)
        );
        assert_eq!(executed, [DEPENDENCY_DIRECTION]);
        assert!(
            selected(&canonical, &canonical, &["docs/README.md".into()])
                .unwrap()
                .is_empty()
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
        assert_eq!(
            selected(&canonical, &canonical, &paths).unwrap(),
            [definition]
        );
        assert!(
            selected(&canonical, &canonical, &["docs/README.md".into()])
                .unwrap()
                .is_empty()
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
