use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use cockpit_core::Digest;
use cockpit_git::{GitRepository, RepositorySnapshot};
use cockpit_protocol::source_coverage::{
    SourceCoverageAdvisory as Advisory, SourceCoverageUnavailable as Reason,
};
use cockpit_verification::source_coverage::{self, CoveragePlan, CoverageScope};
use cockpit_verification::{VerificationCommand, VerificationReusePolicy, execute_bounded};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

const MARKER: &str = ".cargo/core-source-coverage";
const VERSION: &[u8] = b"ai-cockpit-core-source-coverage-v1\n";
const SNAPSHOT_LIMIT: usize = 2 * 1024 * 1024;
const REPORT_LIMIT: u64 = 8 * 1024 * 1024;
const ADVISORY_LIMIT: u64 = 48 * 1024;
const COVERAGE_TIMEOUT_SECONDS: u64 = 90;

fn bounded_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn enabled(root: &Path) -> bool {
    bounded_file(&root.join(MARKER), VERSION.len() as u64).as_deref() == Some(VERSION)
        && root
            .join("crates/cockpit-verification/src/source_coverage.rs")
            .is_file()
        && root.join("crates/cockpit-core/Cargo.toml").is_file()
}

fn unavailable(reason: Reason) -> Advisory {
    Advisory::NotMeasured { reason }
}

fn clean(paths: &[String]) -> bool {
    paths
        .iter()
        .all(|path| path == ".ai" || path.starts_with(".ai/"))
}

fn key(contract: &super::CanonicalContractDocument, source: &str) -> String {
    let identity = format!(
        "{}|{}|{}|{source}",
        contract.contract.repository_id, contract.contract.work_item_id, contract.digest
    );
    Digest::sha256_bytes(identity.as_bytes())
        .as_str()
        .trim_start_matches("sha256:")
        .to_owned()
}

fn storage(root: &Path) -> Option<Dir> {
    let root_dir = Dir::open_ambient_dir(root, cap_std::ambient_authority()).ok()?;
    let ai = super::open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai")).ok()?;
    super::open_cap_directory_nofollow_strict(&ai, "locks", &root.join(".ai/locks")).ok()
}

fn active_contract(root: &Path, work_item: &str) -> Option<super::CanonicalContractDocument> {
    super::read_contract_document(
        &root
            .join(".ai/work-items/active")
            .join(format!("{work_item}.contract.json")),
    )
    .ok()
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct StoredCoverage {
    binding: String,
    advisory: Advisory,
}

fn slot(work_item: &str) -> String {
    Digest::sha256_bytes(work_item.as_bytes())
        .as_str()
        .trim_start_matches("sha256:")
        .to_owned()
}

fn load(directory: &Dir, name: &str, binding: &str) -> Option<Advisory> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = directory.open_with(name, &options).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > ADVISORY_LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(ADVISORY_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > ADVISORY_LIMIT {
        return None;
    }
    let stored: StoredCoverage = serde_json::from_slice(&bytes).ok()?;
    (stored.binding == binding).then_some(stored.advisory)
}

fn reusable(directory: &Dir, name: &str, binding: &str) -> bool {
    match load(directory, name, binding) {
        Some(
            Advisory::Measured { .. }
            | Advisory::NotMeasured {
                reason: Reason::NoRuntimeImpact,
            },
        ) => true,
        Some(Advisory::NotMeasured { .. }) => directory
            .symlink_metadata(name)
            .ok()
            .and_then(|value| value.modified().ok())
            .and_then(|time| time.into_std().elapsed().ok())
            .is_some_and(|age| age < std::time::Duration::from_secs(300)),
        None => false,
    }
}

fn publish(directory: &Dir, name: &str, bytes: &[u8]) -> Option<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let scratch = format!("{name}.{}.{sequence}.tmp", std::process::id());
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    let mut output = directory.open_with(&scratch, &options).ok()?;
    let written = output.write_all(bytes);
    drop(output);
    if written.is_ok() && directory.rename(&scratch, directory, name).is_ok() {
        return Some(());
    }
    let _ = directory.remove_file(scratch);
    None
}

pub(super) fn for_outcome(
    root: &Path,
    work_item: &str,
    snapshot: &RepositorySnapshot,
) -> Option<Box<Advisory>> {
    if !enabled(root) {
        return None;
    }
    let read = || {
        let directory = storage(root)?;
        let name = format!("{}.source-coverage.json", slot(work_item));
        if !directory.symlink_metadata(&name).ok()?.is_file() {
            return None;
        }
        let contract = active_contract(root, work_item)?;
        if !clean(&snapshot.changed_paths) {
            return Some(unavailable(Reason::SourceUnconfirmed));
        }
        let git = GitRepository::discover(root).ok()?;
        let observed = git.source_snapshot_bounded(SNAPSHOT_LIMIT).ok()?;
        if observed.head != snapshot.head || !clean(&observed.changed_paths) {
            return Some(unavailable(Reason::SourceUnconfirmed));
        }
        let source = observed.source_tree_digest;
        load(&directory, &name, &key(&contract, &source))
    };
    Some(Box::new(read().unwrap_or_else(|| {
        unavailable(Reason::NoMatchingVerification)
    })))
}

pub fn observe_after_verification(
    root: &Path,
    work_item: &str,
    receipt: &cockpit_verification::VerificationReceipt,
    snapshot: &RepositorySnapshot,
    runtime: &super::RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) {
    if std::env::var_os("CI").is_some()
        || super::validate_work_item_id(work_item).is_err()
        || !enabled(root)
        || !clean(&snapshot.changed_paths)
    {
        return;
    }
    let Some(local_root) = std::env::var_os("AI_COCKPIT_CORE_COVERAGE_ROOT")
        .and_then(|path| fs::canonicalize(path).ok())
    else {
        return;
    };
    if fs::canonicalize(root).ok().as_ref() != Some(&local_root) {
        return;
    }
    let Some(allowed) = source_coverage::admitted_packages(receipt) else {
        return;
    };
    let collect = || -> Option<()> {
        let root = fs::canonicalize(root).ok()?;
        let directory = storage(&root)?;
        let contract = active_contract(&root, work_item)?;
        let base = contract
            .contract
            .base_commit
            .as_deref()
            .or_else(|| receipt.plan_receipt.as_ref()?.base_revision.as_deref())?;
        let git = GitRepository::discover(&root).ok()?;
        let before = git.source_snapshot_bounded(SNAPSHOT_LIMIT).ok()?;
        if before.head != snapshot.head || !clean(&before.changed_paths) {
            return None;
        }
        let identity = key(&contract, &before.source_tree_digest);
        let slot = slot(work_item);
        let name = format!("{slot}.source-coverage.json");
        if reusable(&directory, &name, &identity) {
            return Some(());
        }
        let lock_name = format!("{slot}.source-coverage.lock");
        let mut options = OpenOptions::new();
        options.write(true).create(true).follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK);
        }
        let lock = directory.open_with(&lock_name, &options).ok()?.into_std();
        if !lock.metadata().ok()?.is_file() {
            return None;
        }
        lock.try_lock().ok()?;
        if reusable(&directory, &name, &identity) {
            return Some(());
        }
        let impact = git
            .observe_scope_paths(base, before.head.as_deref()?)
            .ok()?;
        if !clean(&impact.working_paths) {
            return None;
        }
        super::task_authorization::require_task_caller(
            &root,
            work_item,
            "run_verification",
            runtime,
            caller,
        )
        .ok()?;
        let advisory = source_coverage::plan(&impact.committed_paths).map_or_else(
            || unavailable(Reason::NoRuntimeImpact),
            |plan| {
                if matches!(&plan.scope, CoverageScope::Packages(packages) if packages.iter().any(|package| !allowed.contains(package))) {
                    return unavailable(Reason::NoMatchingVerification);
                }
                run(&root, plan, allowed, &contract.contract)
            },
        );
        let after = git.source_snapshot_bounded(SNAPSHOT_LIMIT).ok()?;
        if before.head != after.head
            || before.source_tree_digest != after.source_tree_digest
            || !clean(&after.changed_paths)
            || active_contract(&root, work_item)?.digest != contract.digest
        {
            return None;
        }
        let bytes = serde_json::to_vec(&StoredCoverage {
            binding: identity,
            advisory,
        })
        .ok()?;
        if bytes.len() as u64 > ADVISORY_LIMIT {
            return None;
        }
        publish(&directory, &name, &bytes)
    };
    let _ = collect();
}

fn required_scenarios_without_declared_check(contract: &cockpit_protocol::Contract) -> Vec<String> {
    let Some(entries) = contract
        .scenario_coverage
        .as_ref()
        .and_then(|value| cockpit_protocol::validate_scenario_coverage_projection(value).ok())
    else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| {
            entry.required
                && !contract.verification.iter().any(|declaration| {
                    matches!(declaration, cockpit_protocol::VerificationDeclaration::Check(check)
            if check.required && check.covers_scenarios.contains(&entry.scenario))
                })
        })
        .map(|entry| {
            entry
                .scenario
                .chars()
                .filter(|ch| !ch.is_control())
                .take(120)
                .collect()
        })
        .take(5)
        .collect()
}

fn run(
    root: &Path,
    plan: CoveragePlan,
    admitted: &[String],
    contract: &cockpit_protocol::Contract,
) -> Advisory {
    let Ok(output) = tempfile::tempdir() else {
        return unavailable(Reason::CollectionFailed);
    };
    let report = output.path().join("report.json");
    let Some(report_arg) = report.to_str() else {
        return unavailable(Reason::CollectionFailed);
    };
    let workspace = matches!(plan.scope, CoverageScope::Workspace);
    let packages = match plan.scope {
        CoverageScope::Packages(packages) => packages,
        CoverageScope::Workspace => admitted.to_vec(),
    };
    let mut args = [
        "coverage",
        "--offline",
        "--json",
        "--summary-only",
        "--output-path",
        report_arg,
    ]
    .map(str::to_owned)
    .to_vec();
    for package in &packages {
        args.extend(["--package".into(), package.clone()]);
    }
    let command = VerificationCommand::new(
        "core-source-coverage",
        "cargo",
        args,
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(root)
    .with_environment(vec![
        (
            "CARGO_TARGET_DIR".into(),
            output.path().join("target").into_os_string(),
        ),
        (
            "CARGO_LLVM_COV_TARGET_DIR".into(),
            output.path().join("instrumented").into_os_string(),
        ),
    ])
    .with_timeout_seconds(COVERAGE_TIMEOUT_SECONDS);
    let Ok(result) = execute_bounded(vec![command], 1) else {
        return unavailable(Reason::CollectionFailed);
    };
    if !result.passed {
        return unavailable(Reason::CollectionFailed);
    }
    let Some(bytes) = bounded_file(&report, REPORT_LIMIT) else {
        return unavailable(Reason::InvalidReport);
    };
    let Ok(mut review) = source_coverage::review_report(root, &plan.source_paths, &bytes) else {
        return unavailable(Reason::InvalidReport);
    };
    let changed_files_with_gaps = review.gaps.len();
    review.gaps.sort_by_key(|gap| {
        (
            gap.uncovered_lines.is_none(),
            std::cmp::Reverse(gap.uncovered_lines),
        )
    });
    review.gaps.truncate(5);
    Advisory::Measured {
        workspace,
        packages,
        measured_changed_files: review.measured_files,
        changed_files_with_gaps,
        gaps: review.gaps,
        elapsed_ms: u64::try_from(result.elapsed_ms).unwrap_or(u64::MAX),
        required_scenarios_without_declared_check: required_scenarios_without_declared_check(
            contract,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_from_a_different_source_or_contract_is_not_reused() {
        let temp = tempfile::tempdir().expect("temporary checkout");
        fs::create_dir_all(temp.path().join(".ai/locks")).expect("bounded advisory directory");
        let directory = storage(temp.path()).expect("pinned directory");
        let advisory = Advisory::Measured {
            workspace: false,
            packages: vec!["cockpit-core".into()],
            measured_changed_files: 1,
            changed_files_with_gaps: 0,
            gaps: Vec::new(),
            elapsed_ms: 12,
            required_scenarios_without_declared_check: Vec::new(),
        };
        let stored = StoredCoverage {
            binding: "source-and-contract-A".into(),
            advisory: advisory.clone(),
        };
        let bytes = serde_json::to_vec(&stored).expect("coverage report");
        assert!(publish(&directory, "coverage.json", &bytes).is_some());
        assert_eq!(
            load(&directory, "coverage.json", "source-and-contract-A"),
            Some(advisory)
        );
        assert_eq!(
            load(&directory, "coverage.json", "source-and-contract-B"),
            None
        );
    }

    #[test]
    #[ignore = "requires the optional pinned cargo-llvm-cov and llvm-tools"]
    fn native_source_coverage_runs_with_an_isolated_instrumented_build() {
        let temp = tempfile::tempdir().expect("temporary checkout");
        let root = temp.path().canonicalize().expect("canonical checkout");
        fs::create_dir_all(root.join(".cargo")).expect("Cargo configuration directory");
        fs::write(
            root.join(".cargo/config.toml"),
            include_bytes!("../../../.cargo/config.toml"),
        )
        .expect("Core coverage alias");
        fs::create_dir_all(root.join("crates/cockpit-core/src")).expect("package directory");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/cockpit-core\"]\n",
        )
        .expect("workspace");
        fs::write(
            root.join("crates/cockpit-core/Cargo.toml"),
            "[package]\nname = \"cockpit-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("package manifest");
        fs::write(root.join("crates/cockpit-core/src/lib.rs"), "pub fn select(b: bool) -> i32 {\n    if b {\n        1\n    } else {\n        2\n    }\n}\n#[test]\nfn positive() { assert_eq!(select(true), 1); }\n").expect("fixture source");
        assert!(
            std::process::Command::new(env!("CARGO"))
                .current_dir(&root)
                .args(["generate-lockfile", "--offline"])
                .status()
                .expect("Cargo")
                .success()
        );
        let contract: cockpit_protocol::Contract = serde_json::from_slice(include_bytes!(
            "../../../tests/conformance/fixtures/unsupported-completion/contract.json"
        ))
        .expect("synthetic Contract");
        let advisory = run(
            &root,
            source_coverage::plan(&["crates/cockpit-core/src/lib.rs".into()])
                .expect("impacted crate"),
            &["cockpit-core".into()],
            &contract,
        );
        let Advisory::Measured {
            measured_changed_files,
            gaps,
            ..
        } = advisory
        else {
            panic!("expected real source coverage, got {advisory:?}");
        };
        assert_eq!(measured_changed_files, 1);
        assert_eq!(gaps[0].uncovered_lines, Some(1));
        assert!(
            !root.join("target").exists(),
            "collector must not populate the ordinary target"
        );
    }
}
