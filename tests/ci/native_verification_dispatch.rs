use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[path = "native_verification_parallel.rs"]
pub(crate) mod parallel;
use parallel::matches_parallel_release_host;

use std::{env, fs::File, io::Read, path::PathBuf};

fn run_identity(value: &str) -> Result<u64> {
    let number = value
        .parse::<u64>()
        .context("invalid hosted diagnostic run identity")?;
    ensure!(
        number > 0 && number.to_string() == value,
        "invalid hosted diagnostic run identity"
    );
    Ok(number)
}

fn bind(
    read: impl Fn(&str) -> Result<String>,
    payload: &Value,
    candidate: &str,
    mode: &str,
    target: &str,
) -> Result<(u64, u64)> {
    let owner = read("GITHUB_REPOSITORY_OWNER")?;
    let repository = read("GITHUB_REPOSITORY")?;
    let reference = read("GITHUB_REF")?;
    let event_ref = payload["ref"]
        .as_str()
        .context("diagnostic event lacks a branch ref")?;
    let target_bound = match read("VERIFICATION_COMMON_COMPONENT").ok().as_deref() {
        None | Some("") if target == "all-native" => {
            mode == "release_tests"
                && payload["inputs"]["native_target"] == target
                && read("GITHUB_WORKFLOW_REF")?
                    == format!(
                        "{repository}/.github/workflows/verification-release-components.yml@{reference}"
                    )
        }
        None | Some("") => payload["inputs"]["native_target"] == target,
        Some("release-parallel") => matches_parallel_release_host(
            "release-parallel",
            mode,
            &payload["inputs"]["native_target"],
            &read("VERIFICATION_NATIVE_TARGET")?,
            target,
            (&read("GITHUB_WORKFLOW_REF")?, &repository, &reference),
        ),
        Some("release-common") => {
            mode == "release_tests"
                && target == "x86_64-unknown-linux-gnu"
                && payload["inputs"]["native_target"]
                    .as_str()
                    .is_some_and(|native| {
                        matches!(
                            native,
                            "x86_64-apple-darwin"
                                | "aarch64-apple-darwin"
                                | "x86_64-pc-windows-msvc"
                        )
                    })
                && read("GITHUB_WORKFLOW_REF")?
                    == format!(
                        "{repository}/.github/workflows/verification-release-components.yml@{reference}"
                    )
        }
        _ => false,
    };
    ensure!(
        read("GITHUB_EVENT_NAME")? == "workflow_dispatch"
            && read("GITHUB_ACTIONS")? == "true"
            && read("RUNNER_ENVIRONMENT")? == "github-hosted"
            && read("GITHUB_REF_TYPE")? == "branch"
            && !owner.is_empty()
            && repository
                .split_once('/')
                .is_some_and(|(namespace, name)| { namespace == owner && !name.is_empty() })
            && read("GITHUB_ACTOR")? == owner
            && read("GITHUB_TRIGGERING_ACTOR")? == owner
            && payload["sender"]["login"] == owner
            && payload["repository"]["full_name"] == repository
            && payload["repository"]["owner"]["login"] == owner
            && reference.strip_prefix("refs/heads/").is_some_and(|branch| {
                !branch.is_empty() && (event_ref == branch || event_ref == reference)
            })
            && read("GITHUB_SHA")? == candidate
            && ["ordinary", "release_tests"].contains(&mode)
            && payload["inputs"]["candidate_sha"] == candidate
            && payload["inputs"]["mode"] == mode
            && target_bound,
        "native diagnostic dispatch authority differs"
    );
    Ok((
        run_identity(&read("GITHUB_RUN_ID")?)?,
        run_identity(&read("GITHUB_RUN_ATTEMPT")?)?,
    ))
}

pub(crate) fn bind_hosted(candidate: &str, mode: &str, target: &str) -> Result<(u64, u64)> {
    const EVENT_LIMIT: u64 = 1024 * 1024;
    let event_path = PathBuf::from(
        env::var_os("GITHUB_EVENT_PATH").context("missing GitHub diagnostic event path")?,
    );
    let temp =
        PathBuf::from(env::var_os("RUNNER_TEMP").context("missing provider temporary root")?)
            .canonicalize()?;
    ensure!(
        event_path.canonicalize()?.starts_with(temp) && event_path.symlink_metadata()?.is_file(),
        "diagnostic event is outside the provider temporary root"
    );
    let mut bytes = Vec::new();
    File::open(event_path)?
        .take(EVENT_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= EVENT_LIMIT,
        "diagnostic event exceeds size limit"
    );
    let event: Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
    if let Ok(branch) = env::var("VERIFICATION_DEFAULT_BRANCH") {
        ensure!(
            !branch.is_empty() && event["repository"]["default_branch"] == branch,
            "diagnostic default branch differs from the provider payload"
        );
    }
    bind(
        |name| env::var(name).with_context(|| format!("missing {name}")),
        &event,
        candidate,
        mode,
        target,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_exact_hosted_owner_branch_source_mode_target_and_attempt_are_bound() {
        let candidate = "1234567890abcdef1234567890abcdef12345678";
        let target = "aarch64-unknown-linux-gnu";
        let actual = [
            ("GITHUB_EVENT_NAME", "workflow_dispatch"),
            ("GITHUB_ACTIONS", "true"),
            ("RUNNER_ENVIRONMENT", "github-hosted"),
            ("GITHUB_REF_TYPE", "branch"),
            ("GITHUB_REF", "refs/heads/candidate"),
            ("GITHUB_REPOSITORY_OWNER", "owner"),
            ("GITHUB_REPOSITORY", "owner/repo"),
            ("GITHUB_ACTOR", "owner"),
            ("GITHUB_TRIGGERING_ACTOR", "owner"),
            ("GITHUB_SHA", candidate),
            ("GITHUB_RUN_ID", "42"),
            ("GITHUB_RUN_ATTEMPT", "2"),
        ];
        let event = json!({"ref":"candidate","sender":{"login":"owner"},
            "repository":{"full_name":"owner/repo","owner":{"login":"owner"}},
            "inputs":{"candidate_sha":candidate,"native_target":target,"mode":"ordinary"}});
        let bind_for = |event: &Value, rewrite: Option<&str>| {
            bind(
                |name| {
                    if rewrite == Some(name) {
                        anyhow::bail!("environment differs");
                    }
                    actual
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, value)| (*value).to_owned())
                        .context("missing input")
                },
                event,
                candidate,
                "ordinary",
                target,
            )
        };
        assert_eq!(bind_for(&event, None).unwrap(), (42, 2));
        assert!(
            bind(
                |name| {
                    if name == "GITHUB_EVENT_NAME" {
                        return Ok("push".to_owned());
                    }
                    actual
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, value)| (*value).to_owned())
                        .context("missing input")
                },
                &event,
                candidate,
                "ordinary",
                target,
            )
            .is_err()
        );
        for (key, _) in actual {
            assert!(bind_for(&event, Some(key)).is_err(), "{key}");
        }
        for pointer in [
            "/ref",
            "/sender/login",
            "/repository/full_name",
            "/repository/owner/login",
            "/inputs/candidate_sha",
            "/inputs/native_target",
            "/inputs/mode",
        ] {
            let mut wrong = event.clone();
            *wrong.pointer_mut(pointer).unwrap() = json!("wrong");
            assert!(bind_for(&wrong, None).is_err(), "{pointer}");
        }
        let mut release_event = event.clone();
        release_event["inputs"]["mode"] = json!("release_tests");
        release_event["inputs"]["native_target"] = json!("x86_64-apple-darwin");
        let common = |event: &Value, host, workflow| {
            bind(
                |name| match name {
                    "VERIFICATION_COMMON_COMPONENT" => Ok("release-common".into()),
                    "GITHUB_WORKFLOW_REF" => Ok(String::from(workflow)),
                    _ => actual
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, value)| (*value).to_owned())
                        .context("missing input"),
                },
                event,
                candidate,
                "release_tests",
                host,
            )
        };
        let release_workflow =
            "owner/repo/.github/workflows/verification-release-components.yml@refs/heads/candidate";
        let linux = "x86_64-unknown-linux-gnu";
        assert_eq!(
            common(&release_event, linux, release_workflow).unwrap(),
            (42, 2)
        );
        assert!(common(&release_event, target, release_workflow).is_err());
        assert!(common(&release_event, linux, "wrong").is_err());
        release_event["inputs"]["native_target"] = json!(linux);
        assert!(common(&release_event, linux, release_workflow).is_err());
        assert!(run_identity("0").is_err());
        assert!(run_identity("02").is_err());
    }
}

#[cfg(test)]
mod parallel_tests {
    use super::*;
    use parallel::RELEASE_PARALLEL_TARGETS;
    use serde_json::json;

    #[test]
    fn parallel_target_requires_all_native_event_exact_release_caller_and_host() {
        let role = "release-parallel";
        let caller =
            "owner/repo/.github/workflows/verification-release-components.yml@refs/heads/candidate";
        let event = json!("all-native");
        for (_, target) in RELEASE_PARALLEL_TARGETS {
            assert!(matches_parallel_release_host(
                role,
                "release_tests",
                &event,
                target,
                target,
                (caller, "owner/repo", "refs/heads/candidate")
            ));
            assert!(!matches_parallel_release_host(
                role,
                "release_tests",
                &event,
                target,
                "other",
                (caller, "owner/repo", "refs/heads/candidate")
            ));
            assert!(!matches_parallel_release_host(
                role,
                "ordinary",
                &event,
                target,
                target,
                (caller, "owner/repo", "refs/heads/candidate")
            ));
            assert!(!matches_parallel_release_host(
                role,
                "release_tests",
                &json!(target),
                target,
                target,
                (caller, "owner/repo", "refs/heads/candidate")
            ));
            assert!(!matches_parallel_release_host(
                role,
                "release_tests",
                &event,
                target,
                target,
                ("wrong", "owner/repo", "refs/heads/candidate")
            ));
        }
        assert!(!matches_parallel_release_host(
            role,
            "release_tests",
            &event,
            "foreign",
            "foreign",
            (caller, "owner/repo", "refs/heads/candidate")
        ));
        assert_eq!(RELEASE_PARALLEL_TARGETS.len(), 5);
    }
}
