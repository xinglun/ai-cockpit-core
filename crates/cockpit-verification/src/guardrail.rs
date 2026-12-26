//! Reconciles a committed candidate with the last accepted baseline.
//!
//! Every changed source must be named by an accepted change decision that was
//! planned before it was implemented and accepts the exact committed content.
//! Every new or changed gate must pass the admission rule. The records, this
//! judge and the CI step that calls it all come from the candidate itself, so
//! this is a process constraint, not an enforced authority. Each report says so.

use crate::gate_admission as rule;
use crate::gate_scope_matching::wildcard_match;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const ROOT: &str = "tests/ci/guardrail/";
const BASELINE: &str = "tests/ci/guardrail/baseline.json";
const DECISIONS: &str = "tests/ci/guardrail/decisions/";
const LEDGER: &str = "tests/ci/guardrail/ledger.json";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
/// A formal root is run by the hosted proof only when this registry names it.
const PROOF_REGISTRY: &str = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal";
/// A chain longer than this is refused rather than walked.
const MAX_CHAIN: usize = 64;

/// Runs one read-only Git command in the judged repository.
pub type Git<'a> = dyn Fn(&[&str]) -> Result<Vec<u8>, String> + 'a;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Territory {
    PhysicalWitness,
    TcbStructure,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputEvidence {
    ConstructedDomainState,
    CallRouteType,
    ObservedPhysicalEnvironment,
    ObservedTcbSourceStructure,
}

/// What a new or changed gate claims about itself.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Responsibility {
    pub territory: Territory,
    pub q1_pure_rule: Answer,
    pub q2_call_route: Answer,
    pub q3_already_proven: Answer,
    pub q4_physical_fact: Answer,
    pub q5_trusted_structure: Answer,
    pub q6_neither: Answer,
    /// The fact being witnessed. Two gates may not claim the same one.
    pub obligation_id: String,
    pub input_evidence: InputEvidence,
    pub subject: String,
}

impl Responsibility {
    fn admitted(&self, unique: bool, accepted: bool) -> bool {
        let answer = |value| match value {
            Answer::Yes => rule::Answer::Yes,
            Answer::No => rule::Answer::No,
            Answer::Unknown => rule::Answer::Unknown,
        };
        let assessment = rule::Assessment {
            pure_rule: answer(self.q1_pure_rule),
            call_route: answer(self.q2_call_route),
            already_proven: answer(self.q3_already_proven),
            physical_fact: answer(self.q4_physical_fact),
            trusted_structure: answer(self.q5_trusted_structure),
            neither: answer(self.q6_neither),
        };
        let territory = match self.territory {
            Territory::PhysicalWitness => rule::Territory::PhysicalWitness,
            Territory::TcbStructure => rule::Territory::TcbStructure,
        };
        let evidence = match self.input_evidence {
            InputEvidence::ConstructedDomainState => rule::InputEvidence::ConstructedDomainState,
            InputEvidence::CallRouteType => rule::InputEvidence::CallRouteType,
            InputEvidence::ObservedPhysicalEnvironment => {
                rule::InputEvidence::ObservedPhysicalEnvironment
            }
            InputEvidence::ObservedTcbSourceStructure => {
                rule::InputEvidence::ObservedTcbSourceStructure
            }
        };
        rule::new_gate_admitted(assessment, territory, evidence, unique, accepted)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Baseline {
    pub schema_version: u32,
    pub revision: String,
    pub tree: String,
    /// The baseline this one was verified against; absent only for the first.
    pub previous: Option<String>,
    pub acceptance: Acceptance,
}

/// An independent review of exact content. It is a record, not an enforced
/// authority.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Acceptance {
    pub reviewer: String,
    pub independent_of_implementer: bool,
    pub content_digest: String,
    pub report: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObligationKind {
    VerusProof,
    PermitType,
    PhysicalWitness,
    TcbStructure,
    /// The rule and its requirement are removed, so no proof follows it.
    RuleWithdrawn,
    NotRequired,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Obligation {
    pub kind: ObligationKind,
    pub reason: String,
    /// Committed files that carry the proof, type boundary or witness.
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GateEntry {
    pub id: String,
    pub registration_digest: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Retirement {
    pub id: String,
    #[serde(default)]
    pub replacement: Vec<String>,
    #[serde(default)]
    pub requirement_withdrawn: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decision {
    pub id: String,
    pub baseline: String,
    pub requirement: String,
    pub paths: Vec<String>,
    pub obligations: Vec<Obligation>,
    #[serde(default)]
    pub gates: Vec<GateEntry>,
    #[serde(default)]
    pub retired_gates: Vec<Retirement>,
    #[serde(default)]
    pub scope_corrections: Vec<String>,
    /// The commit that already held this accepted plan, before implementation.
    #[serde(default)]
    pub plan_revision: Option<String>,
    /// The accepted result: each path's committed blob, or null once deleted.
    #[serde(default)]
    pub contents: BTreeMap<String, Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<Acceptance>,
}

impl Decision {
    /// What a reviewer accepts: everything except the acceptance itself.
    pub fn plan_digest(&self) -> Result<String, String> {
        let mut plan = self.clone();
        plan.acceptance = None;
        let bytes = serde_json::to_vec(&plan).map_err(|error| error.to_string())?;
        Ok(digest(&bytes))
    }

    fn accepted(&self) -> Result<bool, String> {
        let current = self.plan_digest()?;
        Ok(self.acceptance.as_ref().is_some_and(|acceptance| {
            acceptance.independent_of_implementer
                && !acceptance.reviewer.trim().is_empty()
                && acceptance.content_digest == current
        }))
    }
}

/// What a frozen gate turned out to be. A record of the problem, never an
/// admission.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerClass {
    PhysicalWitness,
    TcbStructure,
    OutsideDomain,
    Redundant,
    Mixed,
    Unclassified,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LedgerEntry {
    pub id: String,
    pub class: LedgerClass,
    pub rule: String,
    pub evidence: Vec<String>,
    pub replacement: String,
    pub retirement_condition: String,
    pub questions: BTreeMap<String, Answer>,
    /// An accepted replacement exists, so the gate must now be retired.
    #[serde(default)]
    pub replacement_accepted: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ledger {
    schema_version: u32,
    gates: Vec<LedgerEntry>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub baseline: String,
    pub head: String,
    pub head_tree: String,
    /// Digests of the gate manifest, the formal specifications and the pinned
    /// toolchain of the judged commit.
    pub manifest_digest: String,
    pub specification_digest: String,
    pub toolchain_digest: Option<String>,
    pub changed_sources: usize,
    pub frozen_gates: usize,
    /// Frozen gates still present, by ledger class.
    pub ledger: BTreeMap<LedgerClass, usize>,
    pub admitted_gates: Vec<String>,
    pub retired_gates: Vec<String>,
    /// Always `process_only`: nothing stops the implementer editing records.
    pub enforcement: &'static str,
    pub violations: Vec<String>,
}

#[must_use]
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The digest of one gate row as the manifest spells it, key order aside.
#[must_use]
pub fn registration_digest(row: &Value) -> String {
    digest(row.to_string().as_bytes())
}

fn text(git: &Git<'_>, args: &[&str]) -> Result<String, String> {
    String::from_utf8(git(args)?)
        .map(|value| value.trim().to_owned())
        .map_err(|_| "Git output is not UTF-8".into())
}

fn blob(git: &Git<'_>, revision: &str, path: &str) -> Result<Vec<u8>, String> {
    git(&["cat-file", "blob", &format!("{revision}:{path}")])
}

fn exists(git: &Git<'_>, revision: &str, path: &str) -> bool {
    git(&["cat-file", "-e", &format!("{revision}:{path}")]).is_ok()
}

fn full_revision(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn baseline_at(git: &Git<'_>, revision: &str) -> Result<Baseline, String> {
    let baseline: Baseline = serde_json::from_slice(&blob(git, revision, BASELINE)?)
        .map_err(|error| format!("invalid guardrail baseline: {error}"))?;
    if baseline.schema_version != 1 || !full_revision(&baseline.revision) {
        return Err("unsupported guardrail baseline".into());
    }
    Ok(baseline)
}

/// Every chain root any commit of this history recorded must be the same one,
/// so deleting the record or merging an older branch cannot start a new chain.
/// Rewritten history is not detected.
fn single_root(git: &Git<'_>, head: &str, root: &str) -> Result<(), String> {
    let commits = text(git, &["rev-list", "--full-history", head, "--", BASELINE])?;
    for commit in commits.lines() {
        if exists(git, commit, BASELINE) {
            let recorded = baseline_at(git, commit)?;
            if recorded.previous.is_none() && recorded.revision != root {
                return Err(format!(
                    "history already starts a chain at {}, so a baseline must name its predecessor",
                    recorded.revision
                ));
            }
        }
    }
    Ok(())
}

/// The baseline must be an accepted ancestor. Each later one must name the one
/// before it and still pass the difference check against it, so moving the
/// baseline cannot absorb an unchecked change.
fn verified_baseline(git: &Git<'_>, head: &str) -> Result<Baseline, String> {
    let current = baseline_at(git, head)?;
    let mut link = current.clone();
    let mut tip = head.to_owned();
    for _ in 0..MAX_CHAIN {
        git(&["merge-base", "--is-ancestor", &link.revision, &tip])
            .map_err(|_| format!("baseline {} is not an ancestor", link.revision))?;
        let tree = text(git, &["rev-parse", &format!("{}^{{tree}}", link.revision)])?;
        if link.tree != tree
            || link.acceptance.content_digest != tree
            || !link.acceptance.independent_of_implementer
            || !exists(git, &tip, &link.acceptance.report)
        {
            return Err(format!(
                "baseline {} is not independently accepted for its content",
                link.revision
            ));
        }
        if link.previous.is_none() {
            return single_root(git, head, &link.revision).map(|()| current);
        }
        let earlier = baseline_at(git, &link.revision)?;
        if link.previous.as_deref() != Some(earlier.revision.as_str()) {
            return Err("baseline chain does not name its predecessor".into());
        }
        let step = judge(git, &earlier, &link.revision, false)?;
        if !step.violations.is_empty() {
            return Err(format!(
                "baseline {} did not pass against its predecessor: {}",
                link.revision, step.violations[0]
            ));
        }
        tip = link.revision;
        link = earlier;
    }
    Err("baseline chain is too long".into())
}

fn changed_paths(git: &Git<'_>, base: &str, head: &str) -> Result<BTreeSet<String>, String> {
    let output = git(&[
        "diff",
        "--name-only",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        base,
        head,
        "--",
    ])?;
    output
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| {
            String::from_utf8(path.to_vec()).map_err(|_| "a changed path is not UTF-8".to_owned())
        })
        .collect()
}

/// The guardrail's own append-only review records. The ledger is not one: it
/// changes only through a decision.
fn is_record(path: &str) -> bool {
    path.strip_prefix(ROOT).is_some_and(|name| {
        name == "baseline.json"
            || (name.starts_with("decisions/") && name.ends_with(".json"))
            || (name.starts_with("reviews/") && name.ends_with(".md"))
    })
}

/// Whether Rust or Cargo compiles this file in, however the call is wrapped.
fn compiled_in(git: &Git<'_>, head: &str, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let listing = git(&[
        "grep",
        "-l",
        "-z",
        "-F",
        name,
        head,
        "--",
        "*.rs",
        "*Cargo.toml",
    ]);
    // Git reports no match as a failure.
    let Ok(listing) = listing else { return false };
    listing
        .split(|byte| *byte == 0)
        .filter_map(|hit| std::str::from_utf8(hit).ok()?.split_once(':'))
        .any(|(_, file)| {
            blob(git, head, file).is_ok_and(|bytes| {
                let dense: String = String::from_utf8_lossy(&bytes)
                    .chars()
                    .filter(|character| !character.is_whitespace())
                    .collect();
                dense.match_indices(name).any(|(at, _)| {
                    let before = &dense[..at];
                    let open = before.rfind('"').map_or("", |quote| &before[..quote]);
                    ["include!(", "include_str!(", "include_bytes!(", "path="]
                        .iter()
                        .any(|call| open.ends_with(call))
                })
            })
        })
}

/// Records and user documents need no decision, unless they are compiled in or
/// a source symlink points at them.
fn is_source(git: &Git<'_>, head: &str, path: &str, linked: &BTreeSet<String>) -> bool {
    let document = path.ends_with(".md") && (path.starts_with("docs/") || !path.contains('/'));
    !(is_record(path) || document) || linked.contains(path) || compiled_in(git, head, path)
}

/// What the non-document symlinks of a commit point at.
fn link_targets(git: &Git<'_>, head: &str) -> Result<BTreeSet<String>, String> {
    let listing = git(&["ls-tree", "-r", "-z", head])?;
    let mut targets = BTreeSet::new();
    for entry in listing.split(|byte| *byte == 0) {
        let entry = String::from_utf8_lossy(entry);
        let Some((mode, path)) = entry.split_once('\t') else {
            continue;
        };
        if !mode.starts_with("120000") {
            continue;
        }
        let target = String::from_utf8_lossy(&blob(git, head, path)?).into_owned();
        let mut parts: Vec<&str> = path.split('/').collect();
        parts.pop();
        for part in target.split('/') {
            match part {
                "." | "" => {}
                ".." => {
                    parts.pop();
                }
                name => parts.push(name),
            }
        }
        targets.insert(parts.join("/"));
    }
    Ok(targets)
}

/// Mode and object of every committed path.
type Tree = BTreeMap<String, String>;

fn tree_of(git: &Git<'_>, revision: &str) -> Result<Tree, String> {
    let listing = git(&["ls-tree", "-r", "-z", "--full-tree", revision])?;
    listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let entry = std::str::from_utf8(entry).map_err(|_| "a tree entry is not UTF-8")?;
            let (meta, path) = entry.split_once('\t').ok_or("unreadable tree entry")?;
            let mut meta = meta.split(' ');
            let (mode, _, object) = (meta.next(), meta.next(), meta.next());
            let (Some(mode), Some(object)) = (mode, object) else {
                return Err("unreadable tree entry".to_owned());
            };
            Ok((path.to_owned(), format!("{mode} {object}")))
        })
        .collect()
}

fn is_formal_root(path: &str) -> bool {
    path.starts_with("crates/") && path.contains("/tests/formal/") && path.ends_with(".rs")
}

/// A committed formal root that the hosted proof registry names.
fn registered_proof(git: &Git<'_>, head: &str, path: &str) -> bool {
    is_formal_root(path)
        && exists(git, head, path)
        && git(&[
            "grep",
            "-h",
            "-F",
            &format!("\"{path}\""),
            head,
            "--",
            PROOF_REGISTRY,
        ])
        .is_ok_and(|hits| {
            String::from_utf8_lossy(&hits)
                .lines()
                .any(|line| !line.trim_start().starts_with("//"))
        })
}

/// The production file a `#[path]` line of a formal root compiles.
fn compiled_source(formal: &str, line: &str) -> Option<String> {
    let relative = line
        .trim()
        .strip_prefix("#[path = \"../../src/")?
        .strip_suffix("\"]")?;
    let (krate, _) = formal.split_once("/tests/formal/")?;
    Some(format!("{krate}/src/{relative}"))
}

/// The production files a formal root compiles unconditionally.
fn compiled_sources(git: &Git<'_>, head: &str, formal: &str) -> BTreeSet<String> {
    let Ok(bytes) = blob(git, head, formal) else {
        return BTreeSet::new();
    };
    let mut conditional = false;
    let mut sources = BTreeSet::new();
    for line in String::from_utf8_lossy(&bytes).lines().map(str::trim) {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if !conditional && let Some(source) = compiled_source(formal, line) {
            sources.insert(source);
        }
        // An attribute applies to the next item, so remember a condition.
        conditional = line.starts_with("#[cfg") || (conditional && line.starts_with("#["));
    }
    sources
}

/// A formal root proves a rule file only if it compiles that very file.
fn proves(git: &Git<'_>, head: &str, formal: &str, rule_path: &str) -> bool {
    registered_proof(git, head, formal) && compiled_sources(git, head, formal).contains(rule_path)
}

/// Every production file some formal root of this commit compiles.
fn proven_sources(git: &Git<'_>, revision: &str) -> BTreeSet<String> {
    // Git reports no match as a failure.
    let Ok(output) = git(&[
        "grep",
        "-F",
        "#[path = \"../../src/",
        revision,
        "--",
        "crates",
    ]) else {
        return BTreeSet::new();
    };
    String::from_utf8_lossy(&output)
        .lines()
        .filter_map(|hit| {
            let mut parts = hit.splitn(3, ':').skip(1);
            compiled_source(parts.next()?, parts.next()?)
        })
        .collect()
}

fn is_pure_rule(path: &str) -> bool {
    path.ends_with("_rule.rs") || path.ends_with("/rule.rs")
}

/// Whether the plan was accepted and committed before anything it names
/// changed: its paths still held their baseline content, and every commit since
/// the baseline that touches them descends from it.
fn planned_first(git: &Git<'_>, base: (&str, &Tree), head: &str, decision: &Decision) -> bool {
    let Some(revision) = decision.plan_revision.as_deref() else {
        return false;
    };
    let record = format!("{DECISIONS}{}.json", decision.id);
    let Ok(bytes) = blob(git, revision, &record) else {
        return false;
    };
    let Ok(plan) = serde_json::from_slice::<Decision>(&bytes) else {
        return false;
    };
    // Obligation evidence and gate digests may only be known afterwards.
    let shape = |decision: &Decision| {
        serde_json::json!([
            decision.id,
            decision.baseline,
            decision.requirement,
            decision.paths,
            decision
                .obligations
                .iter()
                .map(|item| item.kind as u8)
                .collect::<Vec<_>>(),
            decision
                .gates
                .iter()
                .map(|item| &item.id)
                .collect::<Vec<_>>(),
            decision.retired_gates,
            decision.scope_corrections,
        ])
    };
    if !full_revision(revision)
        || !plan.accepted().unwrap_or(false)
        || shape(&plan) != shape(decision)
        || git(&["merge-base", "--is-ancestor", revision, head]).is_err()
    {
        return false;
    }
    let Ok(then) = tree_of(git, revision) else {
        return false;
    };
    if decision
        .paths
        .iter()
        .any(|path| then.get(path) != base.1.get(path))
    {
        return false;
    }
    let range = format!("{}..{head}", base.0);
    let mut touching = vec!["rev-list", "--full-history", "--no-merges", &range, "--"];
    touching.extend(decision.paths.iter().map(String::as_str));
    let since = format!("{revision}..{head}");
    let (Ok(touching), Ok(after)) = (
        text(git, &touching),
        text(git, &["rev-list", "--ancestry-path", &since]),
    ) else {
        return false;
    };
    let after: BTreeSet<&str> = after.lines().collect();
    touching.lines().all(|commit| after.contains(commit))
}

/// What a gate command runs, with reporting flags left out.
#[derive(Default, Eq, PartialEq)]
struct Selection {
    /// Program, package, target and features; for any other command, everything.
    target: BTreeSet<Vec<String>>,
    filters: BTreeSet<String>,
    skips: BTreeSet<String>,
    /// Harness switches such as `--exact` or a mode of a custom harness.
    modes: BTreeSet<String>,
}

impl Selection {
    fn of(command: &Value) -> Self {
        let mut arguments = command
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .peekable();
        let mut selection = Self::default();
        let mut harness = false;
        let mut test = false;
        while let Some(argument) = arguments.next() {
            if matches!(
                argument,
                "--quiet" | "-q" | "--verbose" | "-v" | "--locked" | "--offline" | "--nocapture"
            ) || argument.starts_with("--color=")
                || argument.starts_with("--format=")
                || argument.starts_with("--test-threads=")
                || argument.starts_with("--message-format=")
            {
            } else if matches!(
                argument,
                "--color" | "--format" | "--test-threads" | "--message-format"
            ) {
                arguments.next();
            } else if argument == "--" && !harness {
                harness = true;
            } else if !test {
                test = argument == "test";
                selection.target.insert(vec![argument.to_owned()]);
            } else if argument == "--skip" {
                selection.skips.extend(arguments.next().map(str::to_owned));
            } else if let Some(skip) = argument.strip_prefix("--skip=") {
                selection.skips.insert(skip.to_owned());
            } else if !harness
                && matches!(
                    argument,
                    "-p" | "--package"
                        | "--test"
                        | "--bin"
                        | "--example"
                        | "--bench"
                        | "--features"
                        | "--manifest-path"
                        | "--target"
                        | "--profile"
                )
            {
                let value = arguments.next().unwrap_or_default();
                let name = if argument == "--package" {
                    "-p"
                } else {
                    argument
                };
                selection
                    .target
                    .insert(vec![name.to_owned(), value.to_owned()]);
            } else if !argument.starts_with('-') {
                selection.filters.insert(argument.to_owned());
            } else if harness {
                selection.modes.insert(argument.to_owned());
            } else {
                selection.target.insert(vec![argument.to_owned()]);
            }
        }
        // Only `cargo test` has filters; elsewhere every argument is identity.
        if !test {
            let whole: Vec<String> = command
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .filter(|argument| {
                    !matches!(
                        argument.as_str(),
                        "--quiet" | "-q" | "--locked" | "--offline"
                    )
                })
                .collect();
            return Self {
                target: BTreeSet::from([whole]),
                ..Self::default()
            };
        }
        selection
    }

    /// Whether everything `old` runs, this runs too.
    fn covers(&self, old: &Self) -> bool {
        if self == old {
            return true;
        }
        let exact = |selection: &Self| selection.modes.contains("--exact");
        let ignored = |selection: &Self| selection.modes.contains("--ignored");
        let other = |selection: &Self| -> BTreeSet<String> {
            selection
                .modes
                .iter()
                .filter(|mode| {
                    !matches!(mode.as_str(), "--exact" | "--ignored" | "--include-ignored")
                })
                .cloned()
                .collect()
        };
        let everything = self.modes.contains("--include-ignored");
        self.target == old.target
            && other(self) == other(old)
            && (everything
                || (ignored(self) == ignored(old) && !old.modes.contains("--include-ignored")))
            && self.skips.is_subset(&old.skips)
            && (self.filters.is_empty()
                || (!old.filters.is_empty()
                    && old.filters.is_subset(&self.filters)
                    && (!exact(self) || exact(old))))
    }
}

fn dense(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect()
}

/// What a retired gate guaranteed, and so what has to carry it on.
struct Duty {
    /// A physical fact or trusted structure: only a gate can carry it.
    witness: bool,
    /// A rule or call route: a proof or a type boundary carries it.
    logic: bool,
}

fn duty(row: &Value, entry: Option<&LedgerEntry>) -> Duty {
    let Some(entry) = entry else {
        return Duty {
            witness: !row["responsibility"].is_null(),
            logic: false,
        };
    };
    let yes = |prefix: &str| {
        entry
            .questions
            .iter()
            .any(|(name, answer)| name.starts_with(prefix) && *answer == Answer::Yes)
    };
    Duty {
        witness: entry.class != LedgerClass::OutsideDomain || yes("q4") || yes("q5"),
        logic: entry.class != LedgerClass::Redundant && (yes("q1") || yes("q2")),
    }
}

/// Every part of the retired duty names something that can carry it.
#[allow(clippy::too_many_arguments)]
fn carried(
    git: &Git<'_>,
    revisions: (&str, &str),
    trees: (&Tree, &Tree),
    before: &Value,
    after: &BTreeMap<String, Value>,
    decision: &Decision,
    replacement: &[String],
    duty: &Duty,
) -> bool {
    let (base, head) = trees;
    let (base_revision, head_revision) = revisions;
    // A new admitted witness, or a gate that selects everything this one did.
    let witness = |item: &String| {
        after.get(item).is_some_and(|row| {
            (!row["responsibility"].is_null()
                && decision.gates.iter().any(|entry| &entry.id == item))
                || Selection::of(&row["command"]).covers(&Selection::of(&before["command"]))
        })
    };
    let proof = |item: &String| {
        registered_proof(git, head_revision, item)
            && !compiled_sources(git, head_revision, item).is_empty()
    };
    let boundary = |item: &String| {
        item.starts_with("crates/")
            && item.ends_with(".rs")
            && decision.paths.contains(item)
            && head.contains_key(item)
            && blob(git, head_revision, item).is_ok_and(|now| {
                !base.contains_key(item)
                    || blob(git, base_revision, item).is_ok_and(|old| dense(&old) != dense(&now))
            })
    };
    !replacement.is_empty()
        && replacement
            .iter()
            .all(|item| witness(item) || proof(item) || boundary(item))
        && (!duty.witness || replacement.iter().any(witness))
        && (!duty.logic || replacement.iter().any(|item| proof(item) || boundary(item)))
}

/// The declared input must be backed by something the manifest makes run: a
/// native execution for a physical fact, watched sources for a structure.
fn observes_input(row: &Value, claim: &Responsibility) -> bool {
    let listed = |key: &str| row[key].as_array().is_some_and(|items| !items.is_empty());
    !claim.subject.trim().is_empty()
        && match claim.territory {
            Territory::PhysicalWitness => listed("nativeEvidence"),
            Territory::TcbStructure => listed("impactInputs"),
        }
}

fn gate_rows(git: &Git<'_>, revision: &str) -> Result<BTreeMap<String, Value>, String> {
    let manifest: Value = serde_json::from_slice(&blob(git, revision, MANIFEST)?)
        .map_err(|error| format!("invalid gate manifest at {revision}: {error}"))?;
    let rows = manifest["gates"]
        .as_array()
        .ok_or("gate manifest has no gates")?;
    let mut by_id = BTreeMap::new();
    for row in rows {
        let id = row["id"].as_str().ok_or("a gate has no ID")?.to_owned();
        if by_id.insert(id.clone(), row.clone()).is_some() {
            return Err(format!("duplicate gate {id}"));
        }
    }
    Ok(by_id)
}

/// Every recorded decision, including those of earlier baselines.
fn all_decisions(git: &Git<'_>, head: &str) -> Result<Vec<Decision>, String> {
    let listing = git(&["ls-tree", "-r", "-z", "--name-only", head, "--", DECISIONS])?;
    let mut all = Vec::new();
    for path in listing.split(|byte| *byte == 0).filter(|p| !p.is_empty()) {
        let path = std::str::from_utf8(path).map_err(|_| "a decision path is not UTF-8")?;
        let decision: Decision = serde_json::from_slice(&blob(git, head, path)?)
            .map_err(|error| format!("invalid change decision {path}: {error}"))?;
        all.push(decision);
    }
    Ok(all)
}

/// Judge `head` against the accepted baseline it records. A release accepts no
/// frozen gate at all.
pub fn evaluate(git: &Git<'_>, head: &str, releasing: bool) -> Result<Report, String> {
    if !full_revision(head) {
        return Err("the judged revision must be a full commit ID".into());
    }
    let baseline = verified_baseline(git, head)?;
    judge(git, &baseline, head, releasing)
}

fn judge(
    git: &Git<'_>,
    baseline: &Baseline,
    head: &str,
    releasing: bool,
) -> Result<Report, String> {
    let base = baseline.revision.as_str();
    let history = all_decisions(git, head)?;
    let history_retired: BTreeSet<_> = history
        .iter()
        .flat_map(|decision| &decision.retired_gates)
        .map(|retirement| retirement.id.clone())
        .collect();
    let retired_before: BTreeSet<_> = history
        .iter()
        .filter(|decision| decision.baseline != base)
        .flat_map(|decision| &decision.retired_gates)
        .map(|retirement| retirement.id.clone())
        .collect();
    let decisions: Vec<_> = history
        .into_iter()
        .filter(|decision| decision.baseline == base)
        .collect();
    let mut violations = Vec::new();
    let mut accepted = Vec::new();
    for decision in &decisions {
        let current = decision.accepted()?;
        if !current {
            violations.push(format!(
                "decision {} has no independent acceptance of its current plan",
                decision.id
            ));
        }
        accepted.push(current);
    }

    let before_tree = tree_of(git, base)?;
    let after_tree = tree_of(git, head)?;
    // Review records of the baseline are append-only.
    for (path, content) in &before_tree {
        if path.starts_with(DECISIONS) && after_tree.get(path) != Some(content) {
            violations.push(format!(
                "{path}: an earlier decision was changed or removed"
            ));
        }
    }
    let planned: Vec<bool> = decisions
        .iter()
        .zip(&accepted)
        .map(|(decision, ok)| *ok && planned_first(git, (base, &before_tree), head, decision))
        .collect();

    let changed = changed_paths(git, base, head)?;
    let linked = link_targets(git, head)?;
    let sources: Vec<_> = changed
        .iter()
        .filter(|path| is_source(git, head, path, &linked))
        .collect();
    let proven_before = proven_sources(git, base);
    // A rule proven at the baseline stays proven while its file exists.
    let proven_now = proven_sources(git, head);
    for path in &proven_before {
        if after_tree.contains_key(path) && !proven_now.contains(path) {
            violations.push(format!("{path}: its proof was removed"));
        }
    }
    let adds_source = sources.iter().any(|path| !before_tree.contains_key(*path));
    for &path in &sources {
        let content = after_tree.get(path).cloned();
        let naming: Vec<_> = decisions
            .iter()
            .zip(&planned)
            .filter(|(decision, _)| decision.paths.contains(path))
            .collect();
        // Only a decision that planned first and accepted this content counts.
        let current: Vec<_> = naming
            .iter()
            .filter(|(decision, ok)| **ok && decision.contents.get(path) == Some(&content))
            .map(|(decision, _)| *decision)
            .collect();
        let pure = is_pure_rule(path) || proven_before.contains(path);
        let proofs = |decision: &Decision, target: &str| {
            decision
                .obligations
                .iter()
                .filter(|obligation| obligation.kind == ObligationKind::VerusProof)
                .flat_map(|obligation| &obligation.evidence)
                .any(|formal| proves(git, head, formal, target))
        };
        let proven = current.iter().any(|decision| {
            if content.is_some() {
                return proofs(decision, path);
            }
            // A removed rule is followed by the proof of its successor.
            (!adds_source
                && decision
                    .obligations
                    .iter()
                    .any(|item| item.kind == ObligationKind::RuleWithdrawn))
                || decision
                    .paths
                    .iter()
                    .any(|successor| successor != path && proofs(decision, successor))
        });
        let obliged = current
            .iter()
            .any(|decision| !decision.obligations.is_empty());
        if !rule::change_reconciled(
            !naming.is_empty(),
            !current.is_empty(),
            obliged,
            pure,
            proven,
        ) {
            violations.push(if naming.is_empty() {
                format!("{path}: changed without a change decision")
            } else if current.is_empty() {
                format!("{path}: no accepted decision planned first and accepted this content")
            } else if pure && !proven {
                format!("{path}: changed pure rule has no registered proof of this file")
            } else {
                format!("{path}: its decision states no obligation")
            });
        }
    }

    for decision in &decisions {
        for path in &decision.paths {
            if !changed.contains(path) {
                violations.push(format!(
                    "decision {} names {path}, which did not change",
                    decision.id
                ));
            }
        }
        for obligation in &decision.obligations {
            if obligation.kind != ObligationKind::NotRequired && obligation.evidence.is_empty() {
                violations.push(format!("decision {} names no evidence", decision.id));
            }
            for evidence in &obligation.evidence {
                let fits = match obligation.kind {
                    ObligationKind::VerusProof => registered_proof(git, head, evidence),
                    ObligationKind::NotRequired | ObligationKind::RuleWithdrawn => {
                        exists(git, head, evidence)
                    }
                    _ => evidence.ends_with(".rs") && exists(git, head, evidence),
                };
                if !fits {
                    violations.push(format!(
                        "decision {} evidence {evidence} does not carry its obligation",
                        decision.id
                    ));
                }
            }
        }
    }

    let before = gate_rows(git, base)?;
    let after = gate_rows(git, head)?;
    let mut frozen_gates = 0;
    let (entries, ledger) = ledger_of(git, head, &after, &history_retired, &mut violations)?;
    // An accepted replacement cannot be withdrawn to keep the old gate.
    let base_ledger: Entries = match blob(git, base, LEDGER) {
        Ok(bytes) => serde_json::from_slice::<Ledger>(&bytes)
            .map_err(|error| format!("invalid migration ledger at {base}: {error}"))?
            .gates
            .into_iter()
            .map(|entry| (entry.id.clone(), entry))
            .collect(),
        Err(_) => Entries::new(),
    };
    for (id, entry) in &base_ledger {
        if entry.replacement_accepted
            && after.contains_key(id)
            && !entries.get(id).is_some_and(|now| now.replacement_accepted)
        {
            violations.push(format!("gate {id}: its accepted replacement was withdrawn"));
        }
    }
    let mut admitted_gates = Vec::new();
    let accepted_decisions = || {
        decisions
            .iter()
            .zip(&accepted)
            .filter(|(_, current)| **current)
            .map(|(decision, _)| decision)
    };
    let files: Vec<String> =
        String::from_utf8_lossy(&git(&["ls-tree", "-r", "-z", "--name-only", head])?)
            .split('\0')
            .map(str::to_owned)
            .collect();
    for (id, row) in &after {
        let previous = before.get(id);
        if previous.is_none() && retired_before.contains(id) {
            violations.push(format!("gate {id}: reuses the ID of a retired gate"));
            continue;
        }
        if previous == Some(row) && row["responsibility"].is_null() {
            let replaced = entries
                .get(id)
                .is_some_and(|entry| entry.replacement_accepted);
            if rule::legacy_gate_kept(true, releasing, replaced) {
                frozen_gates += 1;
            } else if replaced {
                violations.push(format!(
                    "gate {id}: its replacement is accepted, so retire it"
                ));
            } else {
                violations.push(format!(
                    "gate {id}: not yet migrated, so it cannot be released"
                ));
            }
            continue;
        }
        // An unchanged gate that was admitted earlier stays admitted.
        if previous == Some(row) {
            frozen_gates += 1;
            continue;
        }
        if let Some(previous) = previous
            && scope_corrected(&files, previous, row)
            && rule::scope_correction_kept(
                true,
                true,
                accepted_decisions().any(|decision| decision.scope_corrections.contains(id)),
            )
        {
            frozen_gates += 1;
            continue;
        }
        let Ok(claim) = serde_json::from_value::<Responsibility>(row["responsibility"].clone())
        else {
            violations.push(format!(
                "gate {id}: new or changed without a valid responsibility"
            ));
            continue;
        };
        if !observes_input(row, &claim) {
            violations.push(format!(
                "gate {id}: nothing runs that observes its declared input"
            ));
            continue;
        }
        let unique = after.iter().all(|(other, candidate)| {
            other == id
                || (Selection::of(&candidate["command"]) != Selection::of(&row["command"])
                    && candidate["responsibility"]["obligationId"].as_str()
                        != Some(claim.obligation_id.as_str()))
        });
        let registration = registration_digest(row);
        let approved = accepted_decisions().any(|decision| {
            decision
                .gates
                .iter()
                .any(|entry| &entry.id == id && entry.registration_digest == registration)
        });
        if claim.admitted(unique, approved) {
            admitted_gates.push(id.clone());
        } else {
            violations.push(format!(
                "gate {id}: not admitted (unique: {unique}, accepted: {approved})"
            ));
        }
    }

    let mut retired_gates = Vec::new();
    for id in before.keys().filter(|id| !after.contains_key(*id)) {
        let retiring = accepted_decisions().find_map(|decision| {
            decision
                .retired_gates
                .iter()
                .find(|retirement| &retirement.id == id)
                .map(|retirement| (decision, retirement))
        });
        let replaced = retiring.is_some_and(|(decision, retirement)| {
            carried(
                git,
                (base, head),
                (&before_tree, &after_tree),
                &before[id],
                &after,
                decision,
                &retirement.replacement,
                &duty(&before[id], base_ledger.get(id)),
            )
        });
        let retirement = retiring.map(|(_, retirement)| retirement);
        let withdrawn = retirement.is_some_and(|retirement| {
            retirement
                .requirement_withdrawn
                .as_ref()
                .is_some_and(|reason| !reason.trim().is_empty())
        });
        if rule::gate_removal_admitted(replaced, withdrawn) {
            retired_gates.push(id.clone());
        } else {
            violations.push(format!(
                "gate {id}: removed without an accepted replacement or withdrawal"
            ));
        }
    }

    Ok(Report {
        baseline: baseline.revision.clone(),
        head: head.to_owned(),
        head_tree: text(git, &["rev-parse", &format!("{head}^{{tree}}")])?,
        manifest_digest: digest(&blob(git, head, MANIFEST)?),
        specification_digest: specification_digest(git, head)?,
        toolchain_digest: blob(git, head, "rust-toolchain.toml")
            .ok()
            .map(|bytes| digest(&bytes)),
        changed_sources: sources.len(),
        frozen_gates,
        ledger,
        admitted_gates,
        retired_gates,
        enforcement: "process_only",
        violations,
    })
}

/// Every committed formal root with its content identity.
fn specification_digest(git: &Git<'_>, head: &str) -> Result<String, String> {
    let listing = git(&["ls-tree", "-r", "-z", head, "--", "crates"])?;
    let formal: Vec<u8> = listing
        .split_inclusive(|byte| *byte == 0)
        .filter(|entry| String::from_utf8_lossy(entry).contains("/tests/formal/"))
        .flatten()
        .copied()
        .collect();
    Ok(digest(&formal))
}

type Entries = BTreeMap<String, LedgerEntry>;

/// The migration ledger must account for every gate that carries no admitted
/// responsibility, exactly once, and name no gate that never existed.
fn ledger_of(
    git: &Git<'_>,
    head: &str,
    gates: &BTreeMap<String, Value>,
    retired: &BTreeSet<String>,
    violations: &mut Vec<String>,
) -> Result<(Entries, BTreeMap<LedgerClass, usize>), String> {
    let ledger: Ledger = serde_json::from_slice(&blob(git, head, LEDGER)?)
        .map_err(|error| format!("invalid migration ledger: {error}"))?;
    if ledger.schema_version != 1 {
        return Err("unsupported migration ledger".into());
    }
    let mut entries = BTreeMap::new();
    for entry in ledger.gates {
        let id = entry.id.clone();
        if !gates.contains_key(&id) && !retired.contains(&id) {
            violations.push(format!("ledger names unknown gate {id}"));
        }
        if entries.insert(id.clone(), entry).is_some() {
            violations.push(format!("ledger lists gate {id} twice"));
        }
    }
    let mut counts = BTreeMap::new();
    for (id, row) in gates {
        if row["responsibility"].is_null() {
            match entries.get(id) {
                Some(entry) => *counts.entry(entry.class).or_default() += 1,
                None => violations.push(format!("gate {id}: missing from the migration ledger")),
            }
        }
    }
    Ok((entries, counts))
}

/// Only the impact inputs differ, and every input dropped matches no file.
fn scope_corrected(files: &[String], before: &Value, after: &Value) -> bool {
    let strip = |row: &Value| {
        let mut row = row.clone();
        if let Some(object) = row.as_object_mut() {
            object.remove("impactInputs");
        }
        row
    };
    let inputs = |row: &Value| -> BTreeSet<String> {
        row["impactInputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect()
    };
    strip(before) == strip(after)
        && inputs(before)
            .difference(&inputs(after))
            .all(|pattern| !files.iter().any(|file| wildcard_match(pattern, file)))
}

#[cfg(test)]
mod tests;
