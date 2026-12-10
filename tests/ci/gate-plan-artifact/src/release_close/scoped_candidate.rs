use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    path::Path,
    process::{Command, ExitStatus},
};

use super::{IntelStage, bound_intel_request, require_macos_checkout};

type Step = (&'static str, Command);

pub(super) fn run(scratch: &Path, operation: &str) -> Result<i32> {
    let root = env::current_dir()?;
    let (source, request) = bound_intel_request(&root, IntelStage::Candidate)?;
    let target = request["publishTarget"]
        .as_str()
        .context("missing scoped macOS target")?;
    require_macos_checkout(&root, &source, target)?;

    match operation {
        "scoped-macos-build" => run_sequence(build_commands(&root, target)),
        "scoped-macos-stage" => run_sequence(stage_commands(&root, target)),
        "scoped-macos-staged-acceptance" => {
            let repository = env::var("GITHUB_REPOSITORY")?;
            let from = env::var("FROM_TAG")?;
            let to = env::var("TO_TAG")?;
            ensure!(
                request["fromTag"] == from && request["tag"] == to,
                "scoped macOS acceptance tags differ from bound predecessor and ReleasePlan"
            );
            run_sequence(acceptance_commands(
                &root,
                scratch,
                target,
                &repository,
                &from,
                &to,
            ))
        }
        _ => bail!("unknown scoped macOS release operation"),
    }
}

fn build_commands(root: &Path, target: &str) -> [Step; 4] {
    let source = root.join("release-source");
    let helper = root.join("target/release/cockpit-release");
    let mut local = Command::new("cargo");
    local.current_dir(root).args([
        "build",
        "--locked",
        "--release",
        "--package",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
        "--bin",
        "cockpit-release",
    ]);
    let mut native = Command::new("cargo");
    native.current_dir(&source).args([
        "build",
        "--locked",
        "--release",
        "--package",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
        "--target",
        target,
    ]);
    let mut verify = Command::new(&helper);
    verify
        .current_dir(&source)
        .args(["verify-macos-runtime", "--target", target]);
    let mut package = Command::new(helper);
    package
        .current_dir(&source)
        .args(["package-build-artifacts", "--target", target]);
    [
        ("build workflow helpers", local),
        ("build selected native release runtime", native),
        ("verify native runtime architecture", verify),
        ("package the selected scoped release", package),
    ]
}

fn stage_commands(root: &Path, target: &str) -> [Step; 3] {
    let helper = root.join("target/release/cockpit-release");
    let mut bind = Command::new(&helper);
    bind.current_dir(root.join("release-source"))
        .args(["bind-build-sbom", "--target", target]);
    let mut stage = Command::new(root.join("target/release/ai-cockpit"));
    stage.current_dir(root).args([
        "__stage-platform-release",
        "--plan",
        "scoped-plan/release-input-preflight.json",
        "--dist",
        "release-source/dist",
        "--target-build-source",
        "release-source",
        "--output",
        "dist",
    ]);
    let mut inspect = Command::new(helper);
    inspect.current_dir(root).args([
        "inspect-bound-smoke-archive",
        "--dist",
        "dist",
        "--target",
        target,
    ]);
    [
        ("bind candidate SBOM", bind),
        ("stage the exact digest-bound candidate", stage),
        ("inspect the staged archive", inspect),
    ]
}

fn acceptance_commands(
    root: &Path,
    scratch: &Path,
    target: &str,
    repository: &str,
    from: &str,
    to: &str,
) -> [Step; 2] {
    let helper = root.join("target/release/cockpit-release");
    let source = root.join("release-source");
    let mut install = Command::new(&helper);
    install
        .current_dir(root)
        .args([
            "adopter-acceptance",
            "--repository",
            repository,
            "--tag",
            to,
            "--target",
            target,
            "--candidate-dir",
            "dist",
            "--source-repo",
        ])
        .arg(&source)
        .arg("--output")
        .arg(scratch.join("staged-intel-install"));
    let mut upgrade = Command::new(helper);
    upgrade
        .current_dir(root)
        .args([
            "adopter-upgrade-acceptance",
            "--repository",
            repository,
            "--from-tag",
            from,
            "--to-tag",
            to,
            "--target",
            target,
            "--to-candidate-dir",
            "dist",
            "--source-repo",
        ])
        .arg(&source)
        .arg("--output")
        .arg(scratch.join("staged-intel-upgrade"));
    [
        ("native staged adopter", install),
        ("native staged N-1 adopter", upgrade),
    ]
}

fn run_sequence(commands: impl IntoIterator<Item = Step>) -> Result<i32> {
    for (label, mut command) in commands {
        let status = command.status().with_context(|| format!("start {label}"))?;
        if !status.success() {
            eprintln!("scoped macOS candidate: {label} failed: {status}");
            return Ok(failure_code(status));
        }
    }
    Ok(0)
}

fn failure_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn both_targets_build_from_release_source_and_inspect_the_bound_archive() {
        let root = Path::new("/fixtures/workspace");
        for target in ["x86_64-apple-darwin", "aarch64-apple-darwin"] {
            let [(_, bootstrap), (_, native), (_, verify), (_, package)] =
                build_commands(root, target);
            assert_eq!(bootstrap.get_current_dir(), Some(root));
            assert_eq!(
                &argv(&bootstrap)[5..],
                ["--bin", "ai-cockpit", "--bin", "cockpit-release"]
            );
            assert_eq!(
                native.get_current_dir(),
                Some(root.join("release-source").as_path())
            );
            assert_eq!(&argv(&native)[7..], ["--target", target]);
            assert_eq!(argv(&verify), ["verify-macos-runtime", "--target", target]);
            assert_eq!(
                argv(&package),
                ["package-build-artifacts", "--target", target]
            );
            let [(_, sbom), (_, stage), (_, inspect)] = stage_commands(root, target);
            assert_eq!(
                sbom.get_current_dir(),
                Some(root.join("release-source").as_path())
            );
            assert_eq!(argv(&sbom), ["bind-build-sbom", "--target", target]);
            assert_eq!(
                argv(&stage),
                [
                    "__stage-platform-release",
                    "--plan",
                    "scoped-plan/release-input-preflight.json",
                    "--dist",
                    "release-source/dist",
                    "--target-build-source",
                    "release-source",
                    "--output",
                    "dist"
                ]
            );
            assert_eq!(
                argv(&inspect),
                [
                    "inspect-bound-smoke-archive",
                    "--dist",
                    "dist",
                    "--target",
                    target
                ]
            );
        }
    }

    #[test]
    fn staged_install_and_upgrade_bind_the_same_source_but_have_separate_receipt_paths() {
        let root = Path::new("/fixtures/workspace");
        let scratch = Path::new("/fixtures/scratch");
        let [(_, install), (_, upgrade)] = acceptance_commands(
            root,
            scratch,
            "x86_64-apple-darwin",
            "fixture/project",
            "v1.0.0",
            "v1.0.1",
        );
        let install = argv(&install);
        let upgrade = argv(&upgrade);
        assert_eq!(
            &install[3..7],
            ["--tag", "v1.0.1", "--target", "x86_64-apple-darwin"]
        );
        assert_eq!(
            &upgrade[3..9],
            [
                "--from-tag",
                "v1.0.0",
                "--to-tag",
                "v1.0.1",
                "--target",
                "x86_64-apple-darwin"
            ]
        );
        assert_eq!(
            &install[7..11],
            [
                "--candidate-dir",
                "dist",
                "--source-repo",
                "/fixtures/workspace/release-source"
            ]
        );
        assert_eq!(
            &upgrade[9..13],
            [
                "--to-candidate-dir",
                "dist",
                "--source-repo",
                "/fixtures/workspace/release-source"
            ]
        );
        assert_eq!(
            install.last().unwrap(),
            "/fixtures/scratch/staged-intel-install"
        );
        assert_eq!(
            upgrade.last().unwrap(),
            "/fixtures/scratch/staged-intel-upgrade"
        );
    }

    #[cfg(unix)]
    #[test]
    fn failed_stage_preserves_exit_status_and_prevents_the_next_action() {
        let failure = Command::new("/usr/bin/false");
        let missing = Command::new("/definitely-not-present-cockpit-release-stage");
        assert_eq!(
            run_sequence([("fail", failure), ("never launched", missing)]).unwrap(),
            1
        );
    }
}
