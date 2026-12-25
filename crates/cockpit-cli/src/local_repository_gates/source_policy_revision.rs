use super::impact_handoff_rule::exact_native_eq;
use anyhow::{Result, bail, ensure};
use cockpit_git::GitRepository;
use std::path::Path;

const GIT_OUTPUT_LIMIT: usize = 64 * 1024;

#[cfg(any(test, target_os = "linux", windows))]
pub(super) fn verify_tested_merge(
    repository: &Path,
    tested: &str,
    route_base: &str,
    route_head: &str,
) -> Result<()> {
    let git = GitRepository::discover(repository)?;
    let actual = git.commit_parent_oids_bounded(tested, GIT_OUTPUT_LIMIT)?;
    let [tested_base, tested_source] = actual.as_slice() else {
        bail!("hosted source policy requires a tested pull request merge with exactly two parents");
    };
    ensure!(
        tested_source == route_head,
        "hosted source policy tested merge does not bind the pull request source parent"
    );
    ensure!(
        git.is_ancestor_bounded(route_base, tested_base, GIT_OUTPUT_LIMIT)?,
        "hosted source policy pull request route base is not an ancestor of the tested base"
    );
    Ok(())
}

pub(crate) fn check_exact_ci_source(
    repository: &Path,
    event: &str,
    tested: &str,
    expected_base: &str,
    expected_source: &str,
) -> Result<()> {
    match event {
        "pull_request" => {
            let git = GitRepository::discover(repository)?;
            let actual = git.commit_parent_oids_bounded(tested, GIT_OUTPUT_LIMIT)?;
            ensure!(
                super::impact_handoff_rule::exact_shared_ci_pr_source!(
                    exact_native_eq,
                    actual.len(),
                    2,
                    actual.first().map(String::as_str),
                    expected_base,
                    actual.get(1).map(String::as_str),
                    expected_source
                ),
                "CI shared source policy requires the exact pull request base and source parents"
            );
        }
        "push" => ensure!(
            tested == expected_source,
            "CI shared source policy push checkout must match the route head"
        ),
        _ => bail!("unsupported CI source policy event"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn accepts_exact_and_advanced_bases_but_not_unbound_git_objects() {
        let repository = tempfile::tempdir().expect("temporary Git repository");
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .current_dir(repository.path())
                .output()
                .expect("run fixture Git");
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout)
                .expect("Git object ID")
                .trim()
                .to_owned()
        };
        git(&["init", "-qb", "main"]);
        git(&["commit", "--allow-empty", "-qm", "fixture root"]);
        let tree = git(&["rev-parse", "HEAD^{tree}"]);
        let base = git(&["rev-parse", "HEAD"]);
        let newer = git(&["commit-tree", &tree, "-p", &base, "-m", "newer base"]);
        let source = git(&["commit-tree", &tree, "-p", &base, "-m", "PR source"]);
        let foreign = git(&["commit-tree", &tree, "-m", "unrelated history"]);
        let merge = |first: &str, second: &str| {
            git(&[
                "commit-tree",
                &tree,
                "-p",
                first,
                "-p",
                second,
                "-m",
                "tested merge",
            ])
        };
        let exact = merge(&base, &source);
        let advanced = merge(&newer, &source);
        verify_tested_merge(repository.path(), &exact, &base, &source).expect("exact event base");
        verify_tested_merge(repository.path(), &advanced, &base, &source)
            .expect("event base is an ancestor of the tested base");
        for (tested, route_base, route_head) in [
            (&advanced, &base, &foreign),
            (&advanced, &foreign, &source),
            (&exact, &newer, &source),
            (&merge(&source, &newer), &base, &source),
            (&source, &base, &source),
        ] {
            assert!(
                verify_tested_merge(repository.path(), tested, route_base, route_head).is_err()
            );
        }
    }
}
