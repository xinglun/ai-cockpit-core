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
const PROOF_REGISTRY: &str = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal";
const MAX_CHAIN: usize = 64;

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
    pub previous: Option<String>,
    pub acceptance: Acceptance,
}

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
    RuleWithdrawn,
    NotRequired,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Obligation {
    pub kind: ObligationKind,
    pub reason: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GateEntry {
    pub id: String,
    pub registration_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<RetentionEvidence>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetentionEvidence {
    obligation_id: String,
    subject: String,
    fact: String,
    territory: Territory,
    evidence_path: String,
    evidence_digest: String,
    ordinary_coverage_reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_observation: Option<crate::gate_plan::NativeEvidenceRequirement>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GateRetention {
    Reviewed,
    LegacyDutyUnresolved,
    UnconfirmedEvidence,
    ConflictingEvidence,
    DuplicateObservation,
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
    #[serde(default)]
    pub plan_revision: Option<String>,
    #[serde(default)]
    pub contents: BTreeMap<String, Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amendment: Option<ForwardAmendment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<Acceptance>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ForwardAmendment {
    parent: String,
    predecessor: String,
    #[serde(default, skip_serializing_if = "SourceOrigin::is_accepted")]
    origin: SourceOrigin,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SourceOrigin {
    #[default]
    Accepted,
    PlannedPending {
        plan_revision: String,
        preimages: BTreeMap<String, String>,
    },
    UnacceptedPlanHistory {
        original_plan_revision: String,
        original_plan_object: String,
        superseding_plan_revision: String,
        superseding_plan_object: String,
        preimages: BTreeMap<String, String>,
    },
}

impl SourceOrigin {
    fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted)
    }
}

impl Decision {
    pub fn plan_digest(&self) -> Result<String, String> {
        let mut plan = self.clone();
        plan.acceptance = None;
        let bytes = serde_json::to_vec(&plan).map_err(|error| error.to_string())?;
        Ok(digest(&bytes))
    }

    fn accepted(&self) -> Result<bool, String> {
        if self.amendment.is_some()
            && (!self.gates.is_empty()
                || !self.retired_gates.is_empty()
                || !self.scope_corrections.is_empty())
        {
            return Ok(false);
        }
        let current = self.plan_digest()?;
        Ok(self.acceptance.as_ref().is_some_and(|acceptance| {
            acceptance.independent_of_implementer
                && !acceptance.reviewer.trim().is_empty()
                && acceptance.content_digest == current
        }))
    }
}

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
    pub manifest_digest: String,
    pub specification_digest: String,
    pub toolchain_digest: Option<String>,
    pub changed_sources: usize,
    pub frozen_gates: usize,
    pub gate_retention: BTreeMap<String, GateRetention>,
    pub formal_gate_set_minimal: bool,
    pub pre_push_regression_necessity_assessed: bool,
    pub ledger: BTreeMap<LedgerClass, usize>,
    pub admitted_gates: Vec<String>,
    pub retired_gates: Vec<String>,
    pub enforcement: &'static str,
    pub violations: Vec<String>,
}

#[must_use]
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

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

fn is_record(path: &str) -> bool {
    path.strip_prefix(ROOT).is_some_and(|name| {
        name == "baseline.json"
            || (name.starts_with("decisions/") && name.ends_with(".json"))
            || (name.starts_with("reviews/") && name.ends_with(".md"))
    })
}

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

fn is_source(git: &Git<'_>, head: &str, path: &str, linked: &BTreeSet<String>) -> bool {
    let document = path.ends_with(".md") && (path.starts_with("docs/") || !path.contains('/'));
    !(is_record(path) || document) || linked.contains(path) || compiled_in(git, head, path)
}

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

fn compiled_source(formal: &str, line: &str) -> Option<String> {
    let relative = line
        .trim()
        .strip_prefix("#[path = \"../../src/")?
        .strip_suffix("\"]")?;
    let (krate, _) = formal.split_once("/tests/formal/")?;
    Some(format!("{krate}/src/{relative}"))
}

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
        conditional = line.starts_with("#[cfg") || (conditional && line.starts_with("#["));
    }
    sources
}

fn proves(git: &Git<'_>, head: &str, formal: &str, rule_path: &str) -> bool {
    registered_proof(git, head, formal) && compiled_sources(git, head, formal).contains(rule_path)
}

fn proven_sources(git: &Git<'_>, revision: &str) -> BTreeSet<String> {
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

fn planned_first(git: &Git<'_>, base: (&str, &Tree), head: &str, decision: &Decision) -> bool {
    planned_first_at_depth(git, base, head, decision, 0)
}

fn planned_first_at_depth(
    git: &Git<'_>,
    base: (&str, &Tree),
    head: &str,
    decision: &Decision,
    depth: usize,
) -> bool {
    validated_plan(git, base, head, head, decision, depth).is_some()
}

enum ValidatedPlan {
    Original,
    Transition(String),
}

fn validated_plan(
    git: &Git<'_>,
    base: (&str, &Tree),
    head: &str,
    audit_head: &str,
    decision: &Decision,
    depth: usize,
) -> Option<ValidatedPlan> {
    if depth >= MAX_CHAIN {
        return None;
    }
    let planned = if let Some(amendment) = &decision.amendment {
        ValidatedPlan::Transition(accepted_record_snapshot(
            git,
            head,
            audit_head,
            decision,
            &amendment.parent,
        )?)
    } else {
        ValidatedPlan::Original
    };
    let snapshot = match &planned {
        ValidatedPlan::Original => head,
        ValidatedPlan::Transition(receipt) => receipt,
    };
    planned_first_at_snapshot(git, base, snapshot, audit_head, decision, depth).then_some(planned)
}

fn planned_first_at_snapshot(
    git: &Git<'_>,
    base: (&str, &Tree),
    head: &str,
    audit_head: &str,
    decision: &Decision,
    depth: usize,
) -> bool {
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
        || plan.amendment != decision.amendment
        || (decision.amendment.is_some()
            && (plan.obligations != decision.obligations
                || !plan.contents.is_empty()
                || plan.plan_revision.is_some()))
        || git(&["merge-base", "--is-ancestor", revision, head]).is_err()
    {
        return false;
    }
    let Ok(then) = tree_of(git, revision) else {
        return false;
    };
    if let Some(amendment) = &decision.amendment {
        return forward_planned_first(
            git,
            base,
            (head, revision, audit_head),
            &then,
            decision,
            amendment,
            depth,
        );
    }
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

fn decision_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn regular_mode(entry: &str) -> Option<&str> {
    let (mode, object) = entry.split_once(' ')?;
    (matches!(mode, "100644" | "100755") && full_revision(object)).then_some(mode)
}

fn transition_history_kept(
    git: &Git<'_>,
    parent: &str,
    head: &str,
    revision: &str,
    paths: &[String],
    immutable_record: Option<&str>,
    receipt_transition: Option<&str>,
) -> bool {
    let range = format!("{parent}..{head}");
    let since = format!("{revision}..{head}");
    let (Ok(commits), Ok(after)) = (
        text(git, &["rev-list", &range]),
        text(git, &["rev-list", "--ancestry-path", &since]),
    ) else {
        return false;
    };
    let after: BTreeSet<&str> = after.lines().collect();
    for commit in commits.lines() {
        if immutable_record.is_none() && after.contains(commit) {
            continue;
        }
        let mut args = vec![
            "--literal-pathspecs",
            "diff-tree",
            "--root",
            "-m",
            "--no-renames",
            "--no-commit-id",
            "--name-only",
            "-r",
            "-z",
            commit,
            "--",
        ];
        args.extend(immutable_record);
        args.extend(paths.iter().map(String::as_str));
        let Ok(changes) = git(&args) else {
            return false;
        };
        for changed in changes
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
        {
            if immutable_record.is_some_and(|record| changed == record.as_bytes()) {
                if receipt_transition == Some(commit) {
                    continue;
                }
                return false;
            }
            if !after.contains(commit) || !paths.iter().any(|path| path.as_bytes() == changed) {
                return false;
            }
        }
    }
    true
}

fn source_untouched(git: &Git<'_>, receipt: &str, head: &str, paths: &[String]) -> bool {
    git(&["merge-base", "--is-ancestor", receipt, head]).is_ok()
        && transition_history_kept(git, receipt, head, head, paths, None, None)
}

fn canonical_decision<'a>(
    records: &'a [(String, Decision)],
    tree: &Tree,
    id: &str,
) -> Option<&'a Decision> {
    let record = format!("{DECISIONS}{id}.json");
    if !tree
        .get(&record)
        .is_some_and(|entry| regular_mode(entry).is_some())
    {
        return None;
    }
    let mut matching = records.iter().filter(|(_, item)| item.id == id);
    let (path, decision) = matching.next()?;
    (path == &record && matching.next().is_none()).then_some(decision)
}

fn exact_tree_object(git: &Git<'_>, revision: &str, path: &str) -> Result<Option<String>, String> {
    let bytes = git(&[
        "--literal-pathspecs",
        "ls-tree",
        "-z",
        "--full-tree",
        revision,
        "--",
        path,
    ])?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let entry = std::str::from_utf8(&bytes).map_err(|_| "invalid tree entry")?;
    let (meta, name) = entry
        .strip_suffix('\0')
        .and_then(|entry| entry.split_once('\t'))
        .ok_or("invalid tree entry")?;
    let mut fields = meta.split(' ');
    let (Some(mode), Some(kind), Some(object), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err("invalid tree entry".into());
    };
    if name != path || kind != "blob" || !full_revision(object) {
        return Err("invalid tree object".into());
    }
    Ok(Some(format!("{mode} {object}")))
}

fn accepted_record_snapshot(
    git: &Git<'_>,
    head: &str,
    audit_head: &str,
    decision: &Decision,
    before: &str,
) -> Option<String> {
    let revision = decision.plan_revision.as_deref()?;
    if !full_revision(revision)
        || !full_revision(before)
        || !decision_id(&decision.id)
        || !decision.accepted().ok()?
        || git(&["merge-base", "--is-ancestor", before, head]).is_err()
        || git(&["merge-base", "--is-ancestor", revision, head]).is_err()
        || git(&["merge-base", "--is-ancestor", head, audit_head]).is_err()
    {
        return None;
    }
    let record = format!("{DECISIONS}{}.json", decision.id);
    let tree = tree_of(git, audit_head).ok()?;
    let records = all_decisions(git, audit_head).ok()?;
    let canonical = canonical_decision(&records, &tree, &decision.id)?;
    let predecessor = if let Some(amendment) = &decision.amendment {
        if !decision_id(&amendment.predecessor) {
            return None;
        }
        canonical_decision(&records, &tree, &amendment.predecessor)?;
        Some(format!("{DECISIONS}{}.json", amendment.predecessor))
    } else {
        None
    };
    if serde_json::to_vec(canonical).ok()? != serde_json::to_vec(decision).ok()? {
        return None;
    }
    let current = tree.get(&record)?;
    let plan = exact_tree_object(git, revision, &record).ok()??;
    if current == &plan || regular_mode(&plan).is_none() {
        return None;
    }
    let range = format!("{before}..{head}");
    let history = text(git, &["rev-list", "--first-parent", &range]).ok()?;
    let mut snapshot = None;
    for commit in history.lines() {
        if exact_tree_object(git, commit, &record).ok()?.as_ref() != Some(current) {
            break;
        }
        snapshot = Some(commit);
    }
    let snapshot = snapshot?;
    let previous = text(git, &["rev-parse", &format!("{snapshot}^1")]).ok()?;
    if snapshot == revision
        || git(&["merge-base", "--is-ancestor", revision, snapshot]).is_err()
        || exact_tree_object(git, &previous, &record).ok()?.as_ref() != Some(&plan)
        || !transition_history_kept(
            git,
            revision,
            audit_head,
            revision,
            &[],
            Some(&record),
            Some(snapshot),
        )
        || predecessor.as_deref().is_some_and(|record| {
            !transition_history_kept(git, snapshot, audit_head, snapshot, &[], Some(record), None)
        })
    {
        return None;
    }
    Some(snapshot.to_owned())
}

fn obligation_evidence_fits(
    git: &Git<'_>,
    head: &str,
    kind: ObligationKind,
    evidence: &str,
) -> bool {
    match kind {
        ObligationKind::VerusProof => registered_proof(git, head, evidence),
        ObligationKind::NotRequired | ObligationKind::RuleWithdrawn => exists(git, head, evidence),
        _ => evidence.ends_with(".rs") && exists(git, head, evidence),
    }
}

fn original_plan_precedes_pending_source(
    git: &Git<'_>,
    base: (&str, &Tree),
    parent: &str,
    prior: &Decision,
    revision: &str,
    selected: &[String],
) -> bool {
    if !full_revision(revision)
        || revision == parent
        || prior.amendment.is_some()
        || !prior.gates.is_empty()
        || !prior.retired_gates.is_empty()
        || !prior.scope_corrections.is_empty()
        || prior.paths.is_empty()
        || prior.paths.iter().collect::<BTreeSet<_>>().len() != prior.paths.len()
        || prior
            .plan_revision
            .as_deref()
            .is_some_and(|plan| plan != revision || prior.contents.is_empty())
        || prior
            .contents
            .keys()
            .any(|path| !prior.paths.contains(path))
        || selected
            .iter()
            .any(|path| prior.contents.contains_key(path))
        || git(&["merge-base", "--is-ancestor", base.0, revision]).is_err()
        || git(&["merge-base", "--is-ancestor", revision, parent]).is_err()
    {
        return false;
    }
    let (Ok(tree), Ok(records)) = (tree_of(git, revision), all_decisions(git, revision)) else {
        return false;
    };
    let Some(plan) = canonical_decision(&records, &tree, &prior.id) else {
        return false;
    };
    if !plan.accepted().unwrap_or(false)
        || plan.plan_revision.is_some()
        || plan.amendment.is_some()
        || !plan.gates.is_empty()
        || !plan.retired_gates.is_empty()
        || !plan.scope_corrections.is_empty()
        || plan.baseline != prior.baseline
        || plan.requirement != prior.requirement
        || plan.paths != prior.paths
        || plan.obligations != prior.obligations
        || plan.contents.keys().any(|path| !plan.paths.contains(path))
        || selected.iter().any(|path| plan.contents.contains_key(path))
        || (prior.plan_revision.is_none()
            && !serde_json::to_vec(plan).is_ok_and(|bytes| {
                serde_json::to_vec(prior).is_ok_and(|expected| bytes == expected)
            }))
        || prior
            .paths
            .iter()
            .any(|path| tree.get(path) != base.1.get(path))
    {
        return false;
    }
    let prior_record_valid = if prior.plan_revision.is_some() {
        let Some(snapshot) = accepted_record_snapshot(git, parent, parent, prior, revision) else {
            return false;
        };
        let Ok(receipt_tree) = tree_of(git, &snapshot) else {
            return false;
        };
        prior
            .contents
            .iter()
            .all(|(path, object)| receipt_tree.get(path) == object.as_ref())
    } else {
        let record = format!("{DECISIONS}{}.json", prior.id);
        transition_history_kept(git, revision, parent, revision, &[], Some(&record), None)
    };
    prior_record_valid
        && transition_history_kept(git, base.0, parent, revision, &prior.paths, None, None)
}

fn original_unaccepted_plan(decision: &Decision) -> bool {
    decision.accepted().unwrap_or(false)
        && decision.plan_revision.is_none()
        && decision.amendment.is_none()
        && decision.contents.is_empty()
        && decision.gates.is_empty()
        && decision.retired_gates.is_empty()
        && decision.scope_corrections.is_empty()
        && !decision.paths.is_empty()
        && decision.paths.iter().collect::<BTreeSet<_>>().len() == decision.paths.len()
}

fn unaccepted_recovery_history(
    git: &Git<'_>,
    base: (&str, &Tree),
    parent: &str,
    prior: &Decision,
    original: (&str, &str),
    superseding: (&str, &str),
    selected: &[String],
) -> bool {
    let (first, first_object) = original;
    let (second, second_object) = superseding;
    if !original_unaccepted_plan(prior)
        || !full_revision(first)
        || !full_revision(second)
        || first == second
        || first_object == second_object
        || regular_mode(first_object).is_none()
        || regular_mode(first_object) != regular_mode(second_object)
        || !prior.paths.iter().all(|path| !checker_source(path))
        || git(&["merge-base", "--is-ancestor", base.0, first]).is_err()
        || git(&["merge-base", "--is-ancestor", first, second]).is_err()
        || git(&["merge-base", "--is-ancestor", second, parent]).is_err()
    {
        return false;
    }
    let Ok(baseline_records) = all_decisions(git, base.0) else {
        return false;
    };
    if baseline_records.iter().any(|(_, item)| {
        item.id == prior.id || selected.iter().any(|path| item.contents.contains_key(path))
    }) {
        return false;
    }
    let record = format!("{DECISIONS}{}.json", prior.id);
    let (Ok(first_tree), Ok(second_tree), Ok(parent_tree), Ok(first_records), Ok(second_records)) = (
        tree_of(git, first),
        tree_of(git, second),
        tree_of(git, parent),
        all_decisions(git, first),
        all_decisions(git, second),
    ) else {
        return false;
    };
    let (Some(plan), Some(revised)) = (
        canonical_decision(&first_records, &first_tree, &prior.id),
        canonical_decision(&second_records, &second_tree, &prior.id),
    ) else {
        return false;
    };
    if !original_unaccepted_plan(plan)
        || !original_unaccepted_plan(revised)
        || plan.baseline != base.0
        || revised.baseline != base.0
        || plan.paths != revised.paths
        || revised.paths != prior.paths
        || plan.obligations != revised.obligations
        || revised.obligations != prior.obligations
        || !revised
            .requirement
            .strip_prefix(&plan.requirement)
            .is_some_and(|addition| addition.starts_with('\n') && !addition.trim().is_empty())
        || !serde_json::to_vec(revised)
            .is_ok_and(|bytes| serde_json::to_vec(prior).is_ok_and(|current| bytes == current))
        || first_tree.get(&record).map(String::as_str) != Some(first_object)
        || second_tree.get(&record).map(String::as_str) != Some(second_object)
        || parent_tree.get(&record).map(String::as_str) != Some(second_object)
        || plan
            .paths
            .iter()
            .any(|path| first_tree.get(path) != base.1.get(path))
    {
        return false;
    }
    let single_parent = |commit: &str| -> Option<String> {
        let text = text(git, &["rev-list", "--parents", "-n", "1", commit]).ok()?;
        let fields: Vec<_> = text.split_whitespace().collect();
        let [object, previous] = fields.as_slice() else {
            return None;
        };
        (*object == commit).then(|| (*previous).to_owned())
    };
    let (Some(before_first), Some(before_second)) = (single_parent(first), single_parent(second))
    else {
        return false;
    };
    let original_started = match exact_tree_object(git, &before_first, &record) {
        Ok(None) => {
            transition_history_kept(git, base.0, first, first, &[], Some(&record), Some(first))
        }
        Ok(Some(draft_object)) => (|| -> Option<bool> {
            let draft_tree = tree_of(git, &before_first).ok()?;
            let drafts = all_decisions(git, &before_first).ok()?;
            let draft = canonical_decision(&drafts, &draft_tree, &prior.id)?;
            let before_draft = single_parent(&before_first)?;
            Some(
                regular_mode(&draft_object) == regular_mode(first_object)
                    && draft.acceptance.is_none()
                    && draft.plan_digest().ok()? == plan.plan_digest().ok()?
                    && exact_tree_object(git, &before_draft, &record)
                        .ok()?
                        .is_none()
                    && transition_history_kept(
                        git,
                        base.0,
                        &before_first,
                        &before_first,
                        &[],
                        Some(&record),
                        Some(&before_first),
                    )
                    && transition_history_kept(
                        git,
                        &before_first,
                        first,
                        first,
                        &[],
                        Some(&record),
                        Some(first),
                    ),
            )
        })()
        .unwrap_or(false),
        Err(_) => false,
    };
    if !original_started
        || exact_tree_object(git, &before_second, &record)
            .ok()
            .flatten()
            .as_deref()
            != Some(first_object)
        || !selected.iter().all(|path| {
            exact_tree_object(git, &before_second, path)
                .ok()
                .flatten()
                .as_ref()
                .is_some_and(|object| Some(object) != base.1.get(path))
        })
        || !transition_history_kept(git, first, parent, first, &[], Some(&record), Some(second))
        || !transition_history_kept(git, base.0, parent, first, &prior.paths, None, None)
    {
        return false;
    }
    let range = format!("{}..{parent}", base.0);
    let Ok(commits) = text(git, &["rev-list", &range]) else {
        return false;
    };
    for commit in commits.lines() {
        let Ok(changed) = git(&[
            "--literal-pathspecs",
            "diff-tree",
            "--root",
            "-m",
            "--no-renames",
            "--no-commit-id",
            "--name-only",
            "-r",
            "-z",
            commit,
            "--",
            DECISIONS,
        ]) else {
            return false;
        };
        for path in changed
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
        {
            let Ok(path) = std::str::from_utf8(path) else {
                return false;
            };
            let Ok(object) = exact_tree_object(git, commit, path) else {
                return false;
            };
            if object.is_none() {
                continue;
            }
            if !path.ends_with(".json") {
                return false;
            }
            let Ok(bytes) = blob(git, commit, path) else {
                return false;
            };
            let Ok(item) = serde_json::from_slice::<Decision>(&bytes) else {
                return false;
            };
            if (item.id == prior.id && path != record)
                || (item.baseline == base.0
                    && selected.iter().any(|path| item.contents.contains_key(path)))
            {
                return false;
            }
        }
    }
    true
}

fn forward_planned_first(
    git: &Git<'_>,
    base: (&str, &Tree),
    revisions: (&str, &str, &str),
    then: &Tree,
    decision: &Decision,
    amendment: &ForwardAmendment,
    depth: usize,
) -> bool {
    let (head, revision, audit_head) = revisions;
    let parent = amendment.parent.as_str();
    let predecessor = amendment.predecessor.as_str();
    let paths: BTreeSet<_> = decision.paths.iter().collect();
    if !full_revision(parent)
        || parent == revision
        || !decision_id(predecessor)
        || !decision_id(&decision.id)
        || predecessor == decision.id
        || decision.baseline != base.0
        || paths.is_empty()
        || paths.len() != decision.paths.len()
        || decision.contents.len() != paths.len()
        || git(&["merge-base", "--is-ancestor", base.0, parent]).is_err()
        || !text(git, &["rev-list", "--first-parent", revision])
            .is_ok_and(|history| history.lines().any(|commit| commit == parent))
    {
        return false;
    }
    let record = format!("{DECISIONS}{predecessor}.json");
    let current_record = format!("{DECISIONS}{}.json", decision.id);
    let (Ok(parent_tree), Ok(after_tree), Ok(parent_records), Ok(plan_records), Ok(head_records)) = (
        tree_of(git, parent),
        tree_of(git, head),
        all_decisions(git, parent),
        all_decisions(git, revision),
        all_decisions(git, head),
    ) else {
        return false;
    };
    let Some(prior) = canonical_decision(&parent_records, &parent_tree, predecessor) else {
        return false;
    };
    let Some(current) = canonical_decision(&head_records, &after_tree, &decision.id) else {
        return false;
    };
    if parent_tree.contains_key(&current_record)
        || parent_records
            .iter()
            .any(|(_, item)| item.id == decision.id)
        || canonical_decision(&plan_records, then, &decision.id).is_none()
        || !serde_json::to_vec(current)
            .is_ok_and(|bytes| serde_json::to_vec(decision).is_ok_and(|expected| bytes == expected))
        || prior.baseline != base.0
        || !prior.accepted().unwrap_or(false)
        || after_tree.get(&record) != parent_tree.get(&record)
        || canonical_decision(&head_records, &after_tree, predecessor).is_none()
        || prior.obligations.is_empty()
        || !prior.obligations.iter().all(|obligation| {
            decision.obligations.contains(obligation)
                && (obligation.kind == ObligationKind::NotRequired
                    || !obligation.evidence.is_empty())
                && obligation.evidence.iter().all(|evidence| {
                    obligation_evidence_fits(git, parent, obligation.kind, evidence)
                })
        })
    {
        return false;
    }
    let has_transition = parent_records.iter().any(|(_, item)| {
        item.baseline == base.0
            && item.amendment.is_some()
            && item.plan_revision.is_some()
            && item.accepted().unwrap_or(false)
            && decision
                .paths
                .iter()
                .any(|path| item.contents.contains_key(path))
    });
    let origin_valid = match &amendment.origin {
        SourceOrigin::Accepted => {
            match validated_plan(git, base, parent, audit_head, prior, depth + 1) {
                Some(ValidatedPlan::Original) => !has_transition,
                Some(ValidatedPlan::Transition(receipt)) => {
                    source_untouched(git, &receipt, parent, &decision.paths)
                }
                None => false,
            }
        }
        SourceOrigin::PlannedPending {
            plan_revision,
            preimages,
        } => {
            !has_transition
                && preimages.len() == paths.len()
                && original_plan_precedes_pending_source(
                    git,
                    base,
                    parent,
                    prior,
                    plan_revision,
                    &decision.paths,
                )
        }
        SourceOrigin::UnacceptedPlanHistory {
            original_plan_revision,
            original_plan_object,
            superseding_plan_revision,
            superseding_plan_object,
            preimages,
        } => {
            !has_transition
                && preimages.len() == paths.len()
                && unaccepted_recovery_history(
                    git,
                    base,
                    parent,
                    prior,
                    (original_plan_revision, original_plan_object),
                    (superseding_plan_revision, superseding_plan_object),
                    &decision.paths,
                )
        }
    };
    if !origin_valid {
        return false;
    }
    let (Ok(parent_links), Ok(head_links)) = (link_targets(git, parent), link_targets(git, head))
    else {
        return false;
    };
    let proven_before = proven_sources(git, base.0);
    for path in &decision.paths {
        let (Some(before), Some(after)) = (parent_tree.get(path), after_tree.get(path)) else {
            return false;
        };
        if is_record(path)
            || !is_source(git, parent, path, &parent_links)
            || !is_source(git, head, path, &head_links)
            || !prior.paths.contains(path)
            || base.1.get(path) == Some(before)
            || match &amendment.origin {
                SourceOrigin::Accepted => {
                    prior.contents.get(path).and_then(Option::as_ref) != Some(before)
                }
                SourceOrigin::PlannedPending { preimages, .. }
                | SourceOrigin::UnacceptedPlanHistory { preimages, .. } => {
                    preimages.get(path) != Some(before)
                }
            }
            || then.get(path) != Some(before)
            || before == after
            || regular_mode(before).is_none()
            || regular_mode(before) != regular_mode(after)
            || decision.contents.get(path).and_then(Option::as_ref) != Some(after)
            || ((is_pure_rule(path) || proven_before.contains(path))
                && !prior.obligations.iter().any(|obligation| {
                    obligation.kind == ObligationKind::VerusProof
                        && obligation
                            .evidence
                            .iter()
                            .any(|formal| proves(git, parent, formal, path))
                }))
        {
            return false;
        }
    }
    transition_history_kept(
        git,
        parent,
        head,
        revision,
        &decision.paths,
        Some(&record),
        None,
    )
}

#[derive(Default, Eq, PartialEq)]
struct Selection {
    target: BTreeSet<Vec<String>>,
    filters: BTreeSet<String>,
    skips: BTreeSet<String>,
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

struct Duty {
    witness: bool,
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

fn observes_input(row: &Value, claim: &Responsibility) -> bool {
    let listed = |key: &str| row[key].as_array().is_some_and(|items| !items.is_empty());
    !claim.subject.trim().is_empty()
        && match claim.territory {
            Territory::PhysicalWitness => listed("nativeEvidence"),
            Territory::TcbStructure => listed("impactInputs"),
        }
}

fn gate_obligation_unique(
    gates: &BTreeMap<String, Value>,
    id: &str,
    row: &Value,
    claim: &Responsibility,
) -> bool {
    let selection = Selection::of(&row["command"]);
    gates.iter().all(|(other, candidate)| {
        other == id
            || (Selection::of(&candidate["command"]) != selection
                && candidate["responsibility"]["obligationId"].as_str()
                    != Some(claim.obligation_id.as_str()))
    })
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

fn all_decisions(git: &Git<'_>, head: &str) -> Result<Vec<(String, Decision)>, String> {
    let listing = git(&["ls-tree", "-r", "-z", "--name-only", head, "--", DECISIONS])?;
    let mut all = Vec::new();
    for path in listing.split(|byte| *byte == 0).filter(|p| !p.is_empty()) {
        let path = std::str::from_utf8(path).map_err(|_| "a decision path is not UTF-8")?;
        let decision: Decision = serde_json::from_slice(&blob(git, head, path)?)
            .map_err(|error| format!("invalid change decision {path}: {error}"))?;
        all.push((path.to_owned(), decision));
    }
    Ok(all)
}

fn checker_source(path: &str) -> bool {
    path.starts_with("crates/cockpit-verification/src/guardrail")
        || path.starts_with("crates/cockpit-verification/src/gate_admission")
        || path == "crates/cockpit-verification/src/bin/cockpit-guardrail.rs"
}

fn retention_input_matches(row: &Value, evidence: &RetentionEvidence) -> bool {
    match (evidence.territory, &evidence.native_observation) {
        (Territory::PhysicalWitness, Some(observation)) => {
            !observation.reason.trim().is_empty()
                && row["nativeEvidence"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|entry| {
                        serde_json::from_value::<crate::gate_plan::NativeEvidenceRequirement>(
                            entry.clone(),
                        )
                        .is_ok_and(|registered| registered == *observation)
                    })
        }
        (Territory::TcbStructure, None) => row["impactInputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|pattern| wildcard_match(pattern, &evidence.evidence_path)),
        _ => false,
    }
}

fn check_gate_retention<'a>(
    git: &Git<'_>,
    head: &str,
    tree: &Tree,
    gates: &BTreeMap<String, Value>,
    planned: impl Iterator<Item = &'a Decision>,
) -> BTreeMap<String, GateRetention> {
    let regular = |path: &str| {
        tree.get(path)
            .is_some_and(|entry| entry.starts_with("100644 ") || entry.starts_with("100755 "))
    };
    let eligible = planned
        .filter(|decision| {
            decision.acceptance.as_ref().is_some_and(|acceptance| {
                acceptance.report.starts_with("tests/ci/guardrail/reviews/")
                    && regular(&acceptance.report)
                    && blob(git, head, &acceptance.report)
                        .is_ok_and(|bytes| bytes.iter().any(|byte| !byte.is_ascii_whitespace()))
            }) && !decision.paths.is_empty()
                && decision.paths.iter().all(|path| {
                    !checker_source(path)
                        && decision.contents.get(path) == Some(&tree.get(path).cloned())
                })
        })
        .flat_map(|decision| &decision.gates)
        .filter_map(|gate| gate.retention.as_ref().map(|evidence| (gate, evidence)))
        .fold(
            BTreeMap::<&str, Vec<_>>::new(),
            |mut entries, (gate, evidence)| {
                entries.entry(&gate.id).or_default().push((gate, evidence));
                entries
            },
        );

    let mut assessment = BTreeMap::new();
    let mut observations = BTreeMap::<(&str, &str), Vec<&str>>::new();
    for (id, row) in gates {
        let result = match serde_json::from_value::<Responsibility>(row["responsibility"].clone()) {
            Err(_) => GateRetention::LegacyDutyUnresolved,
            Ok(claim) => {
                let matching: Vec<_> = eligible
                    .get(id.as_str())
                    .into_iter()
                    .flatten()
                    .filter(|(gate, _)| gate.registration_digest == registration_digest(row))
                    .collect();
                match matching.as_slice() {
                    [(_, evidence)]
                        if !claim.obligation_id.trim().is_empty()
                            && claim
                                .admitted(gate_obligation_unique(gates, id, row, &claim), true)
                            && observes_input(row, &claim)
                            && evidence.obligation_id == claim.obligation_id
                            && evidence.subject == claim.subject
                            && evidence.territory == claim.territory
                            && retention_input_matches(row, evidence)
                            && !evidence.fact.trim().is_empty()
                            && !evidence.ordinary_coverage_reason.trim().is_empty()
                            && !checker_source(&evidence.evidence_path)
                            && !evidence.evidence_path.starts_with("tests/ci/guardrail/")
                            && regular(&evidence.evidence_path)
                            && blob(git, head, &evidence.evidence_path).is_ok_and(|bytes| {
                                !bytes.is_empty() && digest(&bytes) == evidence.evidence_digest
                            }) =>
                    {
                        observations
                            .entry((evidence.subject.trim(), evidence.fact.trim()))
                            .or_default()
                            .push(id);
                        GateRetention::Reviewed
                    }
                    [_, _, ..] => GateRetention::ConflictingEvidence,
                    _ => GateRetention::UnconfirmedEvidence,
                }
            }
        };
        assessment.insert(id.clone(), result);
    }
    for ids in observations.into_values().filter(|ids| ids.len() > 1) {
        for id in ids {
            assessment.insert(id.to_owned(), GateRetention::DuplicateObservation);
        }
    }
    assessment
}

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
    let history_records = all_decisions(git, head)?;
    let history: Vec<Decision> = history_records
        .iter()
        .map(|(_, decision)| decision.clone())
        .collect();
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
    let before_tree = tree_of(git, base)?;
    let after_tree = tree_of(git, head)?;
    let rows_result = check_required_rows(git, head, &before_tree, &after_tree, &history);
    let decisions: Vec<_> = history
        .into_iter()
        .filter(|decision| decision.baseline == base)
        .collect();
    let mut violations = Vec::new();
    for (path, decision) in &history_records {
        if decision.amendment.is_some()
            && decision.baseline != base
            && before_tree.get(path) != after_tree.get(path)
        {
            violations.push(format!(
                "decision {}: forward amendment uses wrong baseline",
                decision.id
            ));
        }
    }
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

    if let Err(e) = rows_result {
        violations.push(format!("required test rows: {e}"));
    }
    for (path, content) in &before_tree {
        if path.starts_with(DECISIONS) && after_tree.get(path) != Some(content) {
            violations.push(format!(
                "{path}: an earlier decision was changed or removed"
            ));
        }
    }
    let planned: Vec<_> = decisions
        .iter()
        .zip(&accepted)
        .map(|(decision, ok)| {
            if *ok {
                validated_plan(git, (base, &before_tree), head, head, decision, 0)
            } else {
                None
            }
        })
        .collect();
    for ((decision, accepted), planned) in decisions.iter().zip(&accepted).zip(&planned) {
        if decision.amendment.is_some() && planned.is_none() {
            let reason =
                if *accepted && decision.plan_revision.is_none() && decision.contents.is_empty() {
                    "pending forward amendment"
                } else {
                    "invalid forward amendment"
                };
            violations.push(format!("decision {}: {reason}", decision.id));
        }
    }

    let changed = changed_paths(git, base, head)?;
    let linked = link_targets(git, head)?;
    let sources: Vec<_> = changed
        .iter()
        .filter(|path| is_source(git, head, path, &linked))
        .collect();
    let proven_before = proven_sources(git, base);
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
        let transitioned = naming
            .iter()
            .any(|(_, plan)| matches!(plan, Some(ValidatedPlan::Transition(_))));
        let current: Vec<_> = naming
            .iter()
            .filter(|(decision, plan)| {
                decision.contents.get(path) == Some(&content)
                    && match plan {
                        Some(ValidatedPlan::Original) => !transitioned,
                        Some(ValidatedPlan::Transition(receipt)) => {
                            source_untouched(git, receipt, head, std::slice::from_ref(path))
                        }
                        None => false,
                    }
            })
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
                let fits = obligation_evidence_fits(git, head, obligation.kind, evidence);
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
        let unique = gate_obligation_unique(&after, id, row, &claim);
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

    let gate_retention = check_gate_retention(
        git,
        head,
        &after_tree,
        &after,
        decisions
            .iter()
            .zip(&planned)
            .filter_map(|(decision, planned)| planned.is_some().then_some(decision)),
    );
    let formal_gate_set_minimal = violations.is_empty()
        && !gate_retention.is_empty()
        && gate_retention
            .values()
            .all(|status| *status == GateRetention::Reviewed);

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
        gate_retention,
        formal_gate_set_minimal,
        pre_push_regression_necessity_assessed: false,
        ledger,
        admitted_gates,
        retired_gates,
        enforcement: "process_only",
        violations,
    })
}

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

mod required_test_rows_rule;
use required_test_rows_rule::judge_row as row_rule;

const REQUIRED_TABLE: &str = "tests/ci/workspace_required_tests.json";
const NAME_PLAN: &str = "tests/ci/guardrail/decisions/v7-ci-name-inventory.json";
const ROW_SOURCE: &str = "102f1f494f7fee773c7002349f5b15950ac0c681";
const ROW_TREE: &str = "ff3ba759396467a59d74ab3db58cc5b94c618fd7";
const NAMES: &str = "fea5e36ea0a0ea446340811f2a74c936021a2195f854ca591bd695cc60b4b988";
fn release_hosts(source: &[u8]) -> Result<[String; 5], String> {
    let source = std::str::from_utf8(source).map_err(|e| e.to_string())?;
    let (_, body) = source
        .split_once("enum ReleaseHost {")
        .ok_or("missing ReleaseHost")?;
    let (body, _) = body.split_once('}').ok_or("incomplete ReleaseHost")?;
    let hosts = body
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix(r#"#[serde(rename = ""#)?
                .strip_suffix(r#"")]"#)
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    if hosts.iter().collect::<BTreeSet<_>>().len() != 5 {
        return Err("ambiguous release hosts".into());
    }
    hosts
        .try_into()
        .map_err(|_| "incomplete release hosts".into())
}

#[derive(Clone, Copy)]
struct RowChange {
    present: bool,
    platforms_kept: bool,
    inputs_kept: bool,
    named_in_accepted_correction: bool,
}
enum RowVerdict {
    Kept,
    Corrected,
    Violation,
}
fn judge_row(change: RowChange) -> RowVerdict {
    row_rule!(change)
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SourceObject {
    path: String,
    blob: String,
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Sources {
    revision: String,
    tree: String,
    blobs: Vec<SourceObject>,
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequiredDuty {
    gate: String,
    category: String,
    command: Vec<String>,
    depends_on: Vec<String>,
    candidate_preflight: Value,
    pre_push: bool,
    hci_bound: bool,
    release_hosts: Vec<String>,
    excluded_selectors: Vec<String>,
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Platform {
    context: String,
    target: String,
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequiredRow {
    gate: String,
    target: String,
    name: String,
    platforms: Vec<Platform>,
    impact_inputs: Vec<String>,
}
impl RequiredRow {
    fn key(&self) -> String {
        format!("{}\t{}\t{}", self.gate, self.target, self.name)
    }
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct RequiredTable {
    source: Sources,
    duties: Vec<RequiredDuty>,
    rows: Vec<RequiredRow>,
}

fn decode_rows(data: &[u8]) -> Result<RequiredTable, String> {
    let table: RequiredTable =
        serde_json::from_slice(data).map_err(|e| format!("invalid test inventory: {e}"))?;
    let mut keys = BTreeSet::new();
    for r in &table.rows {
        if [&r.gate, &r.target, &r.name]
            .iter()
            .any(|v| v.is_empty() || v.contains(['\t', '\n', '\r']))
            || !keys.insert(r.key())
        {
            return Err("ambiguous test row".into());
        }
    }
    Ok(table)
}

fn expected_names(rows: &[RequiredRow]) -> Result<BTreeMap<String, (String, Vec<String>)>, String> {
    let mut groups = BTreeMap::new();
    let mut lines = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for row in rows {
        if !lines.insert(format!("{}\n", row.key())) {
            return Err("duplicate name".into());
        }
        targets.insert(&row.target);
        let (target, names) = groups
            .entry(row.gate.clone())
            .or_insert_with(|| (row.target.clone(), Vec::new()));
        if *target != row.target {
            return Err("inconsistent gate target".into());
        }
        names.push(row.name.clone());
    }
    if groups.len() != 24
        || targets.len() != 20
        || lines.len() != 82
        || digest(lines.into_iter().collect::<String>().as_bytes()) != NAMES
    {
        return Err("fixed test identities differ".into());
    }
    Ok(groups)
}

fn verify_command(command: &[String], target: &str, names: &[String]) -> Result<(), String> {
    let mut args = command.iter().map(String::as_str);
    if args.next() != Some("cargo") || args.next() != Some("test") {
        return Err("expected cargo test".into());
    }
    let mut package = None;
    let mut kind = None;
    let mut filters = Vec::new();
    let mut exact = false;
    while let Some(arg) = args.next() {
        match arg {
            "--locked" | "--offline" | "--" => {}
            "-p" | "--package" if package.is_none() => {
                package = Some(args.next().ok_or("missing package")?)
            }
            "--lib" if kind.is_none() => kind = Some("lib".to_owned()),
            "--bin" | "--test" if kind.is_none() => {
                kind = Some(format!(
                    "{}/{}",
                    &arg[2..],
                    args.next().ok_or("missing target")?
                ))
            }
            "--exact" if !exact => exact = true,
            f if !f.starts_with('-') => filters.push(f),
            _ => return Err("ambiguous target or selector".into()),
        }
    }
    if target
        != format!(
            "{}/{}",
            package.ok_or("missing package")?,
            kind.ok_or("missing target")?
        )
        || if exact {
            filters.len() != names.len() || names.iter().any(|n| !filters.contains(&n.as_str()))
        } else {
            match filters.as_slice() {
                [] => false,
                [module] if module.ends_with("::") => {
                    names.is_empty() || names.iter().any(|name| !name.starts_with(*module))
                }
                [full] => names.len() != 1 || names[0] != *full,
                _ => true,
            }
        }
    {
        return Err(format!("inconsistent original selectors for {target}"));
    }
    Ok(())
}

const SOURCE_BINDINGS: [(&str, &str); 19] = [
    (
        "tests/ci/repository_gate_manifest.json",
        "afb8d0aba1618ddc29f5764c20ef0cee08125797",
    ),
    (
        "crates/cockpit-cli/src/release_native_applicability.rs",
        "8bc4d89021a46872008f7d394d47c01add75f384",
    ),
    (
        ".github/workflows/release.yml",
        "e9c41eeaaa86071cbb1b2262ccc6ac6503e49fba",
    ),
    (
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/native_gates.rs",
        "43e46400b5ee493749de5e69631dbec5a6bd7e94",
    ),
    (
        "crates/cockpit-cli/tests/adopter_receipt_cli.rs",
        "b29b0860399393c72b68ac34e490333828b1c292",
    ),
    (
        "crates/cockpit-cli/tests/no_warnings_runner.rs",
        "276476f6242b16ecafcf3b2962b7a2d0de069316",
    ),
    (
        "crates/cockpit-release/tests/published_predecessor.rs",
        "4ed7e5732fd7f04e40020538fe6771141655e77d",
    ),
    (
        "crates/cockpit-repository/tests/project_rule_draft.rs",
        "43107fcb73098eef4b34cc9383b7e58c55b3be14",
    ),
    (
        "crates/cockpit-verification/src/current_release_documentation.rs",
        "c44ac8cb89101fd83acb2e59f3878496fd04ba5c",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader.rs",
        "362f721e9715b4d2264c4047f80d8392184e28b6",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader/capability_claims.rs",
        "aab5cbd6efa20f3d4689b6ef8598596c18ea4a4a",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader/editorial_values.rs",
        "d3c5df123e2557c60225c1104548955afe9089ac",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader/markdown_inventory.rs",
        "0c00c2b9d7c0f649d357cf0b0e2ed881a609289d",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader/publication_rules.rs",
        "1b09f1f8f3e53f8921a65d72a71f4bcac90797d0",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader/rule_authority.rs",
        "99cdcce7a8d69f520a4e0959ea3f8a5dc2daed93",
    ),
    (
        "crates/cockpit-verification/src/documentation_reader/rule_authority/tests.rs",
        "435ae402f2b50e259b745500788b85af72ed541e",
    ),
    (
        "crates/cockpit-verification/src/documentation_test_references.rs",
        "ead38145272d6b1fb46362000ccec601ebfc9220",
    ),
    (
        "crates/cockpit-verification/src/lib.rs",
        "2eca2382c592682f1efef433cc6f6a4f4ca691fa",
    ),
    (
        "crates/cockpit-verification/tests/retirement_policy.rs",
        "2455a37df92a615aa777c420065a3bef21c8bfa0",
    ),
];
const FORMAL_IDS: [&str; 17] = [
    "ci_hci_dependency_cycle_admission",
    "ci_hci_dependency_cycle_projection",
    "ci_hci_human_takeover_outcome",
    "ci_hci_mcp_coordination_acknowledge_binding",
    "ci_hci_mcp_coordination_impact_binding",
    "ci_hci_mcp_coordination_pause_request",
    "ci_hci_mcp_coordination_recover_binding",
    "ci_hci_mcp_coordination_track_unknown",
    "ci_hci_mcp_parallel_slot_entry",
    "ci_hci_object_file_size_advisory_outcome",
    "ci_hci_ordinary_prefix_failure_diagnostic",
    "ci_hci_parallel_pr_conflict_handoff",
    "ci_hci_published_predecessor_exit",
    "ci_hci_release_receipt_custody",
    "ci_hci_reservation_lifetime",
    "ci_hci_work_item_retry_summary",
    "ci_hci_workspace_timeout_cli",
];

fn expected_table(git: &Git<'_>, proposed: &[RequiredRow]) -> Result<RequiredTable, String> {
    let names_by_gate = expected_names(proposed)?;
    let tree = text(
        git,
        &["rev-parse", "--verify", &format!("{ROW_SOURCE}^{{tree}}")],
    )?;
    if tree != ROW_TREE {
        return Err("wrong authority tree".into());
    }
    let entries = tree_of(git, ROW_SOURCE)?;
    let mut blobs = Vec::new();
    let mut hosts = None;
    for (path, id) in SOURCE_BINDINGS.into_iter().chain([(
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_proofs.rs",
        "f8ca8fdf5103244c19b850bf39dd13c1adf91f59",
    )]) {
        if entries.get(path) != Some(&format!("100644 {id}")) {
            return Err(format!("unbound source {path}"));
        }
        let bytes = blob(git, ROW_SOURCE, path)?;
        if path == "crates/cockpit-cli/src/release_native_applicability.rs" {
            hosts = Some(release_hosts(&bytes)?);
        }
        if blobs.len() < 19 {
            blobs.push(SourceObject {
                path: path.into(),
                blob: id.into(),
            })
        }
    }
    let hosts = hosts.ok_or("missing release host source")?;
    let original = gate_rows(git, ROW_SOURCE)?;
    let baseline = gate_rows(git, "2e3e0e50170e3f5b3fd05f8d2351b9de11c7a1cd")?;
    let manifest: Value =
        serde_json::from_slice(&blob(git, ROW_SOURCE, MANIFEST)?).map_err(|e| e.to_string())?;
    let push = manifest["prePushRegressions"]
        .as_array()
        .ok_or("missing prePush")?;
    let mut duties = Vec::new();
    let mut rows = Vec::new();
    for (gate, (target, names)) in names_by_gate {
        let source = original.get(&gate).ok_or("unregistered duty")?;
        if baseline.get(&gate) != Some(source) || push.iter().any(|r| r["id"] == gate) {
            return Err(format!("changed original duty {gate}"));
        }
        let command: Vec<String> =
            serde_json::from_value(source["command"].clone()).map_err(|e| e.to_string())?;
        verify_command(&command, &target, &names)?;
        let impact_inputs: Vec<String> =
            serde_json::from_value(source["impactInputs"].clone()).map_err(|e| e.to_string())?;
        for name in names {
            let platforms = std::iter::once(("formal", hosts[0].as_str()))
                .chain(hosts.iter().map(|t| ("release", t.as_str())))
                .map(|(context, t)| Platform {
                    context: context.into(),
                    target: t.into(),
                })
                .collect();
            rows.push(RequiredRow {
                gate: gate.clone(),
                target: target.clone(),
                name,
                platforms,
                impact_inputs: impact_inputs.clone(),
            });
        }
        duties.push(RequiredDuty {
            category: source["category"].as_str().ok_or("no category")?.into(),
            command,
            depends_on: serde_json::from_value(source["dependsOn"].clone())
                .map_err(|e| e.to_string())?,
            candidate_preflight: source["candidatePreflight"].clone(),
            pre_push: false,
            hci_bound: FORMAL_IDS.contains(&gate.as_str()),
            gate,
            release_hosts: hosts.to_vec(),
            excluded_selectors: vec![],
        });
    }
    rows.sort_by_cached_key(RequiredRow::key);
    Ok(RequiredTable {
        source: Sources {
            revision: ROW_SOURCE.into(),
            tree,
            blobs,
        },
        duties,
        rows,
    })
}

fn compare_fixed(expected: &RequiredTable, table: &RequiredTable) -> Result<(), String> {
    if expected.source != table.source {
        return Err("required test source correspondence".into());
    }
    if expected.duties != table.duties {
        return Err("required test original duty mapping".into());
    }
    if expected.rows != table.rows {
        return Err("required test identities, platforms or impact differ".into());
    }
    Ok(())
}

fn carry_rows(
    old: &RequiredTable,
    new: &RequiredTable,
    corrections: &BTreeSet<String>,
) -> Result<(), String> {
    for before in &old.rows {
        let key = before.key();
        let mut matching = new.rows.iter().filter(|r| r.key() == key);
        let after = matching.next();
        if matching.next().is_some() {
            return Err(format!("duplicate {key}"));
        }
        let change = RowChange {
            present: after.is_some(),
            platforms_kept: after
                .is_some_and(|r| before.platforms.iter().all(|p| r.platforms.contains(p))),
            inputs_kept: after.is_some_and(|r| {
                before
                    .impact_inputs
                    .iter()
                    .all(|p| r.impact_inputs.contains(p))
            }),
            named_in_accepted_correction: corrections.contains(&key),
        };
        if matches!(judge_row(change), RowVerdict::Violation) {
            return Err(format!("lost prior required test duty {key}"));
        }
    }
    Ok(())
}

fn check_required_rows(
    git: &Git<'_>,
    head: &str,
    before: &Tree,
    after: &Tree,
    history: &[Decision],
) -> Result<(), String> {
    let mut prior = BTreeSet::new();
    if let Some(id) = before.get(REQUIRED_TABLE) {
        prior.insert(id.clone());
    }
    let mut corrections = BTreeSet::new();
    for d in history {
        if let Some(Some(id)) = d.contents.get(REQUIRED_TABLE)
            && d.accepted()?
        {
            if !d.paths.iter().any(|p| p == REQUIRED_TABLE) {
                return Err("unplanned test table content".into());
            }
            prior.insert(id.clone());
            if !d.scope_corrections.is_empty()
                && after.get(REQUIRED_TABLE) == Some(id)
                && planned_first(git, (&d.baseline, &tree_of(git, &d.baseline)?), head, d)
            {
                corrections.extend(d.scope_corrections.iter().cloned());
            }
        }
    }
    let Some(current) = after.get(REQUIRED_TABLE) else {
        if prior.is_empty()
            && !after.contains_key(NAME_PLAN)
            && text(git, &["rev-list", "-1", head, "--", REQUIRED_TABLE])?.is_empty()
        {
            return Ok(());
        }
        return Err("required inventory absent".into());
    };
    if !current.starts_with("100644 ") {
        return Err("expected ordinary inventory file".into());
    }
    let table = decode_rows(&blob(git, head, REQUIRED_TABLE)?)?;
    compare_fixed(&expected_table(git, &table.rows)?, &table)?;
    for content in prior {
        let id = content
            .strip_prefix("100644 ")
            .filter(|v| full_revision(v))
            .ok_or("invalid accepted table binding")?;
        let old = decode_rows(&git(&["cat-file", "blob", id])?)?;
        carry_rows(&old, &table, &corrections)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
