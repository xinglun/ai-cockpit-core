use anyhow::{Context, Result, bail};
use clap::Parser;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const REQUIRED_KEYS: [&str; 5] = ["commit", "network_access", "path_env", "schema", "source"];

#[derive(Debug, Parser)]
struct Arguments {
    #[arg(long)]
    lock: PathBuf,
    #[arg(long)]
    reference: Option<PathBuf>,
}

pub fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = std::iter::once(OsString::from("__reference-source-policy")).chain(arguments);
    let parsed = match Arguments::try_parse_from(arguments) {
        Ok(parsed) => parsed,
        Err(error) => {
            let status = error.exit_code();
            let _ = error.print();
            return status;
        }
    };
    match check(&parsed.lock, parsed.reference.as_deref()) {
        Ok(payload) => {
            print_success(&payload);
            0
        }
        Err(error) => {
            eprintln!("ERROR: {error:#}");
            1
        }
    }
}

pub fn run_regression() -> i32 {
    match regression() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("ERROR: {error:#}");
            1
        }
    }
}

fn regression() -> Result<()> {
    let temporary = tempfile::tempdir().context("create reference policy fixture")?;
    let reference = temporary.path().join("reference");
    fs::create_dir_all(&reference).context("create reference checkout fixture")?;
    fixture_git(&reference, &["init", "-q"])?;
    fixture_git(&reference, &["config", "user.name", "fixture"])?;
    fixture_git(
        &reference,
        &["config", "user.email", "fixture@example.invalid"],
    )?;
    fs::write(reference.join("README.md"), "synthetic local fixture\n")
        .context("write reference checkout fixture")?;
    fixture_git(&reference, &["add", "README.md"])?;
    fixture_git(&reference, &["commit", "-qm", "fixture"])?;
    let commit = git_output(&reference, "rev-parse", "HEAD")?;
    let lock = temporary.path().join("reference-source.lock");
    fs::write(
        &lock,
        format!(
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"{commit}\"\nnetwork_access = false\n"
        ),
    )
    .context("write reference source lock fixture")?;
    print_success(&check(&lock, Some(&reference))?);

    let missing = reference.join("missing");
    require_rejected(&lock, &missing, "reference checkout does not exist")?;
    fs::write(reference.join("README.md"), "dirty\n")
        .context("dirty reference checkout fixture")?;
    require_rejected(&lock, &reference, "reference checkout is not clean")?;
    println!(
        "local-only source policy helper validated against a synthetic fixture; no external source is configured"
    );
    Ok(())
}

fn require_rejected(lock: &Path, reference: &Path, expected: &str) -> Result<()> {
    match check(lock, Some(reference)) {
        Err(error) if error.to_string() == expected => {
            eprintln!("ERROR: {error:#}");
            Ok(())
        }
        Err(error) => bail!("unexpected reference policy failure: {error:#}"),
        Ok(_) => bail!("reference policy accepted a rejected fixture: {expected}"),
    }
}

fn fixture_git(root: &Path, arguments: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()
        .context("cannot execute git for reference policy fixture")?;
    if !output.status.success() {
        bail!(
            "reference policy fixture git command failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn print_success(payload: &PolicyResult) {
    println!(
        "{{\"commit\": {}, \"networkAccess\": false, \"ok\": true, \"referenceChecked\": {}, \"source\": \"local-git-checkout\"}}",
        serde_json::to_string(&payload.commit).expect("encode commit"),
        payload.reference_checked
    );
}

struct PolicyResult {
    commit: String,
    reference_checked: bool,
}

fn check(lock_path: &Path, reference: Option<&Path>) -> Result<PolicyResult> {
    let values = parse_lock(lock_path)?;
    let reference = match reference {
        Some(reference) => Some(reference.to_path_buf()),
        None => std::env::var_os(&values["path_env"])
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
    };
    if let Some(reference) = reference.as_deref() {
        check_checkout(reference, &values["commit"])?;
    }
    Ok(PolicyResult {
        commit: values["commit"].clone(),
        reference_checked: reference.is_some(),
    })
}

fn parse_lock(path: &Path) -> Result<BTreeMap<String, String>> {
    let content = fs::read_to_string(path)
        .map_err(|error| anyhow::anyhow!("cannot read reference source lock: {error}"))?;
    let mut values = BTreeMap::new();
    for (index, raw_line) in content.lines().enumerate() {
        let line_number = index + 1;
        let line = raw_line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let (key, raw_value) = line
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("lock line {line_number} is not key=value"))?;
        let key = key.trim();
        let value = raw_value.trim();
        let value = if value.starts_with('"') && value.ends_with('"') {
            if value.len() == 1 {
                String::new()
            } else {
                value[1..value.len() - 1].to_owned()
            }
        } else if value == "true"
            || value == "false"
            || (!value.is_empty() && value.chars().all(|c| c.is_ascii_digit()))
        {
            value.to_owned()
        } else {
            bail!("lock line {line_number} has an unsupported value");
        };
        if values.insert(key.to_owned(), value).is_some() {
            bail!("reference source lock repeats {key}");
        }
    }
    let missing: Vec<_> = REQUIRED_KEYS
        .iter()
        .filter(|key| !values.contains_key(**key))
        .copied()
        .collect();
    if !missing.is_empty() {
        bail!("reference source lock is missing: {}", missing.join(", "));
    }
    if values["schema"] != "1" {
        bail!("reference source lock schema must be 1");
    }
    if values["source"] != "local-git-checkout" {
        bail!("reference source must be local-git-checkout");
    }
    if !valid_environment_name(&values["path_env"]) {
        bail!("reference source path_env must be an uppercase environment name");
    }
    if !valid_commit(&values["commit"]) {
        bail!("reference source commit must be a 40-character lowercase SHA");
    }
    if values["network_access"] != "false" {
        bail!("reference source network_access must be false");
    }
    Ok(values)
}

fn valid_environment_name(value: &str) -> bool {
    let mut characters = value.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_uppercase())
        && characters.all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
}

fn valid_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn check_checkout(path: &Path, expected_commit: &str) -> Result<()> {
    let path = expand_home(path);
    if !path.is_dir() {
        bail!("reference checkout does not exist");
    }
    let root = path;
    let git_marker = root.join(".git");
    if !git_marker.is_dir() && !git_marker.is_file() {
        bail!("reference path is not a Git checkout");
    }
    let actual_commit = git_output(&root, "rev-parse", "HEAD")?;
    if actual_commit != expected_commit {
        bail!("reference checkout HEAD does not match the locked commit");
    }
    if !git_output(&root, "status", "--porcelain")?.is_empty() {
        bail!("reference checkout is not clean");
    }
    Ok(())
}

fn expand_home(path: &Path) -> PathBuf {
    if path == Path::new("~") {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| path.to_path_buf());
    }
    if let Ok(relative) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(relative);
    }
    path.to_path_buf()
}

fn git_output(root: &Path, argument: &str, revision: &str) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg(argument)
        .arg(revision)
        .output()
        .context("reference checkout git check failed: cannot execute git")?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        bail!("reference checkout git check failed: {detail}");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::{parse_lock, valid_commit, valid_environment_name};
    use std::fs;

    #[test]
    fn parser_preserves_lock_contract_and_fail_closed_diagnostics() {
        let directory = tempfile::tempdir().unwrap();
        let lock = directory.path().join("reference-source.lock");
        fs::write(
            &lock,
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\nextra = true\n",
        )
        .unwrap();
        assert!(parse_lock(&lock).is_ok());
        assert!(valid_commit("0123456789abcdef0123456789abcdef01234567"));
        assert!(!valid_commit("0123456789ABCDEF0123456789ABCDEF01234567"));
        assert!(valid_environment_name("AI_COCKPIT_REFERENCE_ROOT"));
        assert!(!valid_environment_name("ai_cockpit"));

        fs::write(
            &lock,
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\nnetwork_access = false\n",
        )
        .unwrap();
        assert!(
            format!("{:#}", parse_lock(&lock).unwrap_err())
                .contains("reference source lock repeats network_access")
        );
    }
}
