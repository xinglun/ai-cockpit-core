use cockpit_verification::workflow_structure::workflow_profile::{PROFILE_PATH, WorkflowProfile};
use std::path::Path;

const WORKFLOWS: &[&str] = &[
    ".github/workflows/ci.yml",
    ".github/workflows/release.yml",
    ".github/workflows/verification-native-components.yml",
    ".github/workflows/verification-release-components.yml",
    ".github/workflows/workflow-observation.yml",
];
const GIT_OWNER: &str =
    "crates/cockpit-verification/src/workflow_structure/test_git_environment.rs";
const ACTION_OWNER: &str = "crates/cockpit-verification/src/action_runtime_policy.rs";

fn action_references(source: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    let file = syn::parse_file(source).map_err(|e| e.to_string())?;
    let mut items = file.items.iter().filter_map(|item| match item {
        syn::Item::Const(item) if item.ident == "ACTIONS" => Some(item),
        _ => None,
    });
    let item = items.next().ok_or("missing registered Action pin source")?;
    if items.next().is_some() {
        return Err("duplicate registered Action pin source".into());
    }
    let syn::Expr::Array(array) = item.expr.as_ref() else {
        return Err("invalid Action pin source".into());
    };
    let mut pins = std::collections::BTreeMap::new();
    for row in &array.elems {
        let syn::Expr::Tuple(tuple) = row else {
            return Err("invalid Action pin record".into());
        };
        let fields = tuple
            .elems
            .iter()
            .map(|expr| match expr {
                syn::Expr::Lit(lit) => match &lit.lit {
                    syn::Lit::Str(value) => Ok(value.value()),
                    _ => Err("expected Action pin string"),
                },
                _ => Err("expected Action pin literal"),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let [action, sha, runtime] = fields.as_slice() else {
            return Err("invalid Action pin fields".into());
        };
        if runtime.is_empty()
            || sha.len() != 40
            || !sha
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || pins
                .insert(action.clone(), format!("{action}@{sha}"))
                .is_some()
        {
            return Err(format!("invalid or duplicate Action pin: {action}"));
        }
    }
    if pins.is_empty() {
        return Err("empty Action pin source".into());
    }
    Ok(pins)
}

struct GitEnvironment {
    system_disabled: String,
    unix_global: String,
    windows_global: String,
}

fn git_environment(source: &str) -> Result<GitEnvironment, String> {
    let file = syn::parse_file(source).map_err(|error| error.to_string())?;
    let field = |name: &str| {
        let mut values = file.items.iter().filter_map(|item| match item {
            syn::Item::Const(item) if item.ident == name => match item.expr.as_ref() {
                syn::Expr::Lit(lit) => match &lit.lit {
                    syn::Lit::Str(value) => Some(value.value()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        });
        let value = values
            .next()
            .ok_or_else(|| format!("missing Git environment configuration {name}"))?;
        if values.next().is_some() {
            return Err(format!("duplicate Git environment configuration {name}"));
        }
        Ok(value)
    };
    Ok(GitEnvironment {
        system_disabled: field("GIT_SYSTEM_DISABLED")?,
        unix_global: field("GIT_GLOBAL_UNIX")?,
        windows_global: field("GIT_GLOBAL_WINDOWS")?,
    })
}

fn rust_channel(source: &str) -> Result<&str, String> {
    let mut channels = source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("channel = \"")?.strip_suffix('"'));
    let channel = channels.next().ok_or("missing Rust toolchain channel")?;
    if channel.is_empty() || channels.next().is_some() {
        return Err("invalid or duplicated Rust toolchain channel".into());
    }
    Ok(channel)
}

fn project_runner(value: &str, profile: &WorkflowProfile) -> String {
    let mut output = String::new();
    let mut offset = 0;
    while offset < value.len() {
        let rest = &value[offset..];
        let ch = rest
            .chars()
            .next()
            .expect("remaining runner projection text");
        if ch.is_ascii_alphanumeric() {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.')))
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let target = if word.starts_with("macos-")
                && (word.ends_with("-intel") || word.ends_with("-x64"))
            {
                Some("x86_64-apple-darwin")
            } else if word.starts_with("macos-") {
                Some("aarch64-apple-darwin")
            } else if word.starts_with("ubuntu-") && word.ends_with("-arm") {
                Some("aarch64-unknown-linux-gnu")
            } else if word.starts_with("ubuntu-") {
                Some("x86_64-unknown-linux-gnu")
            } else if word.starts_with("windows-") {
                Some("x86_64-pc-windows-msvc")
            } else {
                None
            };
            output.push_str(
                target
                    .map(|target| profile.platform(target).runner_image.as_str())
                    .unwrap_or(word),
            );
            offset += end;
        } else {
            output.push(ch);
            offset += ch.len_utf8();
        }
    }
    output
}

fn project(
    source: &str,
    relative: &str,
    profile: &WorkflowProfile,
    rust: &str,
    actions: &std::collections::BTreeMap<String, String>,
    git: &GitEnvironment,
) -> Result<String, String> {
    let source = source.replace("\r\n", "\n");
    let mut output = String::with_capacity(source.len());
    let mut job = "";
    let mut current_target = None;
    let mut step = "";
    let diagnostic = relative == ".github/workflows/verification-native-components.yml";
    let mut times = std::collections::BTreeMap::from(
        cockpit_verification::workflow_structure::linux_diagnostic_timeouts(profile),
    );
    for line in source.lines() {
        let trim = line.trim_start();
        let indent = &line[..line.len() - trim.len()];
        if indent == "  " && trim.ends_with(':') {
            job = trim.trim_end_matches(':');
            current_target = None;
        }
        if indent == "      " && trim.starts_with("- ") {
            step = trim.strip_prefix("- name: ").unwrap_or("");
        }
        if diagnostic
            && job == "run-component"
            && trim.starts_with("timeout-minutes:")
            && matches!(indent.len(), 4 | 8)
        {
            let key = if indent.len() == 4 { "" } else { step };
            if let Some(value) = times.remove(key) {
                output.push_str(&format!("{indent}timeout-minutes: {value}\n"));
                continue;
            }
        }
        let projected = if let Some(reference) = trim
            .strip_prefix("uses: ")
            .or_else(|| trim.strip_prefix("- uses: "))
        {
            if reference.starts_with("./") {
                line.to_owned()
            } else {
                let (action, _) = reference
                    .split_once('@')
                    .ok_or_else(|| format!("{relative}: unpinned action {reference}"))?;
                let expected = actions
                    .get(action)
                    .ok_or_else(|| format!("{relative}: unregistered action {action}"))?;
                format!(
                    "{indent}{}{expected}",
                    if trim.starts_with('-') {
                        "- uses: "
                    } else {
                        "uses: "
                    }
                )
            }
        } else if trim.starts_with("toolchain: ") {
            format!("{indent}toolchain: {rust}")
        } else if let Some(value) = trim.strip_prefix("GIT_CONFIG_NOSYSTEM: ") {
            let quote = value.chars().next().filter(|ch| matches!(ch, '\'' | '"'));
            let value = quote.map_or_else(
                || git.system_disabled.clone(),
                |ch| format!("{ch}{}{ch}", git.system_disabled),
            );
            format!("{indent}GIT_CONFIG_NOSYSTEM: {value}")
        } else if let Some(value) = trim.strip_prefix("GIT_CONFIG_GLOBAL: ") {
            if value.starts_with("${{") {
                format!(
                    "{indent}GIT_CONFIG_GLOBAL: ${{{{ runner.os == 'Windows' && '{}' || '{}' }}}}",
                    git.windows_global, git.unix_global
                )
            } else if value == "NUL" || value == "/dev/null" {
                format!(
                    "{indent}GIT_CONFIG_GLOBAL: {}",
                    if value == "NUL" {
                        &git.windows_global
                    } else {
                        &git.unix_global
                    }
                )
            } else {
                line.to_owned()
            }
        } else if trim.starts_with("runs-on: ") || trim.starts_with("- os: ") {
            project_runner(line, profile)
        } else if let Some(target) = trim
            .strip_prefix("target: ")
            .filter(|target| profile.current.iter().any(|entry| entry.target == *target))
        {
            current_target = Some(target);
            line.to_owned()
        } else if relative.ends_with("/ci.yml") && trim.starts_with("WORKSPACE_TEST_WORKERS: ") {
            format!(
                "{indent}WORKSPACE_TEST_WORKERS: ${{{{ !github.event.repository.private && steps.quality_route.outputs.lane == 'ordinary' && '{}' || '{}' }}}}",
                profile.budgets.ordinary_public_workers, profile.budgets.ordinary_default_workers
            )
        } else if relative.ends_with("/release.yml") {
            let entry = current_target.map(|target| profile.platform(target));
            match (trim.split_once(": ").map(|(key, _)| key), entry, job) {
                (Some("archive"), Some(entry), "build") => {
                    format!("{indent}archive: {}", entry.extension)
                }
                (
                    Some("helper_artifact"),
                    Some(entry),
                    "build" | "smoke_homebrew" | "smoke_linux",
                ) => format!("{indent}helper_artifact: {}", entry.helper_artifact),
                (Some("helper_binary"), Some(entry), "build") => {
                    format!("{indent}helper_binary: {}", entry.helper_binary)
                }
                (Some("timeout-minutes"), _, "build") if indent == "    " => format!(
                    "{indent}timeout-minutes: {}",
                    profile.build_timeout_expression()
                ),
                (Some("timeout-minutes"), _, "native_release_quality") if indent == "    " => {
                    format!(
                        "{indent}timeout-minutes: {}",
                        profile.native_timeout_expression(false)
                    )
                }
                (Some("timeout-minutes"), _, "native_release_quality")
                    if trim.contains("matrix.os") || trim.contains("matrix.target") =>
                {
                    format!(
                        "{indent}timeout-minutes: {}",
                        profile.native_timeout_expression(true)
                    )
                }
                (Some("timeout-minutes"), _, "smoke_homebrew") if indent == "    " => format!(
                    "{indent}timeout-minutes: {}",
                    profile.budgets.homebrew_smoke_minutes
                ),
                (Some("WORKSPACE_TEST_WORKERS"), _, "native_release_quality") => format!(
                    "{indent}WORKSPACE_TEST_WORKERS: '{}'",
                    profile.budgets.release_workspace_workers
                ),
                (Some("name"), _, _)
                    if indent == "          "
                        && (step
                            == "Upload the same-run native Release plan, route and Contract proof"
                            || step == "Download the exact independent Release plan and route"
                            || (job == "native_release_quality"
                                && trim.starts_with("name: release-native-preflight-"))) =>
                {
                    format!("{indent}name: {}", profile.evidence_names.native_preflight)
                }
                (Some("name"), _, "native_release_quality")
                    if step == "Retain exact native gate and Workspace evidence"
                        && indent == "          " =>
                {
                    format!("{indent}name: {}", profile.evidence_names.native_result)
                }
                (Some("name"), _, "native_release_quality")
                    if step == "Retain native release failure diagnostics"
                        && indent == "          " =>
                {
                    format!(
                        "{indent}name: {}",
                        profile.evidence_names.native_diagnostics
                    )
                }
                (Some("name"), _, _)
                    if indent == "          "
                        && step.starts_with("Download exact native release evidence ") =>
                {
                    let target = step.trim_start_matches("Download exact native release evidence ");
                    if !profile.current.iter().any(|entry| entry.target == target) {
                        return Err(format!("unknown native evidence target: {target}"));
                    }
                    format!(
                        "{indent}name: {}",
                        profile
                            .evidence_names
                            .native_result
                            .replace("${{ matrix.target }}", target)
                    )
                }
                _ => line.to_owned(),
            }
        } else {
            line.to_owned()
        };
        output.push_str(&projected);
        output.push('\n');
    }
    if diagnostic && !times.is_empty() {
        return Err(format!(
            "missing Linux timeout projections: {:?}",
            times.keys()
        ));
    }
    Ok(output)
}

pub(super) fn apply(root: &Path, write: bool) -> Result<(), String> {
    let profile = WorkflowProfile::from_source(&super::read(root, PROFILE_PATH)?)?;
    let toolchain = super::read(root, "rust-toolchain.toml")?;
    let rust = rust_channel(&toolchain)?;
    let actions = action_references(&super::read(root, ACTION_OWNER)?)?;
    let git = git_environment(&super::read(root, GIT_OWNER)?)?;
    for relative in WORKFLOWS {
        let original = super::read(root, relative)?;
        let expected = project(&original, relative, &profile, rust, &actions, &git)?;
        if original.replace("\r\n", "\n") != expected {
            if !write {
                return Err(format!(
                    "{relative}: common configuration projection is stale"
                ));
            }
            std::fs::write(root.join(relative), expected)
                .map_err(|e| format!("{relative}: {e}"))?;
        }
    }
    Ok(())
}

pub(super) fn synchronize(root: &Path) -> Result<(), String> {
    use cockpit_verification::workflow_structure::{
        EXECUTION_INVENTORY_PATH, validate_workflow_execution_inventory, workflow_execution_digests,
    };
    const OWNERS: &[&str] = &[PROFILE_PATH, "rust-toolchain.toml"];
    super::configuration_ssot::validate_except(root, OWNERS)?;
    let manifest = cockpit_verification::gate_plan::load_manifest(
        super::read(root, "tests/ci/repository_gate_manifest.json")?.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    validate_workflow_execution_inventory(root, &manifest)?;
    apply(root, true)?;
    let mut digests = workflow_execution_digests(root)?;
    let original = super::read(root, EXECUTION_INVENTORY_PATH)?;
    let mut lines = Vec::new();
    for line in original.lines() {
        if !line.trim_start().starts_with('{') {
            lines.push(line.to_owned());
            continue;
        }
        let row: serde_json::Value = serde_json::from_str(line.trim().trim_end_matches(','))
            .map_err(|error| error.to_string())?;
        let entry = row["entry"]
            .as_str()
            .ok_or("invalid execution inventory entry")?;
        let old = row["digest"]
            .as_str()
            .ok_or("missing execution context digest")?;
        let new = digests
            .remove(entry)
            .ok_or("projection removed or duplicated execution entry")?;
        if old != new
            && !WORKFLOWS
                .iter()
                .any(|workflow| entry.starts_with(&format!("{workflow}:")))
        {
            return Err(format!("unapproved execution context changed: {entry}"));
        }
        lines.push(line.replacen(old, &new, 1));
    }
    if !digests.is_empty() {
        return Err("projection added an unreviewed execution entry".into());
    }
    std::fs::write(
        root.join(EXECUTION_INVENTORY_PATH),
        format!("{}\n", lines.join("\n")),
    )
    .map_err(|error| error.to_string())?;
    validate_workflow_execution_inventory(root, &manifest)?;
    let mut projected = WORKFLOWS.to_vec();
    projected.extend_from_slice(OWNERS);
    projected.push(EXECUTION_INVENTORY_PATH);
    super::configuration_ssot::refresh_projections(root, &projected)?;
    apply(root, false)
}
