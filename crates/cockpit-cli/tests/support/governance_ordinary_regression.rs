use cockpit_core::Digest;
use cockpit_repository::is_source_only_governance_repository;
use cockpit_verification::parity_inputs::{PARITY_PAGES, governance_rows};
use serde_json::{Value, json};
use std::{fs, path::Path};

use super::{
    bind_fixture_prior_archive, commit_fixture_changes, fixture, native_governance_command,
    read_governance_report, run_fixture_git, run_registered_attached_governance_gate,
    write_json_value,
};

pub(super) fn check(fixtures: &Path, workspace: &Path) -> Result<(), String> {
    let source_only = workspace.join("source-only-policy");
    check_source_only_projection(&source_only)?;
    check_full_id_parity(&source_only)?;
    check_adapter_digest(fixtures, workspace)
}

pub(super) fn check_default_writer_expectations(bytes: &[u8]) -> Result<(), String> {
    let report: Value = serde_json::from_slice(bytes)
        .map_err(|error| format!("decode ordinary native report: {error}"))?;
    let expected = json!({
        "currentCycleStart": "2026-02-01T00:00:00Z",
        "currentRelease": "9.9.9",
        "documentationPolicyState": "checked",
        "findings": [],
        "inventory": [
            {
                "classification": "historical",
                "exemption": "before_current_release_cycle",
                "location": "archive",
                "workItemId": "WI-100-release-v1-0-0",
            },
            {
                "classification": "current_release_cycle",
                "decisionPath": ".ai/decisions/WI-900-release-v9-9-9.close.json",
                "lifecycleState": "closed",
                "location": "archive",
                "workItemId": "WI-900-release-v9-9-9",
            },
        ],
        "legacyWarnings": [],
        "problems": [],
        "schemaVersion": 1,
        "state": "passed",
    });
    if report != expected {
        return Err(format!(
            "ordinary report differs from the fixture's expected facts: {report}"
        ));
    }
    Ok(())
}

fn check_source_only_projection(repository: &Path) -> Result<(), String> {
    fs::create_dir_all(repository.join("docs/reference"))
        .map_err(|error| format!("create source-only fixture: {error}"))?;
    fs::write(
        repository.join("cargo-metadata.json"),
        r#"{"packages":[{"version":"9.9.9","source":null}]}"#,
    )
    .map_err(|error| format!("write source-only Cargo metadata: {error}"))?;
    for path in PARITY_PAGES {
        fs::write(repository.join(path), "# Reference parity\n")
            .map_err(|error| format!("write source-only parity page {path}: {error}"))?;
    }
    let ai = repository.join(".ai");
    let guide = ai.join("README.md");
    for case in ["absent governance", "guide-only governance"] {
        if case == "guide-only governance" {
            fs::create_dir(&ai)
                .map_err(|error| format!("create fixture guide directory: {error}"))?;
            fs::write(&guide, "guide\n")
                .map_err(|error| format!("write fixture guide: {error}"))?;
        }
        let native = native_report(repository, case, "source-only", 0)?;
        if native["state"] != "passed"
            || native["documentationPolicyState"] != "not_applicable_unattached"
            || native["findings"] != json!([])
        {
            return Err(format!(
                "{case}: expected a passed unattached governance report, got {native}"
            ));
        }
    }

    for name in [
        "project",
        "work-items",
        "decisions",
        "agent-interface.json",
        "unexpected",
    ] {
        let entry = ai.join(name);
        fs::create_dir(&entry)
            .map_err(|error| format!("create partial governance fixture {name}: {error}"))?;
        check_partial_projection(repository, name)?;
        fs::remove_dir(&entry)
            .map_err(|error| format!("remove partial governance fixture {name}: {error}"))?;
    }

    #[cfg(unix)]
    check_unix_guide_and_permissions(repository, &guide)?;
    Ok(())
}

fn check_partial_projection(repository: &Path, case: &str) -> Result<(), String> {
    let report = native_report(repository, case, "incomplete-attachment", 1)?;
    if is_source_only_governance_repository(repository) {
        return Err(format!(
            "{case}: partial governance was classified as absent"
        ));
    }
    check_partial_projection_report(&report, case)
}

fn check_partial_projection_report(report: &Value, case: &str) -> Result<(), String> {
    if report["state"] != "failed"
        || report["documentationPolicyState"] != "invalid"
        || report["findings"]
            != json!([{
                "workItemId": "repository",
                "code": "invalid_documentation_policy",
                "path": ".ai/project/documentation-policy.json",
                "severity": "error",
            }])
    {
        return Err(format!(
            "{case}: partial governance did not stay blocked: {report}"
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn check_unix_guide_and_permissions(repository: &Path, guide: &Path) -> Result<(), String> {
    use std::io::ErrorKind;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fs::remove_file(guide).map_err(|error| format!("remove regular fixture guide: {error}"))?;
    symlink(repository.join("absent"), guide)
        .map_err(|error| format!("create dangling fixture guide: {error}"))?;
    check_partial_projection(repository, "dangling governance guide")?;
    fs::remove_file(guide).map_err(|error| format!("remove dangling fixture guide: {error}"))?;

    let ai = repository.join(".ai");
    let original = fs::metadata(&ai)
        .map_err(|error| format!("read fixture directory permissions: {error}"))?
        .permissions();
    fs::set_permissions(&ai, fs::Permissions::from_mode(0o000))
        .map_err(|error| format!("deny fixture directory access: {error}"))?;
    let listing = fs::read_dir(&ai);
    let classified_as_source_only = is_source_only_governance_repository(repository);
    let result = match listing {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            if classified_as_source_only {
                Err("unreadable governance was classified as absent".into())
            } else {
                check_partial_projection(repository, "unreadable governance directory")
            }
        }
        Ok(_) => {
            println!("EACCES test not applicable with fixture directory access");
            Ok(())
        }
        Err(error) => Err(format!("inspect unreadable fixture directory: {error}")),
    };
    fs::set_permissions(&ai, original)
        .map_err(|error| format!("restore fixture directory permissions: {error}"))?;
    result
}

fn check_full_id_parity(repository: &Path) -> Result<(), String> {
    let ids = [
        "WI-714-exact-full-id",
        "WI-714-wi712-doc-promotion",
        "WI-714-wi713-current-base-revalidation",
    ];
    let mut expected_rows = std::collections::BTreeMap::new();
    for (path, status) in PARITY_PAGES
        .into_iter()
        .zip(["Implemented", "已实现", "Implemented"])
    {
        let rows = [
            (
                ids[1],
                format!("| {} — documentation | {status} | evidence |", ids[1]),
            ),
            (
                ids[2],
                format!("| {} — redelivery | {status} | evidence |", ids[2]),
            ),
            (ids[0], format!("| {} | {status} | evidence |", ids[0])),
        ];
        let mut text = String::new();
        for (id, row) in rows {
            text.push_str(&row);
            text.push('\n');
            expected_rows
                .entry(id.to_owned())
                .or_insert_with(std::collections::BTreeMap::new)
                .insert(path, row);
        }
        fs::write(repository.join(path), text)
            .map_err(|error| format!("write full-ID parity fixture {path}: {error}"))?;
    }
    let (rows, missing_pages) = governance_rows(repository)?;
    if rows != expected_rows || !missing_pages.is_empty() {
        return Err(format!(
            "full-ID parity did not keep separate rows in every locale: {rows:?}, missing {missing_pages:?}"
        ));
    }
    let expected = ids.map(|id| {
        json!({
            "workItemId": id,
            "code": "missing_work_item",
            "path": "docs/reference/reference-parity.ja.md",
            "severity": "error",
        })
    });
    let native = native_report(repository, "full-ID parity", "source-only", 1)?;
    if native["findings"] != json!(expected) {
        return Err(format!(
            "full-ID parity expected three separate Work Item IDs in its report: {native}"
        ));
    }
    Ok(())
}

fn check_adapter_digest(fixtures: &Path, workspace: &Path) -> Result<(), String> {
    let repository = workspace.join("adapter-digest-drift");
    fixture::build_fixture(
        &fixtures.join("valid.json"),
        &fixtures.join("parity_layout.json"),
        &repository,
    )?;
    bind_fixture_prior_archive(&repository)?;
    run_fixture_git(&repository, &["init", "-q", "-b", "main"])?;
    run_fixture_git(&repository, &["config", "user.name", "Adapter Fixture"])?;
    run_fixture_git(
        &repository,
        &["config", "user.email", "adapter@example.invalid"],
    )?;
    commit_fixture_changes(&repository, "record the baseline governance fixture")?;
    let repository_id = format!("sha256:{}", "a".repeat(64));
    let installed_digest = format!("sha256:{}", "b".repeat(64));
    let section = format!(
        "<!-- AI_COCKPIT_ADAPTER_BEGIN provider=codex adapterVersion=1 repositoryId={repository_id} -->\n\nmanaged\n<!-- AI_COCKPIT_ADAPTER_END -->\n"
    );
    fs::write(repository.join("AGENTS.md"), format!("rules\n{section}"))
        .map_err(|error| format!("write synthetic managed adapter: {error}"))?;
    let adapters = repository.join(".ai/adapters");
    fs::create_dir_all(&adapters)
        .map_err(|error| format!("create synthetic adapter directory: {error}"))?;
    write_json_value(
        &adapters.join("codex.json"),
        &json!({
            "provider": "codex",
            "adapterVersion": 1,
            "target": "AGENTS.md",
            "mode": "managed-section",
            "repositoryId": repository_id,
            "installedDigest": installed_digest,
        }),
        "write synthetic adapter record",
    )?;

    commit_fixture_changes(&repository, "record the adapter digest drift fixture")?;
    let report = run_registered_attached_governance_gate(&repository, "adapter-digest-drift", 1)?;
    let actual_digest = Digest::sha256_bytes(section.as_bytes());
    let message = format!("expected digest {installed_digest}, actual digest {actual_digest}");
    if report["state"] != "failed"
        || report["findings"]
            != json!([{
                "workItemId": "repository",
                "code": "adapter_digest_mismatch",
                "path": "AGENTS.md",
                "severity": "error",
                "message": message,
            }])
    {
        return Err(format!(
            "adapter digest drift did not report both digests: {report}"
        ));
    }
    Ok(())
}

fn native_report(
    repository: &Path,
    case: &str,
    scope: &str,
    exit_code: i32,
) -> Result<Value, String> {
    let report = "target/native-governance-report.json";
    let output = native_governance_command(repository, report, scope)
        .output()
        .map_err(|error| format!("{case}: launch native governance gate: {error}"))?;
    if output.status.code() != Some(exit_code) {
        return Err(format!(
            "{case}: expected native exit {exit_code}, got {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    read_governance_report(&repository.join(report))
}
