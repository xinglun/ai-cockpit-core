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
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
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
        check_onboarding_command_order(
            &mut failures,
            &relative,
            &text,
            "lifecycle",
            &[
                "ai-cockpit start --prepare --repo",
                "ai-cockpit verify --repo",
                "ai-cockpit finish --repo",
                "ai-cockpit work-item outcome --repo",
                "ai-cockpit archive --repo",
            ],
        );
        check_onboarding_command_order(
            &mut failures,
            &relative,
            &text,
            "resource lifecycle",
            &[
                "ai-cockpit work-item finalize --repo",
                "ai-cockpit work-item finalize-verify --repo",
                "ai-cockpit close --repo",
            ],
        );
        for marker in [
            "Outcome: 🟢",
            "--actor",
            "--authority-source",
            "--evidence-ref",
            "--policy-ref",
            "--decided-at",
            "--resume-condition",
        ] {
            if !text.contains(marker) {
                failures.push(format!(
                    "{}: missing structured handoff marker {marker}",
                    relative.display()
                ));
            }
        }
    }
    if !failures.is_empty() {
        return Err(CheckError::Findings(failures.join("\n")));
    }
    Ok(())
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
