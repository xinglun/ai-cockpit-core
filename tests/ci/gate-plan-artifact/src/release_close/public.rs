use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::json;
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

use super::{download, gh_json, peeled_commit, select_artifact};

#[path = "../public_rerun_rule.rs"]
mod public_rerun_rule;
use public_rerun_rule::{
    FileObservation, FreshInstallRoute, first_source_release_eligible, fresh_install_route,
};

#[path = "../../../../../crates/cockpit-release/src/published_predecessor/mod.rs"]
pub(super) mod published_predecessor;
use published_predecessor::{
    PairPurpose, PublishedRelease, immediate_predecessor, is_stable_tag,
    select_published_predecessor,
};

#[derive(Clone, Copy)]
pub(super) enum PublicReceipt {
    Handoff,
    Install,
    Upgrade,
}

pub(super) fn restore_public(scratch: &Path, receipt: PublicReceipt) -> Result<()> {
    let root = env::current_dir()?;
    let (stem, directory) = match receipt {
        PublicReceipt::Handoff => {
            let directory = root.join("handoff");
            if directory.join("homebrew-handoff.json").is_file() {
                return Ok(());
            }
            ("ai-cockpit-publish-handoff".into(), directory)
        }
        PublicReceipt::Install => (
            format!("release-adopter-acceptance-{}", env::var("RELEASE_TAG")?),
            scratch.join("release-adopter-acceptance"),
        ),
        PublicReceipt::Upgrade => (
            format!("release-adopter-upgrade-{}", env::var("RELEASE_TAG")?),
            scratch.join("release-adopter-upgrade"),
        ),
    };
    let id = env::var("GITHUB_RUN_ID")?;
    let previous = previous_attempt()?;
    if source_only_first_release()
        && matches!(receipt, PublicReceipt::Handoff | PublicReceipt::Install)
    {
        return restore_first_release(&root, scratch, &directory, &stem, &id, previous, receipt);
    }
    download(
        &root,
        &env::var("GITHUB_REPOSITORY")?,
        &id,
        &format!("{stem}-{id}-{previous}"),
        &directory,
    )
}

fn source_only_first_release() -> bool {
    first_source_release_eligible!(
        env::var("RELEASE_PLAN_MODE").as_deref().ok(),
        env::var("INPUT_FROM_TAG").as_deref().ok()
    )
}

fn restore_first_release(
    root: &Path,
    scratch: &Path,
    destination: &Path,
    stem: &str,
    run: &str,
    latest_past_attempt: u64,
    receipt: PublicReceipt,
) -> Result<()> {
    let repository = env::var("GITHUB_REPOSITORY")?;
    let pages = gh_json(
        root,
        &[
            "api",
            "--paginate",
            "--slurp",
            &format!("repos/{repository}/actions/runs/{run}/artifacts"),
        ],
    )?;
    let artifact = latest_previous_artifact(&pages, stem, run, latest_past_attempt)?;
    if matches!(receipt, PublicReceipt::Handoff) {
        let artifact = artifact.context(
            "No same-run publication handoff exists; rerun the original publish_handoff job without republishing",
        )?;
        return download(root, &repository, run, artifact, destination);
    }

    let Some(artifact) = artifact else {
        return Ok(());
    };
    let staged = tempfile::tempdir_in(scratch)?;
    download(root, &repository, run, artifact, staged.path())?;
    let identity = regular_or_absent(&staged.path().join("phase-identity.json"))?;
    let receipts = regular_or_absent(&staged.path().join("phase-receipts.json"))?;
    match fresh_install_route!(
        env::var("RELEASE_PLAN_MODE").as_deref().ok(),
        env::var("INPUT_FROM_TAG").as_deref().ok(),
        identity,
        receipts
    ) {
        FreshInstallRoute::Fresh => Ok(()),
        FreshInstallRoute::Resume => {
            ensure!(
                fs::symlink_metadata(destination)
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound),
                "refusing to overwrite prior public install output"
            );
            fs::rename(staged.path(), destination)?;
            Ok(())
        }
        FreshInstallRoute::Blocked => anyhow::bail!(
            "public install recovery contains incomplete phase identity; preserve the existing evidence"
        ),
    }
}

fn regular_or_absent(path: &Path) -> Result<FileObservation> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(FileObservation::Regular),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(FileObservation::Absent),
        Ok(_) => anyhow::bail!(
            "public phase evidence must be a regular file: {}",
            path.display()
        ),
        Err(error) => Err(error.into()),
    }
}

fn latest_previous_artifact<'a>(
    inventory: &'a serde_json::Value,
    stem: &str,
    run: &str,
    latest_past_attempt: u64,
) -> Result<Option<&'a str>> {
    let pages = inventory
        .as_array()
        .filter(|pages| !pages.is_empty())
        .context("incomplete same-run artifact inventory")?;
    let prefix = format!("{stem}-{run}-");
    let mut latest = None;
    let mut seen_attempts = std::collections::BTreeSet::new();
    for page in pages {
        let artifacts = page["artifacts"]
            .as_array()
            .context("malformed same-run artifact inventory")?;
        for entry in artifacts {
            let name = entry["name"].as_str().context("artifact has no name")?;
            let expired = entry["expired"]
                .as_bool()
                .context("artifact expiry is unknown")?;
            let Some(attempt) = name.strip_prefix(&prefix).and_then(|value| {
                value.parse::<u64>().ok().filter(|attempt| {
                    *attempt > 0 && attempt.to_string() == value && *attempt <= latest_past_attempt
                })
            }) else {
                continue;
            };
            if !expired {
                ensure!(
                    seen_attempts.insert(attempt),
                    "duplicate same-run artifact {name}"
                );
                if latest.is_none_or(|(current, _)| attempt > current) {
                    latest = Some((attempt, name));
                }
            }
        }
    }
    Ok(latest.map(|(_, name)| name))
}

fn previous_attempt() -> Result<u64> {
    let attempt: u64 = env::var("GITHUB_RUN_ATTEMPT")?.parse()?;
    attempt
        .checked_sub(1)
        .filter(|attempt| *attempt > 0)
        .context("restoration requires a previous attempt")
}

pub(super) fn restore_selected_handoff() -> Result<()> {
    let root = env::current_dir()?;
    let id = env::var("HANDOFF_RUN_ID")?;
    ensure!(
        id.parse::<u64>()
            .is_ok_and(|number| number > 0 && number.to_string() == id),
        "manual public acceptance requires a completed handoff_run_id"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let run = gh_json(
        &root,
        &[
            "run",
            "view",
            &id,
            "--repo",
            &repository,
            "--json",
            "conclusion",
        ],
    )?;
    ensure!(
        run["conclusion"] == "success",
        "manual public acceptance requires a successful publication run"
    );
    let inventory = gh_json(
        &root,
        &[
            "api",
            &format!("repos/{repository}/actions/runs/{id}/artifacts"),
        ],
    )?;
    let artifacts = inventory["artifacts"]
        .as_array()
        .context("missing publication handoff inventory")?;
    let name = select_artifact(artifacts, "ai-cockpit-publish-handoff-").context(
        "manual public acceptance could not find a non-expired publication handoff artifact",
    )?;
    download(&root, &repository, &id, name, &root.join("handoff"))
}

pub(super) fn is_release_tag(tag: &str) -> bool {
    is_stable_tag(tag)
}

#[cfg(test)]
fn public_inventory_has_only_candidate_or_drafts(bytes: &[u8], candidate: &str) -> bool {
    serde_json::from_slice::<Vec<Vec<PublishedRelease>>>(bytes).is_ok_and(|pages| {
        select_published_predecessor(&pages, candidate, None, PairPurpose::AfterPublication)
            .is_ok_and(|predecessor| predecessor.is_none())
    })
}

pub(super) fn public_inventory() -> Result<Vec<Vec<PublishedRelease>>> {
    let repository = env::var("GITHUB_REPOSITORY")?;
    ensure!(
        repository.split_once('/').is_some_and(|(owner, name)| {
            [owner, name].into_iter().all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part.bytes().all(|value| {
                        value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.')
                    })
            })
        }),
        "invalid release repository identity"
    );
    ensure!(!env::var("GH_TOKEN")?.is_empty(), "missing workflow token");
    let result = Command::new("gh")
        .args([
            "api",
            "--hostname",
            "github.com",
            "--paginate",
            "--slurp",
            &format!("repos/{repository}/releases"),
        ])
        .output()?;
    ensure!(
        result.status.success(),
        "cannot verify published Release inventory; verify provider access and rerun"
    );
    Ok(serde_json::from_slice(&result.stdout)?)
}

#[cfg(test)]
mod first_release_tests {
    use super::public_inventory_has_only_candidate_or_drafts;

    #[test]
    fn requires_complete_inventory_and_rejects_a_different_public_tag() {
        assert!(!public_inventory_has_only_candidate_or_drafts(
            b"[]", "v1.2.3"
        ));
        assert!(!public_inventory_has_only_candidate_or_drafts(
            br#"[[{"draft":false,"prerelease":false,"tag_name":"v1.2.2"}]]"#,
            "v1.2.3"
        ));
        assert!(!public_inventory_has_only_candidate_or_drafts(
            b"[[]]", "v1.2.3"
        ));
        assert!(!public_inventory_has_only_candidate_or_drafts(
            br#"[[{"draft":false,"prerelease":true,"tag_name":"v1.2.3"}]]"#,
            "v1.2.3"
        ));
        assert!(public_inventory_has_only_candidate_or_drafts(
            br#"[[{"draft":false,"prerelease":false,"tag_name":"v1.2.3"}],[]]"#,
            "v1.2.3"
        ));
    }
}

pub(super) fn select_public_pair() -> Result<()> {
    let manual = env::var("EVENT_NAME")? == "workflow_dispatch";
    let to = if manual {
        env::var("INPUT_TO_TAG")?
    } else {
        env::var("GITHUB_REF_NAME")?
    };
    ensure!(
        is_release_tag(&to),
        "to_tag is not a canonical semantic Release tag"
    );
    let purpose = if manual {
        match env::var("RELEASE_PLAN_MODE")?.as_str() {
            "independent_public_acceptance" => PairPurpose::HistoricalCompatibility,
            "normal_release"
            | "source_only_release"
            | "historical_tag_recovery"
            | "post_release_acceptance" => PairPurpose::AfterPublication,
            _ => anyhow::bail!("release plan does not authorize public upgrade acceptance"),
        }
    } else {
        PairPurpose::AfterPublication
    };
    let pages = public_inventory()?;
    let provided = if manual {
        Some(env::var("INPUT_FROM_TAG")?).filter(|tag| !tag.is_empty())
    } else {
        None
    };
    let selected = if manual {
        provided.as_deref()
    } else {
        immediate_predecessor(&pages, &to)
    };
    let from = select_published_predecessor(&pages, &to, selected, purpose)
        .map_err(anyhow::Error::msg)?
        .unwrap_or_default();
    if purpose == PairPurpose::HistoricalCompatibility {
        println!("Running historical compatibility only; this does not satisfy formal N-1.");
    } else if from.is_empty() {
        println!("No previous published stable Release exists; N-1 is not applicable.");
    }
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    let mut output = fs::OpenOptions::new().append(true).open(output)?;
    writeln!(output, "from_tag={from}\nto_tag={to}")?;
    Ok(())
}

pub(super) fn restore_version_rerun(scratch: &Path) -> Result<()> {
    let root = env::current_dir()?;
    let run_id = env::var("GITHUB_RUN_ID")?;
    let attempt: u64 = env::var("GITHUB_RUN_ATTEMPT")?.parse()?;
    let previous = attempt
        .checked_sub(1)
        .filter(|attempt| *attempt > 0)
        .context("version restoration requires a previous attempt")?;
    download(
        &root,
        &env::var("GITHUB_REPOSITORY")?,
        &run_id,
        &format!("post-release-version-consistency-{run_id}-{previous}"),
        &scratch.join("post-release-version-consistency"),
    )
}

#[derive(Deserialize)]
struct CargoTargets {
    packages: Vec<CargoPackage>,
}

#[derive(Deserialize)]
struct CargoPackage {
    name: String,
    targets: Vec<CargoTarget>,
}

#[derive(Deserialize)]
struct CargoTarget {
    name: String,
    kind: Vec<String>,
}

fn release_helper_package(metadata: &CargoTargets) -> Result<&str> {
    let mut owners = metadata.packages.iter().filter(|package| {
        package.targets.iter().any(|target| {
            target.name == "cockpit-release" && target.kind.iter().any(|kind| kind == "bin")
        })
    });
    let owner = owners
        .next()
        .context("the selected source does not declare the cockpit-release binary")?;
    ensure!(
        matches!(owner.name.as_str(), "cockpit-cli" | "cockpit-release") && owners.next().is_none(),
        "the selected source does not declare a unique supported owner for cockpit-release"
    );
    Ok(&owner.name)
}

pub(super) fn verify_version(scratch: &Path) -> Result<i32> {
    let root = env::current_dir()?;
    let output = scratch.join("post-release-version-consistency");
    fs::create_dir_all(&output)?;
    let log_path = output.join("version-consistency.log");
    let mut log = fs::File::create(&log_path)?;
    let tag = env::var("RELEASE_TAG")?;
    let repository = env::var("GITHUB_REPOSITORY")?;
    let result = (|| -> Result<_> {
        let metadata = Command::new("cargo")
            .current_dir(&root)
            .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
            .stderr(log.try_clone()?)
            .output()?;
        ensure!(
            metadata.status.success(),
            "could not inspect the selected source Cargo targets"
        );
        let metadata = serde_json::from_slice(&metadata.stdout)?;
        let package = release_helper_package(&metadata)?;
        Ok(Command::new("cargo")
            .current_dir(&root)
            .args([
                "run",
                "--quiet",
                "--locked",
                "--package",
                package,
                "--bin",
                "cockpit-release",
                "--",
                "public-version-consistency",
            ])
            .arg("--repo")
            .arg(&root)
            .args(["--repository", &repository, "--tag", &tag])
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .status()?)
    })();
    let code = match result {
        Ok(status) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                status
                    .code()
                    .or_else(|| status.signal().map(|signal| 128 + signal))
                    .unwrap_or(1)
            }
            #[cfg(not(unix))]
            status.code().unwrap_or(1)
        }
        Err(error) => {
            writeln!(log, "cannot launch public version check: {error}")?;
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
            {
                127
            } else {
                126
            }
        }
    };
    let commit = peeled_commit(&root, &tag)?;
    let receipt = json!({
        "schemaVersion": 1, "phase": "public_version_consistency", "tag": tag, "commit": commit,
        "state": if code == 0 { "passed" } else { "failed" },
    });
    serde_json::to_writer_pretty(
        fs::File::create(output.join("version-consistency.json"))?,
        &receipt,
    )?;
    io::copy(&mut fs::File::open(log_path)?, &mut io::stdout().lock())?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_version_helper_is_selected_from_the_source_binary_target() {
        let owner = |name| {
            json!({
                "name": name,
                "targets": [{"name": "cockpit-release", "kind": ["bin"]}]
            })
        };
        let library = json!({
            "name": "cockpit-release",
            "targets": [{"name": "cockpit_release", "kind": ["lib"]}]
        });
        for (packages, expected) in [
            (
                vec![library.clone(), owner("cockpit-cli")],
                Some("cockpit-cli"),
            ),
            (vec![owner("cockpit-release")], Some("cockpit-release")),
            (vec![library], None),
            (vec![owner("cockpit-release"), owner("cockpit-cli")], None),
            (vec![owner("unrecognized")], None),
        ] {
            let metadata = serde_json::from_value(json!({"packages": packages})).unwrap();
            assert_eq!(release_helper_package(&metadata).ok(), expected);
        }
    }
}
