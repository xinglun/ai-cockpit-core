mod capability_claims;
#[path = "current_release_documentation.rs"]
mod current_release_documentation;
#[path = "documentation_test_references.rs"]
mod documentation_test_references;
mod editorial_scope;
mod editorial_values;
mod markdown_inventory;
mod publication_rules;
mod rule_authority;
#[cfg(any(unix, all(windows, test)))]
pub(crate) mod scoped_read;

const ROUTE_READMES: &[&str] = &[
    "docs/current/README.md",
    "docs/current/README.zh-CN.md",
    "docs/current/README.ja.md",
    "docs/getting-started/README.md",
    "docs/getting-started/README.zh-CN.md",
    "docs/getting-started/README.ja.md",
    "docs/features/README.md",
    "docs/features/README.zh-CN.md",
    "docs/features/README.ja.md",
    "docs/operations/README.md",
    "docs/operations/README.zh-CN.md",
    "docs/operations/README.ja.md",
];
const PARITY_STATUSES: &[(&str, &[&str])] = &[
    (
        "docs/reference/reference-parity.md",
        &["Implemented", "Partial", "Deferred", "External boundary"],
    ),
    (
        "docs/reference/reference-parity.zh-CN.md",
        &["已实现", "部分实现", "延期", "外部边界"],
    ),
    (
        "docs/reference/reference-parity.ja.md",
        &["Implemented", "Partial", "Deferred", "External boundary"],
    ),
];
const COMPARISON_DOCUMENTS: &[&str] = &[
    "docs/reference/reference-file-comparison.md",
    "docs/reference/reference-file-comparison.zh-CN.md",
    "docs/reference/reference-file-comparison.ja.md",
];
const RELEASE_BASELINES: &[(&str, &str, &str)] = &[
    (
        "docs/release/maintainer-publication.md",
        "Persisted adopter acceptance baseline: `aarch64-apple-darwin`",
        "For the release under review, hosted Linux (`x86_64-unknown-linux-gnu`) and Apple Silicon (`aarch64-apple-darwin`) each require their own target-specific acceptance receipt.",
    ),
    (
        "docs/release/maintainer-publication.zh-CN.md",
        "持久化 adopter acceptance 基线：`aarch64-apple-darwin`",
        "验收当次发布时，托管 Linux（`x86_64-unknown-linux-gnu`）和 Apple Silicon（`aarch64-apple-darwin`）各自需要与该目标对应的验收回执。",
    ),
    (
        "docs/release/maintainer-publication.ja.md",
        "永続化された adopter acceptance baseline: `aarch64-apple-darwin`",
        "対象リリースの受け入れ検証では、ホスト型 Linux（`x86_64-unknown-linux-gnu`）と Apple Silicon（`aarch64-apple-darwin`）のそれぞれに、そのターゲットに対応する受け入れ記録が必要です。",
    ),
];
const BOUNDARY_PHRASES: &[(&str, &str)] = &[
    ("docs/capabilities.md", "human-facing projection"),
    ("docs/capabilities.zh-CN.md", "面向人的 projection"),
    ("docs/capabilities.ja.md", "人間向け projection"),
    (
        "docs/reference/outcome-report.md",
        "never silently translates or changes Contract bytes",
    ),
    (
        "docs/reference/outcome-report.zh-CN.md",
        "不会擅自翻译或改变 Contract bytes",
    ),
    ("docs/reference/outcome-report.ja.md", "勝手に翻訳・変更"),
];
const MCP_DOCS: &[&str] = &[
    "docs/capabilities.md",
    "docs/capabilities.zh-CN.md",
    "docs/capabilities.ja.md",
];
const FEATURE_DOCS: &[(&str, &[&str])] = &[
    (
        "docs/reference/commands.md",
        &[
            "--request",
            "expectedContractDigest",
            "changeId",
            "work-item amendments",
            "check-environment-drift",
            "record-environment-drift",
            "work_item_environment_drift",
            "before admitting the action",
            "requiredRuntimeCapabilities",
            "rejects",
            "read-only",
        ],
    ),
    (
        "docs/reference/commands.ja.md",
        &[
            "--request",
            "expectedContractDigest",
            "changeId",
            "work-item amendments",
            "check-environment-drift",
            "record-environment-drift",
            "work_item_environment_drift",
            "action admission 前",
            "requiredRuntimeCapabilities",
            "拒否",
            "読み取り専用",
        ],
    ),
    (
        "docs/reference/commands.zh-CN.md",
        &[
            "--request",
            "expectedContractDigest",
            "changeId",
            "work-item amendments",
            "check-environment-drift",
            "record-environment-drift",
            "work_item_environment_drift",
            "动作准入前",
            "requiredRuntimeCapabilities",
            "拒绝",
            "只读",
        ],
    ),
    (
        "docs/reference/contract-fields.md",
        &[
            "ContractAmendmentRequest",
            "add",
            "set",
            "clear",
            "remove",
            "replace",
            "reorder",
            "expectedContractDigest",
            "protected",
            "reason",
            "requiredRuntimeCapabilities",
        ],
    ),
    (
        "docs/reference/contract-fields.ja.md",
        &[
            "ContractAmendmentRequest",
            "add",
            "set",
            "clear",
            "remove",
            "replace",
            "reorder",
            "expectedContractDigest",
            "保護",
            "理由",
            "requiredRuntimeCapabilities",
        ],
    ),
    (
        "docs/reference/contract-fields.zh-CN.md",
        &[
            "ContractAmendmentRequest",
            "add",
            "set",
            "clear",
            "remove",
            "replace",
            "reorder",
            "expectedContractDigest",
            "保护",
            "理由",
            "requiredRuntimeCapabilities",
        ],
    ),
    (
        "docs/reference/agent-workflow.md",
        &[
            "request-scoped",
            "record-environment-drift",
            "work_item_environment_drift",
            "serially",
            "amendment/drift capability",
        ],
    ),
    (
        "docs/reference/agent-workflow.ja.md",
        &[
            "request-scoped",
            "record-environment-drift",
            "work_item_environment_drift",
            "直列",
            "明示された capability",
        ],
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        &[
            "request-scoped",
            "record-environment-drift",
            "work_item_environment_drift",
            "串行",
            "amendment/drift capability",
        ],
    ),
];
use crate::historical_parity::HistoricalParityPolicy;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use thiserror::Error;

const ROOT_READMES: [&str; 3] = ["README.md", "README.zh-CN.md", "README.ja.md"];
const LIFECYCLE_READMES: [&str; 3] = [
    "docs/reference/work-item-lifecycle-closure.md",
    "docs/reference/work-item-lifecycle-closure.zh-CN.md",
    "docs/reference/work-item-lifecycle-closure.ja.md",
];
const TARGET: &str = "aarch64-apple-darwin";
const WI_DOCS: &str = "docs/work-items";

#[derive(Clone, Copy)]
pub enum ReaderMode {
    Runtime,
    ColdCompatibility,
}

#[derive(Debug, Error)]
pub enum ReaderError {
    #[error("read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("read historical parity policy: {0}")]
    Policy(#[from] serde_json::Error),
    #[error("expected a regular historical parity policy file: {0}")]
    PolicyFile(PathBuf),
    #[error("Markdown parent directory")]
    MissingParent,
    #[error("{0}")]
    Findings(String),
}

type Result<T> = std::result::Result<T, ReaderError>;

fn python_whitespace(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}')
}

impl ReaderMode {
    fn is_omission(self, policy: &HistoricalParityPolicy, path: &Path, text: &str) -> bool {
        let text = match self {
            Self::Runtime => text,
            Self::ColdCompatibility => text.trim_matches(python_whitespace),
        };
        policy.is_omission(path, text)
    }

    fn policy(self, root: &Path) -> Result<HistoricalParityPolicy> {
        match self {
            Self::Runtime => Ok(HistoricalParityPolicy::built_in()?),
            Self::ColdCompatibility => {
                let path =
                    root.join("crates/cockpit-verification/src/historical_parity_policy.json");
                if !fs::symlink_metadata(&path)?.is_file() {
                    return Err(ReaderError::PolicyFile(path));
                }
                Ok(serde_json::from_str(&read(&path)?)?)
            }
        }
    }
}

fn read_raw(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|source| ReaderError::Read {
        path: path.to_path_buf(),
        source,
    })
}

fn read(path: &Path) -> Result<String> {
    Ok(crate::text_normalization::normalize_text_line_endings(
        &read_raw(path)?,
    ))
}

fn locale(path: &Path) -> usize {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name.ends_with(".zh-CN.md") {
        1
    } else if name.ends_with(".ja.md") {
        2
    } else {
        0
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_terminator([
        '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
}

fn wi_parts(id: &str, allow_letter: bool) -> Option<(&str, &str)> {
    let input = id.strip_prefix("WI-")?;
    let digits = input.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let (number, rest) = input.split_at(digits);
    let rest = if allow_letter && rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        &rest[1..]
    } else {
        rest
    };
    if !rest.is_empty() {
        let suffix = rest.strip_prefix('-')?;
        if suffix.is_empty()
            || !suffix
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return None;
        }
    }
    Some((number.trim_start_matches('0'), rest))
}

fn name_id(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?.strip_suffix(".md")?;
    Some(
        name.strip_suffix(".zh-CN")
            .or_else(|| name.strip_suffix(".ja"))
            .unwrap_or(name),
    )
}

fn markdown_paths(root: &Path, relative: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    let entries = match fs::read_dir(root.join(relative)) {
        Ok(entries) => entries,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let mut directories = Vec::new();
    for entry in entries {
        let entry = entry?;
        let child = relative.join(entry.file_name());
        if child.as_os_str().to_string_lossy().ends_with(".md") {
            paths.push(child.clone());
        }
        if child != Path::new("docs/superpowers") && entry.file_type()?.is_dir() {
            directories.push(child);
        }
    }
    for directory in directories {
        markdown_paths(root, &directory, paths)?;
    }
    Ok(())
}

fn numeric_key(n: &str) -> (usize, &str) {
    (n.len(), n)
}

fn latest_implemented(root: &Path) -> Result<Option<String>> {
    let mut paths = Vec::new();
    if let Ok(entries) = fs::read_dir(root.join(WI_DOCS)) {
        for entry in entries {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with("WI-") && name.ends_with(".md") && locale(&path) == 0 {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut latest: Option<String> = None;
    for path in paths {
        let text = read(&path)?;
        if !text.lines().any(|line| {
            line.strip_prefix("status:")
                .is_some_and(|value| value.trim() == "implemented")
        }) {
            continue;
        }
        let Some(id) = text
            .lines()
            .filter_map(|line| line.strip_prefix("workItemId:").map(str::trim))
            .find(|id| wi_parts(id, false).is_some())
        else {
            continue;
        };
        let number = wi_parts(id, false).expect("validated identifier").0;
        if latest
            .as_deref()
            .and_then(|id| wi_parts(id, false))
            .is_none_or(|(previous, _)| numeric_key(number) > numeric_key(previous))
        {
            latest = Some(id.to_owned());
        }
    }
    Ok(latest)
}

fn diagnostic(
    missing: &mut Vec<String>,
    path: impl std::fmt::Display,
    message: impl std::fmt::Display,
) {
    missing.push(format!("{path}: {message}"));
}

fn required(missing: &mut Vec<String>, path: &str, text: &str, markers: &[&str], message: &str) {
    for marker in markers {
        if !text.contains(marker) {
            diagnostic(missing, path, format_args!("{message} {marker}"));
        }
    }
}

fn frontmatter_wi(id: &str) -> bool {
    const ZERO_POINTS: &[u32] = &[
        0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6,
        0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
        0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0,
        0xff10, 0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0,
        0x11650, 0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60,
        0x16ac0, 0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0,
        0x1e950, 0x1fbf0,
    ];
    let Some(rest) = id.strip_prefix("WI-") else {
        return false;
    };
    let mut normalized = String::from("WI-");
    let mut characters = rest.char_indices().peekable();
    while let Some((_, character)) = characters.peek().copied() {
        if character.is_ascii_digit() {
            normalized.push(character);
        } else {
            let code = character as u32;
            let index = ZERO_POINTS.partition_point(|start| *start <= code);
            let Some(&zero) = index
                .checked_sub(1)
                .and_then(|index| ZERO_POINTS.get(index))
            else {
                break;
            };
            if code > zero + 9 {
                break;
            }
            normalized.push(char::from(b'0' + (code - zero) as u8));
        }
        characters.next();
    }
    if let Some((start, _)) = characters.next() {
        normalized.push_str(&rest[start..]);
    }
    wi_parts(&normalized, true).is_some_and(|(number, _)| numeric_key(number) >= numeric_key("180"))
}

#[derive(Debug, PartialEq, Eq)]
enum MarkdownFrontmatter<'a> {
    Missing,
    Unterminated,
    Scalars(&'a str),
}

fn markdown_frontmatter(text: &str) -> MarkdownFrontmatter<'_> {
    let Some(head) = text.strip_prefix("---\n") else {
        return MarkdownFrontmatter::Missing;
    };
    match head.split_once("---\n") {
        Some((head, _)) => MarkdownFrontmatter::Scalars(head),
        None => MarkdownFrontmatter::Unterminated,
    }
}

fn frontmatter_scalars(head: &str, mode: ReaderMode) -> impl Iterator<Item = (&str, &str)> {
    lines(head).filter_map(move |line| {
        if line.starts_with(python_whitespace) {
            return None;
        }
        let (key, value) = line.split_once(':')?;
        let value = match mode {
            ReaderMode::Runtime => value.trim(),
            ReaderMode::ColdCompatibility => value.trim_matches(python_whitespace),
        };
        Some((key, value))
    })
}

const LEGACY_VERIFIER_KEY: &str = "lastVerifiedBy";
const VERIFICATION_GATE_KEY: &str = "verificationGate";

pub const DOCUMENTATION_FRONTMATTER_KEYS: [&str; 7] = [
    "author",
    "title",
    "description",
    "audience",
    "status",
    "authority",
    LEGACY_VERIFIER_KEY,
];

pub(crate) fn verification_gate_issue(head: &str, mode: ReaderMode) -> Option<String> {
    let gate = crate::gate_plan::DOCUMENTATION_ACCEPTANCE_ID;
    if frontmatter_scalars(head, mode).any(|(key, _)| key == LEGACY_VERIFIER_KEY) {
        return Some(format!(
            "{LEGACY_VERIFIER_KEY} is a Work Item evidence field; use {VERIFICATION_GATE_KEY}: {gate} to declare the check, not a result"
        ));
    }
    let mut declarations = frontmatter_scalars(head, mode)
        .filter_map(|(key, value)| (key == VERIFICATION_GATE_KEY).then_some(value));
    if declarations.next() != Some(gate) || declarations.next().is_some() {
        return Some(format!(
            "declare exactly one {VERIFICATION_GATE_KEY}: {gate}"
        ));
    }
    None
}

pub fn work_item_frontmatter_findings(path: &Path, text: &str) -> Vec<String> {
    let normalized = crate::text_normalization::normalize_text_line_endings(text);
    let mut findings = Vec::new();
    read_scoped_frontmatter(path, &normalized, &mut findings, ReaderMode::Runtime, false);
    findings
}

fn projected_work_item_id(path: &Path) -> Option<&str> {
    name_id(path).filter(|id| path.starts_with(WI_DOCS) && frontmatter_wi(id))
}

fn read_frontmatter(path: &Path, text: &str, missing: &mut Vec<String>, mode: ReaderMode) -> bool {
    read_scoped_frontmatter(
        path,
        text,
        missing,
        mode,
        projected_work_item_id(path).is_none(),
    )
}

fn read_scoped_frontmatter(
    path: &Path,
    text: &str,
    missing: &mut Vec<String>,
    mode: ReaderMode,
    core_document: bool,
) -> bool {
    let id = projected_work_item_id(path);
    let head = match markdown_frontmatter(text) {
        MarkdownFrontmatter::Missing => {
            if id.is_some() {
                diagnostic(
                    missing,
                    path.display(),
                    "missing required Work Item frontmatter",
                );
            } else if core_document {
                diagnostic(
                    missing,
                    path.display(),
                    "missing required Core documentation frontmatter",
                );
            }
            return true;
        }
        MarkdownFrontmatter::Unterminated => {
            diagnostic(missing, path.display(), "malformed frontmatter delimiters");
            return false;
        }
        MarkdownFrontmatter::Scalars(head) => head,
    };
    for key in DOCUMENTATION_FRONTMATTER_KEYS {
        if core_document && key == LEGACY_VERIFIER_KEY {
            continue;
        }
        if !frontmatter_scalars(head, mode).any(|(field, _)| field == key) {
            diagnostic(missing, path.display(), format_args!("missing {key}:"));
        }
    }
    if core_document {
        if let Some(issue) = capability_claims::sensitive_action_claim_issue(head) {
            diagnostic(missing, path.display(), issue);
        }
        if let Some(issue) = verification_gate_issue(head, mode) {
            diagnostic(missing, path.display(), issue);
        }
        if let Err(issue) = editorial_scope::check_audience(head) {
            diagnostic(missing, path.display(), issue);
        }
        let statuses = frontmatter_scalars(head, mode)
            .filter_map(|(key, value)| (key == "status").then_some(value));
        if let Err(issue) = editorial_scope::check_status(statuses) {
            diagnostic(missing, path.display(), issue);
        }
    }
    if let Some(id) = id {
        let mut ids = frontmatter_scalars(head, mode)
            .filter_map(|(key, value)| (key == "workItemId").then_some(value));
        if ids.next() != Some(id) || ids.next().is_some() {
            diagnostic(
                missing,
                path.display(),
                format_args!("workItemId must be exactly {id}"),
            );
        }
    }
    true
}

fn version_tail(text: &str) -> Option<&str> {
    let mut rest = text.strip_prefix('v')?;
    for index in 0..3 {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &rest[digits..];
        if index < 2 {
            rest = rest.strip_prefix('.')?;
        }
    }
    Some(rest)
}

fn persisted_baseline(path: &str, text: &str, exact: &str) -> bool {
    if text.contains(exact) {
        return true;
    }
    let (prefix, suffix) = if path.ends_with(".zh-CN.md") {
        ("v", " adopter acceptance 基线：`aarch64-apple-darwin`")
    } else if path.ends_with(".ja.md") {
        ("v", " adopter acceptance baseline: `aarch64-apple-darwin`")
    } else {
        if text.contains("Adopter acceptance baseline: `aarch64-apple-darwin`") {
            return true;
        }
        (
            "Adopter acceptance baseline for v",
            ": `aarch64-apple-darwin`",
        )
    };
    text.match_indices(prefix).any(|(start, _)| {
        version_tail(&text[start + prefix.len() - 1..]).is_some_and(|rest| rest.starts_with(suffix))
    })
}

fn example_targets(text: &str) -> bool {
    let mut lines = text.lines();
    let mut found = false;
    while let Some(line) = lines.next() {
        let mut command = line.split_whitespace();
        if !matches!(
            command.next(),
            Some("cockpit-release" | r#""$COCKPIT_RELEASE_BIN""#)
        ) || !matches!(
            command.next(),
            Some("adopter-acceptance" | "adopter-upgrade-acceptance")
        ) {
            continue;
        }
        let mut tokens: Vec<_> = command.collect();
        while tokens.last() == Some(&"\\") {
            tokens.pop();
            let Some(next) = lines.next() else {
                return false;
            };
            tokens.extend(next.split_whitespace());
        }
        let mut targets = tokens.windows(2).filter(|pair| pair[0] == "--target");
        if targets.next().is_none_or(|pair| pair[1] != TARGET)
            || targets.next().is_some()
            || tokens.last() == Some(&"--target")
        {
            return false;
        }
        found = true;
    }
    found
}

fn check_core_editorial_values(
    path: &Path,
    text: &str,
    missing: &mut Vec<String>,
    mode: ReaderMode,
) {
    let MarkdownFrontmatter::Scalars(head) = markdown_frontmatter(text) else {
        return;
    };
    let values = |name| {
        frontmatter_scalars(head, mode)
            .filter_map(move |(key, value)| (key == name).then_some(value))
    };
    if let Err(reason) = editorial_values::check_author(values("author")) {
        diagnostic(missing, path.display(), reason);
    }
    let mut titles = values("title");
    match (titles.next(), titles.next()) {
        (Some(title), None) if !title.is_empty() => {
            if let Err(reason) = editorial_values::check_description(title, values("description")) {
                diagnostic(missing, path.display(), reason);
            }
        }
        _ => diagnostic(missing, path.display(), "title must contain one value"),
    }
}

const REVIEWED_STRUCTURAL_PROJECTION: &str =
    "fd5a5f9af11f90bdb5d43fe2e4b046475873b1a359df802c3592046fca5b36cb";

type SourceRecord = (String, Vec<u8>);

fn projection_digest(records: &[SourceRecord]) -> Result<String> {
    use sha2::{Digest, Sha256};
    #[derive(serde::Serialize)]
    struct FileRecord<'a> {
        filename: &'a str,
        bytes: usize,
        sha256: String,
    }
    let rows: Vec<_> = records
        .iter()
        .map(|(filename, raw)| FileRecord {
            filename,
            bytes: raw.len(),
            sha256: format!("{:x}", Sha256::digest(raw)),
        })
        .collect();
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&rows)?)))
}

fn structural_only(path: &Path, raw: &[u8], reviewed: &[SourceRecord]) -> bool {
    if path.starts_with("docs") || ROOT_READMES.iter().any(|p| path == Path::new(p)) {
        return false;
    }
    reviewed
        .iter()
        .any(|(name, bytes)| path == Path::new(name) && bytes == raw)
}

fn scan(
    root: &Path,
    mode: ReaderMode,
    reviewed: &[SourceRecord],
    mut report: impl FnMut(String),
) -> Result<Vec<String>> {
    let parity = mode.policy(root)?;
    let mut omitted_corpus = true;
    for (path, _) in [PARITY_STATUSES[0], PARITY_STATUSES[2], PARITY_STATUSES[1]] {
        let full = root.join(path);
        if !full.is_file()
            || full.is_symlink()
            || !mode.is_omission(&parity, Path::new(path), &read(&full)?)
        {
            omitted_corpus = false;
            break;
        }
    }
    let mut missing = Vec::new();
    let mut retired = 0;
    let mut public = String::new();
    for path in ROOT_READMES {
        let full = root.join(path);
        let text = read(&full)?;
        read_frontmatter(Path::new(path), &text, &mut missing, mode);
        publication_rules::check_declared_rules(Path::new(path), &text, &mut missing);
        check_core_editorial_values(Path::new(path), &text, &mut missing, mode);
        for target in missing_markdown_links(root, &text) {
            diagnostic(&mut missing, path, target);
        }
        public.push_str(&text);
        public.push('\n');
    }
    let mut paths = Vec::new();
    markdown_paths(root, Path::new("docs"), &mut paths)?;
    let mut remaining = markdown_inventory::all(root)?;
    for path in ROOT_READMES {
        remaining.remove(Path::new(path));
    }
    for relative in paths {
        remaining.remove(&relative);
        let full = root.join(&relative);
        let text = read(&full)?;
        if projected_work_item_id(&relative).is_none() {
            if !relative.starts_with("docs/archive") {
                publication_rules::check_declared_rules(&relative, &text, &mut missing);
            }
            public.push_str(&text);
            check_core_editorial_values(&relative, &text, &mut missing, mode);
            public.push('\n');
        }
        if !read_frontmatter(&relative, &text, &mut missing, mode) {
            continue;
        }
        if editorial_scope::registered_historical_omission(&relative)
            && mode.is_omission(&parity, &relative, &text)
            && let MarkdownFrontmatter::Scalars(head) = markdown_frontmatter(&text)
            && !frontmatter_scalars(head, mode)
                .any(|(field, value)| field == "status" && value == "retired")
        {
            diagnostic(
                &mut missing,
                relative.display(),
                "historical omission must declare status: retired",
            );
        }
        for target in
            missing_markdown_links(full.parent().ok_or(ReaderError::MissingParent)?, &text)
        {
            if omitted_corpus && parity.is_retired_evidence_link(root, &relative, target) {
                retired += 1;
            } else {
                diagnostic(&mut missing, relative.display(), target);
            }
        }
    }
    for path in remaining {
        if !fs::symlink_metadata(root.join(&path))?
            .file_type()
            .is_file()
        {
            diagnostic(
                &mut missing,
                path.display(),
                "Markdown must be a regular file",
            );
            continue;
        }
        let raw = read_raw(&root.join(&path))?;
        let text = crate::text_normalization::normalize_text_line_endings(&raw);
        if !path.starts_with("docs/archive") {
            publication_rules::check_declared_rules(&path, &text, &mut missing);
        }
        check_core_editorial_values(&path, &text, &mut missing, mode);
        if !structural_only(&path, raw.as_bytes(), reviewed) {
            read_frontmatter(&path, &text, &mut missing, mode);
        }
    }
    if retired > 0 {
        report(format!(
            "{retired} links to omitted legacy WI evidence remain unavailable (not verified)"
        ));
    }
    for path in ROUTE_READMES {
        if !root.join(path).exists() {
            diagnostic(
                &mut missing,
                path,
                "missing three-language reader route entry",
            );
        }
    }
    for path in LIFECYCLE_READMES {
        required(
            &mut missing,
            path,
            &read(&root.join(path))?,
            &[
                "start",
                "preflight",
                "checkpoint",
                "verify",
                "finish",
                "archive",
                "close",
            ],
            "lifecycle route omits",
        );
    }
    for (path, statuses) in PARITY_STATUSES {
        let full = root.join(path);
        if full.exists() {
            let text = read(&full)?;
            if mode.is_omission(&parity, Path::new(path), &text) {
                report(format!(
                    "{path}: historical parity replay retired (not executed)"
                ));
            } else {
                required(&mut missing, path, &text, statuses, "missing parity status");
            }
        }
    }
    for path in COMPARISON_DOCUMENTS {
        let text = read(&root.join(path))?;
        if mode.is_omission(&parity, Path::new(path), &text) {
            report(format!(
                "{path}: historical comparison replay retired (not executed)"
            ));
            continue;
        }
        diagnostic(
            &mut missing,
            path,
            "retired comparison page must use the canonical omission without coverage claims",
        );
    }
    for (path, phrase, _) in RELEASE_BASELINES {
        if !persisted_baseline(path, &read(&root.join(path))?, phrase) {
            diagnostic(
                &mut missing,
                path,
                "missing persisted single-target acceptance baseline",
            );
        }
    }
    report("historical release acceptance receipt replay: retired (not executed)".to_owned());
    for (path, _, target_rule) in RELEASE_BASELINES {
        let text = read(&root.join(path))?;
        if !text.contains("`immutable: false`") {
            diagnostic(
                &mut missing,
                path,
                "provider immutable=false truth is missing",
            );
        }
        if !text.contains(target_rule) {
            diagnostic(
                &mut missing,
                path,
                "hosted Linux acceptance evidence boundary is missing",
            );
        }
        if ["public immutable `v", "immutable public `v"]
            .iter()
            .any(|claim| text.contains(claim))
        {
            diagnostic(
                &mut missing,
                path,
                "mutable provider Release is described as immutable",
            );
        }
    }
    for (path, phrase) in BOUNDARY_PHRASES {
        if !read(&root.join(path))?.contains(phrase) {
            diagnostic(
                &mut missing,
                path,
                format_args!("missing explicit boundary statement: {phrase}"),
            );
        }
    }
    for path in MCP_DOCS {
        let text = read(&root.join(path))?;
        for tool in [
            "status",
            "work_item_get",
            "work_item_outcome",
            "work_item_status",
            "work_item_list",
            "blockers",
            "safe_actions",
            "knowledge_query",
            "evidence_get",
            "delegated_evidence_list",
            "repository_observe",
            "preflight",
            "verify",
            "work_item_validate",
            "work_item_parallel",
        ] {
            if !text.contains(&format!("`{tool}`")) {
                diagnostic(
                    &mut missing,
                    path,
                    format_args!("MCP tool inventory omits {tool}"),
                );
            }
        }
    }
    for path in [
        "docs/reference/commands.md",
        "docs/reference/commands.zh-CN.md",
        "docs/reference/commands.ja.md",
    ] {
        let text = read(&root.join(path))?;
        for command in ["capability show", "diagnose"] {
            if !text.contains(&format!("`{command}`")) {
                diagnostic(
                    &mut missing,
                    path,
                    format_args!("CLI command inventory omits {command}"),
                );
            }
        }
    }
    for (path, _, _) in RELEASE_BASELINES {
        let text = read(&root.join(path))?;
        if !text.contains("x86_64-unknown-linux-gnu") {
            diagnostic(
                &mut missing,
                path,
                "maintainer target-specific acceptance evidence is missing",
            );
        }
        if !text.contains(TARGET) {
            diagnostic(
                &mut missing,
                path,
                "documented acceptance example target is missing",
            );
        }
        if !example_targets(&text) {
            diagnostic(
                &mut missing,
                path,
                "acceptance example target must match the documented example convention",
            );
        }
    }
    for (path, _) in PARITY_STATUSES {
        let text = read(&root.join(path))?;
        if mode.is_omission(&parity, Path::new(path), &text) {
            continue;
        }
        if !text.contains("humanHandoff")
            || !(text.contains("Implemented") || text.contains("已实现"))
        {
            diagnostic(
                &mut missing,
                path,
                "human-facing MCP projection status is stale",
            );
        }
        let latest = latest_implemented(root)?;
        if let Some(latest) = latest.as_deref() {
            required(
                &mut missing,
                path,
                &text,
                &[latest],
                "current implementation baseline omits",
            );
        }
        let status = if locale(Path::new(path)) == 1 {
            "已实现"
        } else {
            "Implemented"
        };
        required(
            &mut missing,
            path,
            &text,
            &[status],
            "current implementation baseline omits",
        );
    }
    for path in [
        "docs/operations/README.md",
        "docs/operations/README.zh-CN.md",
        "docs/operations/README.ja.md",
    ] {
        let text = read(&root.join(path))?;
        if text
            .match_indices('v')
            .any(|(start, _)| version_tail(&text[start..]).is_some())
        {
            diagnostic(
                &mut missing,
                path,
                "operations baseline must not hard-code a release version",
            );
        }
    }
    for path in [
        "docs/reference/contract-fields.md",
        "docs/reference/contract-fields.zh-CN.md",
        "docs/reference/contract-fields.ja.md",
    ] {
        required(
            &mut missing,
            path,
            &read(&root.join(path))?,
            &["Implemented", "Partial", "External", "Contract", "Summary"],
            "Contract/Summary field mapping omits",
        );
    }
    for (path, markers) in FEATURE_DOCS {
        required(
            &mut missing,
            path,
            &read(&root.join(path))?,
            markers,
            "amendment/environment-drift guidance omits",
        );
    }
    for phrase in [
        "WI-03 至 WI-38",
        "WI-36 已在本地验收",
        "WI-35 负责",
        "internal progress plan",
        "development checkout",
    ] {
        if public.contains(phrase) {
            missing.push(format!(
                "public documentation contains internal phrase: {phrase}"
            ));
        }
    }
    if public.lines().any(|line| {
        let line = match mode {
            ReaderMode::Runtime => line.trim(),
            ReaderMode::ColdCompatibility => line.trim_matches(python_whitespace),
        };
        line == "ai-cockpit mcp"
    }) {
        missing.push(
            "public documentation contains repository-less ai-cockpit mcp command".to_owned(),
        );
    }
    Ok(missing)
}

pub fn check(root: &Path, mode: ReaderMode) -> Result<()> {
    let checkout = markdown_inventory::checkout(root)?;
    let Some(observation) = checkout else {
        return check_with_roles(root, mode, &[]);
    };
    if projection_digest(&observation.records)? != REVIEWED_STRUCTURAL_PROJECTION {
        return check_with_roles(root, mode, &[]);
    }
    check_with_roles(root, mode, &observation.records)?;
    if markdown_inventory::checkout(root)?.as_ref() != Some(&observation) {
        return Err(io::Error::other("Markdown checkout changed during validation").into());
    }
    Ok(())
}

pub fn check_exported_source(root: &Path, records: &[(String, Vec<u8>)]) -> Result<()> {
    let reviewed = if projection_digest(records)? == REVIEWED_STRUCTURAL_PROJECTION {
        records
    } else {
        &[]
    };
    check_with_roles(root, ReaderMode::ColdCompatibility, reviewed)
}

fn check_with_roles(root: &Path, mode: ReaderMode, reviewed: &[SourceRecord]) -> Result<()> {
    let mut missing = scan(root, mode, reviewed, |message| println!("{message}"))?;
    publication_rules::check(root, &mut missing);
    if matches!(mode, ReaderMode::Runtime) {
        documentation_test_references::check(root, &mut missing);
    }
    if !missing.is_empty() {
        return Err(ReaderError::Findings(missing.join("\n")));
    }
    crate::resource_finalization_documents::check_current_documents(root)
        .map_err(ReaderError::Findings)?;
    let release = current_release_documentation::check(root, || {
        Err("release declaration requires verification of the original close inputs".to_owned())
    })
    .map_err(ReaderError::Findings)?;
    println!("{}", release.message());
    Ok(())
}

fn missing_markdown_links<'a>(parent: &Path, mut text: &'a str) -> Vec<&'a str> {
    let mut missing = Vec::new();
    while let Some((_, after_open)) = text.split_once('[') {
        let Some((label, after_label)) = after_open.split_once(']') else {
            break;
        };
        text = after_label;
        if label.is_empty() {
            continue;
        }
        let Some(destination) = after_label.strip_prefix('(') else {
            continue;
        };
        let Some((target, remainder)) = destination.split_once(')') else {
            break;
        };
        if target.is_empty() {
            continue;
        }
        text = remainder;
        if ["http://", "https://", "#", "mailto:"]
            .iter()
            .any(|prefix| target.starts_with(prefix))
        {
            continue;
        }
        let target = target.split_once('#').map_or(target, |(path, _)| path);
        let path = if parent.as_os_str().is_empty() {
            Path::new(".").join(target)
        } else {
            parent.join(target)
        };
        if !path.exists() {
            missing.push(target);
        }
    }
    missing
}

pub fn source_only_terminal_records_unavailable(repository: &Path) -> bool {
    let governance = repository.join(".ai");
    let metadata = match fs::symlink_metadata(&governance) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return false;
    }
    let entries = match fs::read_dir(&governance) {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let name = entry.file_name();
        if name != "README.md" && name != "glossary.md" {
            return false;
        }
        let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
            return false;
        };
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod markdown_link_tests {
    use super::{
        HistoricalParityPolicy, ReaderMode, missing_markdown_links, read_frontmatter,
        source_only_terminal_records_unavailable,
    };
    use std::fs;
    use std::path::Path;

    #[test]
    fn classifies_only_empty_and_guide_only_source_layouts() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let guides = root.join(".ai");
        assert!(source_only_terminal_records_unavailable(root));
        fs::create_dir(&guides).unwrap();
        assert!(source_only_terminal_records_unavailable(root));
        fs::write(guides.join("README.md"), "fixture guide\n").unwrap();
        fs::write(guides.join("glossary.md"), "fixture glossary\n").unwrap();
        assert!(source_only_terminal_records_unavailable(root));
        fs::write(guides.join("other-guide.md"), "not a guide entry\n").unwrap();
        assert!(!source_only_terminal_records_unavailable(root));
    }

    #[test]
    fn current_collaboration_tables_cite_existing_rust_declarations() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut findings = Vec::new();
        super::documentation_test_references::check(&root, &mut findings);
        assert!(findings.is_empty(), "{findings:#?}");
    }

    #[test]
    fn keeps_legacy_target_matching_skip_rules_and_order() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("present.md"), "").unwrap();
        let text = "[a](https://example.invalid) [b](mailto:x) [c](#x) [d](present.md#x) \
                    [](not-a-match.md) [e](missing.md#section) [f](missing.md) \
                    [nested [label](another.md) [g]() [h](last.md)";
        assert_eq!(
            missing_markdown_links(root.path(), text),
            ["missing.md", "missing.md", "another.md", "last.md"]
        );
        assert!(missing_markdown_links(Path::new(""), "[a](#x)").is_empty());
    }

    #[test]
    fn core_frontmatter_names_one_registered_gate_without_claiming_a_result() {
        let base = "author: fixture\ntitle: Notes\ndescription: fixture\naudience: [maintainer]\nstatus: draft\nauthority: example\n";
        for path in [
            "README.md",
            "docs/current/README.zh-CN.md",
            "docs/work-items/README.md",
        ] {
            for (declaration, valid) in [
                ("verificationGate: docs_acceptance\n", true),
                ("", false),
                ("verificationGate: documentation-acceptance\n", false),
                ("verificationGate: passed\n", false),
                ("verificationGate: pending\n", false),
                (
                    "verificationGate: docs_acceptance\nverificationGate: docs_acceptance\n",
                    false,
                ),
                ("lastVerifiedBy: documentation-acceptance\n", false),
                (
                    "verificationGate: docs_acceptance\nlastVerifiedBy: pending\n",
                    false,
                ),
            ] {
                let document = format!("---\n{base}{declaration}---\n");
                let mut findings = Vec::new();
                assert!(read_frontmatter(
                    Path::new(path),
                    &document,
                    &mut findings,
                    ReaderMode::Runtime,
                ));
                assert_eq!(
                    findings.is_empty(),
                    valid,
                    "{path} {declaration:?}: {findings:?}"
                );
            }
        }
    }

    #[test]
    fn work_item_directory_does_not_exempt_authored_docs() {
        for (name, diagnosis) in [
            (
                "docs/work-items/README.md",
                "missing required Core documentation frontmatter",
            ),
            (
                "docs/work-items/nested/guide.ja.md",
                "missing required Core documentation frontmatter",
            ),
            (
                "docs/work-items/WI-1230.zh-CN.md",
                "missing required Work Item frontmatter",
            ),
        ] {
            let mut findings = Vec::new();
            assert!(read_frontmatter(
                Path::new(name),
                "# Navigation",
                &mut findings,
                ReaderMode::Runtime,
            ));
            assert_eq!(findings.len(), 1, "{name}: {findings:?}");
            assert!(findings[0].ends_with(diagnosis), "{findings:?}");
        }
        let projection = "---\nauthor: Ray\ntitle: Work\ndescription: A recorded task\naudience: agent\nstatus: implemented\nauthority: example\nlastVerifiedBy: fixture\nworkItemId: WI-1230\n---\n";
        let mut findings = Vec::new();
        let path = Path::new("docs/work-items/WI-1230.md");
        assert!(read_frontmatter(
            path,
            projection,
            &mut findings,
            ReaderMode::Runtime
        ));
        assert!(findings.is_empty(), "{findings:?}");
        assert!(super::work_item_frontmatter_findings(path, projection).is_empty());
    }

    #[test]
    fn authored_frontmatter_reports_missing_fields_and_unterminated_delimiters() {
        for (path, frontmatter) in [
            (
                "docs/reference/reader-notes.md",
                "---\nauthor: fixture\ntitle: Notes\naudience: [maintainer]\nstatus: current\nauthority: example\nverificationGate: docs_acceptance\n---\n# Notes\n",
            ),
            (
                "docs/work-items/WI-1230.md",
                "---\nauthor: fixture\ntitle: Notes\naudience: agent\nstatus: implemented\nauthority: example\nlastVerifiedBy: fixture\nworkItemId: WI-1230\n---\n# Notes\n",
            ),
        ] {
            let mut findings = Vec::new();
            assert!(read_frontmatter(
                Path::new(path),
                frontmatter,
                &mut findings,
                ReaderMode::Runtime,
            ));
            assert_eq!(findings, [format!("{path}: missing description:")]);
        }

        let path = Path::new("docs/reference/reader-notes.md");
        let mut findings = Vec::new();
        assert!(!read_frontmatter(
            path,
            "---\ntitle: Notes\n",
            &mut findings,
            ReaderMode::Runtime,
        ));
        assert_eq!(
            findings,
            ["docs/reference/reader-notes.md: malformed frontmatter delimiters"]
        );
    }

    #[test]
    fn source_documentation_uses_core_editorial_scope() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        super::check(&root, ReaderMode::Runtime).unwrap();
    }

    #[test]
    fn current_editorial_frontmatter_rejects_missing_and_mixed_fields() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = Path::new("docs/reference/source-file-budget.md");
        let real = super::read(&root.join(path)).unwrap();
        let mut findings = Vec::new();
        assert!(read_frontmatter(
            path,
            &real,
            &mut findings,
            ReaderMode::Runtime
        ));
        assert!(findings.is_empty(), "{findings:?}");

        let (_, body) = real[4..].split_once("\n---\n").unwrap();
        for (text, expected) in [
            (
                body.to_owned(),
                "missing required Core documentation frontmatter",
            ),
            (
                real.replace("status: current", "status: passed"),
                "documentation lifecycle value",
            ),
            (
                real.replace("status: current", "status: current\nstatus: retired"),
                "documentation lifecycle value",
            ),
            (
                real.replace("contributor, maintainer, reviewer", "contributor, wrong"),
                "known reader roles",
            ),
            (
                real.replace(
                    "contributor, maintainer, reviewer",
                    "contributor, contributor",
                ),
                "repeat a reader role",
            ),
            (
                real.replace(
                    "audience: [contributor, maintainer, reviewer]",
                    "audience: []",
                ),
                "known reader roles",
            ),
            (
                real.replace("status: current", "audience: [maintainer]\nstatus: current"),
                "appear exactly once",
            ),
        ] {
            findings.clear();
            assert!(read_frontmatter(
                path,
                &text,
                &mut findings,
                ReaderMode::Runtime
            ));
            assert!(
                findings.iter().any(|finding| finding.contains(expected)),
                "{findings:?}"
            );
        }

        let policy = HistoricalParityPolicy::built_in().unwrap();
        let historical = Path::new("docs/reference/reference-parity.md");
        let stub = super::read(&root.join(historical)).unwrap();
        assert!(ReaderMode::Runtime.is_omission(&policy, historical, &stub));
        assert!(super::editorial_scope::registered_historical_omission(
            historical
        ));
        assert!(!super::editorial_scope::registered_historical_omission(
            path
        ));
        assert!(!ReaderMode::Runtime.is_omission(
            &policy,
            historical,
            &(stub + "\n# Additional policy\n")
        ));
    }

    #[test]
    fn reads_localized_scalars_without_interpreting_markdown_or_yaml() {
        use super::{MarkdownFrontmatter, frontmatter_scalars, markdown_frontmatter};
        use std::collections::BTreeMap;

        for (title, description) in [
            ("Reader notes", "Read: first"),
            ("読者向けノート", "最初に: 読む"),
            ("读者说明", "阅读: 从这里开始"),
        ] {
            let text = format!(
                "---\nworkItemId: WI-999-fixture\ntitle: {title}\ndescription: {description}\nstatus: draft\n  status: nested\nstatus: ready\nnotes:\nlastVerifiedBy:  Example Writer  \n---\nstatus: body\n"
            );
            let MarkdownFrontmatter::Scalars(head) = markdown_frontmatter(&text) else {
                panic!("synthetic scalar header was not read");
            };
            let rows = frontmatter_scalars(head, ReaderMode::ColdCompatibility)
                .collect::<BTreeMap<_, _>>();
            assert_eq!(
                rows,
                BTreeMap::from([
                    ("workItemId", "WI-999-fixture"),
                    ("title", title),
                    ("description", description),
                    ("status", "ready"),
                    ("notes", ""),
                    ("lastVerifiedBy", "Example Writer"),
                ])
            );
            assert_eq!(
                frontmatter_scalars(head, ReaderMode::Runtime)
                    .filter(|(key, _)| *key == "status")
                    .collect::<Vec<_>>(),
                [("status", "draft"), ("status", "ready")]
            );
        }
        assert_eq!(
            markdown_frontmatter("# Notes\n"),
            MarkdownFrontmatter::Missing
        );
        assert_eq!(
            markdown_frontmatter("---\ntitle: Notes\n"),
            MarkdownFrontmatter::Unterminated
        );
    }

    #[test]
    fn preserves_cold_outer_whitespace_without_relaxing_the_runtime_policy() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let policy = HistoricalParityPolicy::built_in().unwrap();
        for name in [
            "reference-parity.md",
            "reference-parity.zh-CN.md",
            "reference-parity.ja.md",
        ] {
            let path = Path::new("docs/reference").join(name);
            let declaration = super::read(&root.join(&path)).unwrap();
            let record = format!("\u{1f}{}\u{1f}", declaration.trim());
            assert!(ReaderMode::ColdCompatibility.is_omission(&policy, &path, &record));
            assert!(!ReaderMode::Runtime.is_omission(&policy, &path, &record));
        }
        let path = Path::new("docs/work-items/WI-999-fixture.zh-CN.md");
        let document = "---\nauthor: fixture\ntitle: 冷路径\ndescription: synthetic\naudience: example\nstatus: draft\nauthority: example\nlastVerifiedBy: fixture\nworkItemId: \u{1f}WI-999-fixture\u{1f}\n---\n";
        let mut cold = Vec::new();
        assert!(read_frontmatter(
            path,
            document,
            &mut cold,
            ReaderMode::ColdCompatibility
        ));
        assert!(cold.is_empty());
        let mut runtime = Vec::new();
        assert!(read_frontmatter(
            path,
            document,
            &mut runtime,
            ReaderMode::Runtime
        ));
        assert_eq!(
            runtime,
            ["docs/work-items/WI-999-fixture.zh-CN.md: workItemId must be exactly WI-999-fixture"]
        );
    }
}

#[cfg(test)]
mod native_acceptance_examples {
    #[test]
    fn target_validation_follows_native_examples_and_rejects_bad_arguments() {
        use super::example_targets;

        assert!(example_targets(
            r#""$COCKPIT_RELEASE_BIN" adopter-acceptance \
          --target aarch64-apple-darwin
cockpit-release adopter-upgrade-acceptance --target aarch64-apple-darwin"#
        ));
        assert!(!example_targets(
            "cockpit-release adopter-upgrade-acceptance --target x86_64-apple-darwin"
        ));
        assert!(!example_targets(
            "cockpit-release adopter-acceptance --target aarch64-apple-darwin --target aarch64-apple-darwin"
        ));
        assert!(!example_targets(
            "cockpit-release adopter-acceptance --target"
        ));
    }
}

#[cfg(test)]
mod current_release_declaration_tests {
    use super::*;

    #[test]
    fn source_only_distinguishes_unreleased_checkout_from_unsubstantiated_release() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            current_release_documentation::check(root.path(), || panic!("no release declared"))
                .unwrap(),
            current_release_documentation::Status::NotReleased
        );
        let docs = root.path().join("docs/release");
        fs::create_dir_all(&docs).unwrap();
        fs::write(
            docs.join("current-release.json"),
            b"{\"status\":\"passed\"}\n",
        )
        .unwrap();
        assert!(
            current_release_documentation::check(root.path(), || {
                Err("no verified release evidence".to_owned())
            })
            .unwrap_err()
            .contains("no verified release evidence")
        );
    }
}

#[cfg(test)]
mod source_role_tests {
    use super::*;

    #[test]
    fn exact_raw_version_only_and_engineering_always_checked() {
        let bytes = b"review\n";
        for (name, expected) in [
            ("evidence.md", true),
            ("README.md", false),
            ("docs/guide.md", false),
        ] {
            let records = [(name.to_owned(), bytes.to_vec())];
            let path = Path::new(name);
            assert_eq!(structural_only(path, bytes, &records), expected);
            assert!(!structural_only(path, b"review\r\n", &records));
            assert!(!structural_only(path, bytes, &[]));
            assert!(!structural_only(Path::new("other.md"), bytes, &records));
            let mut missing = vec![];
            read_frontmatter(
                path,
                "review\n",
                &mut missing,
                ReaderMode::ColdCompatibility,
            );
            assert_eq!(missing.len(), 1);
            assert!(missing[0].contains("missing required Core documentation frontmatter"));
        }
    }

    #[test]
    fn candidate_records_do_not_establish_the_reviewed_role() {
        let mut records = vec![
            ("one.md".to_owned(), b"one\n".to_vec()),
            ("two.md".to_owned(), b"two\n".to_vec()),
        ];
        let digest = projection_digest(&records).unwrap();
        assert_ne!(digest, REVIEWED_STRUCTURAL_PROJECTION);
        assert_ne!(projection_digest(&records[..1]).unwrap(), digest);
        records.reverse();
        assert_ne!(projection_digest(&records).unwrap(), digest);
    }
}
