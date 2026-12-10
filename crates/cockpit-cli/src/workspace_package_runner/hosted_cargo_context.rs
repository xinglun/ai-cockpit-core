use super::verify_native_observer;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use std::{ffi::OsStr, fmt::Write};

const RUNNER_DIGEST: &str = "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256";
const IGNORED_ENVIRONMENT: &[&str] = &[
    "_",
    "SHLVL",
    "OLDPWD",
    "GITHUB_ACTION",
    "GITHUB_ENV",
    "GITHUB_OUTPUT",
    "GITHUB_PATH",
    "GITHUB_STATE",
    "GITHUB_STEP_SUMMARY",
    "AI_COCKPIT_DEFER_WORKTREE_CLEANUP",
    "ROUTE_CONTRACT_PATH",
    "ROUTE_LANE",
    "ROUTE_PROFILE",
    "AI_COCKPIT_VERIFICATION_RECEIPT",
    "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
    "AI_COCKPIT_RUNTIME_BIN",
    "AI_COCKPIT_VERIFICATION_REPOSITORY",
    "AI_COCKPIT_GATE_ID",
    "AI_COCKPIT_GATE_MANIFEST_DIGEST",
    "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
    "AI_COCKPIT_GATE_STAGE",
];

pub(super) fn capture(execution_repository: &Path, coverage_repository: &Path) -> Option<Value> {
    let execution_repository = execution_repository.canonicalize().ok()?;
    let coverage_repository = coverage_repository.canonicalize().ok()?;
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let mut child = Command::new(rustc)
        .arg("-vV")
        .current_dir(&execution_repository)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(_) => break,
            None if start.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    let mut hosts = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("host: "));
    let host = hosts.next()?;
    if hosts.next().is_some() {
        return None;
    }
    let runner_name = if host.contains("-windows-") {
        "cockpit-process-observer-test-runner.exe"
    } else {
        "cockpit-process-observer-test-runner"
    };
    let runner = coverage_repository.join("target/release").join(runner_name);
    let digest = env::var_os(RUNNER_DIGEST)?;
    let digest = digest.to_str()?;
    let runner_path = runner.to_str()?;
    let context = json!({
        "hostTarget": host,
        "configuration": "absent",
        "runnerPath": runner_path,
        "runnerDigest": format!("sha256:{digest}"),
    });
    let valid = matches_with_environment(
        &context,
        &execution_repository,
        &coverage_repository,
        host,
        |name| env::var_os(name),
    );
    valid.then_some(context)
}

pub(super) fn matches(
    execution_output: &Value,
    execution_repository: &Path,
    coverage_repository: &Path,
    host_target: &str,
) -> bool {
    matches_with_environment(
        &execution_output["cargoContext"],
        execution_repository,
        coverage_repository,
        host_target,
        |name| env::var_os(name),
    )
}

pub(super) fn environment_matches(execution_output: &Value) -> bool {
    environment_digest(env::vars_os()).is_some_and(|digest| {
        execution_output["environmentDigest"].as_str() == Some(digest.as_str())
    })
}

fn matches_with_environment(
    sealed_context: &Value,
    execution_repository: &Path,
    coverage_repository: &Path,
    host_target: &str,
    get: impl Fn(&str) -> Option<OsString>,
) -> bool {
    let mut host_parts = host_target.split('-');
    if host_parts.clone().count() < 2
        || !host_parts.all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
    {
        return false;
    }
    if get("CARGO_BUILD_TARGET").is_some_and(|target| !target.is_empty() && target != host_target) {
        return false;
    }
    let home = get("CARGO_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            get("HOME")
                .filter(|path| !path.is_empty())
                .map(|home| PathBuf::from(home).join(".cargo"))
        });
    let Some(home) = home else {
        return false;
    };
    if !has_default_cargo_configuration(execution_repository, &home)
        || !has_default_cargo_configuration(coverage_repository, &home)
    {
        return false;
    }
    let runner_name = if host_target.contains("-windows-") {
        "cockpit-process-observer-test-runner.exe"
    } else {
        "cockpit-process-observer-test-runner"
    };
    let runner = coverage_repository.join("target/release").join(runner_name);
    let runner_key = format!(
        "CARGO_TARGET_{}_RUNNER",
        host_target.replace('-', "_").to_ascii_uppercase(),
    );
    if get(&runner_key).as_deref() != Some(runner.as_os_str()) {
        return false;
    }
    let Some(digest) = get(RUNNER_DIGEST) else {
        return false;
    };
    let (Some(digest), Some(runner_path)) = (digest.to_str(), runner.to_str()) else {
        return false;
    };
    let observed_context = json!({
        "hostTarget": host_target,
        "configuration": "absent",
        "runnerPath": runner_path,
        "runnerDigest": format!("sha256:{digest}"),
    });
    sealed_context == &observed_context && verify_native_observer(&runner, digest).is_ok()
}

fn has_default_cargo_configuration(repository: &Path, home: &Path) -> bool {
    let Ok(repository) = repository.canonicalize() else {
        return false;
    };
    if !repository.is_dir() {
        return false;
    }
    let cargo_home = repository.join(home);
    repository
        .ancestors()
        .map(|directory| directory.join(".cargo"))
        .chain(std::iter::once(cargo_home))
        .all(|directory| {
            ["config", "config.toml"]
                .into_iter()
                .all(|name| is_absent(&directory.join(name)))
        })
}

fn is_absent(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound
    )
}

fn environment_digest(entries: impl IntoIterator<Item = (OsString, OsString)>) -> Option<String> {
    let mut values = Vec::new();
    for (key, value) in entries {
        if IGNORED_ENVIRONMENT
            .iter()
            .any(|name| OsStr::new(name) == key)
        {
            continue;
        }
        values.push((key.into_string().ok()?, value.into_string().ok()?));
    }
    values.sort_unstable();
    let encoded = serde_json::to_string(&values).ok()?;
    let mut ascii = String::with_capacity(encoded.len());
    for character in encoded.chars() {
        if character < '\u{7f}' {
            ascii.push(character);
        } else {
            let mut units = [0_u16; 2];
            for unit in character.encode_utf16(&mut units) {
                write!(ascii, "\\u{unit:04x}").ok()?;
            }
        }
    }
    Some(format!("sha256:{}", hex::encode(Sha256::digest(ascii))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn proof_requires_no_config_in_both_roots_and_the_same_live_observer() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let execution = root.join("execution");
        let coverage = root.join("coverage");
        let home = root.join("home");
        let host = "x86_64-unknown-linux-gnu";
        let runner = coverage.join("target/release/cockpit-process-observer-test-runner");
        fs::create_dir_all(runner.parent().unwrap()).unwrap();
        fs::create_dir_all(execution.join(".cargo")).unwrap();
        fs::create_dir_all(coverage.join(".cargo")).unwrap();
        fs::create_dir(&home).unwrap();
        fs::write(&runner, b"observer fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let digest = hex::encode(Sha256::digest(b"observer fixture"));
        let mut vars = BTreeMap::from([
            ("CARGO_HOME", home.into_os_string()),
            (
                "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER",
                runner.clone().into_os_string(),
            ),
            (RUNNER_DIGEST, OsString::from(&digest)),
        ]);
        let proof = json!({
            "hostTarget": host,
            "configuration": "absent",
            "runnerPath": runner,
            "runnerDigest": format!("sha256:{digest}"),
        });
        let compare = |proof: &Value, vars: &BTreeMap<&str, OsString>| {
            matches_with_environment(proof, &execution, &coverage, host, |key| {
                vars.get(key).cloned()
            })
        };
        assert!(compare(&proof, &vars));
        assert!(!compare(&Value::Null, &vars));
        let mut mismatched = proof.clone();
        mismatched["runnerDigest"] = json!("sha256:wrong");
        assert!(!compare(&mismatched, &vars));

        for directory in [&execution, &coverage] {
            let config = directory.join(".cargo/config.toml");
            fs::write(&config, "").unwrap();
            assert!(!compare(&proof, &vars));
            fs::remove_file(config).unwrap();
        }
        vars.insert("CARGO_BUILD_TARGET", OsString::from("other-target"));
        assert!(!compare(&proof, &vars));
        vars.remove("CARGO_BUILD_TARGET");

        fs::write(&runner, b"different bytes").unwrap();
        assert!(!compare(&proof, &vars));
    }

    #[test]
    #[cfg(test)]
    fn environment_digest_matches_the_shell_json_encoding() {
        assert!(!environment_matches(&Value::Null));
        assert!(!matches(
            &Value::Null,
            Path::new("."),
            Path::new("."),
            "invalid"
        ));
        let environment = [
            ("Z".into(), "line\n".into()),
            ("GITHUB_ENV".into(), "ignored".into()),
            ("é".into(), "🦀\u{7f}".into()),
            ("A".into(), "\"\\\t".into()),
        ];
        assert_eq!(
            environment_digest(environment).unwrap(),
            "sha256:b4870b0a4afdc7ce8e4ee6b0aa1892584f38f2bcc4aabec424f33c9f528e24df"
        );
    }
}
