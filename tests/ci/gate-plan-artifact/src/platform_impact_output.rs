use super::{platform_impact, tested_impact_revision_git::git_read};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{env, fs, io::Write, path::Path};

const POLICY_FILES: [&str; 8] = [
    ".github/workflows/ci.yml",
    "tests/ci/gate-plan-artifact/src/platform_impact.rs",
    "tests/ci/gate-plan-artifact/src/platform_impact_output.rs",
    "tests/ci/gate-plan-artifact/src/revision_binding.rs",
    "tests/ci/gate-plan-artifact/src/tested_impact.rs",
    "tests/ci/gate-plan-artifact/src/tested_impact_revision_git.rs",
    "tests/ci/gate-plan-artifact/Cargo.toml",
    "tests/ci/gate-plan-artifact/Cargo.lock",
];

fn regular_tree_entries(repo: &Path, revision: &str, paths: &[&str]) -> Option<Vec<u8>> {
    let args = ["--literal-pathspecs", "ls-tree", "-z", revision, "--"]
        .into_iter()
        .chain(paths.iter().copied())
        .collect::<Vec<_>>();
    let entries = git_read(repo, &args)?;
    let mut seen = std::collections::BTreeSet::new();
    for entry in entries.strip_suffix(b"\0")?.split(|byte| *byte == 0) {
        if !entry.starts_with(b"100644 blob ") {
            return None;
        }
        let name = &entry[entry.iter().position(|byte| *byte == b'\t')? + 1..];
        if !paths.iter().any(|path| path.as_bytes() == name) || !seen.insert(name) {
            return None;
        }
    }
    (seen.len() == paths.len()).then_some(entries)
}

fn same_policy(repo: &Path, references: [&str; 3]) -> bool {
    let entries = references.map(|revision| regular_tree_entries(repo, revision, &POLICY_FILES));
    entries[0].is_some() && entries[0] == entries[1] && entries[0] == entries[2]
}

pub(super) fn emit(repo: &Path, route: &Value, current: &Value) -> Result<()> {
    let event = current["eventName"].as_str().context("event missing")?;
    let tested = current["testedRevision"]
        .as_str()
        .context("tested revision missing")?;
    let workflow = current["workflowRevision"]
        .as_str()
        .context("workflow revision missing")?;
    let base = current["observation"]["baseRevision"].as_str();
    let ordinary_confirmed = current["observation"]["state"] == "confirmed"
        && route["contractPath"].is_null()
        && route["contractDigest"].is_null()
        && matches!(route["risk"].as_str(), Some("low" | "normal" | "medium"))
        && base.is_some_and(|base| same_policy(repo, [base, tested, workflow]))
        && git_read(
            repo,
            &["ls-tree", "-rz", "--name-only", tested, "--", ".ai"],
        )
        .is_some_and(|paths| paths.is_empty() || paths == b".ai/README.md\0");
    let changes = ordinary_confirmed
        .then(|| {
            current["observation"]["changes"]
                .as_array()?
                .iter()
                .map(|change| Some((change["kind"].as_str()?, change["path"].as_str()?)))
                .collect::<Option<Vec<_>>>()
        })
        .flatten();
    let proposed = platform_impact::select_platform_suites(event, changes.as_deref());
    let safe_modes = !proposed.full
        && base.zip(changes.as_deref()).is_some_and(|(base, changes)| {
            let paths = changes.iter().map(|(_, path)| *path).collect::<Vec<_>>();
            paths.is_empty()
                || (regular_tree_entries(repo, base, &paths).is_some()
                    && regular_tree_entries(repo, tested, &paths).is_some())
        });
    let fallback_reason = if changes.is_none() {
        Some("ordinary_impact_not_confirmed")
    } else if proposed.full {
        Some("changes_outside_reviewed_platform_map")
    } else if !safe_modes {
        Some("changed_paths_not_verified_as_regular_files")
    } else {
        None
    };
    let decision = if proposed.full || safe_modes {
        proposed
    } else {
        platform_impact::select_platform_suites(event, None)
    };
    let selection = json!({
        "windowsBoundaries":decision.windows_boundaries,
        "windowsRepositoryLibrary":decision.windows_repository_library,
        "macWorkspace":decision.mac_workspace,
        "linuxSbomSmoke":decision.linux_sbom_smoke,
        "v1BehavioralOracle":decision.v1_behavioral_oracle,
        "full":decision.full
    });
    let artifact = json!({
        "schemaVersion":1,"kind":"ci_platform_selection","repository":current["repository"],
        "workflowRevision":workflow,"runId":current["runId"],"runAttempt":current["runAttempt"],
        "eventName":event,"sourceHeadRevision":current["sourceHeadRevision"],
        "testedRevision":tested,"testedTree":current["testedTree"],
        "testedManifestDigest":current["testedManifestDigest"],
        "testedImpactDigest":current["receiptDigest"],
        "lane": if changes.is_some() { "ordinary" } else { "unconfirmed" },
        "fallbackReason":fallback_reason,
        "selection":selection,
    });
    let receipt = repo.join("target/ci-platform-selection.json");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(receipt)?;
    serde_json::to_writer_pretty(&mut file, &artifact)?;
    file.write_all(b"\n")?;
    file.sync_all()?;

    let windows = [
        ("boundaries", decision.windows_boundaries),
        (
            "repository-library-lifecycle",
            decision.windows_repository_library,
        ),
        (
            "repository-library-remaining",
            decision.windows_repository_library,
        ),
    ]
    .into_iter()
    .filter_map(|(suite, needed)| needed.then_some(suite))
    .collect::<Vec<_>>();
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    let mut outputs = fs::OpenOptions::new().append(true).open(output)?;
    ensure!(outputs.metadata()?.is_file(), "invalid GitHub output file");
    writeln!(outputs, "windows={}", serde_json::to_string(&windows)?)?;
    writeln!(outputs, "windows_any={}", !windows.is_empty())?;
    writeln!(
        outputs,
        "windows_boundaries={}",
        decision.windows_boundaries
    )?;
    writeln!(
        outputs,
        "windows_repository_library={}",
        decision.windows_repository_library
    )?;
    writeln!(outputs, "mac_workspace={}", decision.mac_workspace)?;
    writeln!(outputs, "linux_sbom_smoke={}", decision.linux_sbom_smoke)?;
    writeln!(
        outputs,
        "v1_behavioral_oracle={}",
        decision.v1_behavioral_oracle
    )?;
    Ok(())
}
