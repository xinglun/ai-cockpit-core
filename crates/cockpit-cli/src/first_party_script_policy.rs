use crate::repository_precheck::private_prepolicy_trace as prepolicy;
mod native_interpreter;
mod source_budget;

use anyhow::{Context, Result, bail};
use clap::Parser;
use cockpit_repository::rust_source_comment_and_doc_ranges;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[derive(Debug, Parser)]
struct PolicyCommand {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    base: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    require_green_file_sizes: bool,
}

pub(crate) const SOURCE_BUDGET_EXIT: i32 = 3;

#[derive(Debug)]
struct SourceBudgetExceeded(Vec<String>);

impl std::fmt::Display for SourceBudgetExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "🔴 source file budget exceeded; split by responsibility and rerun this gate in the same work item: {}",
            self.0.join("; ")
        )
    }
}

impl std::error::Error for SourceBudgetExceeded {}

pub fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let input = std::iter::once(OsString::from("__first-party-script-policy")).chain(arguments);
    let options = match PolicyCommand::try_parse_from(input) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return error.exit_code();
        }
    };
    if let Err(error) = check_source_policy(
        &options.repo,
        &options.base,
        &options.head,
        options.require_green_file_sizes,
    ) {
        eprintln!("{error:#}");
        return if error.is::<SourceBudgetExceeded>() {
            SOURCE_BUDGET_EXIT
        } else {
            1
        };
    }
    println!(
        "first-party Python and shell source policy passed; Rust comment policy passed; YAML comment policy passed"
    );
    0
}

#[derive(Clone)]
struct TreeEntry {
    mode: String,
    object_id: String,
    byte_size: usize,
}

pub(crate) fn reject_retired_gate_entries(
    manifest: &cockpit_verification::gate_plan::GateManifest,
) -> Result<()> {
    for gate in &manifest.gates {
        if let Some(program) = gate.command.first()
            && is_script_path(program.as_bytes())
        {
            bail!(
                "retired shell gate entry {:?} in gate {:?}; use the registered native entry",
                program,
                gate.id,
            );
        }
    }
    Ok(())
}

pub fn enforce_committed_source_policy(repository: &Path, base: &str, head: &str) -> Result<()> {
    check_source_policy(repository, base, head, false)
}

fn check_source_policy(
    repository: &Path,
    base: &str,
    head: &str,
    require_green_file_sizes: bool,
) -> Result<()> {
    let base_commit = prepolicy::simple(14, || resolve_commit(repository, base))?;
    let head_commit = prepolicy::simple(15, || resolve_commit(repository, head))?;
    if !run_git(
        repository,
        &["merge-base", "--is-ancestor", &base_commit, &head_commit],
    )?
    .status
    .success()
    {
        bail!("Rust-only source check requires an explicit ancestor base commit")
    }
    let baseline = prepolicy::simple(16, || tree(repository, &base_commit))?;
    let current = prepolicy::simple(17, || tree(repository, &head_commit))?;
    let retained_core_budget = cockpit_core::core_source_file_budget::requires_core_size_policy(
        is_core_source(&baseline),
        is_core_source(&current),
    );
    if retained_core_budget {
        prepolicy::simple(18, || {
            inspect_source_file_budgets(&current, require_green_file_sizes)
        })?;
    }
    let baseline_script_blobs =
        prepolicy::simple(19, || baseline_script_blobs(repository, &baseline))?;
    let mut findings = BTreeSet::<Vec<u8>>::new();
    for (path, entry) in &current {
        let fixture = is_test_data_path(path);
        if fixture && !is_executable(&entry.mode) {
            continue;
        }
        if is_script_path(path) {
            findings.insert(path.clone());
            continue;
        }
        if is_executable(&entry.mode) && has_python_or_shell_shebang(repository, &entry.object_id)?
        {
            findings.insert(path.clone());
            continue;
        }
        if fixture || is_documentation_path(path) {
            continue;
        }
        if baseline_script_blobs.contains(&entry.object_id) {
            findings.insert(path.clone());
            continue;
        }
        if is_declarative_path(path) || is_native_source_path(path) {
            continue;
        }
        if has_python_or_shell_shebang(repository, &entry.object_id)? {
            findings.insert(path.clone());
        }
    }
    let renames = prepolicy::simple(20, || renamed_paths(repository, &base_commit, &head_commit))?;
    for (old_path, new_path) in &renames {
        if is_script_path(old_path)
            && !is_test_data_path(new_path)
            && !is_documentation_path(new_path)
        {
            findings.insert(new_path.clone());
        }
    }
    if findings.is_empty() {
        prepolicy::simple(21, || {
            reject_core_manifest_script_commands(repository, &current)
        })?;
        prepolicy::simple(22, || inspect_yaml_source_comments(repository, &current))?;
        if retained_core_budget {
            prepolicy::simple(23, || inspect_toml_source_comments(repository, &current))?;
        }
        return prepolicy::simple(24, || {
            inspect_rust_source(repository, &current, retained_core_budget)
        });
    }
    let paths = findings
        .iter()
        .map(|path| escape_path(path))
        .collect::<Vec<_>>()
        .join(", ");
    if findings.iter().any(|path| baseline.contains_key(path)) {
        bail!(
            "inherited first-party Python or shell script detected in candidate {head_commit}: {paths}"
        );
    }
    bail!(
        "new first-party Python or shell script detected between {base_commit} and {head_commit}: {paths}"
    )
}

fn inspect_source_file_budgets(
    current: &BTreeMap<Vec<u8>, TreeEntry>,
    require_green: bool,
) -> Result<()> {
    use source_budget::Level;
    let mut errors = Vec::new();
    let mut warnings = 0_usize;
    for (path, entry) in current {
        let Some(budget) = source_budget::measure(path, entry.byte_size) else {
            continue;
        };
        let name = || escape_path(path);
        if !regular_source(entry) {
            errors.push(format!("{} must be a regular committed file", name()));
            continue;
        }
        match budget.level {
            Level::Green => {}
            Level::Yellow if require_green => errors.push(format!(
                "{} ({}): {} bytes; release requires green <= {} bytes",
                name(),
                budget.class.label(),
                entry.byte_size,
                budget.green_max
            )),
            Level::Yellow => {
                warnings += 1;
                eprintln!(
                    "🟡 source file budget: {} ({}): {} bytes, {} bytes remaining of {}",
                    name(),
                    budget.class.label(),
                    entry.byte_size,
                    budget.maximum - entry.byte_size,
                    budget.maximum
                );
            }
            Level::Red => errors.push(format!(
                "{} ({}): {} bytes, exceeds {} by {} bytes; green target <= {} bytes",
                name(),
                budget.class.label(),
                entry.byte_size,
                budget.maximum,
                entry.byte_size - budget.maximum,
                budget.green_max
            )),
        }
    }
    if !errors.is_empty() {
        return Err(SourceBudgetExceeded(errors).into());
    }
    if warnings == 0 {
        eprintln!("🟢 source file budgets met");
    }
    Ok(())
}

fn is_core_source(tree: &BTreeMap<Vec<u8>, TreeEntry>) -> bool {
    cockpit_core::core_source_file_budget::is_committed_core_source(|path| {
        tree.get(path.as_bytes()).is_some_and(regular_source)
    })
}

fn reject_core_manifest_script_commands(
    repository: &Path,
    current: &BTreeMap<Vec<u8>, TreeEntry>,
) -> Result<()> {
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
    if !is_core_source(current) {
        return Ok(());
    }
    reject_ambiguous_workflow_structure(repository, current)?;
    let entry = current
        .get(MANIFEST.as_bytes())
        .context("Rust-only policy requires the first-party gate manifest in the candidate tree")?;
    if !regular_source(entry) {
        bail!("Rust-only policy requires a regular committed file: {MANIFEST}");
    }
    let blob = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
    if !blob.status.success() {
        bail!("Rust-only policy could not read committed {MANIFEST}");
    }
    let manifest: cockpit_verification::gate_plan::GateManifest =
        serde_json::from_slice(&blob.stdout).with_context(|| format!("parse {MANIFEST}"))?;
    for gate in manifest.gates {
        let mut args = gate.command.iter().map(String::as_str);
        let native = matches!(
            (args.next(), args.next()),
            (
                Some("cargo"),
                Some("build" | "check" | "clippy" | "fmt" | "run" | "test")
            ) | (
                Some("ai-cockpit"),
                Some("__governance-integrity-source-only")
            )
        );
        if !native {
            bail!(
                "Rust-only policy requires a declared native execution entry for first-party gate {:?} in {MANIFEST}",
                gate.id
            );
        }
    }
    Ok(())
}

fn reject_ambiguous_workflow_structure(
    repository: &Path,
    current: &BTreeMap<Vec<u8>, TreeEntry>,
) -> Result<()> {
    use cockpit_verification::workflow_structure::{
        BYTE_LIMIT, WorkflowFile, validate_workflow_structure,
    };
    let declared_rust = current
        .get(b"rust-toolchain.toml".as_slice())
        .map(|entry| -> Result<String> {
            if !regular_source(entry) || entry.byte_size > BYTE_LIMIT {
                bail!("Rust toolchain declaration must be a bounded regular committed file");
            }
            let blob = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
            if !blob.status.success() || blob.stdout.len() != entry.byte_size {
                bail!("could not read the committed Rust toolchain declaration");
            }
            let text = std::str::from_utf8(&blob.stdout)
                .context("Rust toolchain declaration must be UTF-8")?;
            let document: toml::Value =
                toml::from_str(text).context("parse committed Rust toolchain declaration")?;
            let channel = document
                .get("toolchain")
                .and_then(|toolchain| toolchain.get("channel"))
                .and_then(toml::Value::as_str)
                .context("committed Rust toolchain declaration is missing its channel")?;
            let mut segments = channel.split('.');
            for _ in 0..3 {
                if !segments.next().is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())) {
                    bail!("committed Rust toolchain channel must be pinned to an exact numeric version");
                }
            }
            if segments.next().is_some() {
                bail!("committed Rust toolchain channel must be pinned to an exact numeric version");
            }
            Ok(channel.to_owned())
        })
        .transpose()?;
    for (path, entry) in current {
        let file = if path == b".github/workflows/release-verification.yml" {
            WorkflowFile::ReleaseVerification
        } else if path.starts_with(b".github/workflows/")
            && (has_extension(path, b"yml") || has_extension(path, b"yaml"))
        {
            WorkflowFile::Workflow
        } else if path.starts_with(b".github/actions/")
            && matches!(
                path.rsplit(|byte| *byte == b'/').next(),
                Some(b"action.yml" | b"action.yaml")
            )
        {
            WorkflowFile::CompositeAction
        } else {
            continue;
        };
        let name = escape_path(path);
        if !regular_source(entry) || entry.byte_size > BYTE_LIMIT {
            bail!("Rust-only policy requires bounded regular workflow source: {name}");
        }
        let blob = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
        if !blob.status.success() || blob.stdout.len() != entry.byte_size {
            bail!("Rust-only policy could not read the committed workflow: {name}");
        }
        let yaml = std::str::from_utf8(&blob.stdout)
            .with_context(|| format!("Rust-only policy requires UTF-8 workflow source: {name}"))?;
        validate_workflow_structure(yaml, file, declared_rust.as_deref())
            .map_err(|error| anyhow::anyhow!("Rust-only workflow structure {name}: {error}"))?;
    }
    Ok(())
}

fn inspect_yaml_source_comments(
    repository: &Path,
    current: &BTreeMap<Vec<u8>, TreeEntry>,
) -> Result<()> {
    use cockpit_verification::workflow_structure::BYTE_LIMIT;
    use cockpit_verification::yaml_source_comments::yaml_comment_lines;

    let mut violations = Vec::new();
    for (path, entry) in current {
        if !(has_extension(path, b"yml") || has_extension(path, b"yaml"))
            || (!path.starts_with(b".github/")
                && (is_test_data_path(path) || is_documentation_path(path)))
        {
            continue;
        }
        let name = escape_path(path);
        if !regular_source(entry) || entry.byte_size > BYTE_LIMIT {
            bail!("YAML comment policy requires bounded regular committed YAML source: {name}");
        }
        let blob = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
        if !blob.status.success() || blob.stdout.len() != entry.byte_size {
            bail!("YAML comment policy could not read committed source: {name}");
        }
        let source = std::str::from_utf8(&blob.stdout)
            .with_context(|| format!("YAML comment policy requires UTF-8 source: {name}"))?;
        let lines = yaml_comment_lines(source).map_err(|error| {
            anyhow::anyhow!("YAML comment policy could not analyze {name}: {error}")
        })?;
        violations.extend(lines.into_iter().map(|line| format!("{name}:{line}")));
    }
    if !violations.is_empty() {
        bail!(
            "YAML source comment detected: {}; move explanations to project documentation",
            violations.join(", ")
        );
    }
    Ok(())
}

fn inspect_toml_source_comments(
    repository: &Path,
    current: &BTreeMap<Vec<u8>, TreeEntry>,
) -> Result<()> {
    use cockpit_verification::toml_source_comments::{TOML_SOURCE_BYTE_LIMIT, toml_comment_lines};

    let mut violations = Vec::new();
    for (path, entry) in current {
        if !has_extension(path, b"toml") || is_test_data_path(path) || is_documentation_path(path) {
            continue;
        }
        let name = escape_path(path);
        if !regular_source(entry) || entry.byte_size > TOML_SOURCE_BYTE_LIMIT {
            bail!("TOML comment policy requires bounded regular committed TOML source: {name}");
        }
        let blob = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
        if !blob.status.success() || blob.stdout.len() != entry.byte_size {
            bail!("TOML comment policy could not read committed source: {name}");
        }
        let source = std::str::from_utf8(&blob.stdout)
            .with_context(|| format!("TOML comment policy requires UTF-8 source: {name}"))?;
        let lines = toml_comment_lines(source).map_err(|error| {
            anyhow::anyhow!("TOML comment policy could not analyze {name}: {error}")
        })?;
        violations.extend(lines.into_iter().map(|line| format!("{name}:{line}")));
    }
    if !violations.is_empty() {
        bail!(
            "TOML source comment detected: {}; move explanations to project documentation",
            violations.join(", ")
        );
    }
    Ok(())
}

fn inspect_rust_source(
    repository: &Path,
    current: &BTreeMap<Vec<u8>, TreeEntry>,
    check_native_launches: bool,
) -> Result<()> {
    let mut findings = RustSourceFindings::default();
    if check_native_launches {
        inspect_core_rust_blobs(repository, current, &mut findings)?;
    } else {
        for (path, entry) in rust_source_entries(current) {
            let path = escape_path(path);
            if !regular_source(entry) {
                bail!("Rust comment policy requires regular committed source: {path}");
            }
            let after = read_rust_source(repository, entry, &path)?;
            findings.scan(&after, &path, false)?;
        }
    }
    findings.reject_violations()
}

fn rust_source_entries(
    current: &BTreeMap<Vec<u8>, TreeEntry>,
) -> impl Iterator<Item = (&[u8], &TreeEntry)> {
    current
        .iter()
        .filter(|(path, _)| has_extension(path, b"rs"))
        .map(|(path, entry)| (path.as_slice(), entry))
}

fn inspect_core_rust_blobs(
    repository: &Path,
    current: &BTreeMap<Vec<u8>, TreeEntry>,
    findings: &mut RustSourceFindings,
) -> Result<()> {
    use cockpit_git::{
        MAX_EXACT_BLOB_BATCH_BYTES, MAX_EXACT_BLOB_BATCH_OBJECTS, MAX_EXACT_BLOB_BYTES,
    };
    use std::time::{Duration, Instant};

    const _: () = assert!(MAX_EXACT_BLOB_BATCH_OBJECTS > 0);
    const _: () = assert!(MAX_EXACT_BLOB_BATCH_BYTES >= MAX_EXACT_BLOB_BYTES);
    let deadline =
        Instant::now() + Duration::from_secs(cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS);
    let mut entries = rust_source_entries(current).peekable();
    while let Some(&(path, entry)) = entries.peek() {
        if !regular_source(entry) {
            bail!(
                "Rust comment policy requires regular committed source: {}",
                escape_path(path)
            );
        }
        if entry.byte_size > MAX_EXACT_BLOB_BYTES {
            bail!(
                "Rust source exceeds the native launch inspection limit: {}",
                escape_path(path)
            );
        }
        let mut reads = Vec::new();
        let mut paths = Vec::new();
        let mut remaining_bytes = MAX_EXACT_BLOB_BATCH_BYTES;
        while let Some(&(path, entry)) = entries.peek() {
            if !regular_source(entry)
                || entry.byte_size > MAX_EXACT_BLOB_BYTES
                || entry.byte_size > remaining_bytes
                || reads.len() == MAX_EXACT_BLOB_BATCH_OBJECTS
            {
                break;
            }
            let _ = entries.next();
            remaining_bytes -= entry.byte_size;
            reads.push((entry.object_id.as_str(), entry.byte_size));
            paths.push(path);
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .context("Rust committed-source scan exceeded its deadline")?;
        let first = paths
            .first()
            .context("Rust committed-source batch is empty")?;
        let blobs = prepolicy::pair(25, prepolicy::git, || {
            cockpit_git::read_exact_blobs_bounded(repository, &reads, remaining)
        })
        .with_context(|| {
            format!(
                "Rust comment policy could not read committed batch starting at {}",
                escape_path(first)
            )
        })?;
        if blobs.len() != paths.len() {
            bail!("Rust committed-source batch did not return every requested blob");
        }
        for (path, bytes) in paths.into_iter().zip(blobs) {
            let path = escape_path(path);
            let source = std::str::from_utf8(&bytes)
                .with_context(|| format!("Rust comment policy requires UTF-8 source: {path}"))?;
            findings.scan(source, &path, true)?;
            if Instant::now() >= deadline {
                bail!("Rust committed-source scan exceeded its deadline");
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct RustSourceFindings {
    violations: Vec<String>,
    interpreter_launches: Vec<String>,
}

impl RustSourceFindings {
    fn scan(&mut self, source: &str, path: &str, check_native_launches: bool) -> Result<()> {
        for span in rust_source_comment_and_doc_ranges(source)
            .with_context(|| format!("Rust comment policy could not analyze {path}"))?
        {
            let text = comment_text(&source[span.clone()]);
            if exact_license_header(source, span.start, text) {
                continue;
            }
            let line = 1 + source.as_bytes()[..span.start]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count();
            self.violations.push(format!("{path}:{line}"));
        }
        if check_native_launches {
            let programs = native_interpreter::direct_interpreters(source).map_err(|error| {
                anyhow::anyhow!("Rust native launch policy could not analyze {path}: {error}")
            })?;
            self.interpreter_launches.extend(
                programs
                    .into_iter()
                    .map(|program| format!("{path} ({program})")),
            );
        }
        Ok(())
    }

    fn reject_violations(self) -> Result<()> {
        if !self.interpreter_launches.is_empty() {
            bail!(
                "first-party interpreter launch detected: {}; use a native Rust process fixture",
                self.interpreter_launches.join(", ")
            );
        }
        if !self.violations.is_empty() {
            bail!(
                "Rust source comment detected: {}; express behavior in names, types, and tests",
                self.violations.join(", ")
            );
        }
        Ok(())
    }
}

fn regular_source(entry: &TreeEntry) -> bool {
    matches!(entry.mode.as_str(), "100644" | "100755")
}

fn comment_text(text: &str) -> &str {
    if text.starts_with("//") {
        text.strip_suffix('\r').unwrap_or(text)
    } else {
        text
    }
}

fn exact_license_header(source: &str, offset: usize, comment: &str) -> bool {
    let prefix = &source[..offset];
    matches!(prefix, "" | "\u{feff}") && comment == "// SPDX-License-Identifier: MIT"
}

fn read_rust_source(repository: &Path, entry: &TreeEntry, path: &str) -> Result<String> {
    let output = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
    if !output.status.success() {
        bail!("Rust comment policy could not read committed source: {path}");
    }
    String::from_utf8(output.stdout)
        .with_context(|| format!("Rust comment policy requires UTF-8 source: {path}"))
}

fn resolve_commit(repository: &Path, revision: &str) -> Result<String> {
    let revision = format!("{revision}^{{commit}}");
    let output = run_git(
        repository,
        &["rev-parse", "--verify", "--end-of-options", &revision],
    )?;
    if !output.status.success() {
        bail!("Rust-only source check could not resolve its explicit Git base or head")
    }
    String::from_utf8(output.stdout)
        .context("Git commit identifier is not UTF-8")
        .map(|value| value.trim().to_owned())
}

fn tree(repository: &Path, commit: &str) -> Result<BTreeMap<Vec<u8>, TreeEntry>> {
    let output = run_git(
        repository,
        &["ls-tree", "-r", "-z", "--full-tree", "-l", commit],
    )?;
    if !output.status.success() {
        bail!("Rust-only source check could not read a committed Git tree")
    }
    let mut entries = BTreeMap::new();
    for record in output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|item| !item.is_empty())
    {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("Git tree entry has no path separator")?;
        let header = std::str::from_utf8(&record[..separator])
            .context("Git tree entry header is not UTF-8")?;
        let fields = header.split_ascii_whitespace().collect::<Vec<_>>();
        if fields.len() != 4 || fields[1] != "blob" {
            bail!("Git tree entry does not have the expected blob fields")
        }
        entries.insert(
            record[separator + 1..].to_vec(),
            TreeEntry {
                mode: fields[0].to_owned(),
                object_id: fields[2].to_owned(),
                byte_size: fields[3].parse().context("invalid committed blob size")?,
            },
        );
    }
    Ok(entries)
}

fn baseline_script_blobs(
    repository: &Path,
    baseline: &BTreeMap<Vec<u8>, TreeEntry>,
) -> Result<BTreeSet<String>> {
    let mut blobs = BTreeSet::new();
    for (path, entry) in baseline {
        if is_test_data_path(path) || is_documentation_path(path) {
            continue;
        }
        if is_script_path(path)
            || (is_executable(&entry.mode)
                && has_python_or_shell_shebang(repository, &entry.object_id)?)
        {
            blobs.insert(entry.object_id.clone());
        }
    }
    Ok(blobs)
}

fn renamed_paths(repository: &Path, base: &str, head: &str) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let output = run_git(
        repository,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames=50%",
            "--name-status",
            "-z",
            base,
            head,
        ],
    )?;
    if !output.status.success() {
        bail!("Rust-only source check could not compare the explicit Git trees")
    }
    let fields = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    let mut index = 0;
    while index < fields.len() {
        let status = fields[index];
        index += 1;
        if status
            .first()
            .is_some_and(|value| matches!(value, b'R' | b'C'))
        {
            if index + 1 >= fields.len() {
                bail!("Git rename record is incomplete")
            }
            result.push((fields[index].to_vec(), fields[index + 1].to_vec()));
            index += 2;
        } else {
            if index >= fields.len() {
                bail!("Git change record is incomplete")
            }
            index += 1;
        }
    }
    Ok(result)
}

fn has_python_or_shell_shebang(repository: &Path, object_id: &str) -> Result<bool> {
    let mut child = prepolicy::simple(32, || {
        Command::new("git")
            .arg("--no-replace-objects")
            .args(["cat-file", "blob", object_id])
            .current_dir(repository)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    })
    .context("start Git blob reader for Rust-only source check")?;
    let mut stdout = child.stdout.take().context("open Git blob reader output")?;
    let mut prefix = Vec::with_capacity(256);
    prepolicy::simple(33, || stdout.by_ref().take(256).read_to_end(&mut prefix))?;
    prepolicy::simple(34, || io::copy(&mut stdout, &mut io::sink()))
        .context("drain Git blob reader")?;
    if !prepolicy::pair(
        35,
        |r: &std::io::Result<std::process::ExitStatus>| match r {
            Ok(s) if s.success() => "ok",
            Ok(s) if s.code().is_some() => "nonzero",
            Ok(_) => "no_exit_code",
            Err(_) => "io_error",
        },
        || child.wait(),
    )
    .context("wait for Git blob reader")?
    .success()
    {
        bail!("Git could not read a committed source blob")
    }
    Ok(is_python_or_shell_shebang(&prefix))
}

fn is_python_or_shell_shebang(bytes: &[u8]) -> bool {
    let line = bytes
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    let Some(interpreter) = line.strip_prefix("#!") else {
        return false;
    };
    let mut words = interpreter.split_ascii_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    let candidate = if command_name(first) == "env" {
        words
            .find(|word| !word.starts_with('-') && !word.contains('='))
            .unwrap_or_default()
    } else {
        first
    };
    is_known_interpreter(&command_name(candidate).to_ascii_lowercase())
}

fn is_known_interpreter(name: &str) -> bool {
    name.starts_with("python")
        || [
            "sh",
            "bash",
            "dash",
            "ash",
            "zsh",
            "ksh",
            "mksh",
            "fish",
            "csh",
            "tcsh",
            "pwsh",
            "powershell",
        ]
        .contains(&name)
}

fn command_name(command: &str) -> &str {
    command.rsplit(['/', '\\']).next().unwrap_or(command)
}

fn is_script_path(path: &[u8]) -> bool {
    [
        b"py".as_slice(),
        b"pyw",
        b"sh",
        b"bash",
        b"zsh",
        b"ksh",
        b"mksh",
        b"fish",
        b"csh",
        b"tcsh",
        b"ps1",
        b"psm1",
        b"bat",
        b"cmd",
        b"command",
    ]
    .iter()
    .any(|extension| has_extension(path, extension))
}

fn is_test_data_path(path: &[u8]) -> bool {
    let mut components = path.split(|byte| *byte == b'/');
    if components.next() != Some(b"tests".as_slice()) {
        return false;
    }
    let data_dirs = [
        b"fixture".as_slice(),
        b"fixtures",
        b"data",
        b"testdata",
        b"test-data",
        b"snapshots",
    ];
    components.any(|component| data_dirs.contains(&component))
}

fn is_documentation_path(path: &[u8]) -> bool {
    path.starts_with(b"docs/")
        || path.starts_with(b"doc/")
        || [b"md".as_slice(), b"markdown", b"rst", b"adoc"]
            .iter()
            .any(|extension| has_extension(path, extension))
}

fn is_declarative_path(path: &[u8]) -> bool {
    [
        b"json".as_slice(),
        b"json5",
        b"jsonl",
        b"yaml",
        b"yml",
        b"toml",
        b"xml",
        b"csv",
        b"tsv",
        b"lock",
        b"ini",
        b"conf",
        b"properties",
    ]
    .iter()
    .any(|extension| has_extension(path, extension))
}

fn is_native_source_path(path: &[u8]) -> bool {
    [
        b"rs".as_slice(),
        b"c",
        b"h",
        b"cc",
        b"cpp",
        b"cxx",
        b"go",
        b"java",
        b"kt",
        b"kts",
        b"swift",
        b"cs",
        b"m",
        b"mm",
    ]
    .iter()
    .any(|extension| has_extension(path, extension))
}

fn has_extension(path: &[u8], extension: &[u8]) -> bool {
    let name = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    name[dot + 1..].eq_ignore_ascii_case(extension)
}

fn is_executable(mode: &str) -> bool {
    mode == "100755"
}

fn escape_path(path: &[u8]) -> String {
    path.iter()
        .flat_map(|byte| std::ascii::escape_default(*byte))
        .map(char::from)
        .collect()
}

fn run_git(repository: &Path, arguments: &[&str]) -> Result<Output> {
    let step = match arguments.first().copied() {
        Some("rev-parse") => 26,
        Some("merge-base") => 27,
        Some("ls-tree") => 28,
        Some("cat-file") => 29,
        Some("diff") => 30,
        _ => 31,
    };
    prepolicy::status(step, || {
        Command::new("git")
            .arg("--no-replace-objects")
            .args(arguments)
            .current_dir(repository)
            .stdin(Stdio::null())
            .output()
    })
    .context("run read-only Git source check")
}

#[cfg(test)]
mod tests {
    use super::enforce_committed_source_policy;
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Output};

    fn git(root: &Path, arguments: &[&str]) -> Output {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .output()
            .expect("synthetic Git command");
        assert!(
            output.status.success(),
            "git {:?}: {}",
            arguments,
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("synthetic repository directory");
        git(root.path(), &["init", "-q"]);
        git(root.path(), &["config", "user.name", "Policy fixture"]);
        git(
            root.path(),
            &["config", "user.email", "policy-fixture@example.invalid"],
        );
        fs::create_dir_all(root.path().join("src")).expect("Rust source directory");
        fs::write(root.path().join("src/lib.rs"), "pub fn fixture() {}\n")
            .expect("synthetic Rust source");
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "-qm", "synthetic base"]);
        root
    }

    fn add_and_commit(root: &Path, path: &str, bytes: &[u8]) {
        let destination = root.join(path);
        fs::create_dir_all(destination.parent().expect("file parent"))
            .expect("create synthetic path");
        fs::write(destination, bytes).expect("write synthetic file");
        git(root, &["add", path]);
        git(root, &["commit", "-qm", "synthetic change"]);
    }

    fn head(root: &Path) -> String {
        String::from_utf8(git(root, &["rev-parse", "HEAD"]).stdout)
            .expect("commit identifier")
            .trim()
            .to_owned()
    }

    #[test]
    fn rust_source_batches_match_single_reads_and_ignore_the_dirty_worktree() {
        let root = repository();
        for i in 0..=cockpit_git::MAX_EXACT_BLOB_BATCH_OBJECTS {
            let path = root.path().join(format!("src/unit-{i:04}.rs"));
            let source = if i == 0 || i == cockpit_git::MAX_EXACT_BLOB_BATCH_OBJECTS {
                "pub fn same_blob() {}\n// a committed comment\n"
            } else {
                "pub fn same_blob() {}\n"
            };
            fs::write(path, source).expect("write committed-source fixture");
        }
        git(root.path(), &["add", "src"]);
        git(
            root.path(),
            &["commit", "-qm", "synthetic batch boundaries"],
        );
        let before = super::tree(root.path(), &head(root.path())).expect("committed source tree");
        fs::write(
            root.path().join("src/unit-0000.rs"),
            "pub fn dirty_worktree_changed_this() {}\n",
        )
        .expect("dirty worktree cannot affect the committed scan");
        let single =
            super::inspect_rust_source(root.path(), &before, false).expect_err("single read");
        let batch = super::inspect_rust_source(root.path(), &before, true)
            .expect_err("committed batch read");
        assert_eq!(single.to_string(), batch.to_string());
        let issue = batch.to_string();
        assert!(issue.contains("src/unit-0000.rs:2"), "{issue}");
        assert!(
            issue.contains(&format!(
                "src/unit-{:04}.rs:2",
                cockpit_git::MAX_EXACT_BLOB_BATCH_OBJECTS
            )),
            "{issue}"
        );
    }

    #[test]
    fn newly_added_python_and_shell_paths_are_rejected() {
        for (path, body) in [
            ("tests/ci/new_check.py", b"print('fixture')\n".as_slice()),
            ("tests/ci/new_check.sh", b"#!/bin/sh\nprintf fixture\n"),
        ] {
            let root = repository();
            let base = head(root.path());
            add_and_commit(root.path(), path, body);
            let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
                .expect_err("new script must be rejected");
            assert!(format!("{error:#}").contains(path));
        }
    }

    #[test]
    fn executable_interpreter_fixtures_are_not_inert_source_data() {
        let root = repository();
        let base = head(root.path());
        let fixtures = [
            ("tests/fixtures/bash-probe.sh", b"#!/bin/bash\n".as_slice()),
            ("tests/fixtures/python-probe", b"#!/usr/bin/env python3\n"),
            (
                "tests/fixtures/powershell-probe.ps1",
                b"#!/usr/bin/env pwsh\n",
            ),
        ];
        for (path, bytes) in fixtures {
            add_and_commit(root.path(), path, bytes);
        }
        let data_head = head(root.path());
        assert!(enforce_committed_source_policy(root.path(), &base, &data_head).is_ok());

        for (path, _) in fixtures {
            git(root.path(), &["update-index", "--chmod=+x", "--", path]);
        }
        git(
            root.path(),
            &["commit", "-qm", "mark identical fixture bytes executable"],
        );
        let executable_head = head(root.path());
        let data_tree = super::tree(root.path(), &data_head).unwrap();
        let executable_tree = super::tree(root.path(), &executable_head).unwrap();
        for (path, _) in fixtures {
            let data = &data_tree[path.as_bytes()];
            let executable = &executable_tree[path.as_bytes()];
            assert_eq!(data.mode, "100644", "{path}");
            assert_eq!(executable.mode, "100755", "{path}");
            assert_eq!(data.object_id, executable.object_id, "{path}");
        }
        let error = enforce_committed_source_policy(root.path(), &data_head, &executable_head)
            .expect_err("the source gate must reject executable interpreter program fixtures");
        let message = format!("{error:#}");
        for (path, _) in fixtures {
            assert!(message.contains(path), "{message}");
        }
    }

    #[test]
    fn inherited_scripts_are_rejected_while_docs_configuration_and_fixture_data_are_allowed() {
        let root = repository();
        add_and_commit(
            root.path(),
            "tests/ci/legacy_helper.sh",
            b"#!/bin/sh\nprintf legacy\n",
        );
        let base = head(root.path());
        add_and_commit(
            root.path(),
            "docs/migration.md",
            b"#!/bin/sh\nRun python3 helper.py and shell commands in this example.\n",
        );
        add_and_commit(
            root.path(),
            "tests/fixtures/fixture.sh",
            b"#!/bin/sh\nprintf literal-fixture\n",
        );
        add_and_commit(
            root.path(),
            "tests/ci/fixture.json",
            br##"{"command":"python3 helper.py","example":"#!/bin/sh"}"##,
        );
        add_and_commit(
            root.path(),
            "tests/ci/policy-fixture.yml",
            b"steps:\n  - run: python3 helper.py\n",
        );
        add_and_commit(
            root.path(),
            "src/new.rs",
            b"#![allow(dead_code)]\nconst EXAMPLE: &str = \"#!/bin/sh\";\n",
        );
        let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("unchanged first-party helpers must be rejected");
        assert!(format!("{error:#}").contains("tests/ci/legacy_helper.sh"));
        git(root.path(), &["rm", "tests/ci/legacy_helper.sh"]);
        git(root.path(), &["commit", "-qm", "retire synthetic helper"]);
        assert!(enforce_committed_source_policy(root.path(), &base, &head(root.path())).is_ok());
    }

    #[test]
    fn cargo_metadata_is_allowed_and_other_first_party_interpreter_inputs_are_rejected() {
        let root = repository();
        let base = head(root.path());
        for (path, content) in [
            (
                "Cargo.toml",
                b"[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"
                    .as_slice(),
            ),
            (
                "Cargo.lock",
                b"version = 4\n\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
            ),
            ("src/new.rs", b"pub fn read_only() {}\n"),
        ] {
            add_and_commit(root.path(), path, content);
        }
        let rust_head = head(root.path());
        assert!(enforce_committed_source_policy(root.path(), &base, &rust_head).is_ok());

        for (path, content) in [
            (
                "tools/shell_probe",
                b"#!/bin/sh\nprintf fixture\n".as_slice(),
            ),
            ("tools/sample.ps1", b"Write-Output 'fixture'\n"),
            (
                "tools/powershell_probe",
                b"#!/usr/bin/env pwsh\nWrite-Output 'fixture'\n",
            ),
        ] {
            add_and_commit(root.path(), path, content);
        }
        let error = enforce_committed_source_policy(root.path(), &rust_head, &head(root.path()))
            .expect_err("new interpreter sources must be rejected");
        assert!(
            error
                .to_string()
                .ends_with(": tools/powershell_probe, tools/sample.ps1, tools/shell_probe"),
            "{error}"
        );
    }

    #[test]
    fn renamed_script_is_rejected() {
        let root = repository();
        add_and_commit(
            root.path(),
            "tools/check.sh",
            b"#!/bin/sh\nprintf 'the same helper'\n",
        );
        let base = head(root.path());
        git(root.path(), &["mv", "tools/check.sh", "tools/check.txt"]);
        fs::write(
            root.path().join("tools/check.txt"),
            b"#!/bin/sh\nprintf 'the same helper'\nprintf 'one changed line'\n",
        )
        .expect("modify renamed script");
        git(root.path(), &["add", "tools/check.txt"]);
        git(root.path(), &["commit", "-qm", "rename synthetic script"]);
        let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("renamed script must be rejected");
        assert!(format!("{error:#}").contains("tools/check.txt"));
    }

    #[test]
    fn extensionless_python_is_rejected_and_invalid_base_fails_closed() {
        let root = repository();
        let base = head(root.path());
        add_and_commit(
            root.path(),
            "tools/check",
            b"#!/usr/bin/env -S python3 -u\nprint('fixture')\n",
        );
        git(root.path(), &["update-index", "--chmod=+x", "tools/check"]);
        git(root.path(), &["commit", "--amend", "--no-edit"]);
        let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("interpreter script must be rejected");
        assert!(format!("{error:#}").contains("tools/check"));
        let error = enforce_committed_source_policy(root.path(), "missing-base", "HEAD")
            .expect_err("missing baseline must fail closed");
        assert!(format!("{error:#}").contains("resolve"));
    }

    #[test]
    fn core_toml_source_comments_fail_without_mistaking_strings_or_cargo_lock() {
        let root = repository();
        for path in cockpit_core::core_source_file_budget::IDENTITY_PATHS {
            add_and_commit(root.path(), path, b"[package]\n");
        }
        add_and_commit(
            root.path(),
            "tests/ci/repository_gate_manifest.json",
            include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
        );
        add_and_commit(
            root.path(),
            "Cargo.lock",
            b"# automatically generated lockfile\n",
        );
        add_and_commit(
            root.path(),
            ".cargo/audit-fixture.toml",
            b"[toolchain]\nchannel = \"fixture#tag\"\n",
        );
        let base = head(root.path());
        enforce_committed_source_policy(root.path(), &base, &base)
            .expect("comment-free Core fixture");
        add_and_commit(
            root.path(),
            ".cargo/audit-fixture.toml",
            b"[toolchain]\nchannel = \"fixture#tag\" # authored config comment\n",
        );
        let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("authored TOML comment");
        assert!(
            format!("{error:#}")
                .contains("TOML source comment detected: .cargo/audit-fixture.toml:2")
        );
    }

    #[test]
    fn committed_candidate_budget_flags_an_unchanged_large_core_file() {
        let root = repository();
        for path in [
            "crates/cockpit-cli/Cargo.toml",
            "crates/cockpit-verification/Cargo.toml",
        ] {
            add_and_commit(root.path(), path, b"[package]\n");
        }
        add_and_commit(root.path(), "docs/oversized.md", &vec![b'x'; 32 * 1024 + 1]);
        let base = head(root.path());
        add_and_commit(root.path(), "src/current.rs", b"pub fn current() {}\n");
        let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("unchanged oversized file must fail on the real source route");
        let message = format!("{error:#}");
        assert!(message.contains("🔴 source file budget"), "{message}");
        assert!(
            message.contains("docs/oversized.md")
                && message.contains("by 1 bytes")
                && message.contains("green target <= 26214 bytes")
                && message.contains("rerun this gate in the same work item"),
            "{message}"
        );
        git(root.path(), &["rm", "crates/cockpit-cli/Cargo.toml"]);
        git(root.path(), &["commit", "-qm", "remove identity marker"]);
        let removed = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("a Core baseline stays governed after a candidate removes a marker");
        assert!(format!("{removed:#}").contains("source file budget"));
        add_and_commit(root.path(), "docs/oversized.md", &vec![b'x'; 32 * 1024]);
        let candidate = super::tree(root.path(), &head(root.path())).expect("candidate tree");
        assert!(
            super::inspect_source_file_budgets(&candidate, false).is_ok(),
            "the exact maximum is only yellow in development"
        );
        let release = super::check_source_policy(root.path(), &base, &head(root.path()), true)
            .expect_err("release rejects even a yellow file");
        assert!(
            format!("{release:#}").contains("docs/oversized.md")
                && format!("{release:#}").contains("release requires green <= 26214 bytes")
        );
        add_and_commit(root.path(), "docs/oversized.md", &vec![b'x'; 26214]);
        super::check_source_policy(root.path(), &base, &head(root.path()), true)
            .expect("the exact green maximum permits release");
    }

    #[test]
    fn candidate_tree_rejects_unchanged_first_party_script() {
        let root = repository();
        add_and_commit(
            root.path(),
            "tools/inherited.sh",
            b"#!/bin/sh\nprintf inherited\n",
        );
        let base = head(root.path());
        add_and_commit(root.path(), "src/current.rs", b"pub fn current() {}\n");
        let error = enforce_committed_source_policy(root.path(), &base, &head(root.path()))
            .expect_err("the candidate tree cannot inherit a first-party script");
        assert!(format!("{error:#}").contains("tools/inherited.sh"));
    }

    #[test]
    fn release_policy_baseline_cannot_be_older_than_retired_script_removal() {
        let source = repository();
        add_and_commit(
            source.path(),
            "tests/release/version_consistency.sh",
            b"#!/bin/sh\nprintf retired\n",
        );
        let legacy_base = head(source.path());
        git(
            source.path(),
            &["rm", "tests/release/version_consistency.sh"],
        );
        git(
            source.path(),
            &["commit", "-qm", "retire version consistency script"],
        );
        let policy_baseline = head(source.path());

        let workflow_copy = tempfile::tempdir().expect("workflow checkout directory");
        git(
            source.path(),
            &[
                "worktree",
                "add",
                "--detach",
                workflow_copy.path().to_str().expect("workflow path"),
                &policy_baseline,
            ],
        );
        assert!(
            !workflow_copy
                .path()
                .join("tests/release/version_consistency.sh")
                .exists()
        );

        add_and_commit(
            source.path(),
            "docs/release-guide.md",
            b"Release instructions\n",
        );
        add_and_commit(source.path(), "tests/fixtures/release-input.json", b"{}\n");
        assert!(
            enforce_committed_source_policy(source.path(), &policy_baseline, &head(source.path()))
                .is_ok()
        );

        add_and_commit(
            source.path(),
            "tests/release/version_consistency.sh",
            b"#!/bin/sh\nprintf restored\n",
        );
        let error =
            enforce_committed_source_policy(source.path(), &policy_baseline, &head(source.path()))
                .expect_err("selected release source must not restore a retired script");
        assert!(format!("{error:#}").contains("tests/release/version_consistency.sh"));

        let error = enforce_committed_source_policy(source.path(), &policy_baseline, &legacy_base)
            .expect_err("release sources older than policy baseline must fail closed");
        assert!(format!("{error:#}").contains("ancestor"));
    }
}
