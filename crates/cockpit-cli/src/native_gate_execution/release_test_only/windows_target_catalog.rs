use super::LocalNativeRequest;
use anyhow::Result;
use cockpit_core::Digest;
use cockpit_verification::workflow_structure::windows_native_checks::agent_adapter_phase::C6_ROSTER;

pub(super) const C6_CATALOG_DIGEST: &str =
    "513bf0ff2a0a6822d277a1ab415f489351c885eb1530f786b19c0eb5a2a99361";
const C6_CARGO_DIGEST: &str = "2f6ad610878d6bfcb3440ec9164f4260a009527446dde776917dd5d15ce01786";
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Instant,
};

#[derive(Debug)]
pub(in crate::native_gate_execution::release_test_only) struct UnconfirmedCatalogCleanup;

impl std::fmt::Display for UnconfirmedCatalogCleanup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Windows catalog process cleanup unconfirmed")
    }
}

impl std::error::Error for UnconfirmedCatalogCleanup {}

pub(in crate::native_gate_execution::release_test_only) fn windows_catalog_output(
    mut command: Command,
    cutoff: Instant,
    stdout: usize,
    stderr: usize,
) -> Result<Output> {
    let (Some(stdout), Some(stderr)) = (NonZeroUsize::new(stdout), NonZeroUsize::new(stderr))
    else {
        anyhow::bail!("invalid Windows catalog observation limits")
    };
    cockpit_verification::windows_owned_process::output_windows_command_until_with_limits(
        &mut command,
        cutoff,
        stdout,
        stderr,
    )
    .map_err(|_| UnconfirmedCatalogCleanup.into())
}

fn tool_environment(command: &mut Command, root: &Path, cwd: &Path) {
    command
        .env_clear()
        .current_dir(cwd)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("TMP", root)
        .env("TEMP", root)
        .env("TMPDIR", root);
    for name in ["SystemRoot", "SystemDrive", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
}

fn git(request: &LocalNativeRequest, args: &[&str], cutoff: Instant) -> Result<Option<String>> {
    let mut command = Command::new(&request.git);
    tool_environment(&mut command, &request.scratch, &request.repo);
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "--no-replace-objects",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args);
    let output = windows_catalog_output(command, cutoff, 65536, 1024)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Ok(None);
    }
    Ok(String::from_utf8(output.stdout).ok())
}

fn cargo_equal(actual: &str) -> bool {
    actual == C6_CARGO_DIGEST
}

fn roster(rows: &BTreeMap<String, String>) -> bool {
    if rows.len() != C6_ROSTER.len()
        || !rows
            .iter()
            .zip(C6_ROSTER)
            .all(|((key, oid), expected)| key.as_str() == expected.0 && oid.as_str() == expected.1)
    {
        return false;
    }
    let canonical: String = rows
        .iter()
        .map(|(key, oid)| format!("{key} {oid}\n"))
        .collect();
    Digest::sha256_bytes(canonical.as_bytes())
        .as_str()
        .strip_prefix("sha256:")
        == Some(C6_CATALOG_DIGEST)
}

fn target_relative(key: &str) -> Option<String> {
    if key == "lib:cockpit_agent" {
        return Some("crates/cockpit-agent/src/lib.rs".into());
    }
    let name = key.strip_prefix("test:")?;
    if !C6_ROSTER.iter().any(|(expected, _)| *expected == key) {
        return None;
    }
    Some(format!("crates/cockpit-agent/tests/{name}.rs"))
}

fn declared_targets(bytes: &[u8], repo: &Path) -> Option<Vec<String>> {
    use serde_json::Value;
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let canonical = |candidate: &Value, expect: PathBuf| -> Option<bool> {
        let path = Path::new(candidate.as_str()?);
        if !path.is_absolute() {
            return None;
        }
        Some(path.canonicalize().ok()? == expect.canonicalize().ok()?)
    };
    if value["version"].as_u64()? != 1 || !canonical(&value["workspace_root"], repo.to_owned())? {
        return None;
    }
    let mut pkgs = value["packages"]
        .as_array()?
        .iter()
        .filter(|row| row["name"].as_str() == Some("cockpit-agent"));
    let p = pkgs.next()?;
    if pkgs.next().is_some()
        || !p.get("source")?.is_null()
        || !canonical(
            &p["manifest_path"],
            repo.join("crates/cockpit-agent/Cargo.toml"),
        )?
        || value["workspace_members"]
            .as_array()?
            .iter()
            .filter(|member| member.as_str() == p["id"].as_str())
            .count()
            != 1
        || p["id"].as_str().is_none()
    {
        return None;
    }
    let targets = p["targets"].as_array()?;
    if targets.len() != C6_ROSTER.len() {
        return None;
    }
    let mut keys = Vec::with_capacity(C6_ROSTER.len());
    for t in targets {
        let [kind] = t["kind"].as_array()?.as_slice() else {
            return None;
        };
        if t["test"].as_bool() != Some(true)
            || t.get("required-features")
                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
        {
            return None;
        }
        let key = format!("{}:{}", kind.as_str()?, t["name"].as_str()?);
        let relative = target_relative(&key)?;
        if !canonical(&t["src_path"], repo.join(&relative))? || keys.contains(&key) {
            return None;
        }
        keys.push(key);
    }
    Some(keys)
}

pub(in crate::native_gate_execution::release_test_only) fn windows_catalog_inputs_match(
    request: &LocalNativeRequest,
    cutoff: Instant,
) -> Result<bool> {
    if !cargo_equal(&request.cargo_sha256)
        || !cargo_equal(&cockpit_release::manifest::sha256_file(&request.cargo)?)
    {
        return Ok(false);
    }
    let mut rows = BTreeMap::new();
    for (key, _) in C6_ROSTER {
        let Some(relative) = target_relative(key) else {
            return Ok(false);
        };
        let file = request.repo.join(&relative);
        if cockpit_cli::release_cargo_configuration::read_diagnostic_regular(
            &request.repo,
            &file,
            1024 * 1024,
        )
        .is_err()
        {
            return Ok(false);
        }
        let Some(record) = git(
            request,
            &["ls-tree", "--full-tree", &request.head, "--", &relative],
            cutoff,
        )?
        else {
            return Ok(false);
        };
        let Some((info, path)) = record
            .strip_suffix('\n')
            .and_then(|line| line.split_once('\t'))
        else {
            return Ok(false);
        };
        let Some(oid) = info
            .strip_prefix("100644 blob ")
            .or_else(|| info.strip_prefix("100755 blob "))
        else {
            return Ok(false);
        };
        if path != relative
            || !C6_ROSTER.contains(&(*key, oid))
            || git(
                request,
                &["hash-object", "--no-filters", "--", &relative],
                cutoff,
            )?
            .as_deref()
            .and_then(|s| s.strip_suffix('\n'))
                != Some(oid)
        {
            return Ok(false);
        }
        rows.insert((*key).to_owned(), oid.to_owned());
    }
    Ok(roster(&rows))
}

pub(in crate::native_gate_execution::release_test_only) fn read_windows_target_catalog(
    request: &LocalNativeRequest,
    scratch: &Path,
    cutoff: Instant,
) -> Result<bool> {
    if !windows_catalog_inputs_match(request, cutoff)? {
        return Ok(false);
    }
    let home = scratch.join("windows-catalog-home");
    std::fs::create_dir(&home)?;
    let mut command = Command::new(&request.cargo);
    tool_environment(&mut command, &home, &request.repo);
    command
        .env("CARGO_HOME", &home)
        .env("CARGO_TARGET_DIR", home.join("target"))
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TERM_COLOR", "never")
        .env(
            "RUSTC",
            crate::native_gate_execution::registered_test_environment::sibling_compiler(
                &request.cargo,
            ),
        )
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ]);
    let output = windows_catalog_output(command, cutoff, 8 * 1024 * 1024, 64 * 1024)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Ok(false);
    }
    Ok(declared_targets(&output.stdout, &request.repo).is_some())
}

#[cfg(test)]
pub(in crate::native_gate_execution::release_test_only) fn assert_catalog_scope() {
    let mut rows = C6_ROSTER
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect::<BTreeMap<_, _>>();
    assert!(roster(&rows) && cargo_equal(C6_CARGO_DIGEST));
    assert!(!cargo_equal("foreign"));
    assert!(target_relative("lib:cockpit_agent").is_some());
    assert!(target_relative("test:context").is_some());
    assert!(target_relative("test:unknown").is_none());
    rows.insert("test:context".into(), "stale".into());
    assert!(!roster(&rows));
    let repository = tempfile::tempdir().unwrap();
    let root = repository.path();
    let path = root.join("crates/cockpit-agent/Cargo.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, []).unwrap();
    let targets = C6_ROSTER
        .iter()
        .map(|(key, _)| {
            let (kind, name) = key.split_once(':').unwrap();
            let source = root.join(target_relative(key).unwrap());
            std::fs::create_dir_all(source.parent().unwrap()).unwrap();
            std::fs::write(&source, []).unwrap();
            serde_json::json!({"kind":[kind],"name":name,"src_path":source,"test":true})
        })
        .collect::<Vec<_>>();
    let mut document = serde_json::json!({
        "version":1,"workspace_root":root,"workspace_members":["agent"],
        "packages":[{"name":"cockpit-agent","id":"agent","source":null,"manifest_path":path,"targets":targets}]
    });
    let read = |doc: &serde_json::Value| declared_targets(&serde_json::to_vec(doc).unwrap(), root);
    assert_eq!(read(&document).unwrap().len(), C6_ROSTER.len());
    let mut duplicate = document.clone();
    duplicate["packages"][0]["targets"][1] = document["packages"][0]["targets"][0].clone();
    assert!(read(&duplicate).is_none());
    document["packages"][0]["targets"][0]["src_path"] = serde_json::json!(path);
    assert!(read(&document).is_none());
}
