use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

const MAX_TARGETS: usize = 128;

fn valid_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn observed_targets(plan: &Value) -> Vec<Value> {
    plan["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let package = entry["identity"]["package"]
                .as_str()
                .filter(|name| valid_token(name))?;
            let target = entry["identity"]["target"]
                .as_str()
                .filter(|name| valid_token(name))?;
            Some(json!({"package": package, "target": target}))
        })
        .take(MAX_TARGETS)
        .collect()
}

pub(super) fn retain(plan: &Value, mode: &str, elapsed: Duration, verified_children: usize) {
    let Some(path) = env::var_os("CI_COMPARISON_DIAGNOSTIC_DIR") else {
        return;
    };
    let Some(scope) = env::var("CI_FAILURE_DIAGNOSTIC_SCOPE")
        .ok()
        .filter(|value| valid_token(value))
    else {
        return;
    };
    let Some(candidate) = plan["candidate"]
        .as_str()
        .filter(|value| value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    else {
        return;
    };
    if !matches!(mode, "native" | "rustdoc") {
        return;
    }
    let targets = observed_targets(plan);
    let global_config = match env::var("GIT_CONFIG_GLOBAL").as_deref() {
        Ok("/dev/null") | Ok("NUL") => "disabled",
        Ok(_) => "explicit",
        Err(_) => "default",
    };
    let author_available = Command::new("git")
        .args(["var", "GIT_AUTHOR_IDENT"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()
        .map(|status| status.success());
    let report = json!({
        "schemaVersion": 1, "kind": "ci_comparison_observation", "coverageClaimed": false,
        "platform": "macos", "scope": scope, "mode": mode, "testedRevision": candidate,
        "runId": plan["run"], "attempt": plan["attempt"], "elapsedMs": elapsed.as_millis(),
        "verifiedChildCount": verified_children,
        "targetsTruncatedOrUnlisted": targets.len() < verified_children,
        "targets": targets,
        "runnerGitAuthorAvailable": author_available,
        "gitSystemConfigDisabled": env::var("GIT_CONFIG_NOSYSTEM").as_deref() == Ok("1"),
        "gitGlobalConfigMode": global_config,
        "gitAuthorNameEnvPresent": env::var_os("GIT_AUTHOR_NAME").is_some(),
        "gitAuthorEmailEnvPresent": env::var_os("GIT_AUTHOR_EMAIL").is_some()
    });
    let path = PathBuf::from(path);
    let write = (|| -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(&path)?;
        if !fs::symlink_metadata(&path)?.is_dir() {
            return Err(std::io::Error::other("invalid comparison directory").into());
        }
        serde_json::to_writer(
            fs::File::create_new(path.join(format!("{scope}-{mode}.json")))?,
            &report,
        )?;
        Ok(())
    })();
    if write.is_err() {
        eprintln!("Mac comparison observation unavailable");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_names_never_export_paths_or_arbitrary_output() {
        let plan = json!({"entries":[
            {"identity":{"package":"cockpit-repository","target":"recovery_decision","source":"/private/path"}},
            {"identity":{"package":"private@example.invalid","target":"ignored"}}
        ]});
        assert_eq!(
            observed_targets(&plan),
            vec![json!({"package":"cockpit-repository","target":"recovery_decision"})]
        );
    }
}
