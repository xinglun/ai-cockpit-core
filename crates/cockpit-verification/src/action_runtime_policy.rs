use std::{fs, path::Path};

const ACTIONS: [(&str, &str, &str); 7] = [
    (
        "actions/checkout",
        "3d3c42e5aac5ba805825da76410c181273ba90b1",
        "node24",
    ),
    (
        "actions/upload-artifact",
        "043fb46d1a93c77aae656e7c1c64a875d1fc6a0a",
        "node24",
    ),
    (
        "actions/download-artifact",
        "3e5f45b2cfb9172054b4087a40e8e0b5a5461e7c",
        "node24",
    ),
    (
        "actions/attest-build-provenance",
        "4d101475d8b20a2381f78447822ac1eab6504dd8",
        "node24",
    ),
    (
        "anchore/sbom-action",
        "e22c389904149dbc22b58101806040fa8d37a610",
        "node24",
    ),
    (
        "softprops/action-gh-release",
        "fe965f7af51af5f2602596916f38a38df2e33de0",
        "node24",
    ),
    (
        "dtolnay/rust-toolchain",
        "6c977a6ca4077a0ceb28ffbe03f59d46e9ac8772",
        "composite",
    ),
];
pub fn approved_action_reference(name: &str) -> Option<String> {
    ACTIONS
        .iter()
        .find(|(action, _, _)| *action == name)
        .map(|(action, sha, _)| format!("{action}@{sha}"))
}

pub(crate) fn has_approved_action_pin(reference: &str) -> bool {
    reference.split_once('@').is_some_and(|(name, revision)| {
        ACTIONS.iter().any(|(action, sha, runtime)| {
            name == *action && revision == *sha && !runtime.is_empty()
        })
    })
}

pub fn check_action_runtime_policy_regression(root: &Path) -> Result<(), String> {
    check_action_runtime_policy(root)?;
    println!(
        "action runtime policy passed: .github/workflows/ci.yml .github/workflows/release.yml"
    );

    let ci_path = ".github/workflows/ci.yml";
    let ci = read_normalized_text(&root.join(ci_path))?;
    let checkout = format!("actions/checkout@{}", ACTIONS[0].1);
    for (pin, expected) in [
        ("v7", "unpinned action"),
        (
            "11bd71901bbe5b1630ceea73d27597364c9af683",
            "stale actions/checkout",
        ),
    ] {
        let result = validate_action_runtime_policy(|workflow| {
            if workflow == ci_path {
                Ok(ci.replace(&checkout, &format!("actions/checkout@{pin}")))
            } else {
                read_action_workflow(root, workflow)
            }
        });
        match result {
            Err(error) if error.contains(expected) => {}
            Err(error) => return Err(format!("expected {expected}, got: {error}")),
            Ok(()) => {
                return Err(format!(
                    "action runtime policy accepted a fixture expecting {expected}"
                ));
            }
        }
    }
    println!("action runtime policy static checks passed");
    Ok(())
}

pub fn check_action_runtime_policy(root: &Path) -> Result<(), String> {
    validate_action_runtime_policy(|workflow| read_action_workflow(root, workflow))
}

fn read_action_workflow(root: &Path, workflow: &str) -> Result<String, String> {
    let path = root.join(workflow);
    if !path.is_file() {
        return Err(format!("workflow is missing: {workflow}"));
    }
    read_normalized_text(&path)
}

fn validate_action_runtime_policy(
    mut read_workflow: impl FnMut(&str) -> Result<String, String>,
) -> Result<(), String> {
    let workflows = [".github/workflows/ci.yml", ".github/workflows/release.yml"];
    let mut inputs = Vec::new();
    for workflow in workflows {
        let content = read_workflow(workflow)?;
        use crate::workflow_structure::RepositoryGateDispatch;
        let dispatch = if workflow == ".github/workflows/ci.yml" {
            RepositoryGateDispatch::Ci
        } else {
            RepositoryGateDispatch::Release
        };
        if let Err(error) = dispatch.check_workflow(&content) {
            return Err(format!(
                "workflow is missing a registered repository gate runner: {workflow}: {error}"
            ));
        }
        if content.contains("run_repository_gates.py") {
            return Err(format!(
                "workflow references a retired Python gate runner: {workflow}"
            ));
        }
        inputs.push((workflow, content));
    }
    let mut seen = [false; ACTIONS.len()];
    for (workflow, content) in inputs {
        for reference in action_references(&content) {
            let (action, sha) = reference
                .split_once('@')
                .ok_or_else(|| format!("{workflow} has an unpinned action: {reference}"))?;
            if sha.len() != 40
                || !sha
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(format!("{workflow} has an unpinned action: {reference}"));
            }
            let Some((index, (_, expected_sha, runtime))) = ACTIONS
                .iter()
                .enumerate()
                .find(|(_, (known_action, _, _))| *known_action == action)
            else {
                return Err(format!(
                    "{workflow} has an action without an approved runtime baseline: {action}"
                ));
            };
            if sha != *expected_sha {
                return Err(format!(
                    "{workflow} has stale {action} ref: {sha} (expected {expected_sha})"
                ));
            }
            if runtime.is_empty() {
                return Err(format!("runtime baseline is missing for {action}"));
            }
            seen[index] = true;
        }
    }
    for (index, (action, _, _)) in ACTIONS.iter().enumerate() {
        if !seen[index] {
            return Err(format!(
                "required action is absent from supplied workflows: {action}"
            ));
        }
    }
    let ci = read_workflow(".github/workflows/ci.yml")?;
    let release = read_workflow(".github/workflows/release.yml")?;
    validate_sbom_gate(&ci, &release)
}

fn job_block<'a>(workflow: &'a str, job: &str) -> Option<&'a str> {
    let heading = format!("\n  {job}:\n");
    let block = workflow.split_once(&heading)?.1;
    let end = block
        .match_indices("\n  ")
        .find_map(|(pos, _)| {
            let next = block.as_bytes().get(pos + 3)?;
            (!next.is_ascii_whitespace() && *next != b'#').then_some(pos)
        })
        .unwrap_or(block.len());
    Some(&block[..end])
}

fn validate_sbom_gate(ci: &str, release: &str) -> Result<(), String> {
    let require = |content: &str, exact: &str| {
        (content.lines().filter(|line| line.trim() == exact).count() == 1)
            .then_some(())
            .ok_or_else(|| format!("Linux SBOM gate requires exactly one {exact}"))
    };
    let gate = job_block(ci, "sbom_smoke").ok_or("Linux SBOM gate is missing")?;
    let build = job_block(release, "build").ok_or("release SBOM build job is missing")?;
    let (name, pin, _) = ACTIONS
        .iter()
        .find(|(name, _, _)| *name == "anchore/sbom-action")
        .ok_or("approved SBOM generator is missing")?;
    for shared in [
        format!("uses: {name}@{pin}").as_str(),
        "path: .",
        "format: spdx-json",
        "upload-artifact: false",
        "upload-release-assets: false",
    ] {
        require(gate, shared)?;
        require(build, shared)?;
    }
    for invariant in [
        "needs: [route, platform-impact]",
        r#"if: "!cancelled() && github.event_name == 'pull_request' && needs.route.result == 'success' && (needs.platform-impact.result != 'success' || needs.platform-impact.outputs.linux_sbom_smoke != 'false')""#,
        &format!(
            "runs-on: {}",
            crate::workflow_structure::workflow_profile::PROFILE
                .platform("x86_64-unknown-linux-gnu")
                .runner_image
        ),
        "contents: read",
        "persist-credentials: false",
        "output-file: dist/sbom-spdx-x86_64-unknown-linux-gnu.json",
        "path: dist/ai-cockpit-v*-x86_64-unknown-linux-gnu.spdx.json",
        "if-no-files-found: error",
    ] {
        require(gate, invariant)?;
    }
    let mut remaining = gate;
    for step in [
        "cargo build --locked --release --package cockpit-cli --bin ai-cockpit --bin cockpit-release --target x86_64-unknown-linux-gnu",
        "release/cockpit-release package-build-artifacts --target x86_64-unknown-linux-gnu",
        "Generate SPDX SBOM",
        "release/cockpit-release bind-build-sbom --target x86_64-unknown-linux-gnu",
        "Retain the verified Linux SBOM",
    ] {
        remaining = remaining
            .split_once(step)
            .ok_or_else(|| format!("Linux SBOM gate is missing or reorders {step}"))?
            .1;
    }
    if gate.contains("continue-on-error") || gate.contains("contents: write") {
        return Err("Linux SBOM gate must block on failure and cannot publish".into());
    }
    Ok(())
}

fn action_references(content: &str) -> Vec<String> {
    let mut references = Vec::new();
    for line in content.lines() {
        let bytes = line.as_bytes();
        let mut offset = 0;
        while offset < bytes.len() {
            let Some(relative) = bytes[offset..]
                .windows(b"uses:".len())
                .position(|window| window == b"uses:")
            else {
                break;
            };
            let marker = offset + relative + b"uses:".len();
            let mut cursor = marker;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let action_start = cursor;
            while cursor < bytes.len()
                && bytes[cursor] != b'@'
                && !bytes[cursor].is_ascii_whitespace()
            {
                cursor += 1;
            }
            if cursor == action_start || cursor >= bytes.len() || bytes[cursor] != b'@' {
                offset = marker;
                continue;
            }
            let action_end = cursor;
            cursor += 1;
            let sha_start = cursor;
            while cursor < bytes.len() && !bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor > sha_start {
                let action = String::from_utf8_lossy(&bytes[action_start..action_end]);
                let sha = String::from_utf8_lossy(&bytes[sha_start..cursor]);
                references.push(format!("{action}@{sha}"));
            }
            offset = cursor.max(marker);
        }
    }
    references
}

fn read_normalized_text(path: &Path) -> Result<String, String> {
    let text =
        fs::read_to_string(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    Ok(crate::text_normalization::normalize_text_line_endings(
        &text,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_ci_contains_a_release_equivalent_linux_sbom_gate() {
        let ci = include_str!("../../../.github/workflows/ci.yml").replace("\r\n", "\n");
        let release = include_str!("../../../.github/workflows/release.yml").replace("\r\n", "\n");
        assert_eq!(validate_sbom_gate(&ci, &release), Ok(()));
        assert!(
            validate_sbom_gate(&ci.replacen("  sbom_smoke:", "  retired:", 1), &release).is_err()
        );
        for (original, drift) in [
            ("bind-build-sbom --target", "echo"),
            (
                "outputs.linux_sbom_smoke != 'false'",
                "outputs.linux_sbom_smoke != 'true'",
            ),
            (
                "upload-release-assets: false",
                "upload-release-assets: true",
            ),
            ("if-no-files-found: error", "if-no-files-found: warn"),
        ] {
            let (before, gate) = ci.split_once("\n  sbom_smoke:\n").unwrap();
            let changed = format!(
                "{before}\n  sbom_smoke:\n{}",
                gate.replacen(original, drift, 1)
            );
            assert!(validate_sbom_gate(&changed, &release).is_err(), "{drift}");
        }
        let changed = release.replacen("format: spdx-json", "format: cyclonedx-json", 1);
        assert!(validate_sbom_gate(&ci, &changed).is_err());
    }
}
