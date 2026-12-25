use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
};
use thiserror::Error;

const POLICY_PATH: &str = "crates/cockpit-cli/src/documentation_budget_policy.json";
const WORKSPACE_COVERAGE_REGRESSION_COMMAND: [&str; 11] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--test",
    "gate_plan",
    "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution",
    "--",
    "--test-threads=1",
];
const HOSTED_RUNTIME_REGRESSION_COMMAND: [&str; 10] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--test",
    "hosted_runtime_artifacts",
    "--test",
    "hosted_worktree_cleanup",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BudgetMode {
    Runtime,
    ColdCompatibility,
}

#[derive(Debug, Error)]
pub enum BudgetError {
    #[error("{0}")]
    Rule(String),
    #[error("{action} {path}: {source}")]
    File {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error("{action}: {source}")]
    Json {
        action: &'static str,
        source: serde_json::Error,
    },
    #[error(transparent)]
    Io(#[from] io::Error),
}

type Result<T> = std::result::Result<T, BudgetError>;

fn failure(message: impl Into<String>) -> BudgetError {
    BudgetError::Rule(message.into())
}

impl BudgetMode {
    fn policy(self, root: &Path) -> Result<DocumentationBudgetPolicy> {
        let cold;
        let text = if self == Self::ColdCompatibility {
            let path = root.join(POLICY_PATH);
            if !fs::symlink_metadata(&path)
                .map_err(|source| BudgetError::File {
                    action: "inspect documentation budget policy",
                    path: path.clone(),
                    source,
                })?
                .is_file()
            {
                return Err(failure(format!(
                    "documentation budget policy is not a regular file: {}",
                    path.display()
                )));
            }
            cold = read_normalized_text(&path)?;
            &cold
        } else {
            include_str!("../../cockpit-cli/src/documentation_budget_policy.json")
        };
        serde_json::from_str(text).map_err(|source| BudgetError::Json {
            action: "parse documentation budget policy",
            source,
        })
    }

    fn whitespace(self, character: char) -> bool {
        character.is_whitespace()
            || (self == Self::ColdCompatibility && matches!(character, '\u{1c}'..='\u{1f}'))
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DocumentationBudgetPolicy {
    baseline_bytes: u64,
    maximum_bytes: u64,
    read_set: Vec<String>,
    optional_generated_file: String,
    guide_ids: Vec<String>,
    ordinary_forbidden: Vec<String>,
    ordinary_verification: GuidanceSection,
    workflow_reuse: GuidanceSection,
    protected_regressions: Vec<ProtectedRegression>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GuidanceSection {
    heading: String,
    required: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProtectedRegression {
    gate_id: String,
    entry_point: String,
}

pub fn check(root: &Path, mode: BudgetMode) -> Result<String> {
    let policy = mode.policy(root)?;
    if mode == BudgetMode::ColdCompatibility {
        check_clean_measurement(&policy)?;
    }
    let (sizes, omitted) = measure_read_set(root, &policy, false)?;
    let baseline_bytes = policy.baseline_bytes;
    let maximum_bytes = policy.maximum_bytes;
    let total = sizes.values().sum::<u64>();
    if total > maximum_bytes {
        return Err(failure(format!(
            "ordinary default read set grew beyond the budget: {total} > {maximum_bytes}"
        )));
    }
    if total >= baseline_bytes {
        return Err(failure("the default read set did not shrink"));
    }

    let ordinary =
        read_normalized_text(&root.join("agents/skills/ordinary-work-item.md"))?.to_lowercase();
    for forbidden in &policy.ordinary_forbidden {
        if ordinary.contains(forbidden) {
            return Err(failure(format!(
                "ordinary guide contains conditional {forbidden} guidance"
            )));
        }
    }

    let before_verification_heading = &policy.ordinary_verification.heading;
    let before_verification_offset =
        ordinary.find(before_verification_heading).ok_or_else(|| {
            failure("ordinary guide must require an evidence-reuse decision before verification")
        })?;
    let before_verification = section_after(
        &ordinary[before_verification_offset + before_verification_heading.len()..],
        "\n## ",
        mode,
    );
    for required_rule in &policy.ordinary_verification.required {
        if !before_verification.contains(required_rule) {
            return Err(failure(format!(
                "ordinary guide omits required verification entry rule: {required_rule}"
            )));
        }
    }

    let workflow =
        read_normalized_text(&root.join("docs/reference/agent-workflow.md"))?.to_lowercase();
    let reuse_heading = &policy.workflow_reuse.heading;
    let reuse_offset = workflow
        .find(reuse_heading)
        .ok_or_else(|| failure("agent workflow must define the full reuse procedure"))?;
    let reuse_section = section_after(
        &workflow[reuse_offset + reuse_heading.len()..],
        "\n### ",
        mode,
    );
    for required_rule in &policy.workflow_reuse.required {
        if !reuse_section.contains(required_rule) {
            return Err(failure(format!(
                "verification reuse guidance omits required rule: {required_rule}"
            )));
        }
    }

    let manifest_path = root.join("tests/ci/repository_gate_manifest.json");
    let manifest_text = read_normalized_text(&manifest_path)?;
    let manifest: Value =
        serde_json::from_str(&manifest_text).map_err(|source| BudgetError::Json {
            action: "parse gate manifest",
            source,
        })?;
    let gates = manifest["gates"]
        .as_array()
        .ok_or_else(|| failure("gate manifest must contain a gates array"))?;
    for regression in &policy.protected_regressions {
        let gate_id = regression.gate_id.as_str();
        let expected_command = regression.entry_point.as_str();
        let mut matching = gates
            .iter()
            .filter(|gate| gate["id"].as_str() == Some(gate_id));
        let gate = match mode {
            BudgetMode::Runtime => matching.next(),
            BudgetMode::ColdCompatibility => matching.next_back(),
        };
        let command = gate.and_then(|gate| gate["command"].as_array());
        let protected = if gate_id == crate::gate_plan::DOCUMENTATION_ACCEPTANCE_ID
            && expected_command == "__documentation-acceptance"
        {
            command.is_some_and(|command| {
                command.iter().map(Value::as_str).eq(
                    crate::gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND
                        .into_iter()
                        .map(Some),
                )
            })
        } else if gate_id == "ci_workspace_coverage_regression"
            && expected_command
                == "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution"
        {
            command.is_some_and(|command| {
                command
                    .iter()
                    .map(Value::as_str)
                    .eq(WORKSPACE_COVERAGE_REGRESSION_COMMAND.into_iter().map(Some))
            })
        } else if gate_id == "ci_hosted_runtime_verification_regression"
            && expected_command
                == "synthetic_hosted_runner_syncs_and_archives_a_regular_passed_receipt"
        {
            command.is_some_and(|command| {
                command
                    .iter()
                    .map(Value::as_str)
                    .eq(HOSTED_RUNTIME_REGRESSION_COMMAND.into_iter().map(Some))
            })
        } else {
            command
                .and_then(|command| command.first())
                .and_then(Value::as_str)
                == Some(expected_command)
        };
        if !protected {
            return Err(failure(format!(
                "verification evidence reuse regression is not protected by {gate_id}"
            )));
        }
    }

    let index = read_normalized_text(&root.join("agents/skills/README.md"))?;
    for guide_id in &policy.guide_ids {
        let guide_path = root.join("agents/skills").join(format!("{guide_id}.md"));
        if !guide_path.is_file() {
            return Err(failure(format!(
                "missing task guide: {}",
                guide_path.display()
            )));
        }
        if !index.contains(guide_id) {
            return Err(failure(format!("guide is not discoverable: {guide_id}")));
        }
    }

    let reduction = baseline_bytes as i64 - total as i64;
    let percent =
        (reduction as f64 / baseline_bytes as f64 * 100.0 * 10.0).round_ties_even() / 10.0;
    let mut file_sizes = Map::new();
    for (path, size) in sizes {
        file_sizes.insert(path, json!(size));
    }
    legacy_json(
        &json!({
            "baselineBytes": baseline_bytes,
            "currentBytes": total,
            "reductionBytes": reduction,
            "reductionPercent": percent,
            "files": file_sizes,
            "omittedUntrackedGeneratedFiles": omitted,
        }),
        mode,
    )
}

fn measure_read_set(
    root: &Path,
    policy: &DocumentationBudgetPolicy,
    fixture: bool,
) -> Result<(BTreeMap<String, u64>, Vec<String>)> {
    let mut sizes = BTreeMap::new();
    let mut omitted = Vec::new();
    for relative in &policy.read_set {
        let path = Path::new(relative);
        let full_path = root.join(path);
        let metadata = match fs::symlink_metadata(&full_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if relative != &policy.optional_generated_file {
                    return Err(failure(format!(
                        "required read-set entry is missing: {relative}"
                    )));
                }
                let tracked = git_at(root, fixture)
                    .args(["ls-files", "--cached", "-z", "--", relative])
                    .output()
                    .map_err(|source| BudgetError::File {
                        action: "check Git index for",
                        path: path.to_path_buf(),
                        source,
                    })?;
                if !tracked.status.success() {
                    return Err(failure(format!(
                        "Git could not inspect index entry {relative}"
                    )));
                }
                if !tracked.stdout.is_empty() {
                    return Err(failure(format!(
                        "tracked generated interface is missing: {relative}"
                    )));
                }
                omitted.push(relative.to_string());
                continue;
            }
            Err(source) => {
                return Err(BudgetError::File {
                    action: "inspect",
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        if !metadata.file_type().is_file() {
            return Err(failure(format!(
                "read-set entry is not a regular file: {relative}"
            )));
        }
        sizes.insert(relative.to_string(), metadata.len());
    }
    Ok((sizes, omitted))
}

fn read_normalized_text(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).map_err(|source| BudgetError::File {
        action: "read",
        path: path.to_path_buf(),
        source,
    })?;
    Ok(crate::text_normalization::normalize_text_line_endings(
        &text,
    ))
}

fn section_after(text: &str, next_heading: &str, mode: BudgetMode) -> String {
    let section = match text.find(next_heading) {
        Some(end) => &text[..end],
        None => text,
    };
    section
        .split(|character| mode.whitespace(character))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn legacy_json(value: &Value, mode: BudgetMode) -> Result<String> {
    let compact = serde_json::to_string(value).map_err(|source| BudgetError::Json {
        action: "encode budget report",
        source,
    })?;
    let mut output = String::with_capacity(compact.len() + 32);
    let mut in_string = false;
    let mut escaped = false;
    for character in compact.chars() {
        if in_string && !character.is_ascii() && mode == BudgetMode::ColdCompatibility {
            use std::fmt::Write;
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(output, "\\u{unit:04x}").expect("write UTF-16 JSON escape");
            }
        } else {
            output.push(character);
        }
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
        } else if character == '"' {
            in_string = true;
        } else if character == ',' || character == ':' {
            output.push(' ');
        }
    }
    Ok(output)
}

fn git_at(root: &Path, fixture: bool) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root);
    if fixture {
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
                command.env_remove(name);
            }
        }
    }
    command
}

fn check_clean_measurement(policy: &DocumentationBudgetPolicy) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let git = |arguments: &[&str]| -> Result<()> {
        let output = git_at(root, true).args(arguments).output()?;
        if !output.status.success() {
            return Err(failure(format!(
                "documentation budget Git self-check failed: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            )));
        }
        Ok(())
    };
    git(&["init", "--quiet"])?;
    let interface = root.join(".ai/agent-interface.json");
    for relative in policy
        .read_set
        .iter()
        .filter(|path| *path != ".ai/agent-interface.json")
    {
        let relative = Path::new(relative);
        if !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(failure(
                "budget fixture read-set entries must be relative paths",
            ));
        }
        let path = root.join(relative);
        fs::create_dir_all(
            path.parent()
                .ok_or_else(|| failure("read-set entry has no parent"))?,
        )?;
        fs::write(path, b"fixture")?;
    }
    let (sizes, omitted) = measure_read_set(root, policy, true)?;
    if omitted != [".ai/agent-interface.json"] || sizes.values().sum::<u64>() != 28 {
        return Err(failure(
            "documentation budget clean read-set self-check failed",
        ));
    }
    fs::write(&interface, b"generated fixture")?;
    let (sizes, omitted) = measure_read_set(root, policy, true)?;
    if sizes.get(".ai/agent-interface.json") != Some(&17) || !omitted.is_empty() {
        return Err(failure(
            "documentation budget generated read-set self-check failed",
        ));
    }
    git(&["add", "-f", ".ai/agent-interface.json"])?;
    fs::remove_file(interface)?;
    let tracked = measure_read_set(root, policy, true)
        .err()
        .map(|error| error.to_string());
    if tracked.as_deref()
        != Some("tracked generated interface is missing: .ai/agent-interface.json")
    {
        return Err(failure(
            "documentation budget tracked-but-missing self-check failed",
        ));
    }
    git(&["rm", "--cached", "--quiet", ".ai/agent-interface.json"])?;
    fs::remove_file(root.join("AGENTS.md"))?;
    let required = measure_read_set(root, policy, true)
        .err()
        .map(|error| error.to_string());
    if required.as_deref() != Some("required read-set entry is missing: AGENTS.md") {
        return Err(failure(
            "documentation budget missing-guide self-check failed",
        ));
    }
    Ok(())
}
