use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::path::Path;

const MAX_DIAGNOSTIC_CHARS: usize = 32 * 1024;

#[derive(serde::Serialize)]
pub(crate) struct DiagnosticMetadata {
    pub(crate) path: String,
    pub(crate) digest: String,
    pub(crate) truncated: bool,
}

pub(crate) fn persist_gate_diagnostic(
    repository: &Path,
    artifact_root: &Path,
    gate_id: &str,
    output: &str,
) -> Result<DiagnosticMetadata> {
    if gate_id.is_empty() || gate_id.contains(['/', '\\', ':']) || matches!(gate_id, "." | "..") {
        bail!("invalid diagnostic gate ID");
    }
    persist(repository, artifact_root, gate_id, output, true)
}

pub(crate) fn persist_gate_evidence(
    repository: &Path,
    artifact_root: &Path,
    gate_id: &str,
    output: &str,
) -> Result<DiagnosticMetadata> {
    persist(repository, artifact_root, gate_id, output, false)
}

#[cfg(any(test, target_os = "linux"))]
pub(crate) fn bounded_acceptance_evidence(output: &str) -> bool {
    !output.trim().is_empty() && !exceeds_diagnostic_limit(output)
}

fn exceeds_diagnostic_limit(output: &str) -> bool {
    output.chars().count() > MAX_DIAGNOSTIC_CHARS
}

fn persist(
    repository: &Path,
    artifact_root: &Path,
    gate_id: &str,
    output: &str,
    mark_truncation: bool,
) -> Result<DiagnosticMetadata> {
    let truncated = exceeds_diagnostic_limit(output);
    let bounded = if truncated && mark_truncation {
        let head_chars = MAX_DIAGNOSTIC_CHARS / 2;
        let tail_chars = MAX_DIAGNOSTIC_CHARS - head_chars;
        let head = output.chars().take(head_chars).collect::<String>();
        let tail_start = output
            .char_indices()
            .rev()
            .nth(tail_chars - 1)
            .expect("truncated diagnostic contains the full suffix")
            .0;
        format!("{head}\n[diagnostic truncated]\n{}", &output[tail_start..])
    } else {
        output.chars().take(MAX_DIAGNOSTIC_CHARS).collect()
    };
    let path = artifact_root
        .join("repository-gate-diagnostics")
        .join(format!("{gate_id}.log"));
    super::write_report_bytes_atomically(&path, bounded.as_bytes())?;
    Ok(DiagnosticMetadata {
        path: path
            .strip_prefix(repository)
            .map(|relative| {
                relative
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/")
            })
            .unwrap_or_else(|_| path.display().to_string()),
        digest: format!("sha256:{}", hex::encode(Sha256::digest(bounded.as_bytes()))),
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[cfg(unix)]
    #[test]
    fn reported_relative_path_opens_the_persisted_diagnostic() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().join(r"review\records");
        let metadata = persist_gate_diagnostic(repo.path(), &root, "ordinary", "line\n").unwrap();
        assert_eq!(
            fs::read(repo.path().join(metadata.path)).unwrap(),
            b"line\n"
        );
    }

    #[test]
    fn diagnostic_and_evidence_keep_their_distinct_truncation_bytes() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().join("target");
        let head = "界".repeat(MAX_DIAGNOSTIC_CHARS / 2);
        let middle = "中".repeat(MAX_DIAGNOSTIC_CHARS / 2);
        let failure = "失敗: expected fixture assertion\n";
        let tail = format!(
            "{}{failure}",
            "後".repeat(MAX_DIAGNOSTIC_CHARS / 2 - failure.chars().count())
        );
        let output = format!("{head}{middle}{tail}");
        let diagnostic = persist_gate_diagnostic(repo.path(), &root, "failure", &output).unwrap();
        let evidence = persist_gate_evidence(repo.path(), &root, "evidence", &output).unwrap();

        for (metadata, gate, expected) in [
            (
                diagnostic,
                "failure",
                format!("{head}\n[diagnostic truncated]\n{tail}"),
            ),
            (evidence, "evidence", format!("{head}{middle}")),
        ] {
            assert_eq!(
                metadata.path,
                format!("target/repository-gate-diagnostics/{gate}.log")
            );
            assert!(metadata.truncated);
            assert_eq!(
                fs::read(repo.path().join(&metadata.path)).unwrap(),
                expected.as_bytes()
            );
            assert_eq!(
                metadata.digest,
                format!(
                    "sha256:{}",
                    hex::encode(Sha256::digest(expected.as_bytes()))
                )
            );
        }
    }
}
