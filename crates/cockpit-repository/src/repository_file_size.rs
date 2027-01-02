use super::{
    Digest, ObserverError, registered_worktree_evidence::projection_read::ProjectionRoot,
    repository_id, tracked_development_base,
};
use cockpit_core::file_size_policy::{
    FileSizeDisposition, FileSizeExit, FileSizeLimits, FileSizeRedAction, select_file_size_exit,
};
use cockpit_git::GitRepository;
use cockpit_protocol::{
    RepositoryConfig, RepositoryFileSizeFinding, RepositoryFileSizePolicy, RepositoryFileSizeReport,
};
use std::{collections::BTreeMap, path::Path};

const INVENTORY_BYTES: usize = 32 * 1024 * 1024;
const MAX_VISIBLE_FINDINGS: usize = 20;
type Inventory = BTreeMap<Vec<u8>, u64>;

struct FileSizeAssessment {
    policy_action: FileSizeRedAction,
    report: RepositoryFileSizeReport,
}

pub fn assess_repository_file_sizes(
    root: &Path,
    candidate: &str,
    comparison_base: &str,
) -> Result<Option<RepositoryFileSizeReport>, ObserverError> {
    assess_file_size_policy(root, candidate, comparison_base)
        .map(|assessment| assessment.map(|assessment| assessment.report))
}

pub(crate) fn assess_and_enforce_repository_file_sizes(
    root: &Path,
    candidate: &str,
    comparison_base: &str,
) -> Result<Option<RepositoryFileSizeReport>, ObserverError> {
    let Some(assessment) = assess_file_size_policy(root, candidate, comparison_base)? else {
        return Ok(None);
    };
    enforce_file_size_report(root, assessment.policy_action, &assessment.report)?;
    Ok(Some(assessment.report))
}

fn assess_file_size_policy(
    root: &Path,
    candidate: &str,
    comparison_base: &str,
) -> Result<Option<FileSizeAssessment>, ObserverError> {
    use cockpit_core::core_source_file_budget::{
        BudgetClass, IDENTITY_PATHS, requires_core_size_policy,
    };
    let git = GitRepository::discover(root).map_err(|error| state(root, error))?;
    let candidate_is_core = git
        .committed_regular_paths_bounded(candidate, &IDENTITY_PATHS, 4096)
        .map_err(|error| state(root, error))?;
    let base_is_core = !candidate_is_core
        && comparison_base != "unborn"
        && comparison_base != candidate
        && git
            .committed_regular_paths_bounded(comparison_base, &IDENTITY_PATHS, 4096)
            .map_err(|error| state(root, error))?;
    if requires_core_size_policy(base_is_core, candidate_is_core) {
        let inventory = git
            .committed_file_size_inventory(candidate, INVENTORY_BYTES)
            .map_err(|error| state(root, error))?;
        if let Some(path) = inventory
            .non_regular_paths
            .iter()
            .find(|path| BudgetClass::for_path(path).is_some())
        {
            let path: String = path
                .iter()
                .copied()
                .flat_map(std::ascii::escape_default)
                .map(char::from)
                .collect();
            return Err(ObserverError::State {
                path: root.into(),
                message: format!(
                    "🔴 source file budget: {path} must be a regular committed file; repair the entry and rerun the same work item"
                ),
            });
        }
        let serialized =
            serde_json::to_vec(&BudgetClass::ALL.map(|class| (class.label(), class.limits())))
                .map_err(|error| state(root, error))?;
        let result = report_inventory(
            &inventory.regular_sizes,
            candidate,
            comparison_base,
            Digest::sha256_bytes(&serialized),
            FileSizeRedAction::Block,
            |path| BudgetClass::for_path(path).map(|class| class.limits()),
            |_, _| None,
        );
        return Ok(Some(FileSizeAssessment {
            policy_action: FileSizeRedAction::Block,
            report: result,
        }));
    }
    let primary = tracked_development_base::project_checkout(root)?;
    let settings = ProjectionRoot::open_for_project_config(&primary)?;
    let Some(stored) = settings.read_project_config()? else {
        return Ok(None);
    };
    let config: RepositoryConfig = toml::from_str(&stored).map_err(|error| state(root, error))?;
    let Some(policy) = config.file_size else {
        return Ok(None);
    };
    if config.repository_id != repository_id(root).to_string() {
        return Err(state(
            root,
            "file-size policy belongs to a different repository",
        ));
    }
    let report = match evaluate_committed(&git, &policy, candidate, comparison_base) {
        Ok(report) => report,
        Err(error) => RepositoryFileSizeReport {
            candidate: candidate.into(),
            comparison_base: comparison_base.into(),
            policy_digest: Digest::sha256_bytes(
                &serde_json::to_vec(&policy).map_err(|error| state(root, error))?,
            ),
            unavailable: Some(error.to_string()),
            blocked: 0,
            warnings: 0,
            advisory_red: 0,
            grandfathered: 0,
            findings: Vec::new(),
        },
    };
    require_unchanged_file_size_settings(root, &settings, &stored)?;
    Ok(Some(FileSizeAssessment {
        policy_action: FileSizeRedAction::ReportOnly,
        report,
    }))
}

fn require_unchanged_file_size_settings(
    root: &Path,
    settings: &ProjectionRoot,
    stored: &str,
) -> Result<(), ObserverError> {
    if settings.read_project_config()?.as_deref() == Some(stored) {
        return Ok(());
    }
    Err(state(
        root,
        "file-size policy changed during observation; rerun the check",
    ))
}

fn enforce_file_size_report(
    root: &Path,
    policy_action: FileSizeRedAction,
    report: &RepositoryFileSizeReport,
) -> Result<(), ObserverError> {
    match select_file_size_exit(policy_action, report.unavailable.as_deref(), report.blocked) {
        FileSizeExit::Continue => Ok(()),
        FileSizeExit::RetryObservation | FileSizeExit::RepairAndRetry => {
            Err(ObserverError::State {
                path: root.into(),
                message: report.to_string(),
            })
        }
    }
}

fn state(root: &Path, error: impl std::fmt::Display) -> ObserverError {
    ObserverError::State {
        path: root.into(),
        message: format!(
            "repository file-size check unavailable: {error}; restore the declared inputs, then rerun verification in the same work item"
        ),
    }
}

fn evaluate_committed(
    git: &GitRepository,
    policy: &RepositoryFileSizePolicy,
    candidate: &str,
    comparison_base: &str,
) -> Result<RepositoryFileSizeReport, Box<dyn std::error::Error + Send + Sync>> {
    let inventory = git.committed_file_sizes(candidate, INVENTORY_BYTES)?;
    let debt = if let Some(base) = policy.debt_baseline.as_deref() {
        if !git.is_ancestor_bounded(base, comparison_base, 16384)?
            || !git.is_ancestor_bounded(base, candidate, 16384)?
        {
            return Err(
                "grandfather baseline must be an ancestor of the comparison base and candidate"
                    .into(),
            );
        }
        let baseline = git.committed_file_sizes(base, INVENTORY_BYTES)?;
        let previous = if base == comparison_base {
            None
        } else {
            Some(git.committed_file_sizes(comparison_base, INVENTORY_BYTES)?)
        };
        Some((baseline, previous))
    } else {
        None
    };
    Ok(report_inventory(
        &inventory,
        candidate,
        comparison_base,
        Digest::sha256_bytes(&serde_json::to_vec(policy)?),
        FileSizeRedAction::ReportOnly,
        |path| limits_for(path, policy),
        |path, limits| {
            debt.as_ref().and_then(|(baseline, previous)| {
                old_red_at_same_path(path, baseline, previous.as_ref(), limits)
            })
        },
    ))
}

fn report_inventory(
    inventory: &Inventory,
    candidate: &str,
    comparison_base: &str,
    policy_digest: Digest,
    action: FileSizeRedAction,
    limits_for: impl Fn(&[u8]) -> Option<FileSizeLimits>,
    old_debt: impl Fn(&[u8], FileSizeLimits) -> Option<u64>,
) -> RepositoryFileSizeReport {
    let mut result = RepositoryFileSizeReport {
        candidate: candidate.into(),
        comparison_base: comparison_base.into(),
        policy_digest,
        unavailable: None,
        blocked: 0,
        warnings: 0,
        advisory_red: 0,
        grandfathered: 0,
        findings: Vec::new(),
    };
    let mut blocking = Vec::new();
    let mut advisory = Vec::new();
    for (path, bytes) in inventory {
        let Some(limits) = limits_for(path) else {
            continue;
        };
        let disposition = limits.classify(*bytes, old_debt(path, limits), action);
        let (count, destination) = match disposition {
            FileSizeDisposition::Green => continue,
            FileSizeDisposition::Yellow => (&mut result.warnings, &mut advisory),
            FileSizeDisposition::RedBlocking => (&mut result.blocked, &mut blocking),
            FileSizeDisposition::RedReported => (&mut result.advisory_red, &mut advisory),
            FileSizeDisposition::RedGrandfathered => (&mut result.grandfathered, &mut advisory),
        };
        *count += 1;
        if destination.len() < MAX_VISIBLE_FINDINGS {
            destination.push(RepositoryFileSizeFinding {
                path: path
                    .iter()
                    .copied()
                    .flat_map(std::ascii::escape_default)
                    .map(char::from)
                    .collect(),
                bytes: *bytes,
                limit_bytes: limits.red_limit(),
                green_max_bytes: limits.green_max(),
                disposition,
            });
        }
    }
    result.findings = blocking
        .into_iter()
        .chain(advisory)
        .take(MAX_VISIBLE_FINDINGS)
        .collect();
    result
}

fn old_red_at_same_path(
    path: &[u8],
    baseline: &Inventory,
    previous: Option<&Inventory>,
    limits: FileSizeLimits,
) -> Option<u64> {
    let baseline = *baseline.get(path)?;
    let previous = match previous {
        Some(files) => *files.get(path)?,
        None => baseline,
    };
    let bound = baseline.min(previous);
    (bound > limits.red_limit()).then_some(bound)
}

fn limits_for(path: &[u8], policy: &RepositoryFileSizePolicy) -> Option<FileSizeLimits> {
    if path.starts_with(b".ai/") {
        return None;
    }
    let name = path.rsplit(|byte| *byte == b'/').next()?;
    let separator = name.iter().rposition(|byte| *byte == b'.')?;
    let extension = &name[separator + 1..];
    let matches = |names: &[&[u8]]| {
        names
            .iter()
            .any(|name| extension.eq_ignore_ascii_case(name))
    };
    if matches(&[b"md", b"mdx", b"rst", b"adoc", b"asciidoc", b"txt", b"tex"]) {
        Some(policy.documentation)
    } else if matches(&[
        b"rs", b"go", b"c", b"h", b"cc", b"cpp", b"hpp", b"cs", b"java", b"kt", b"kts", b"swift",
        b"m", b"mm", b"js", b"jsx", b"ts", b"tsx", b"mjs", b"cjs", b"py", b"rb", b"php", b"sh",
        b"bash", b"zsh", b"ps1", b"lua", b"r", b"scala", b"dart", b"vue", b"svelte", b"html",
        b"css", b"scss", b"sql", b"ex", b"exs", b"zig", b"fs", b"ml", b"hs",
    ]) {
        Some(policy.source)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_file_size_settings_are_reread_on_the_held_root() {
        let fixture = tempfile::tempdir().expect("temporary project settings");
        let root = fixture
            .path()
            .canonicalize()
            .expect("canonical fixture root");

        let settings = ProjectionRoot::open_for_project_config(&root).unwrap();
        assert!(settings.read_project_config().unwrap().is_none());
        std::fs::create_dir(root.join(".ai")).unwrap();
        assert!(settings.read_project_config().unwrap().is_none());

        let path = root.join(".ai/cockpit.toml");
        let initial = "sample = 1\r\n";
        std::fs::write(&path, initial).unwrap();
        let stored = settings.read_project_config().unwrap().unwrap();
        assert_eq!(stored.as_bytes(), initial.as_bytes());
        require_unchanged_file_size_settings(&root, &settings, &stored).unwrap();

        std::fs::write(&path, "sample = 2\n").unwrap();
        let Err(ObserverError::State { path, message }) =
            require_unchanged_file_size_settings(&root, &settings, &stored)
        else {
            panic!("expected the file-size observation error for changed settings");
        };
        assert_eq!(path, root);
        assert_eq!(
            message,
            concat!(
                "repository file-size check unavailable: ",
                "file-size policy changed during observation; rerun the check; ",
                "restore the declared inputs, then rerun verification in the same work item"
            ),
        );
    }

    #[test]
    fn fixed_core_budget_tracks_committed_identity_when_checkout_has_no_markers() {
        use cockpit_core::core_source_file_budget::IDENTITY_PATHS;
        let repo = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(repo.path())
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        run(&["init", "-q"]);
        for marker in IDENTITY_PATHS {
            let path = repo.path().join(marker);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"[package]\n").unwrap();
        }
        std::fs::write(repo.path().join("oversized.md"), vec![b'a'; 32769]).unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "baseline"]);
        let base = run(&["rev-parse", "HEAD"]);
        for marker in IDENTITY_PATHS {
            run(&["rm", "-q", "--", marker]);
        }
        run(&["commit", "-qm", "candidate without the visible markers"]);
        let candidate = run(&["rev-parse", "HEAD"]);
        let report = assess_repository_file_sizes(repo.path(), &candidate, &base)
            .unwrap()
            .expect("a Core comparison base selects the fixed budget");
        assert_eq!(report.blocked, 1);
        assert_eq!(report.findings[0].path, "oversized.md");

        #[cfg(unix)]
        {
            let path = repo.path().join("oversized.md");
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink("fixture-target.md", &path).unwrap();
            run(&["add", "--", "oversized.md"]);
            run(&["commit", "-qm", "non-regular budgeted path"]);
            let candidate = run(&["rev-parse", "HEAD"]);
            let error = assess_repository_file_sizes(repo.path(), &candidate, &base).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("oversized.md must be a regular committed file")
            );
        }
    }

    #[test]
    fn attached_checkout_reports_old_debt_and_new_sizes_without_blocking() {
        let repo = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(repo.path())
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        run(&["init", "-q"]);
        std::fs::write(repo.path().join("old.md"), [b'a'; 200]).unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "baseline"]);
        let base = run(&["rev-parse", "HEAD"]);
        std::fs::write(repo.path().join("new.rs"), [b'a'; 200]).unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "candidate"]);
        let head = run(&["rev-parse", "HEAD"]);
        assert!(
            assess_repository_file_sizes(repo.path(), &head, &base)
                .unwrap()
                .is_none()
        );

        let ai = repo.path().join(".ai");
        std::fs::create_dir(&ai).unwrap();
        let policy = |mode: &str| {
            let identity = Digest::sha256_bytes(b"fixture");
            format!(
                "protocol_version = 1\nrepository_id = \"{identity}\"\n[file_size]\nred_action = \"{mode}\"\ndebt_baseline = \"{base}\"\n[file_size.source]\nyellow_bytes = 50\nred_bytes = 100\n[file_size.documentation]\nyellow_bytes = 50\nred_bytes = 100\n"
            )
        };
        let config = ai.join("cockpit.toml");
        std::fs::write(&config, policy("block")).unwrap();
        let legacy = assess_repository_file_sizes(repo.path(), &head, &base)
            .unwrap()
            .unwrap();
        assert_eq!(
            (legacy.blocked, legacy.advisory_red, legacy.grandfathered),
            (0, 1, 1)
        );
        assert_eq!(
            legacy
                .findings
                .iter()
                .find(|finding| finding.path == "new.rs")
                .unwrap()
                .disposition,
            FileSizeDisposition::RedReported
        );
        enforce_file_size_report(repo.path(), FileSizeRedAction::ReportOnly, &legacy)
            .expect("objects report red without blocking");
        assert!(legacy.to_string().contains("green <= 49"));
        std::fs::write(config, policy("report_only")).unwrap();
        let indicated = assess_repository_file_sizes(repo.path(), &head, &base)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                indicated.blocked,
                indicated.advisory_red,
                indicated.grandfathered
            ),
            (0, 1, 1)
        );
        assert_ne!(indicated.policy_digest, legacy.policy_digest);
    }

    #[test]
    fn unavailable_hard_observation_cannot_be_continuation() {
        let root = tempfile::tempdir().unwrap();
        let mut report = report_inventory(
            &Inventory::new(),
            "candidate",
            "base",
            Digest::sha256_bytes(b"fixture"),
            FileSizeRedAction::Block,
            |_| None,
            |_, _| None,
        );
        report.unavailable = Some("fixture observation unavailable".into());
        assert!(enforce_file_size_report(root.path(), FileSizeRedAction::Block, &report).is_err());
        assert!(
            enforce_file_size_report(root.path(), FileSizeRedAction::ReportOnly, &report).is_ok()
        );
    }

    #[test]
    fn deleted_resolved_or_reintroduced_paths_cannot_keep_the_old_baseline() {
        let limits = FileSizeLimits::new(50, 100).unwrap();
        let path = b"docs/guide.md".as_slice();
        let frozen = Inventory::from([(path.to_vec(), 200)]);
        for (previous, expected) in [(None, Some(200)), (Some(180), Some(180)), (Some(100), None)] {
            let current = previous.map(|size| Inventory::from([(path.to_vec(), size)]));
            assert_eq!(
                old_red_at_same_path(path, &frozen, current.as_ref(), limits),
                expected
            );
        }
        assert_eq!(
            old_red_at_same_path(path, &frozen, Some(&Inventory::new()), limits),
            None
        );
    }

    #[test]
    fn core_inventory_uses_class_specific_warning_and_block_limits() {
        use FileSizeDisposition::{RedBlocking, Yellow};
        use cockpit_core::core_source_file_budget::BudgetClass;

        for (path, class) in [
            ("src/lib.rs", BudgetClass::Rust),
            ("tests/check.rs", BudgetClass::RustTest),
            ("docs/guide.md", BudgetClass::Markdown),
            ("AGENTS.md", BudgetClass::AgentGuidance),
            (
                "docs/reference/commands.md",
                BudgetClass::GeneratedReference,
            ),
        ] {
            assert_eq!(BudgetClass::for_path(path.as_bytes()), Some(class));
            let maximum = class.maximum() as u64;
            let warning = maximum - maximum / 5;
            for (bytes, expected) in [
                (warning - 1, None),
                (warning, Some(Yellow)),
                (maximum, Some(Yellow)),
                (maximum + 1, Some(RedBlocking)),
            ] {
                let inventory = Inventory::from([
                    (path.as_bytes().to_vec(), bytes),
                    (b"ignored.bin".to_vec(), u64::MAX),
                ]);
                let report = report_inventory(
                    &inventory,
                    "candidate",
                    "base",
                    Digest::sha256_bytes(b"core"),
                    FileSizeRedAction::Block,
                    |key| BudgetClass::for_path(key).map(|class| class.limits()),
                    |_, _| None,
                );
                assert_eq!(report.candidate, "candidate");
                assert_eq!(report.comparison_base, "base");
                assert_eq!(report.policy_digest, Digest::sha256_bytes(b"core"));
                assert!(report.unavailable.is_none());
                assert_eq!(report.warnings, usize::from(expected == Some(Yellow)));
                assert_eq!(report.blocked, usize::from(expected == Some(RedBlocking)));
                assert_eq!((report.advisory_red, report.grandfathered), (0, 0));
                assert_eq!(report.findings.len(), usize::from(expected.is_some()));
                if let Some(disposition) = expected {
                    let finding = &report.findings[0];
                    assert_eq!(finding.path, path);
                    assert_eq!(finding.disposition, disposition);
                    assert_eq!(finding.bytes, bytes);
                    assert_eq!(finding.limit_bytes, maximum);
                    assert_eq!(finding.green_max_bytes, warning - 1);
                }
            }
        }
    }
}
