//! Reconciles a committed candidate with the last accepted baseline.
//!
//! Every changed source must be named by an accepted change decision, and every
//! new or changed gate must pass the admission rule. The records live in the
//! candidate itself, so this is a process constraint: whoever can write the
//! candidate can write the records. Each report says so.

use crate::gate_admission as rule;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const ROOT: &str = "tests/ci/guardrail/";
const BASELINE: &str = "tests/ci/guardrail/baseline.json";
const DECISIONS: &str = "tests/ci/guardrail/decisions/";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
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
    /// Frozen gates must be classified before this time.
    pub classification_due_unix: u64,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub baseline: String,
    pub head: String,
    pub changed_sources: usize,
    pub frozen_gates: usize,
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
        if !exists(git, &link.revision, BASELINE) {
            return match link.previous {
                None => Ok(current),
                Some(_) => Err("the previous baseline is missing".into()),
            };
        }
        let earlier = baseline_at(git, &link.revision)?;
        if link.previous.as_deref() != Some(earlier.revision.as_str()) {
            return Err("baseline chain does not name its predecessor".into());
        }
        if link.classification_due_unix > earlier.classification_due_unix {
            return Err("a later baseline postpones the classification of frozen gates".into());
        }
        let step = judge(git, &earlier, &link.revision, 0)?;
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

/// Documents and the guardrail's own review records need no decision. The
/// baseline pointer is judged by the chain above instead.
fn is_source(path: &str) -> bool {
    !(path.ends_with(".md") || path.starts_with("docs/") || path.starts_with(ROOT))
}

fn is_pure_rule(path: &str) -> bool {
    path.ends_with("_rule.rs") || path.ends_with("/rule.rs")
}

/// A formal root proves a rule file only if it compiles that very file.
fn proves(formal: &str, source: &str, rule_path: &str) -> bool {
    let Some(relative) = rule_path
        .split_once("/src/")
        .map(|(_, tail)| format!("../../src/{tail}"))
    else {
        return false;
    };
    let same_crate = formal.split_once("/tests/formal/").map(|(krate, _)| krate)
        == rule_path.split_once("/src/").map(|(krate, _)| krate);
    same_crate && source.contains(&format!("#[path = \"{relative}\"]"))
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

/// Judge `head` against the accepted baseline it records. `now_unix` is
/// observed by the caller.
pub fn evaluate(git: &Git<'_>, head: &str, now_unix: u64) -> Result<Report, String> {
    if !full_revision(head) {
        return Err("the judged revision must be a full commit ID".into());
    }
    let baseline = verified_baseline(git, head)?;
    judge(git, &baseline, head, now_unix)
}

fn judge(git: &Git<'_>, baseline: &Baseline, head: &str, now_unix: u64) -> Result<Report, String> {
    let base = baseline.revision.as_str();
    let history = all_decisions(git, head)?;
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

    let changed = changed_paths(git, base, head)?;
    for path in changed.iter().filter(|path| is_source(path)) {
        let naming: Vec<_> = decisions
            .iter()
            .zip(&accepted)
            .filter(|(decision, _)| decision.paths.contains(path))
            .collect();
        let pure = is_pure_rule(path) && exists(git, head, path);
        let proven = naming.iter().any(|(decision, _)| {
            decision
                .obligations
                .iter()
                .filter(|obligation| obligation.kind == ObligationKind::VerusProof)
                .flat_map(|obligation| &obligation.evidence)
                .any(|formal| {
                    blob(git, head, formal)
                        .is_ok_and(|source| proves(formal, &String::from_utf8_lossy(&source), path))
                })
        });
        let obliged = naming
            .iter()
            .any(|(decision, _)| !decision.obligations.is_empty());
        if !rule::change_reconciled(
            !naming.is_empty(),
            naming.iter().any(|(_, current)| **current),
            obliged,
            pure,
            proven,
        ) {
            violations.push(if naming.is_empty() {
                format!("{path}: changed without a change decision")
            } else if pure && !proven {
                format!("{path}: changed pure rule has no proof of this file")
            } else {
                format!("{path}: its decision is not accepted or states no obligation")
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
                if !exists(git, head, evidence) {
                    violations.push(format!(
                        "decision {} evidence {evidence} is not committed",
                        decision.id
                    ));
                }
            }
        }
    }

    let before = gate_rows(git, base)?;
    let after = gate_rows(git, head)?;
    let mut frozen_gates = 0;
    let mut admitted_gates = Vec::new();
    let accepted_decisions = || {
        decisions
            .iter()
            .zip(&accepted)
            .filter(|(_, current)| **current)
            .map(|(decision, _)| decision)
    };
    for (id, row) in &after {
        let previous = before.get(id);
        if previous.is_none() && retired_before.contains(id) {
            violations.push(format!("gate {id}: reuses the ID of a retired gate"));
            continue;
        }
        if previous == Some(row) && row["responsibility"].is_null() {
            if rule::legacy_gate_kept(true, now_unix <= baseline.classification_due_unix, false) {
                frozen_gates += 1;
            } else {
                violations.push(format!("gate {id}: its classification is overdue"));
            }
            continue;
        }
        // An unchanged gate that was admitted earlier stays admitted.
        if previous == Some(row) {
            frozen_gates += 1;
            continue;
        }
        if let Some(previous) = previous
            && scope_corrected(git, head, previous, row)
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
        let unique = after.iter().all(|(other, candidate)| {
            other == id
                || (candidate["command"] != row["command"]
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
        let retirement = accepted_decisions()
            .flat_map(|decision| &decision.retired_gates)
            .find(|retirement| &retirement.id == id);
        let replaced = retirement.is_some_and(|retirement| {
            !retirement.replacement.is_empty()
                && retirement
                    .replacement
                    .iter()
                    .all(|path| exists(git, head, path))
        });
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
        changed_sources: changed.iter().filter(|path| is_source(path)).count(),
        frozen_gates,
        admitted_gates,
        retired_gates,
        enforcement: "process_only",
        violations,
    })
}

/// Only the impact inputs differ, and every input dropped no longer exists.
fn scope_corrected(git: &Git<'_>, head: &str, before: &Value, after: &Value) -> bool {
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
            .all(|path| !exists(git, head, path))
}

#[cfg(test)]
mod tests;
