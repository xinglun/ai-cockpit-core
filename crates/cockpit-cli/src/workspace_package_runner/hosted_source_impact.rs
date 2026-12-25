use super::{development_json, strict_subset_members, workspace_impact_plan_from_metadata};
use anyhow::Result;
use cockpit_verification::incremental_impact::{ChangeKind, ChangedPath};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub(crate) enum Selection {
    NoChange,
    Partial {
        metadata: Vec<u8>,
        selected: Value,
        all: Value,
    },
    Full(FullWorkspaceFallback),
}

pub(crate) enum FullWorkspaceFallback {
    UnprovenOwnership(String),
    SerialOnly(String),
}

impl FullWorkspaceFallback {
    pub(crate) fn diagnostic(&self) -> &str {
        match self {
            Self::UnprovenOwnership(reason) | Self::SerialOnly(reason) => reason,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct UnprovenWorkspaceOwnership(String);

pub(crate) fn plan(repo: &Path, changes: &[ChangedPath], receipt_digest: &str) -> Selection {
    if changes.is_empty() {
        return Selection::NoChange;
    }
    let result = (|| -> Result<Selection> {
        let (plan, bytes) = resolved_plan(repo, changes, receipt_digest)?;
        let Some((selected, _)) = strict_subset_members(&plan)? else {
            return Ok(Selection::Full(FullWorkspaceFallback::SerialOnly(
                plan["reason"]
                    .as_str()
                    .unwrap_or("workspace source closure needs all packages")
                    .to_owned(),
            )));
        };
        let metadata = development_json::selected_metadata(bytes.as_bytes(), selected)?;
        Ok(Selection::Partial {
            metadata,
            selected: plan["selectedPackages"].clone(),
            all: plan["allPackages"].clone(),
        })
    })();
    result.unwrap_or_else(|error| {
        let reason = error.to_string();
        Selection::Full(if error.is::<UnprovenWorkspaceOwnership>() {
            FullWorkspaceFallback::UnprovenOwnership(reason)
        } else {
            FullWorkspaceFallback::SerialOnly(reason)
        })
    })
}

fn resolved_plan(
    repo: &Path,
    changes: &[ChangedPath],
    receipt_digest: &str,
) -> Result<(Value, String)> {
    let changes = owned_inputs(changes)?;
    let mut cargo = Command::new("cargo");
    cargo
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--all-features",
        ])
        .arg("--filter-platform")
        .arg(super::rustc_host_target()?)
        .current_dir(repo);
    let output = cockpit_agent::run_bounded_probe(
        cargo,
        Duration::from_secs(60),
        16 * 1024 * 1024,
        64 * 1024,
    )
    .map_err(|error| anyhow::anyhow!("workspace dependency inventory unavailable: {error}"))?;
    anyhow::ensure!(
        output.status.success(),
        "workspace dependency inventory could not be resolved offline"
    );
    let bytes = cockpit_verification::text_normalization::normalize_text_line_endings(
        &String::from_utf8(output.stdout)?,
    );
    let impact =
        json!({"mode":"incremental","changedPaths":changes,"receiptDigest":receipt_digest});
    let plan = workspace_impact_plan_from_metadata(repo, &impact, &bytes)?;
    Ok((plan, bytes))
}

fn owned_inputs(changes: &[ChangedPath]) -> Result<Vec<ChangedPath>> {
    let mut inputs = Vec::new();
    for change in changes {
        anyhow::ensure!(
            matches!(change.kind, ChangeKind::Added | ChangeKind::Modified),
            "ambiguous workspace input: {}",
            change.path
        );
        let owners: &[&str] = match change.path.as_str() {
            "crates/cockpit-cli/src/documentation_budget_policy.json" => {
                &["cockpit-cli", "cockpit-verification"]
            }
            "crates/cockpit-repository/src/collaboration/composition_supervision/backend_rule.rs" => {
                &["cockpit-repository", "cockpit-verification"]
            }
            "docs/reference/source-file-budget.md"
            | "docs/reference/source-file-budget.zh-CN.md"
            | "docs/reference/source-file-budget.ja.md" => &["cockpit-core", "cockpit-cli"],
            "docs/reference/agent-first-start.md" => &["cockpit-agent", "cockpit-cli"],
            "docs/reference/commands.md"
            | "docs/reference/commands.zh-CN.md"
            | "docs/reference/commands.ja.md" => &[
                "cockpit-agent",
                "cockpit-cli",
                "cockpit-mcp",
                "cockpit-protocol",
                "cockpit-release",
                "cockpit-repository",
                "cockpit-verification",
            ],
            _ => &[],
        };
        if !owners.is_empty() {
            inputs.extend(owners.iter().map(|owner| ChangedPath {
                path: format!("crates/{owner}/Cargo.toml"),
                kind: change.kind,
            }));
            continue;
        }
        let (owner, owned) = change
            .path
            .strip_prefix("crates/")
            .and_then(|rest| rest.split_once('/'))
            .ok_or_else(|| {
                UnprovenWorkspaceOwnership(format!(
                    "workspace input has no proven package owner: {}",
                    change.path
                ))
            })?;
        if owner.is_empty()
            || !owned.ends_with(".rs")
            || !(owned.starts_with("src/") || owned.starts_with("tests/"))
            || change.path.starts_with("crates/cockpit-verification/src/")
        {
            return Err(UnprovenWorkspaceOwnership(format!(
                "workspace input is shared or not a bounded Rust source: {}",
                change.path
            ))
            .into());
        }
        inputs.push(change.clone());
    }
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn change(path: &str, kind: ChangeKind) -> ChangedPath {
        ChangedPath {
            path: path.into(),
            kind,
        }
    }

    #[test]
    fn hosted_source_scope_uses_real_cargo_roots_and_reverse_dependencies() {
        use cockpit_verification::incremental_impact::admits_hosted_workspace_subset;
        assert!(admits_hosted_workspace_subset("pull_request", true, true));
        assert!(admits_hosted_workspace_subset("merge", true, true));
        assert!(!admits_hosted_workspace_subset("merge", true, false));
        assert!(!admits_hosted_workspace_subset("merge", false, true));
        assert!(!admits_hosted_workspace_subset("release", true, true));
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().canonicalize().unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        for (name, dependencies) in [
            ("alpha", ""),
            (
                "beta",
                "[dev-dependencies]\nalpha = { path = \"../alpha\" }\n",
            ),
            ("spare", ""),
        ] {
            let package = repo.join("crates").join(name);
            fs::create_dir_all(package.join("src")).unwrap();
            fs::write(package.join("Cargo.toml"), format!(
                "[package]\nname = \"{name}\"\nversion = \"0.0.1\"\nedition = \"2024\"\n{dependencies}"
            )).unwrap();
            fs::write(package.join("src/lib.rs"), "#[test]\nfn succeeds() {}\n").unwrap();
        }
        let lock = Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        assert!(matches!(
            plan(&repo, &[], "sha256:fixture"),
            Selection::NoChange
        ));
        let current = [change("crates/alpha/src/lib.rs", ChangeKind::Modified)];
        let Selection::Partial {
            metadata,
            selected,
            all,
        } = plan(&repo, &current, "sha256:fixture")
        else {
            panic!("the exact native planning path must keep alpha and its dev dependent")
        };
        assert_eq!(selected, json!(["alpha", "beta"]));
        assert_eq!(all, json!(["alpha", "beta", "spare"]));
        let selected_metadata: Value = serde_json::from_slice(&metadata).unwrap();
        assert_eq!(selected_metadata["packages"].as_array().unwrap().len(), 2);
        for (input, reason) in [
            (
                change("crates/alpha/src/lib.rs", ChangeKind::Deleted),
                "ambiguous",
            ),
            (
                change("docs/unknown.md", ChangeKind::Modified),
                "no proven package owner",
            ),
            (
                change("crates/alpha/Cargo.toml", ChangeKind::Modified),
                "shared",
            ),
        ] {
            let Selection::Full(message) = plan(&repo, &[input], "sha256:fixture") else {
                panic!("unknown or shared changes must run the existing full path")
            };
            assert!(
                message.diagnostic().contains(reason),
                "{}",
                message.diagnostic()
            );
            assert_eq!(
                matches!(message, FullWorkspaceFallback::UnprovenOwnership(_)),
                reason != "ambiguous"
            );
        }
        let docs =
            owned_inputs(&[change("docs/reference/commands.md", ChangeKind::Modified)]).unwrap();
        for owner in [
            "cockpit-cli",
            "cockpit-mcp",
            "cockpit-protocol",
            "cockpit-agent",
        ] {
            assert!(
                docs.iter()
                    .any(|path| path.path == format!("crates/{owner}/Cargo.toml"))
            );
        }
    }
    #[test]
    fn hosted_source_scope_selects_verification_for_real_cross_package_policy_inputs() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        for input in [
            "crates/cockpit-cli/src/documentation_budget_policy.json",
            "crates/cockpit-repository/src/collaboration/composition_supervision/backend_rule.rs",
        ] {
            let result = resolved_plan(
                &repo,
                &[change(input, ChangeKind::Modified)],
                "sha256:fixture",
            )
            .unwrap();
            assert_eq!(result.0["mode"], "incremental", "{}", result.0);
            assert!(
                result.0["selectedPackages"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("cockpit-verification"))
            );
        }
        let isolated = "crates/cockpit-cli/src/cognitive_benefit.rs";
        assert!(repo.join(isolated).is_file());
        let result = resolved_plan(
            &repo,
            &[change(isolated, ChangeKind::Modified)],
            "sha256:fixture",
        )
        .unwrap();
        assert_eq!(result.0["mode"], "incremental", "{}", result.0);
        assert_eq!(result.0["selectedPackages"], json!(["cockpit-cli"]));
    }
}
