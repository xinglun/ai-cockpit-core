mod binding_rule;

use super::{Prepared, hosted_optional_impact::route_matches, workspace_fallback_partition};
use anyhow::{Context, Result, ensure};
use cockpit_git::{GitRepository, MAX_BOUNDED_GIT_OUTPUT_BYTES, with_observation_deadline};
use cockpit_verification::gate_plan::GatePlan;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command, time::Instant};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FullFallbackAdmission<'a> {
    pub(super) partition: workspace_fallback_partition::WorkspaceFallbackPartition<'a>,
    tested_tree: &'a str,
    route_base: &'a str,
    tested_base: &'a str,
    source_head: &'a str,
    verified_impact_digest: &'a str,
    #[cfg(target_os = "linux")]
    #[serde(skip)]
    pub(super) workspace_binding: super::ordinary_workspace_lane::WorkspaceLaneBinding,
}

#[cfg(target_os = "linux")]
pub(super) fn from_verified<'a>(
    prepared: &'a Prepared,
    verified: &'a super::hosted::VerifiedHostedImpact,
    fallback: &crate::workspace_package_runner::hosted_source_impact::FullWorkspaceFallback,
    deadline: Instant,
) -> Option<FullFallbackAdmission<'a>> {
    if !prepared.is_hosted() {
        return None;
    }
    project_if_unproven(prepared, Some(verified), Some(fallback), deadline)
}

fn project_if_unproven<'a>(
    prepared: &'a Prepared,
    verified: Option<&'a Value>,
    fallback: Option<&crate::workspace_package_runner::hosted_source_impact::FullWorkspaceFallback>,
    deadline: Instant,
) -> Option<FullFallbackAdmission<'a>> {
    use crate::workspace_package_runner::hosted_source_impact::FullWorkspaceFallback;
    if !matches!(fallback, Some(FullWorkspaceFallback::UnprovenOwnership(_))) {
        return None;
    }
    verified_projection(prepared, verified?, deadline).ok()
}

fn verified_projection<'a>(
    prepared: &'a Prepared,
    verified: &'a Value,
    deadline: Instant,
) -> Result<FullFallbackAdmission<'a>> {
    let route = &prepared.route;
    ensure!(
        binding_rule::ordinary_uncontracted_route!(
            route.stage.as_str(),
            verified["eventName"].as_str(),
            route.risk.as_str(),
            ("pull_request", "pull_request"),
            ("merge", "push"),
            ("low", "medium", "normal"),
            route.contract_path.is_some(),
            route.contract_digest.is_some(),
            prepared.development.is_some()
        ) && verified["schemaVersion"] == 1
            && verified["kind"] == "ci_tested_impact"
            && binding_rule::verified_receipt_identity!(
                verified["sourceHeadRevision"].as_str(),
                route.head_revision.as_str(),
                verified["testedManifestDigest"].as_str(),
                route.manifest_digest.as_str(),
                verified["observation"]["state"].as_str(),
                "confirmed",
                verified["observation"]["changes"].as_array().map(Vec::len)
            )
            && route_matches(route, verified)
            && route.manifest_digest
                == format!("sha256:{:x}", Sha256::digest(&prepared.manifest_bytes)),
        "full fallback lacks the exact verified ordinary route and manifest"
    );
    let tested = verified["testedRevision"]
        .as_str()
        .context("no tested commit")?;
    let tested_tree = verified["testedTree"].as_str().context("no tested tree")?;
    let tested_base = verified["observation"]["baseRevision"]
        .as_str()
        .context("no tested comparison base")?;
    let digest = verified["receiptDigest"]
        .as_str()
        .filter(|digest| {
            digest
                .strip_prefix("sha256:")
                .is_some_and(|hex| cockpit_core::lower_hex::has_width(hex, &[64]))
        })
        .context("invalid authenticated tested-source receipt digest")?;
    let partition =
        workspace_fallback_partition::plan(route, &prepared.manifest.gates, tested, true)
            .context("registered full fallback has no exact partition")?;
    VerifiedLineage::admit(route, tested, &prepared.repository, deadline)?;
    let git = GitRepository::discover(&prepared.repository)?;
    let snapshot = with_observation_deadline(deadline, || {
        git.source_snapshot_bounded(MAX_BOUNDED_GIT_OUTPUT_BYTES)
    })?;
    ensure!(
        snapshot.head.as_deref() == Some(tested)
            && snapshot.changed_paths.is_empty()
            && GitRepository::commit_tree_oid_until(&prepared.repository, tested, deadline)?
                == tested_tree
            && crate::read_bounded_regular(&prepared.repository, &prepared.manifest_path)?
                == prepared.manifest_bytes,
        "tested source, Git tree or registered manifest changed"
    );
    let expected_base = if route.stage == "pull_request" {
        with_observation_deadline(deadline, || {
            git.commit_parent_oids_bounded(tested, 64 * 1024)
        })?
        .into_iter()
        .next()
        .context("tested merge has no base parent")?
    } else {
        route.base_revision.clone()
    };
    ensure!(
        binding_rule::exact_full_fallback_binding!(
            expected_base.as_str(),
            tested_base,
            Instant::now() < deadline
        ),
        "tested base or deadline changed"
    );
    Ok(FullFallbackAdmission {
        partition,
        tested_tree,
        route_base: &route.base_revision,
        tested_base,
        source_head: &route.head_revision,
        verified_impact_digest: digest,
        #[cfg(target_os = "linux")]
        workspace_binding: super::ordinary_workspace_lane::WorkspaceLaneBinding::from_admitted(
            route,
            tested,
            tested_tree,
            tested_base,
            digest,
        ),
    })
}

fn observe_git(source: &Path, args: &[&str], deadline: Instant) -> Result<String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    ensure!(
        !remaining.is_zero(),
        "full-history observation deadline expired"
    );
    let mut command = Command::new("git");
    let path = std::env::var_os("PATH");
    command.env_clear();
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command
        .current_dir(source)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .arg("--no-replace-objects")
        .args(args);
    let output = cockpit_agent::run_bounded_probe(command, remaining, 64 * 1024, 64 * 1024)
        .map_err(|error| anyhow::anyhow!("full-history Git observation: {error}"))?;
    ensure!(
        output.status.success(),
        "full-history Git observation failed"
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub(in crate::local_repository_gates) struct VerifiedLineage<'a> {
    route: &'a GatePlan,
    tested: &'a str,
}

impl<'a> VerifiedLineage<'a> {
    pub(in crate::local_repository_gates) fn admit(
        route: &'a GatePlan,
        tested: &'a str,
        source: &Path,
        deadline: Instant,
    ) -> Result<Self> {
        ensure!(
            matches!(route.stage.as_str(), "pull_request" | "merge")
                && route.contract_path.is_none()
                && route.contract_digest.is_none()
                && [
                    tested,
                    route.base_revision.as_str(),
                    route.head_revision.as_str()
                ]
                .iter()
                .all(|oid| oid.len() == tested.len()
                    && cockpit_core::lower_hex::has_width(oid, &[40, 64])),
            "private full-history lane requires an ordinary source-bound route"
        );
        let lineage = Self { route, tested };
        lineage.verify(source, deadline)?;
        Ok(lineage)
    }

    pub(in crate::local_repository_gates) fn verify(
        &self,
        source: &Path,
        deadline: Instant,
    ) -> Result<()> {
        ensure!(
            observe_git(source, &["rev-parse", "HEAD"], deadline)? == self.tested
                && observe_git(source, &["rev-parse", "--is-shallow-repository"], deadline)?
                    == "false",
            "private lane requires exact tested HEAD and full history"
        );
        let dot_git = source.join(".git");
        ensure!(
            dot_git.canonicalize()? == dot_git
                && dot_git.is_dir()
                && !dot_git.join("commondir").exists()
                && !dot_git.join("info/grafts").exists()
                && !dot_git.join("objects/info/alternates").exists(),
            "private lane cannot use substituted or shared Git history"
        );
        let config = observe_git(
            source,
            &["config", "--local", "--name-only", "--list"],
            deadline,
        )?;
        ensure!(
            !config.lines().any(|line| {
                let key = line.to_ascii_lowercase();
                key == "extensions.partialclone"
                    || (key.starts_with("remote.")
                        && (key.ends_with(".promisor") || key.ends_with(".partialclonefilter")))
            }),
            "private lane cannot use an external promisor for full Git history"
        );
        for pack in fs::read_dir(dot_git.join("objects/pack"))? {
            ensure!(
                Instant::now() < deadline,
                "history observation exceeded its deadline"
            );
            ensure!(
                pack?.path().extension().is_none_or(|ext| ext != "promisor"),
                "private lane cannot use a partial Git object pack"
            );
        }
        cockpit_git::with_observation_deadline(deadline, || {
            if self.route.stage == "pull_request" {
                crate::local_repository_gates::source_policy_revision::verify_tested_merge(
                    source,
                    self.tested,
                    &self.route.base_revision,
                    &self.route.head_revision,
                )?;
            } else {
                let git = cockpit_git::GitRepository::discover(source)?;
                ensure!(
                    self.route.head_revision == self.tested
                        && git.is_ancestor_bounded(
                            &self.route.base_revision,
                            self.tested,
                            64 * 1024
                        )?,
                    "private merge lane does not bind ordinary route ancestry"
                );
            }
            Ok(())
        })?;
        ensure!(
            Instant::now() < deadline,
            "history observation exceeded its deadline"
        );
        Ok(())
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use crate::local_repository_gates::{
        admitted_phase_tests::registered_fixture,
        workspace_fallback_partition::same_job::verified_merge_fixture,
    };
    use crate::workspace_package_runner::hosted_source_impact::FullWorkspaceFallback;
    use serde_json::json;
    use std::time::Duration;

    fn test_body(prepared: &Prepared, tested: &str, deadline: Instant) -> Value {
        let git = GitRepository::discover(&prepared.repository).unwrap();
        let parents = with_observation_deadline(deadline, || {
            git.commit_parent_oids_bounded(tested, 64 * 1024)
        })
        .unwrap();
        let tree =
            GitRepository::commit_tree_oid_until(&prepared.repository, tested, deadline).unwrap();
        let route = serde_json::to_value(&prepared.route).unwrap();
        json!({
            "schemaVersion":1,"kind":"ci_tested_impact","eventName":"pull_request",
            "sourceHeadRevision":prepared.route.head_revision,
            "testedRevision":tested,"testedTree":tree,"testedManifestDigest":prepared.route.manifest_digest,
            "routeDigest":format!("sha256:{:x}", Sha256::digest(serde_json::to_vec(&route).unwrap())),
            "receiptDigest":format!("sha256:{}", "1".repeat(64)),
            "observation":{"state":"confirmed","baseRevision":parents[0],
                "changes":[{"path":".github/workflows/ci.yml","kind":"modified"}]}
        })
    }

    #[test]
    fn verified_ordinary_admission_keeps_exact_advanced_merge_and_refuses_other_authority() {
        let deadline = Instant::now() + Duration::from_secs(10);
        let (source, base, head, tested) = verified_merge_fixture();
        let mut prepared =
            registered_fixture(source.path().canonicalize().unwrap(), tested.clone());
        prepared.route.base_revision = base.clone();
        prepared.route.head_revision = head;
        prepared.route.risk = "normal".into();
        let current = test_body(&prepared, &tested, deadline);
        let unproven = FullWorkspaceFallback::UnprovenOwnership("shared".into());
        let same_text = FullWorkspaceFallback::SerialOnly("shared".into());
        assert!(project_if_unproven(&prepared, None, Some(&unproven), deadline).is_none());
        assert!(project_if_unproven(&prepared, Some(&current), None, deadline).is_none());
        assert!(
            project_if_unproven(&prepared, Some(&current), Some(&same_text), deadline).is_none()
        );
        let exact = project_if_unproven(&prepared, Some(&current), Some(&unproven), deadline)
            .expect("verified ordinary unproven ownership in the real merge graph");
        assert_eq!(exact.route_base, base);
        assert_ne!(exact.tested_base, base);
        assert_eq!(exact.tested_tree, current["testedTree"]);
        assert!(
            project_if_unproven(&prepared, Some(&current), Some(&unproven), Instant::now())
                .is_none(),
            "an exact receipt cannot renew the inherited deadline"
        );
        for (name, value) in [
            ("routeDigest", json!(null)),
            ("sourceHeadRevision", json!(base)),
            ("testedRevision", json!(base)),
            ("testedTree", json!(base)),
            ("testedManifestDigest", json!(base)),
            ("receiptDigest", json!(null)),
        ] {
            let mut other = current.clone();
            other[name] = value;
            assert!(
                project_if_unproven(&prepared, Some(&other), Some(&unproven), deadline).is_none(),
                "{name}"
            );
        }
        let mut other = current.clone();
        other["observation"]["state"] = json!("unknown");
        assert!(project_if_unproven(&prepared, Some(&other), Some(&unproven), deadline).is_none());
        other = current.clone();
        other["observation"]["baseRevision"] = json!(base);
        assert!(project_if_unproven(&prepared, Some(&other), Some(&unproven), deadline).is_none());
        prepared.route.contract_path = Some("Contract.md".into());
        let bound_contract = test_body(&prepared, &tested, deadline);
        assert!(
            project_if_unproven(&prepared, Some(&bound_contract), Some(&unproven), deadline)
                .is_none()
        );
        prepared.route.contract_path = None;
        prepared.route.stage = "release".into();
        let bound_release = test_body(&prepared, &tested, deadline);
        assert!(
            project_if_unproven(&prepared, Some(&bound_release), Some(&unproven), deadline)
                .is_none()
        );
        prepared.route.stage = "pull_request".into();
        fs::write(&prepared.manifest_path, b"changed after binding").unwrap();
        assert!(
            project_if_unproven(&prepared, Some(&current), Some(&unproven), deadline).is_none()
        );
    }
}
