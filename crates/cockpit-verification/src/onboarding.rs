use crate::documentation_reader::{ReaderMode, verification_gate_issue};
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const SUCCESS: &str = "getting-started semantic checks passed: 13 tri-language routes; no historical source coverage claim";

#[derive(Clone, Copy)]
pub enum Mode {
    Strict,
    ColdCompatibility,
}

impl Mode {
    fn has_frontmatter_key(self, text: &str, key: &str) -> bool {
        match self {
            Self::Strict => text.lines().any(|line| line.starts_with(key)),
            Self::ColdCompatibility => text
                .split([
                    '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
                ])
                .any(|line| line.starts_with(key)),
        }
    }
}

#[derive(Debug, Error)]
pub enum CheckError {
    #[error("{0}")]
    Findings(String),
    #[error("read {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Walk(#[from] io::Error),
}

impl CheckError {
    pub fn cold_diagnostic(&self) -> String {
        match self {
            Self::Read { path, source } if source.kind() == io::ErrorKind::InvalidData => {
                format!("UnicodeDecodeError: {}: {source}", path.display())
            }
            _ => match self.source() {
                Some(source) => format!("{self}: {source}"),
                None => self.to_string(),
            },
        }
    }
}

fn read_normalized_text(path: &Path) -> Result<String, CheckError> {
    let text = fs::read_to_string(path).map_err(|source| CheckError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(crate::text_normalization::normalize_text_line_endings(
        &text,
    ))
}

pub fn check(root: &Path, mode: Mode) -> Result<(), CheckError> {
    const SUFFIXES: [&str; 3] = [".md", ".zh-CN.md", ".ja.md"];
    let mut failures = Vec::new();
    let relative_docs = Path::new("docs/getting-started");
    let docs = root.join(relative_docs);
    for stem in [
        "README",
        "30-second-start",
        "installation",
        "installation-security",
        "calibration",
        "first-calibration",
        "first-work-item",
        "adopter-configuration",
        "standard-adoption-guide",
        "security-release-verification",
        "examples/android",
        "examples/ios",
        "examples/java",
    ] {
        for suffix in SUFFIXES {
            let name = format!("{stem}{suffix}");
            let relative = relative_docs.join(&name);
            let path = docs.join(name);
            if !path.is_file() {
                failures.push(format!("{}: missing onboarding page", relative.display()));
                continue;
            }
            let text = read_normalized_text(&path)?;
            let Some(frontmatter) = text.strip_prefix("---\n") else {
                failures.push(format!("{}: missing frontmatter", relative.display()));
                continue;
            };
            let frontmatter = frontmatter
                .split_once("---\n")
                .map_or(frontmatter, |(head, _)| head);
            for key in [
                "author:",
                "title:",
                "description:",
                "audience:",
                "status:",
                "authority:",
                "capabilityClaims:",
            ] {
                if !mode.has_frontmatter_key(frontmatter, key) {
                    failures.push(format!("{}: missing {key}", relative.display()));
                }
            }
            let reader_mode = match mode {
                Mode::Strict => ReaderMode::Runtime,
                Mode::ColdCompatibility => ReaderMode::ColdCompatibility,
            };
            if let Some(issue) = verification_gate_issue(frontmatter, reader_mode) {
                failures.push(format!("{}: {issue}", relative.display()));
            }
        }
    }

    let mut public_text = String::new();
    if docs.is_dir() {
        append_onboarding_markdown(&docs, &mut public_text)?;
    }
    for marker in ["make ai-", "./install.sh", "Makefile.ai", ".ai/guards/"] {
        if public_text.contains(marker) {
            failures.push(format!(
                "getting-started route contains reference-only marker: {marker}"
            ));
        }
    }

    for suffix in SUFFIXES {
        let name = format!("first-work-item{suffix}");
        let path = docs.join(&name);
        if !path.is_file() {
            continue;
        }
        let relative = relative_docs.join(name);
        let text = read_normalized_text(&path)?;
        let closure_name = format!("work-item-lifecycle-closure{suffix}");
        let closure_relative = Path::new("docs/reference").join(&closure_name);
        let closure_path = root.join(&closure_relative);
        let (ordinary, resource, language) = match suffix {
            ".ja.md" => ("通常のローカル手順", "外部リソースに紐づく手順", "ja"),
            ".zh-CN.md" => ("普通本地流程", "外部资源绑定流程", "zh-CN"),
            _ => ("ordinary-local-route", "resource-bound-route", "en"),
        };
        check_first_item_route(
            &mut failures,
            &relative,
            &text,
            &closure_name,
            ordinary,
            resource,
            language,
        );
        if closure_path.is_file() {
            check_closure_commands(
                &mut failures,
                &closure_relative,
                &read_normalized_text(&closure_path)?,
            );
        } else {
            failures.push(format!(
                "{}: missing lifecycle command authority",
                closure_relative.display()
            ));
        }
    }
    if !failures.is_empty() {
        return Err(CheckError::Findings(failures.join("\n")));
    }
    Ok(())
}

fn shell_examples(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut candidate = String::new();
    let mut bash = false;
    for line in text.lines().map(str::trim) {
        if line == "```bash" {
            bash = true;
        } else if line == "```" && bash {
            bash = false;
            candidate.clear();
        } else if bash && !line.starts_with('#') {
            if let Some(fragment) = line.strip_suffix('\\') {
                candidate.push_str(fragment.trim_end());
                candidate.push(' ');
            } else if !line.is_empty() {
                candidate.push_str(line);
                result.push(std::mem::take(&mut candidate));
            }
        }
    }
    result
}

fn check_first_item_route(
    failures: &mut Vec<String>,
    path: &Path,
    text: &str,
    closure_name: &str,
    ordinary: &str,
    resource: &str,
    language: &str,
) {
    let commands = shell_examples(text);
    check_onboarding_command_order(
        failures,
        path,
        &commands.join("\n"),
        "first-item lifecycle",
        &[
            "ai-cockpit start --prepare --repo",
            "ai-cockpit work-item status --repo",
            "ai-cockpit preflight --repo",
            "ai-cockpit verify --repo",
            "ai-cockpit finish --repo",
            "ai-cockpit work-item outcome --repo",
        ],
    );
    const VERIFY: &str = r#"ai-cockpit verify --repo "$repo" --work-item "$id""#;
    let matching_verify: Vec<_> = commands
        .iter()
        .filter(|command| command.starts_with("ai-cockpit verify "))
        .map(String::as_str)
        .collect();
    if matching_verify != [VERIFY] {
        failures.push(format!(
            "{}: run only the current Contract declarations via {VERIFY}; do not override the project check",
            path.display()
        ));
    }
    let mut starts = commands
        .iter()
        .filter(|command| command.starts_with("ai-cockpit start "));
    if !starts.next().is_some_and(|command| {
        command.contains(r#"--repo "$repo" --id "$id""#)
            && command.contains("--deliverable repository_work")
            && command.contains(r#"--verification "$project_check""#)
            && command.contains(r#"--authority "$authority""#)
    }) || starts.next().is_some()
    {
        failures.push(format!(
            "{}: start once with the same Work Item ID, its delivery type --deliverable repository_work, actual authority, and explicit owner-approved --verification",
            path.display()
        ));
    }
    for marker in [
        r#"<a id="continue-the-same-work-item"></a>"#,
        r#"ai-cockpit work-item new --repo "$repo" --id "$id""#,
        "Outcome: 🟢",
        "work-item amend --request",
    ] {
        if !text.contains(marker) {
            failures.push(format!(
                "{}: missing first-item handoff marker {marker}",
                path.display()
            ));
        }
    }
    let expected_outcome =
        format!(r#"ai-cockpit work-item outcome --repo "$repo" --id "$id" --language {language}"#);
    if !commands.contains(&expected_outcome) {
        failures.push(format!(
            "{}: render the current Outcome in {language}",
            path.display()
        ));
    }
    for target in [ordinary, resource, "record-authorized-close"] {
        let link = format!("](../reference/{closure_name}#{target})");
        if !text.contains(&link) {
            failures.push(format!(
                "{}: link directly to lifecycle authority {link}",
                path.display()
            ));
        }
    }
    if text.contains("--human-decision approved")
        || commands.iter().any(|command| {
            command.starts_with("ai-cockpit close ")
                || command.starts_with("ai-cockpit work-item finalize")
                || command.contains("--human-decision")
                || command.contains("--authority-source")
        })
    {
        failures.push(format!(
            "{}: first-item trial must link to lifecycle authority, not execute provider finalization or record approval",
            path.display()
        ));
    }
}

fn check_closure_commands(failures: &mut Vec<String>, path: &Path, text: &str) {
    let commands = shell_examples(text);
    check_onboarding_command_order(
        failures,
        path,
        &commands.join("\n"),
        "resource lifecycle",
        &[
            "ai-cockpit work-item finalize --repo",
            "ai-cockpit work-item finalize-verify --repo",
            "ai-cockpit close --repo",
        ],
    );
    for marker in [
        r#"--human-decision "$actual_decision""#,
        r#"--actor "$actual_human_actor""#,
        "--authority-source",
        "--reason",
        "--evidence-ref",
        "--policy-ref",
        "--decided-at",
        "--resume-condition",
    ] {
        if !commands
            .iter()
            .find(|command| command.starts_with("ai-cockpit close "))
            .is_some_and(|command| command.contains(marker))
        {
            failures.push(format!(
                "{}: missing actual-human Close flag {marker}",
                path.display()
            ));
        }
    }
    if !text.contains(r#"<a id="record-authorized-close"></a>"#) {
        failures.push(format!(
            "{}: missing authoritative Close link target",
            path.display()
        ));
    }
}

fn append_onboarding_markdown(directory: &Path, output: &mut String) -> Result<(), CheckError> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_name().to_string_lossy().ends_with(".md") {
            output.push_str(&read_normalized_text(&path)?);
            output.push('\n');
        }
        if entry.file_type()?.is_dir() {
            append_onboarding_markdown(&path, output)?;
        }
    }
    Ok(())
}

fn check_onboarding_command_order(
    failures: &mut Vec<String>,
    path: &Path,
    text: &str,
    label: &str,
    commands: &[&str],
) {
    let offsets: Vec<_> = commands.iter().map(|command| text.find(command)).collect();
    let missing: Vec<_> = commands
        .iter()
        .zip(&offsets)
        .filter_map(|(command, offset)| offset.is_none().then_some(*command))
        .collect();
    if !missing.is_empty() {
        failures.push(format!(
            "{}: {label} omits {}",
            path.display(),
            missing.join(", ")
        ));
    } else if !offsets.is_sorted() {
        failures.push(format!(
            "{}: {label} commands are out of order",
            path.display()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST_ITEM: &str = r#"<a id="continue-the-same-work-item"></a>
ai-cockpit work-item new --repo "$repo" --id "$id"
Outcome: 🟢
work-item amend --request
[local](../reference/work-item-lifecycle-closure.md#ordinary-local-route)
[resource](../reference/work-item-lifecycle-closure.md#resource-bound-route)
[record](../reference/work-item-lifecycle-closure.md#record-authorized-close)
```bash
ai-cockpit start --prepare --repo "$repo" --id "$id" --deliverable repository_work --verification "$project_check" --authority "$authority"
ai-cockpit work-item status --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --work-item "$id"
ai-cockpit verify --repo "$repo" --work-item "$id"
ai-cockpit finish --repo "$repo" --work-item "$id"
ai-cockpit work-item outcome --repo "$repo" --id "$id" --language en
```
"#;
    const CLOSURE: &str = r#"<a id="record-authorized-close"></a>
```bash
ai-cockpit work-item finalize --repo "$repo"
ai-cockpit work-item finalize-verify --repo "$repo"
ai-cockpit close --repo "$repo" --human-decision "$actual_decision" --actor "$actual_human_actor" --authority-source "$source" --reason "$reason" --evidence-ref "$evidence" --policy-ref "$policy" --decided-at "$time" --resume-condition "$condition"
```
"#;

    fn first_item_findings(text: &str) -> Vec<String> {
        let mut failures = Vec::new();
        check_first_item_route(
            &mut failures,
            Path::new("docs/getting-started/first-work-item.md"),
            text,
            "work-item-lifecycle-closure.md",
            "ordinary-local-route",
            "resource-bound-route",
            "en",
        );
        failures
    }

    #[test]
    fn repository_onboarding_checks_all_three_authoritative_routes() {
        const PUBLISHED_ITEM: &str =
            include_str!("../../../docs/getting-started/first-work-item.md");
        const PUBLISHED_CLOSURE: &str =
            include_str!("../../../docs/reference/work-item-lifecycle-closure.md");

        assert!(first_item_findings(PUBLISHED_ITEM).is_empty());
        let mut failures = Vec::new();
        check_closure_commands(
            &mut failures,
            Path::new("docs/reference/work-item-lifecycle-closure.md"),
            PUBLISHED_CLOSURE,
        );
        assert!(failures.is_empty(), "{failures:?}");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        check(&root, Mode::Strict).unwrap();
    }

    #[test]
    fn first_item_requires_declaring_and_running_the_exact_project_check() {
        assert!(first_item_findings(FIRST_ITEM).is_empty());
        let omitted = FIRST_ITEM.replace(r#"--verification "$project_check""#, "");
        assert_ne!(omitted, FIRST_ITEM);
        assert!(
            first_item_findings(&omitted)
                .iter()
                .any(|line| line.contains("explicit owner-approved --verification"))
        );
        let overridden = FIRST_ITEM.replace(
            r#"ai-cockpit verify --repo "$repo" --work-item "$id""#,
            r#"ai-cockpit verify --repo "$repo" --work-item "$id" --command cargo --args test"#,
        );
        assert_ne!(overridden, FIRST_ITEM);
        assert!(
            first_item_findings(&overridden)
                .iter()
                .any(|line| line.contains("run only the current Contract declarations"))
        );
    }

    #[test]
    fn first_item_and_closure_reject_copying_an_old_approval() {
        let copied = format!(
            "{FIRST_ITEM}\n```bash\nai-cockpit close --repo ./ --human-decision approved\n```\n"
        );
        assert_ne!(copied, FIRST_ITEM);
        assert!(
            first_item_findings(&copied)
                .iter()
                .any(|line| line.contains("not execute provider finalization or record approval"))
        );
        let path = Path::new("docs/reference/work-item-lifecycle-closure.md");
        let mut failures = Vec::new();
        check_closure_commands(&mut failures, path, CLOSURE);
        assert!(failures.is_empty(), "{failures:?}");
        let old = CLOSURE.replace(
            r#"--actor "$actual_human_actor""#,
            "--actor human:previous-owner",
        );
        assert_ne!(old, CLOSURE);
        check_closure_commands(&mut failures, path, &old);
        assert!(
            failures
                .iter()
                .any(|line| line.contains("missing actual-human Close flag --actor"))
        );
    }

    #[test]
    fn cold_frontmatter_preserves_legacy_separator_handling_only() {
        for separator in [
            '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ] {
            let text = format!("title: fixture{separator}author: fixture");
            assert!(Mode::ColdCompatibility.has_frontmatter_key(&text, "author:"));
            assert!(!Mode::Strict.has_frontmatter_key(&text, "author:"));
        }
        for mode in [Mode::ColdCompatibility, Mode::Strict] {
            assert!(mode.has_frontmatter_key("title: fixture\nauthor: fixture", "author:"));
        }
    }

    #[test]
    fn invalid_utf8_is_a_read_failure_in_both_modes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("docs/getting-started/calibration.ja.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, [0xff]).unwrap();
        for mode in [Mode::ColdCompatibility, Mode::Strict] {
            let failure = check(directory.path(), mode).unwrap_err();
            assert!(
                matches!(failure, CheckError::Read { source, .. } if source.kind() == io::ErrorKind::InvalidData)
            );
        }
        let diagnostic = check(directory.path(), Mode::ColdCompatibility)
            .unwrap_err()
            .cold_diagnostic();
        assert!(diagnostic.starts_with("UnicodeDecodeError:"));
        assert!(diagnostic.contains("calibration.ja.md"));
        assert!(!diagnostic.contains("Traceback"));
    }
}
