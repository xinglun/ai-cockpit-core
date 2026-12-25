use cockpit_cli::release_observation::ReleaseObservation;
use std::{path::Path, process::Command};

use serde::Deserialize;
use serde_json::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn download_prior_attempt(
    repository: &str,
    run_id: u64,
    prior_attempt: u64,
    workflow_head: &str,
    stage: &str,
    artifact_prefix: &str,
    archive_path: &Path,
) -> Result<bool> {
    let stage_prefix = match stage {
        "staged_adopter_acceptance" => "staged-adopter-acceptance",
        "staged_adopter_upgrade_acceptance" => "staged-adopter-upgrade",
        _ => return Err("unsupported staged acceptance job".into()),
    };
    if stage_prefix != artifact_prefix
        || run_id == 0
        || prior_attempt == 0
        || !repository.split_once('/').is_some_and(|(owner, repo)| {
            [owner, repo].into_iter().all(|segment| {
                !matches!(segment, "" | "." | "..")
                    && segment.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
                    })
            })
        })
        || workflow_head.len() != 40
        || !workflow_head
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("prior-attempt provider lookup identity is invalid".into());
    }

    let observation = ReleaseObservation::new();
    let run_endpoint = format!("repos/{repository}/actions/runs/{run_id}");
    let name = format!("{artifact_prefix}-{run_id}-{prior_attempt}");
    let jobs = fetch_pages(
        &observation,
        &format!("{run_endpoint}/attempts/{prior_attempt}/jobs?per_page=100"),
        "{total_count,items:.jobs}",
    )
    .map_err(|error| {
        format!(
            "exact prior-attempt jobs API query failed or returned incomplete pagination: {error}"
        )
    })?;
    let artifacts = fetch_pages(
        &observation,
        &format!("{run_endpoint}/artifacts?per_page=100&name={name}"),
        "{total_count,items:.artifacts}",
    )
    .map_err(|error| {
        format!("prior-run artifact API query failed or returned incomplete pagination: {error}")
    })?;

    let matches = named(&artifacts, &name);
    let artifact = match matches.as_slice() {
        [] => {
            validate_skipped_job(
                &jobs,
                "staged_adopter_acceptance",
                run_id,
                prior_attempt,
                workflow_head,
            )?;
            return Ok(false);
        }
        [artifact] => *artifact,
        _ => return Err("more than one artifact matches the exact prior-attempt name".into()),
    };
    let artifact_id = artifact["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or("exact prior-attempt artifact has no valid numeric ID")?;
    if artifact["expired"] != false
        || !artifact["size_in_bytes"]
            .as_u64()
            .is_some_and(|size| size > 0)
        || artifact["workflow_run"]["id"].as_u64() != Some(run_id)
        || artifact["workflow_run"]["head_sha"].as_str() != Some(workflow_head)
    {
        return Err("exact artifact is expired or belongs to a different workflow run/head".into());
    }

    download(
        &observation,
        &format!("repos/{repository}/actions/artifacts/{artifact_id}/zip"),
        archive_path,
    )?;
    Ok(true)
}

#[derive(Deserialize)]
struct Page {
    total_count: usize,
    items: Vec<Value>,
}

fn fetch_pages(
    observation: &ReleaseObservation,
    endpoint: &str,
    filter: &str,
) -> Result<Vec<Value>> {
    let mut command = Command::new("gh");
    command.args(["api", "--paginate", endpoint, "--jq", filter]);
    let output = observation.output(command)?;
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.status.success() {
        return Err("provider pagination command failed".into());
    }
    let mut expected = None;
    let mut items = Vec::new();
    for page in serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Page>() {
        let page = page?;
        if *expected.get_or_insert(page.total_count) != page.total_count {
            return Err("provider pagination count changed".into());
        }
        items.extend(page.items);
        if items.len() > page.total_count {
            return Err("provider pagination returned more items than reported".into());
        }
    }
    if expected != Some(items.len()) {
        return Err("provider pagination is incomplete".into());
    }
    Ok(items)
}

fn named<'a>(items: &'a [Value], name: &str) -> Vec<&'a Value> {
    items
        .iter()
        .filter(|item| item["name"].as_str() == Some(name))
        .collect()
}

fn validate_skipped_job(
    jobs: &[Value],
    stage: &str,
    run_id: u64,
    prior_attempt: u64,
    workflow_head: &str,
) -> Result<()> {
    let matches = named(jobs, stage);
    let job = match matches.as_slice() {
        [] => {
            return Err(
                "exact prior attempt has no stage job record; cannot establish that the stage was skipped"
                    .into(),
            );
        }
        [job] => *job,
        _ => {
            return Err(
                "exact prior attempt has duplicate stage jobs; refusing to choose one".into(),
            );
        }
    };
    if !job["id"].as_u64().is_some_and(|id| id > 0)
        || job["run_id"].as_u64() != Some(run_id)
        || job["head_sha"].as_str() != Some(workflow_head)
        || job
            .get("run_attempt")
            .is_some_and(|attempt| attempt.as_u64() != Some(prior_attempt))
    {
        return Err("exact prior-attempt stage job identity is missing or mismatched".into());
    }
    if job["status"] != "completed"
        || job["conclusion"] != "skipped"
        || !job["steps"].as_array().is_some_and(Vec::is_empty)
    {
        return Err(
            "exact prior-attempt stage ran, was not conclusively skipped, or has step evidence; artifact is missing"
                .into(),
        );
    }
    if prior_attempt != 1 {
        return Err("missing exact prior-attempt artifact after attempt 1; earlier attempts are not searched".into());
    }
    Ok(())
}

fn download(observation: &ReleaseObservation, endpoint: &str, archive_path: &Path) -> Result<()> {
    let directory = archive_path
        .parent()
        .ok_or("artifact archive has no parent")?;
    let temporary = tempfile::NamedTempFile::new_in(directory)?;
    let mut command = Command::new("gh");
    command
        .args(["api", endpoint])
        .stdout(temporary.as_file().try_clone()?);
    let status = observation
        .status(command)
        .map_err(|error| format!("exact prior-attempt artifact download by ID failed: {error}"))?;
    if !status.success() {
        return Err("exact prior-attempt artifact download by ID failed".into());
    }
    if temporary.as_file().metadata()?.len() == 0 {
        return Err("artifact download by ID did not produce a regular archive".into());
    }
    temporary.persist_noclobber(archive_path)?;
    Ok(())
}

#[cfg(all(test, unix))]
mod deadline_tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, time::Instant};

    #[test]
    fn staged_provider_observation_deadline_refuses_actual_fixture() {
        let fixture = tempfile::tempdir().unwrap();
        let gh = fixture.path().join("gh");
        fs::write(&gh, "#!/bin/sh\nprintf 'called' > \"$AI_COCKPIT_FIXTURE_MARKER\"\nif [ \"$2\" = slow ]; then printf partial; /bin/sleep 2; exit 0; fi\nprintf '{\"total_count\":0,\"items\":[]}\n'\n").unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
        let marker = fixture.path().join("called");
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "staged_attempt_provider::deadline_tests::provider_deadline_fixture",
                "--nocapture",
            ])
            .env("PATH", fixture.path())
            .env("AI_COCKPIT_FIXTURE_MARKER", &marker)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[test]
    fn provider_deadline_fixture() {
        let Some(marker) = std::env::var_os("AI_COCKPIT_FIXTURE_MARKER") else {
            return;
        };
        let marker = std::path::PathBuf::from(marker);
        assert!(
            fetch_pages(&ReleaseObservation::new(), "fixture", "fixture")
                .unwrap()
                .is_empty()
        );
        assert!(marker.is_file());
        fs::remove_file(&marker).unwrap();
        cockpit_git::with_observation_deadline(Instant::now(), || {
            assert!(fetch_pages(&ReleaseObservation::new(), "fixture", "fixture").is_err());
            assert!(!marker.exists());
            let archive = marker.with_extension("zip");
            assert!(download(&ReleaseObservation::new(), "fixture", &archive).is_err());
            assert!(!archive.exists());
            assert!(!marker.exists());
        });
        let archive = marker.with_extension("zip");
        let start = Instant::now();
        let error = cockpit_git::with_observation_deadline(
            start + std::time::Duration::from_millis(200),
            || download(&ReleaseObservation::new(), "slow", &archive).unwrap_err(),
        );
        assert!(marker.is_file(), "fixture must start before deadline");
        assert!(!archive.exists(), "partial output must not be committed");
        assert!(error.to_string().contains("deadline"), "{error}");
        assert!(start.elapsed() < std::time::Duration::from_millis(1500));
    }
}
