use anyhow::{Context, Result, bail};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

const PENDING_FIXTURE_ROWS: &str = "__pending-parity-fixture-rows";
pub const RUN_FIXED_REGRESSION: &str = "__parity-status-regression";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layout {
    locales: Vec<Locale>,
    work_item_document: Vec<String>,
    registry_seed: Value,
    current_classifications: Vec<String>,
    default_classification: String,
    default_terminal_decision: String,
    document_statuses: BTreeMap<String, String>,
    evidence_reference: String,
    decision_reference: String,
    historical_evidence: String,
    historical_decision: String,
    parity_row: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Locale {
    document_suffix: String,
    parity_path: PathBuf,
    current_status: String,
    historical_status: String,
    pending_status: String,
    reference_separator: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    #[serde(default)]
    work_items: Vec<WorkItem>,
    repository_phase: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkItem {
    id: String,
    classification: Option<String>,
    terminal_decision: Option<String>,
}

fn read_fixture_bytes(path: &Path) -> Result<Vec<u8>> {
    let metadata =
        fs::symlink_metadata(path).with_context(|| format!("inspect {}", path.display()))?;
    if !metadata.is_file() || metadata.len() > 1_048_576 {
        bail!("expected a small regular fixture file: {}", path.display());
    }
    fs::read(path).with_context(|| format!("read {}", path.display()))
}

fn read_fixture<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&read_fixture_bytes(path)?)
        .with_context(|| format!("read {}", path.display()))
}

impl Layout {
    fn verify_parity_paths(&self) -> Result<()> {
        let suffixes: Vec<_> = self
            .locales
            .iter()
            .map(|locale| locale.document_suffix.as_str())
            .collect();
        if suffixes != ["", ".zh-CN", ".ja"]
            || self.locales.iter().any(|locale| {
                locale.parity_path
                    != Path::new(&format!(
                        "docs/reference/reference-parity{}.md",
                        locale.document_suffix
                    ))
            })
        {
            bail!("invalid fixture document paths");
        }
        Ok(())
    }
}

fn render(template: &str, values: &[(&str, &str)]) -> Result<String> {
    let mut text = String::new();
    let mut remaining = template;
    while let Some((prefix, after_open)) = remaining.split_once('{') {
        text.push_str(prefix);
        let (field, after_close) = after_open
            .split_once('}')
            .context("unclosed fixture field")?;
        let (_, value) = values
            .iter()
            .find(|(name, _)| *name == field)
            .with_context(|| format!("unknown fixture field: {field}"))?;
        text.push_str(value);
        remaining = after_close;
    }
    text.push_str(remaining);
    Ok(text)
}

struct FixtureDocuments(Vec<(PathBuf, String)>);

impl FixtureDocuments {
    fn assemble(spec: Fixture, layout: Layout) -> Result<Self> {
        if spec.repository_phase.is_some_and(|phase| !phase.is_empty()) {
            bail!("document-only rendering does not support Git fixture phases");
        }
        layout.verify_parity_paths()?;

        let mut files = vec![(
            PathBuf::from("reference/pending-parity-registry.json"),
            format!("{}\n", serde_json::to_string_pretty(&layout.registry_seed)?),
        )];
        let document_template = layout.work_item_document.join("\n");
        let mut rows: Vec<Vec<String>> = vec![Vec::new(); layout.locales.len()];
        for item in spec.work_items {
            if !item.id.strip_prefix("WI-").is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            }) {
                bail!("invalid synthetic fixture Work Item name");
            }
            let classification = item
                .classification
                .as_ref()
                .unwrap_or(&layout.default_classification);
            let current = layout.current_classifications.contains(classification);
            let terminal = item
                .terminal_decision
                .as_ref()
                .unwrap_or(&layout.default_terminal_decision);
            let (evidence, decision) = if current {
                let status = layout
                    .document_statuses
                    .get(terminal)
                    .with_context(|| format!("unsupported terminalDecision fixture: {terminal}"))?;
                let doc = render(
                    &document_template,
                    &[("workItemId", &item.id), ("status", status)],
                )?;
                for locale in &layout.locales {
                    let path = PathBuf::from("work-items")
                        .join(format!("{}{}.md", item.id, locale.document_suffix));
                    if let Some((_, contents)) =
                        files.iter_mut().find(|(existing, _)| *existing == path)
                    {
                        *contents = doc.clone();
                    } else {
                        files.push((path, doc.clone()));
                    }
                }
                (
                    render(&layout.evidence_reference, &[("workItemId", &item.id)])?,
                    render(
                        &layout.decision_reference,
                        &[("workItemId", &item.id), ("decision", terminal)],
                    )?,
                )
            } else {
                (
                    layout.historical_evidence.clone(),
                    layout.historical_decision.clone(),
                )
            };
            let short = item.id.split('-').take(2).collect::<Vec<_>>().join("-");
            for (locale, rows) in layout.locales.iter().zip(&mut rows) {
                let status = if current {
                    &locale.current_status
                } else {
                    &locale.historical_status
                };
                rows.push(render(
                    &layout.parity_row,
                    &[
                        ("shortId", &short),
                        ("status", status),
                        ("evidence", &evidence),
                        ("separator", &locale.reference_separator),
                        ("decision", &decision),
                    ],
                )?);
            }
        }
        for (locale, rows) in layout.locales.iter().zip(rows) {
            files.push((
                locale.parity_path.strip_prefix("docs")?.to_path_buf(),
                format!("{}\n", rows.join("\n")),
            ));
        }
        Ok(Self(files))
    }

    fn write_new(self, output: &Path) -> Result<()> {
        if output.file_name().and_then(|name| name.to_str()) != Some("docs") {
            bail!("fixture document destination must be a new docs directory");
        }
        fs::create_dir(output)
            .with_context(|| format!("create new fixture docs {}", output.display()))?;
        for (relative, contents) in self.0 {
            write_fixture_file(output, &relative, &contents)?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FixedRegressionSupport {
    purpose: String,
    spec: Value,
    without_evidence: PathBuf,
    files: BTreeMap<PathBuf, Value>,
}

impl FixedRegressionSupport {
    fn prepare(self, input: &Value) -> Result<Vec<(PathBuf, String)>> {
        if self.purpose != "synthetic-test-only"
            || !self.without_evidence.starts_with(".ai/evidence")
            || !self.files.contains_key(&self.without_evidence)
        {
            bail!("invalid built-in parity regression support");
        }
        let mut missing_evidence = self.spec.clone();
        missing_evidence
            .as_object_mut()
            .context("invalid built-in parity regression specification")?
            .insert("mutation".into(), Value::String("missing_evidence".into()));
        let omit_evidence = input == &missing_evidence;
        if input != &self.spec && !omit_evidence {
            bail!("expected the fixed synthetic parity regression specification");
        }
        let mut support = Vec::new();
        for (path, value) in self.files {
            if path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
                || (path != Path::new("cargo-metadata.json") && !path.starts_with(".ai"))
                || path.extension().and_then(|extension| extension.to_str()) != Some("json")
            {
                bail!("invalid built-in parity regression support path");
            }
            if !omit_evidence || path != self.without_evidence {
                support.push((path, format!("{}\n", serde_json::to_string_pretty(&value)?)));
            }
        }
        Ok(support)
    }
}

fn build_fixed_fixture(spec: &Path, output: &Path) -> Result<PathBuf> {
    if output.file_name().and_then(|name| name.to_str()) != Some("repo") {
        bail!("fixed parity fixture destination must be a new repo directory");
    }
    let input: Value = read_fixture(spec)?;
    let support: FixedRegressionSupport =
        serde_json::from_str(include_str!("parity_fixture_regression_support.json"))
            .context("read built-in synthetic parity regression support")?;
    let evidence = support.without_evidence.clone();
    let support = support.prepare(&input)?;
    let layout: Layout = read_fixture(&spec.with_file_name("parity_layout.json"))?;
    let mut fixture: Fixture = serde_json::from_value(input)?;
    fixture.work_items.retain(|item| {
        let classification = item
            .classification
            .as_ref()
            .unwrap_or(&layout.default_classification);
        layout.current_classifications.contains(classification)
    });
    if fixture.work_items.len() != 1 {
        bail!("fixed parity regression expects one current archived Work Item");
    }
    let documents = FixtureDocuments::assemble(fixture, layout)?;
    fs::create_dir(output).context("create new fixed parity fixture")?;
    for (path, contents) in support {
        write_fixture_file(output, &path, &contents)?;
    }
    documents.write_new(&output.join("docs"))?;
    Ok(output.join(evidence))
}

fn check_fixed_fixture(
    runtime: &Path,
    repo: &Path,
    show_errors: bool,
) -> std::io::Result<ExitStatus> {
    use crate::native_governance_integrity::{Scope, registered_arguments};

    let mut checker = Command::new(runtime);
    checker
        .args(registered_arguments(Scope::ArchivedAttached))
        .current_dir(repo)
        .stdout(Stdio::null());
    for key in [
        "GITHUB_ACTIONS",
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "GITHUB_EVENT_PATH",
        "GITHUB_BASE_REF",
    ] {
        checker.env_remove(key);
    }
    if !show_errors {
        checker.stderr(Stdio::null());
    }
    checker.status()
}

fn checker_exit_code(status: ExitStatus) -> i32 {
    crate::no_warnings::child_exit_code(&status)
}

fn run_fixed_regression_check(root: &Path) -> Result<i32> {
    let directory = tempfile::Builder::new()
        .prefix("parity-status.")
        .tempdir()?;
    let repo = directory.path().join("repo");
    let evidence = build_fixed_fixture(
        &root.join("tests/ci/fixtures/governance-integrity/valid.json"),
        &repo,
    )?;
    let runtime = std::env::current_exe().context("resolve the native governance Runtime")?;
    let positive = match check_fixed_fixture(&runtime, &repo, true) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("launch governance integrity checker: {error}");
            return Ok(match error.kind() {
                std::io::ErrorKind::NotFound => 127,
                _ => 126,
            });
        }
    };
    if !positive.success() {
        return Ok(checker_exit_code(positive));
    }
    let report_path = repo.join("target/governance-integrity-report.json");
    let passing_report: Value = read_fixture(&report_path)?;
    if passing_report["state"] != "passed"
        || !passing_report["inventory"].as_array().is_some_and(
            |items| matches!(items.as_slice(), [item] if item["lifecycleState"] == "closed"),
        )
    {
        bail!("parity status regression expected one closed Work Item in the passing report");
    }
    fs::remove_file(evidence).context("remove the synthetic parity evidence")?;
    fs::remove_file(&report_path).context("discard the passing parity report")?;
    let failed = check_fixed_fixture(&runtime, &repo, false)
        .context("launch the native governance check for missing evidence")?;
    if failed.code() != Some(1) {
        eprintln!("parity status regression expected a missing-evidence failure, got {failed}");
        return Ok(1);
    }
    let report = match fs::read(&report_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read parity failure report: {error}");
            return Ok(2);
        }
    };
    let report: Value = match serde_json::from_slice(&report) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("parse parity failure report: {error}");
            return Ok(4);
        }
    };
    if let Err(error) = validate_missing_evidence_report(&report) {
        return Ok(error.code());
    }
    println!("parity status regression passed");
    Ok(0)
}

#[derive(Debug, PartialEq, Eq)]
enum MissingEvidenceReportError {
    NoFindings,
    InconsistentResult,
}

impl MissingEvidenceReportError {
    fn code(self) -> i32 {
        match self {
            Self::NoFindings => {
                eprintln!("parity failure report must contain findings");
                5
            }
            Self::InconsistentResult => 4,
        }
    }
}

fn validate_missing_evidence_report(report: &Value) -> Result<(), MissingEvidenceReportError> {
    let findings = report
        .get("findings")
        .and_then(Value::as_array)
        .ok_or(MissingEvidenceReportError::NoFindings)?;
    if report["state"] != "failed"
        || !findings
            .iter()
            .any(|finding| finding.get("code").and_then(Value::as_str) == Some("missing_evidence"))
    {
        return Err(MissingEvidenceReportError::InconsistentResult);
    }
    Ok(())
}

pub fn run_fixed_regression(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    if arguments.next().is_some() {
        eprintln!("usage: ai-cockpit {RUN_FIXED_REGRESSION}");
        return 2;
    }
    match std::env::current_dir()
        .context("resolve parity regression source directory")
        .and_then(|root| run_fixed_regression_check(&root))
    {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn write_fixture_file(output: &Path, relative: &Path, contents: &str) -> Result<()> {
    let path = output.join(relative);
    fs::create_dir_all(path.parent().context("fixture document directory")?)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?
        .write_all(contents.as_bytes())?;
    Ok(())
}

#[derive(Parser)]
struct PendingOptions {
    #[arg(long)]
    fixture: PathBuf,
    #[arg(long)]
    layout: PathBuf,
    #[arg(long)]
    short_id: String,
}

#[derive(Serialize)]
struct PendingFixtureRow {
    path: PathBuf,
    row: String,
    markdown: String,
}

fn pending_fixture_rows(options: PendingOptions) -> Result<Vec<PendingFixtureRow>> {
    if !options.short_id.strip_prefix("WI-").is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        bail!("invalid pending fixture short id");
    }
    let layout: Layout = read_fixture(&options.layout)?;
    layout.verify_parity_paths()?;
    for relative in ["docs", "docs/reference"] {
        let path = options.fixture.join(relative);
        if !fs::symlink_metadata(&path)?.is_dir() {
            bail!(
                "expected a regular pending fixture directory: {}",
                path.display()
            );
        }
    }
    let prefix = format!("| {} ", options.short_id);
    layout
        .locales
        .into_iter()
        .map(|locale| {
            let text = String::from_utf8(read_fixture_bytes(
                &options.fixture.join(&locale.parity_path),
            )?)
            .with_context(|| format!("decode {}", locale.parity_path.display()))?;
            let text = cockpit_verification::text_normalization::normalize_text_line_endings(&text);
            let lines: Vec<_> = text
                .split_terminator([
                    '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                    '\u{2029}',
                ])
                .collect();
            let current = format!("| {} |", locale.current_status);
            let pending = format!("| {} |", locale.pending_status);
            let mut matching = lines.iter().filter(|line| line.starts_with(&prefix));
            let matched = matching
                .next()
                .filter(|line| line.contains(&current) && matching.next().is_none())
                .with_context(|| {
                    format!(
                        "expected one current fixture row in {}",
                        locale.parity_path.display()
                    )
                })?;
            let remaining = lines
                .iter()
                .filter(|line| *line != matched)
                .copied()
                .collect::<Vec<_>>();
            Ok(PendingFixtureRow {
                path: locale.parity_path,
                row: matched.replacen(&current, &pending, 1),
                markdown: format!("{}\n", remaining.join("\n")),
            })
        })
        .collect()
}

pub fn run_pending_rows(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command(PENDING_FIXTURE_ROWS, arguments, |options| {
        println!(
            "{}",
            serde_json::to_string(&pending_fixture_rows(options)?)?
        );
        Ok(())
    })
}

fn run_command<T: Parser>(
    command: &str,
    arguments: impl Iterator<Item = OsString>,
    run: impl FnOnce(T) -> Result<()>,
) -> i32 {
    let options = match T::try_parse_from(std::iter::once(OsString::from(command)).chain(arguments))
    {
        Ok(options) => options,
        Err(error) => {
            let _ = error.print();
            return error.exit_code();
        }
    };
    if let Err(error) = run(options) {
        eprintln!("{error:#}");
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_evidence_report_requires_a_failed_result_and_the_expected_finding() {
        let missing = serde_json::json!({"code":"missing_evidence"});
        assert!(
            validate_missing_evidence_report(&serde_json::json!({
                "state":"failed", "findings":[missing],
            }))
            .is_ok()
        );
        assert_eq!(
            validate_missing_evidence_report(&serde_json::json!({
                "state":"passed", "findings":[missing],
            })),
            Err(MissingEvidenceReportError::InconsistentResult)
        );
        assert_eq!(
            validate_missing_evidence_report(&serde_json::json!({
                "state":"failed", "findings":[{"code":"invalid_policy"}],
            })),
            Err(MissingEvidenceReportError::InconsistentResult)
        );
    }

    #[test]
    fn missing_evidence_report_distinguishes_missing_findings_from_empty_findings() {
        for report in [
            serde_json::json!({"state":"failed"}),
            serde_json::json!({"state":"failed", "findings": null}),
        ] {
            assert_eq!(
                validate_missing_evidence_report(&report),
                Err(MissingEvidenceReportError::NoFindings)
            );
        }
        assert_eq!(
            validate_missing_evidence_report(&serde_json::json!({
                "state":"failed", "findings": [],
            })),
            Err(MissingEvidenceReportError::InconsistentResult)
        );
    }

    fn shared_fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/ci/fixtures/governance-integrity")
            .join(name)
    }

    #[test]
    fn fixture_documents_preserve_legacy_bytes_and_links() {
        let layout = read_fixture(&shared_fixture("parity_layout.json")).unwrap();
        let spec = read_fixture(&shared_fixture("valid.json")).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("docs");
        FixtureDocuments::assemble(spec, layout)
            .unwrap()
            .write_new(&output)
            .unwrap();
        assert_eq!(
            fs::read_to_string(output.join("reference/pending-parity-registry.json")).unwrap(),
            "{\n  \"entries\": [],\n  \"schemaVersion\": 1\n}\n"
        );
        let chinese =
            fs::read_to_string(output.join("reference/reference-parity.zh-CN.md")).unwrap();
        assert!(chinese.starts_with(
            "| WI-900 — fixture | 已实现 | `.ai/evidence/WI-900-release-v9-9-9.verification.json`；"
        ));
        assert!(chinese.contains("| WI-100 — fixture | 历史 |"));
        assert!(
            output
                .join("work-items/WI-900-release-v9-9-9.ja.md")
                .is_file()
        );
        assert!(!directory.path().join(".ai").exists());
    }

    #[test]
    fn pending_fixture_rows_normalize_line_endings_and_reject_ambiguous_rows() {
        let layout: Layout = read_fixture(&shared_fixture("parity_layout.json")).unwrap();
        let fixture = tempfile::tempdir().unwrap();
        let reference = fixture.path().join("docs/reference");
        fs::create_dir_all(&reference).unwrap();
        let options = || PendingOptions {
            fixture: fixture.path().to_path_buf(),
            layout: shared_fixture("parity_layout.json"),
            short_id: "WI-901".into(),
        };
        for locale in &layout.locales {
            let path = fixture.path().join(&locale.parity_path);
            fs::write(
                path,
                format!(
                    "first\r\n| WI-901 — fixture | {} | literal |\r\nlast\r\n",
                    locale.current_status
                ),
            )
            .unwrap();
        }
        let pending = pending_fixture_rows(options()).unwrap();
        assert_eq!(
            pending
                .iter()
                .map(|entry| entry.row.as_str())
                .collect::<Vec<_>>(),
            [
                "| WI-901 — fixture | In progress | literal |",
                "| WI-901 — fixture | 进行中 | literal |",
                "| WI-901 — fixture | In progress | literal |",
            ]
        );
        assert!(
            pending
                .iter()
                .all(|entry| entry.markdown == "first\nlast\n")
        );
        let english = reference.join("reference-parity.md");
        let original = fs::read(&english).unwrap();
        assert!(original.windows(2).any(|window| window == b"\r\n"));
        fs::write(
            &english,
            [original.as_slice(), original.as_slice()].concat(),
        )
        .unwrap();
        assert!(pending_fixture_rows(options()).is_err());
    }

    #[test]
    fn fixed_regression_fixture_is_bounded_and_does_not_overwrite() {
        let spec = shared_fixture("valid.json");
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("repo");
        let evidence = build_fixed_fixture(&spec, &output).unwrap();
        assert!(evidence.is_file());
        assert!(output.join("cargo-metadata.json").is_file());
        assert!(
            output
                .join("docs/reference/reference-parity.ja.md")
                .is_file()
        );
        let sentinel = output.join("sentinel");
        fs::write(&sentinel, "unchanged").unwrap();
        assert!(build_fixed_fixture(&spec, &output).is_err());
        assert_eq!(fs::read_to_string(sentinel).unwrap(), "unchanged");

        let other = shared_fixture("awaiting-merge-close.json");
        let rejected = directory.path().join("other").join("repo");
        assert!(build_fixed_fixture(&other, &rejected).is_err());
        assert!(!rejected.exists());
    }

    #[test]
    fn fixture_documents_reject_git_phases_and_an_existing_destination() {
        let layout = read_fixture(&shared_fixture("parity_layout.json")).unwrap();
        let spec = read_fixture(&shared_fixture("awaiting-merge-close.json")).unwrap();
        assert!(FixtureDocuments::assemble(spec, layout).is_err());

        let layout = read_fixture(&shared_fixture("parity_layout.json")).unwrap();
        let spec = read_fixture(&shared_fixture("valid.json")).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("docs");
        fs::create_dir(&output).unwrap();
        let sentinel = output.join("not-a-fixture.md");
        fs::write(&sentinel, "unchanged").unwrap();
        assert!(
            FixtureDocuments::assemble(spec, layout)
                .unwrap()
                .write_new(&output)
                .is_err()
        );
        assert_eq!(fs::read_to_string(sentinel).unwrap(), "unchanged");
        assert_eq!(fs::read_dir(output).unwrap().count(), 1);
    }
}
