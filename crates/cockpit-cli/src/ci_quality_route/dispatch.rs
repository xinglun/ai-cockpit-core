use anyhow::Result;
use std::path::{Path, PathBuf};

pub(super) fn contract_gate_command(
    runtime: &Path,
    repo: &Path,
    contract: &Path,
    stage: &str,
    base: &str,
) -> std::process::Command {
    let mut command = std::process::Command::new(runtime);
    command
        .current_dir(repo)
        .args(["gate", "--repo"])
        .arg(repo)
        .arg("--contract")
        .arg(contract)
        .args(["--stage", stage, "--runner", "hosted"])
        .args(["--base-revision", base])
        .arg("--report")
        .arg(repo.join("target/rust-contract-quality-gate.json"));
    command
}

pub(super) fn hosted_verification_repository(
    repo: &Path,
    lane: &str,
    has_contract: bool,
    resolve_active: impl FnOnce(&Path, &Path) -> Result<PathBuf>,
) -> Result<PathBuf> {
    match (lane, has_contract) {
        ("active", true) => resolve_active(
            repo,
            Path::new("target/hosted-runtime-worktree-cleanup.json"),
        ),
        ("archived", true) | ("ordinary", false) => Ok(repo.to_owned()),
        _ => anyhow::bail!("hosted quality route lane and Contract do not agree"),
    }
}

pub(super) fn hosted_gate_command(
    repo: &Path,
    runtime: &Path,
    verification_repository: &Path,
    checker: &Path,
    checker_digest: &str,
    has_contract: bool,
) -> std::process::Command {
    let mut command = std::process::Command::new(runtime);
    command
        .current_dir(repo)
        .env(
            "AI_COCKPIT_VERIFICATION_REPOSITORY",
            verification_repository,
        )
        .env("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN", runtime)
        .args(["__repository-gate-execute", "--hosted-session", "--repo"])
        .arg(repo)
        .args(["--manifest", "tests/ci/repository_gate_manifest.json"])
        .args(["--route-receipt", "target/quality-route.json"])
        .args(["--report", "target/repository-gates.json"])
        .arg("--runtime-shadow-policy-bin")
        .arg(checker)
        .args(["--runtime-shadow-policy-sha256", checker_digest]);
    if has_contract {
        command
            .arg("--contract-gate-report")
            .arg("target/rust-contract-quality-gate.json");
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_dispatch_binds_the_exact_native_program_arguments_and_scope() {
        let repo = Path::new("synthetic-repository");
        let runtime = repo.join("target/release/ai-cockpit");
        let checker = repo.join("target/release/cockpit-runtime-shadow-policy");
        let active = repo.join("attached");
        let lexical = |path: &Path| path.to_string_lossy().into_owned();
        let forbidden = |_: &Path, _: &Path| {
            panic!("only the active admitted lane may resolve attached evidence")
        };
        assert_eq!(
            hosted_verification_repository(repo, "ordinary", false, forbidden).unwrap(),
            repo
        );
        assert_eq!(
            hosted_verification_repository(repo, "archived", true, forbidden).unwrap(),
            repo
        );
        for (lane, has_contract) in [
            ("active", false),
            ("archived", false),
            ("ordinary", true),
            ("unknown", true),
        ] {
            assert!(hosted_verification_repository(repo, lane, has_contract, forbidden).is_err());
        }
        let mut resolve_count = 0;
        let selected = hosted_verification_repository(repo, "active", true, |source, receipt| {
            assert_eq!(source, repo);
            assert_eq!(
                receipt,
                Path::new("target/hosted-runtime-worktree-cleanup.json")
            );
            resolve_count += 1;
            Ok(active.clone())
        })
        .unwrap();
        assert_eq!(selected, active);
        assert_eq!(resolve_count, 1);
        for (repository, has_contract) in [(repo, false), (active.as_path(), true), (repo, true)] {
            let command = hosted_gate_command(
                repo,
                &runtime,
                repository,
                &checker,
                "exact-digest",
                has_contract,
            );
            assert_eq!(command.get_program(), runtime.as_os_str());
            assert_eq!(command.get_current_dir(), Some(repo));
            let mut expected = [
                "__repository-gate-execute",
                "--hosted-session",
                "--repo",
                &lexical(repo),
                "--manifest",
                "tests/ci/repository_gate_manifest.json",
                "--route-receipt",
                "target/quality-route.json",
                "--report",
                "target/repository-gates.json",
                "--runtime-shadow-policy-bin",
                &lexical(&checker),
                "--runtime-shadow-policy-sha256",
                "exact-digest",
            ]
            .map(str::to_owned)
            .to_vec();
            if has_contract {
                expected.extend([
                    "--contract-gate-report".into(),
                    "target/rust-contract-quality-gate.json".into(),
                ]);
            }
            assert_eq!(
                command
                    .get_args()
                    .map(|arg| arg.to_string_lossy())
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(
                command.get_envs().collect::<Vec<_>>(),
                [
                    (
                        std::ffi::OsStr::new("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN"),
                        Some(runtime.as_os_str())
                    ),
                    (
                        std::ffi::OsStr::new("AI_COCKPIT_VERIFICATION_REPOSITORY"),
                        Some(repository.as_os_str())
                    ),
                ]
            );
        }
        let contract = repo.join("active.contract.json");
        let command = contract_gate_command(&runtime, repo, &contract, "merge", "exact-base");
        assert_eq!(command.get_program(), runtime.as_os_str());
        assert_eq!(command.get_current_dir(), Some(repo));
        assert_eq!(command.get_envs().count(), 0);
        assert_eq!(
            command
                .get_args()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>(),
            [
                "gate",
                "--repo",
                &lexical(repo),
                "--contract",
                &lexical(&contract),
                "--stage",
                "merge",
                "--runner",
                "hosted",
                "--base-revision",
                "exact-base",
                "--report",
                &lexical(&repo.join("target/rust-contract-quality-gate.json")),
            ]
        );
    }
}
