use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use thiserror::Error;

#[cfg(unix)]
mod scoped_presence;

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

enum ReadSetEntry {
    File(u64),
    Other,
    Missing,
}

trait BudgetInputs {
    fn entry(&self, root: &Path, relative: &str) -> io::Result<ReadSetEntry>;
    fn text(&self, root: &Path, relative: &str) -> Result<String>;
    fn guide(&self, path: &Path, relative: &str) -> Result<bool>;
}

struct PathInputs;

impl BudgetInputs for PathInputs {
    fn entry(&self, root: &Path, relative: &str) -> io::Result<ReadSetEntry> {
        match fs::symlink_metadata(root.join(relative)) {
            Ok(metadata) if metadata.file_type().is_file() => {
                Ok(ReadSetEntry::File(metadata.len()))
            }
            Ok(_) => Ok(ReadSetEntry::Other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ReadSetEntry::Missing),
            Err(error) => Err(error),
        }
    }

    fn text(&self, root: &Path, relative: &str) -> Result<String> {
        read_normalized_text(&root.join(relative))
    }

    fn guide(&self, path: &Path, _: &str) -> Result<bool> {
        Ok(path.is_file())
    }
}

#[cfg(unix)]
pub struct RuntimeBudgetBorrow<'a> {
    pub root: &'a Path,
    pub directory: &'a cap_std::fs::Dir,
    pub validated: &'a fs::Metadata,
}

#[cfg(unix)]
#[derive(Debug)]
pub enum ScopedBudgetError {
    Root(BudgetError),
    Budget(BudgetError),
}

#[cfg(unix)]
struct ScopedInputs<'a> {
    directory: &'a cap_std::fs::Dir,
}

#[cfg(unix)]
impl BudgetInputs for ScopedInputs<'_> {
    fn entry(&self, _: &Path, relative: &str) -> io::Result<ReadSetEntry> {
        use scoped_presence::Presence;
        match scoped_presence::entry_presence(self.directory, Path::new(relative)) {
            Presence::Present(metadata) if metadata.file_type().is_file() => {
                Ok(ReadSetEntry::File(metadata.len()))
            }
            Presence::Present(_) => Ok(ReadSetEntry::Other),
            Presence::ConfirmedAbsent => Ok(ReadSetEntry::Missing),
            Presence::Unresolved(error) => Err(error),
        }
    }

    fn text(&self, root: &Path, relative: &str) -> Result<String> {
        let text = crate::documentation_reader::scoped_read::DocumentRead::borrow(self.directory)
            .read_text(Path::new(relative))
            .map_err(|source| BudgetError::File {
                action: "read",
                path: root.join(relative),
                source,
            })?;
        Ok(crate::text_normalization::normalize_text_line_endings(
            &text,
        ))
    }

    fn guide(&self, _: &Path, relative: &str) -> Result<bool> {
        use scoped_presence::Presence;
        match scoped_presence::guide_presence(self.directory, Path::new(relative)) {
            Presence::Present(observed) => Ok(observed.unwrap_or(false)),
            Presence::ConfirmedAbsent => Ok(false),
            Presence::Unresolved(source) => Err(BudgetError::File {
                action: "inspect",
                path: PathBuf::from(relative),
                source,
            }),
        }
    }
}

#[cfg(unix)]
fn confirm_pair(input: &RuntimeBudgetBorrow<'_>) -> Result<()> {
    use cap_std::fs::MetadataExt as _;
    use std::os::unix::fs::MetadataExt as _;
    let paired = input.directory.dir_metadata().and_then(|opened| {
        if input.validated.is_dir()
            && opened.is_dir()
            && (input.validated.dev(), input.validated.ino()) == (opened.dev(), opened.ino())
        {
            Ok(())
        } else {
            Err(io::Error::other(
                "source directory identity could not be confirmed",
            ))
        }
    });
    paired.map_err(|source| BudgetError::File {
        action: "inspect",
        path: input.root.to_path_buf(),
        source,
    })
}

#[cfg(unix)]
fn conclude(
    observed: Result<String>,
    terminal: Result<()>,
) -> std::result::Result<String, ScopedBudgetError> {
    let report = observed.map_err(ScopedBudgetError::Budget)?;
    terminal.map_err(ScopedBudgetError::Root)?;
    Ok(report)
}

#[cfg(unix)]
pub fn check_runtime_scoped(
    input: RuntimeBudgetBorrow<'_>,
) -> std::result::Result<String, ScopedBudgetError> {
    confirm_pair(&input).map_err(ScopedBudgetError::Root)?;
    let observed = BudgetMode::Runtime.policy(input.root).and_then(|policy| {
        check_measured(
            input.root,
            BudgetMode::Runtime,
            &policy,
            &ScopedInputs {
                directory: input.directory,
            },
            |relative| confirm_untracked(input.root, relative, false),
        )
    });
    conclude(observed, confirm_pair(&input))
}

pub fn check(root: &Path, mode: BudgetMode) -> Result<String> {
    let policy = mode.policy(root)?;
    if mode == BudgetMode::ColdCompatibility {
        check_clean_measurement(&policy)?;
    }
    check_measured(root, mode, &policy, &PathInputs, |relative| {
        confirm_untracked(root, relative, false)
    })
}

pub fn check_exported_source(
    root: &Path,
    source: &Path,
    commit: &str,
    deadline: Instant,
) -> Result<String> {
    let mode = BudgetMode::ColdCompatibility;
    let pinned = PinnedSource::open(root, source, commit, deadline)?;
    let policy = mode.policy(root)?;
    pinned.remaining()?;
    check_clean_measurement(&policy)?;
    pinned.confirm_budget_inputs(&policy)?;
    let report = check_measured(root, mode, &policy, &PathInputs, |relative| {
        pinned.confirm_undelivered(relative)
    })?;
    pinned.confirm_budget_inputs(&policy)?;
    pinned.confirm_head()?;
    Ok(report)
}

struct PinnedSource<'a> {
    root: &'a Path,
    source: &'a Path,
    commit: &'a str,
    deadline: Instant,
}

struct PinnedGit {
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl<'a> PinnedSource<'a> {
    fn open(root: &'a Path, source: &'a Path, commit: &'a str, deadline: Instant) -> Result<Self> {
        if commit.len() != 40
            || !commit
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(failure(
                "exported source commit must be 40 lowercase hexadecimal characters",
            ));
        }
        let pinned = Self {
            root,
            source,
            commit,
            deadline: effective_deadline(
                deadline,
                Instant::now() + Duration::from_secs(crate::DEFAULT_EXECUTION_SECONDS),
            ),
        };
        pinned.remaining()?;
        let export = canonical_directory(root)?;
        let checkout = canonical_directory(source)?;
        if export.starts_with(&checkout) || checkout.starts_with(&export) {
            return Err(failure(
                "exported source and its checkout must not contain each other",
            ));
        }
        for ancestor in export.ancestors() {
            if entry_exists(&ancestor.join(".git"))? {
                return Err(failure(
                    "exported source must be outside any Git repository",
                ));
            }
        }
        let discovered = pinned.git(root, &["rev-parse", "--git-dir"])?;
        if discovered.code != 128
            || !String::from_utf8_lossy(&discovered.stderr).contains("not a git repository")
        {
            return Err(failure(
                "exported source must be outside any Git repository",
            ));
        }
        let top_level = pinned.git_line(&["rev-parse", "--show-toplevel"])?;
        if canonical_directory(Path::new(&top_level))? != checkout {
            return Err(failure(
                "exported source checkout must be the Git top level directory",
            ));
        }
        pinned.confirm_head()?;
        Ok(pinned)
    }

    fn remaining(&self) -> Result<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(failure("exported source observation deadline has expired"));
        }
        Ok(remaining)
    }

    fn confirm_head(&self) -> Result<()> {
        if self.git_line(&["rev-parse", "--verify", "HEAD^{commit}"])? != self.commit {
            return Err(failure(
                "exported source commit does not match the checkout HEAD",
            ));
        }
        Ok(())
    }

    fn confirm_budget_inputs(&self, policy: &DocumentationBudgetPolicy) -> Result<()> {
        let mut inputs = policy
            .read_set
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        inputs.extend(
            [
                POLICY_PATH,
                "agents/skills/ordinary-work-item.md",
                "docs/reference/agent-workflow.md",
                "tests/ci/repository_gate_manifest.json",
                "agents/skills/README.md",
            ]
            .map(str::to_string),
        );
        inputs.extend(
            policy
                .guide_ids
                .iter()
                .map(|guide_id| format!("agents/skills/{guide_id}.md")),
        );
        for relative in &inputs {
            if self.delivered(relative)? {
                self.confirm_pinned_bytes(relative)?;
            }
        }
        Ok(())
    }

    fn delivered(&self, relative: &str) -> Result<bool> {
        if !Path::new(relative)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(failure(format!(
                "exported source entry must be a relative path: {relative}"
            )));
        }
        let mut path = self.root.to_path_buf();
        let mut parts = Path::new(relative).components().peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(source) => {
                    return Err(BudgetError::File {
                        action: "inspect",
                        path,
                        source,
                    });
                }
            };
            let expected = if parts.peek().is_some() {
                metadata.is_dir()
            } else {
                metadata.is_file()
            };
            if !expected {
                return Err(failure(format!(
                    "exported source entry is not a regular file below real directories: {relative}"
                )));
            }
        }
        Ok(true)
    }

    fn confirm_pinned_bytes(&self, relative: &str) -> Result<()> {
        let tree = self.tree_entry(relative)?;
        let index = self.index_entry(relative)?;
        let differs = || {
            failure(format!(
                "exported source does not match the pinned commit: {relative}"
            ))
        };
        let text = std::str::from_utf8(&tree).map_err(|_| differs())?;
        let (header, path) = text
            .strip_suffix('\0')
            .and_then(|entry| entry.split_once('\t'))
            .ok_or_else(differs)?;
        let mut fields = header.split(' ');
        let (Some(file_mode @ ("100644" | "100755")), Some("blob"), Some(object), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(differs());
        };
        if path != relative || index != format!("{file_mode} {object} 0\t{relative}\0").into_bytes()
        {
            return Err(differs());
        }
        let exported = self.git(self.root, &["hash-object", "--no-filters", "--", relative])?;
        if exported.code != 0 || exported.stdout != format!("{object}\n").into_bytes() {
            return Err(differs());
        }
        Ok(())
    }

    fn confirm_undelivered(&self, relative: &str) -> Result<()> {
        if self.delivered(relative)?
            || !self.tree_entry(relative)?.is_empty()
            || !self.index_entry(relative)?.is_empty()
        {
            return Err(failure(format!(
                "tracked generated interface is missing: {relative}"
            )));
        }
        Ok(())
    }

    fn tree_entry(&self, relative: &str) -> Result<Vec<u8>> {
        let output = self.git(
            self.source,
            &["ls-tree", "-z", "--full-tree", self.commit, "--", relative],
        )?;
        if output.code != 0 {
            return Err(failure(format!(
                "Git could not inspect commit entry {relative}"
            )));
        }
        Ok(output.stdout)
    }

    fn index_entry(&self, relative: &str) -> Result<Vec<u8>> {
        let output = self.git(
            self.source,
            &["ls-files", "--cached", "--stage", "-z", "--", relative],
        )?;
        if output.code != 0 {
            return Err(failure(format!(
                "Git could not inspect index entry {relative}"
            )));
        }
        Ok(output.stdout)
    }

    fn git_line(&self, arguments: &[&str]) -> Result<String> {
        let output = self.git(self.source, arguments)?;
        let line = String::from_utf8(output.stdout)
            .ok()
            .filter(|_| output.code == 0)
            .and_then(|text| text.strip_suffix('\n').map(str::to_string));
        line.ok_or_else(|| {
            failure(format!(
                "exported source Git observation failed: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ))
        })
    }

    fn git(&self, directory: &Path, arguments: &[&str]) -> Result<PinnedGit> {
        let mut environment = std::env::vars_os()
            .filter(|(name, _)| {
                !name
                    .to_string_lossy()
                    .to_ascii_uppercase()
                    .starts_with("GIT_")
            })
            .collect::<Vec<_>>();
        environment.extend(
            [
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("LC_ALL", "C"),
            ]
            .map(|(name, value)| (name.into(), value.into())),
        );
        let arguments = [
            "--no-replace-objects",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
        ]
        .iter()
        .chain(arguments)
        .map(|argument| argument.to_string())
        .collect();
        let command = crate::VerificationCommand::new(
            "exported-source-git",
            "git",
            arguments,
            crate::VerificationReusePolicy::NeverReuse,
        )
        .with_current_dir(directory)
        .with_cleared_environment()
        .with_environment(environment)
        .with_nonreusable_timeout(self.remaining()?)
        .map_err(failure)?;
        let receipt = crate::execute_bounded(vec![command], 1)
            .map_err(|error| failure(format!("exported source Git observation: {error}")))?;
        let incomplete = || failure("exported source Git observation was incomplete");
        let record = receipt.execution_records.first().ok_or_else(incomplete)?;
        if !record.spawned
            || record.timed_out
            || record.stdout_truncated
            || record.stderr_truncated
            || record.cleanup_uncertainty.is_some()
        {
            return Err(incomplete());
        }
        Ok(PinnedGit {
            code: record.exit_code.ok_or_else(incomplete)?,
            stdout: decode_hex(&record.stdout_hex).ok_or_else(incomplete)?,
            stderr: decode_hex(&record.stderr_hex).ok_or_else(incomplete)?,
        })
    }
}

fn effective_deadline(requested: Instant, local: Instant) -> Instant {
    requested.min(local)
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|offset| u8::from_str_radix(&text[offset..offset + 2], 16).ok())
        .collect()
}

fn canonical_directory(path: &Path) -> Result<PathBuf> {
    let canonical = fs::canonicalize(path).map_err(|source| BudgetError::File {
        action: "resolve",
        path: path.to_path_buf(),
        source,
    })?;
    if !canonical.is_dir() {
        return Err(failure(format!("not a directory: {}", path.display())));
    }
    Ok(canonical)
}

fn entry_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(BudgetError::File {
            action: "inspect",
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn check_measured(
    root: &Path,
    mode: BudgetMode,
    policy: &DocumentationBudgetPolicy,
    inputs: &impl BudgetInputs,
    confirm_omission: impl Fn(&str) -> Result<()>,
) -> Result<String> {
    let (sizes, omitted) = measure_read_set_with(root, policy, inputs, confirm_omission)?;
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

    let ordinary = inputs
        .text(root, "agents/skills/ordinary-work-item.md")?
        .to_lowercase();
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

    let workflow = inputs
        .text(root, "docs/reference/agent-workflow.md")?
        .to_lowercase();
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

    let manifest_text = inputs.text(root, "tests/ci/repository_gate_manifest.json")?;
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

    let index = inputs.text(root, "agents/skills/README.md")?;
    for guide_id in &policy.guide_ids {
        let guide_path = root.join("agents/skills").join(format!("{guide_id}.md"));
        if !inputs.guide(&guide_path, &format!("agents/skills/{guide_id}.md"))? {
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
    measure_read_set_with(root, policy, &PathInputs, |relative| {
        confirm_untracked(root, relative, fixture)
    })
}

fn confirm_untracked(root: &Path, relative: &str, fixture: bool) -> Result<()> {
    let tracked = git_at(root, fixture)
        .args(["ls-files", "--cached", "-z", "--", relative])
        .output()
        .map_err(|source| BudgetError::File {
            action: "check Git index for",
            path: PathBuf::from(relative),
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
    Ok(())
}

fn measure_read_set_with(
    root: &Path,
    policy: &DocumentationBudgetPolicy,
    inputs: &impl BudgetInputs,
    confirm_omission: impl Fn(&str) -> Result<()>,
) -> Result<(BTreeMap<String, u64>, Vec<String>)> {
    let mut sizes = BTreeMap::new();
    let mut omitted = Vec::new();
    for relative in &policy.read_set {
        let entry = inputs
            .entry(root, relative)
            .map_err(|source| BudgetError::File {
                action: "inspect",
                path: Path::new(relative).to_path_buf(),
                source,
            })?;
        match entry {
            ReadSetEntry::File(size) => {
                sizes.insert(relative.to_string(), size);
            }
            ReadSetEntry::Other => {
                return Err(failure(format!(
                    "read-set entry is not a regular file: {relative}"
                )));
            }
            ReadSetEntry::Missing => {
                if relative != &policy.optional_generated_file {
                    return Err(failure(format!(
                        "required read-set entry is missing: {relative}"
                    )));
                }
                confirm_omission(relative)?;
                omitted.push(relative.to_string());
            }
        }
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

#[cfg(test)]
mod deadline_tests {
    use super::{Duration, Instant, effective_deadline};

    #[test]
    fn exported_source_deadline_takes_the_earlier_limit() {
        let early = Instant::now();
        let late = early + Duration::from_secs(1);
        assert_eq!(effective_deadline(early, late), early);
        assert_eq!(effective_deadline(late, early), early);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use cap_std::fs::Dir;
    use std::os::unix::fs::symlink;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let policy = BudgetMode::Runtime.policy(&source).unwrap();
        let guides = policy
            .guide_ids
            .iter()
            .map(|id| format!("agents/skills/{id}.md"));
        for relative in policy.read_set.iter().cloned().chain(guides).chain(
            [
                "docs/reference/agent-workflow.md",
                "tests/ci/repository_gate_manifest.json",
            ]
            .map(String::from),
        ) {
            let target = root.join(&relative);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            if relative == policy.optional_generated_file {
                fs::write(target, b"{}").unwrap();
            } else {
                fs::copy(source.join(&relative), target).unwrap();
            }
        }
        (tmp, root)
    }

    fn scoped(root: &Path) -> std::result::Result<String, ScopedBudgetError> {
        let validated = fs::metadata(root).unwrap();
        let directory = Dir::from_std_file(fs::File::open(root).unwrap());
        check_runtime_scoped(RuntimeBudgetBorrow {
            root,
            directory: &directory,
            validated: &validated,
        })
    }

    fn rule(root: &Path) -> String {
        match scoped(root) {
            Err(ScopedBudgetError::Budget(BudgetError::Rule(message))) => message,
            other => panic!("expected a rule failure, got {other:?}"),
        }
    }

    fn unreadable(root: &Path) -> PathBuf {
        match scoped(root) {
            Err(ScopedBudgetError::Budget(BudgetError::File {
                action: "inspect",
                path,
                ..
            })) => path,
            other => panic!("expected an unresolved input, got {other:?}"),
        }
    }

    #[test]
    fn scoped_report_matches_path_report() {
        let (_tmp, root) = fixture();
        let expected = check(&root, BudgetMode::Runtime).unwrap();
        assert_eq!(scoped(&root).unwrap(), expected);
        assert_eq!(check(&root, BudgetMode::Runtime).unwrap(), expected);
    }

    #[test]
    fn scoped_budget_reads_all_four_text_inputs_through_budget_inputs() {
        struct RecordingInputs<'a> {
            scoped: ScopedInputs<'a>,
            reads: std::cell::RefCell<Vec<String>>,
        }

        impl BudgetInputs for RecordingInputs<'_> {
            fn entry(&self, root: &Path, relative: &str) -> io::Result<ReadSetEntry> {
                self.scoped.entry(root, relative)
            }

            fn text(&self, root: &Path, relative: &str) -> Result<String> {
                self.reads.borrow_mut().push(relative.to_owned());
                self.scoped.text(root, relative)
            }

            fn guide(&self, path: &Path, relative: &str) -> Result<bool> {
                self.scoped.guide(path, relative)
            }
        }

        let (_tmp, root) = fixture();
        let directory = Dir::from_std_file(fs::File::open(&root).unwrap());
        let inputs = RecordingInputs {
            scoped: ScopedInputs {
                directory: &directory,
            },
            reads: std::cell::RefCell::new(Vec::new()),
        };
        let mode = BudgetMode::Runtime;
        let policy = mode.policy(&root).unwrap();
        let report = check_measured(&root, mode, &policy, &inputs, |_| {
            panic!("the fixture already contains the optional generated file")
        })
        .unwrap();
        assert_eq!(report, check(&root, mode).unwrap());
        assert_eq!(
            inputs.reads.into_inner(),
            [
                "agents/skills/ordinary-work-item.md",
                "docs/reference/agent-workflow.md",
                "tests/ci/repository_gate_manifest.json",
                "agents/skills/README.md",
            ]
        );
    }

    #[test]
    fn mismatched_pair_reads_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let validated = fs::metadata(other.path()).unwrap();
        let directory = Dir::from_std_file(fs::File::open(tmp.path()).unwrap());
        let result = check_runtime_scoped(RuntimeBudgetBorrow {
            root: tmp.path(),
            directory: &directory,
            validated: &validated,
        });
        assert!(matches!(
            result,
            Err(ScopedBudgetError::Root(BudgetError::File { action: "inspect", path, .. }))
                if path == tmp.path()
        ));
    }

    #[test]
    fn first_budget_error_survives_the_final_check() {
        assert!(matches!(
            conclude(Err(failure("first")), Err(failure("terminal"))),
            Err(ScopedBudgetError::Budget(BudgetError::Rule(message))) if message == "first"
        ));
        assert!(matches!(
            conclude(Ok("report".into()), Err(failure("terminal"))),
            Err(ScopedBudgetError::Root(BudgetError::Rule(message))) if message == "terminal"
        ));
    }

    #[test]
    fn confirmed_absence_and_entry_kind_keep_their_rules() {
        let (_tmp, root) = fixture();
        let generated = root.join(".ai/agent-interface.json");
        fs::remove_file(&generated).unwrap();
        assert!(
            git_at(&root, true)
                .args(["init", "--quiet"])
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(
            scoped(&root).unwrap(),
            check(&root, BudgetMode::Runtime).unwrap()
        );
        symlink("../AGENTS.md", &generated).unwrap();
        assert_eq!(
            rule(&root),
            "read-set entry is not a regular file: .ai/agent-interface.json"
        );
        fs::remove_file(root.join("AGENTS.md")).unwrap();
        assert_eq!(rule(&root), "required read-set entry is missing: AGENTS.md");
    }

    #[test]
    fn unresolved_entry_is_not_absent() {
        let (tmp, root) = fixture();
        fs::rename(root.join(".ai"), tmp.path().join("outside")).unwrap();
        symlink(tmp.path().join("outside"), root.join(".ai")).unwrap();
        assert_eq!(unreadable(&root), Path::new(".ai/README.md"));
    }

    #[test]
    fn guide_outcomes_and_total_keep_their_rules() {
        let (tmp, root) = fixture();
        let policy = BudgetMode::Runtime.policy(&root).unwrap();
        let guide_id = policy
            .guide_ids
            .iter()
            .find(|id| !policy.read_set.contains(&format!("agents/skills/{id}.md")))
            .unwrap();
        let relative = format!("agents/skills/{guide_id}.md");
        let guide = root.join(&relative);
        let missing = format!("missing task guide: {}", guide.display());
        fs::remove_file(&guide).unwrap();
        assert_eq!(rule(&root), missing);
        fs::create_dir(&guide).unwrap();
        assert_eq!(rule(&root), missing);
        fs::remove_dir(&guide).unwrap();
        fs::write(tmp.path().join("outside.md"), b"guide").unwrap();
        symlink(tmp.path().join("outside.md"), &guide).unwrap();
        assert_eq!(unreadable(&root), Path::new(&relative));
        fs::write(
            root.join("AGENTS.md"),
            vec![b'x'; policy.maximum_bytes as usize + 1],
        )
        .unwrap();
        assert!(rule(&root).starts_with("ordinary default read set grew beyond the budget: "));
    }
}
