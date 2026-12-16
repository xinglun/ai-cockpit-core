use std::{
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use cockpit_core::governance::governance_assurance::HostEvidence;
use serde_json::Value;

use crate::run_bounded_probe;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GithubRuleTarget {
    repository_id: u64,
    project: String,
    branch: String,
    rule_ref: String,
    expected_authority_oid: String,
}

impl GithubRuleTarget {
    pub fn new(
        repository_id: u64,
        owner: &str,
        repository: &str,
        branch: &str,
        expected_authority_oid: &str,
    ) -> Option<Self> {
        let owner_valid = !owner.is_empty()
            && owner.len() <= 39
            && owner.bytes().next()?.is_ascii_alphanumeric()
            && owner.bytes().last()?.is_ascii_alphanumeric()
            && owner
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || x == b'-');
        let repository_valid = !repository.is_empty()
            && repository.len() <= 100
            && !matches!(repository, "." | "..")
            && repository.bytes().all(segment_byte);
        let branch_valid = !branch.is_empty()
            && branch.len() <= 255
            && !branch.starts_with("refs/")
            && !branch.contains("..")
            && branch.split('/').all(|part| {
                !part.is_empty()
                    && !part.starts_with('.')
                    && !part.ends_with('.')
                    && !part.ends_with(".lock")
                    && part.bytes().all(segment_byte)
            });
        (repository_id != 0
            && owner_valid
            && repository_valid
            && branch_valid
            && oid_is_exact(expected_authority_oid))
        .then(|| Self {
            repository_id,
            project: format!("{owner}/{repository}").to_ascii_lowercase(),
            branch: branch.to_owned(),
            rule_ref: format!("refs/heads/{branch}"),
            expected_authority_oid: expected_authority_oid.to_owned(),
        })
    }

    fn repo_path(&self) -> String {
        format!("repos/{}", self.project)
    }

    fn ref_path(&self) -> String {
        format!(
            "{}/git/ref/heads/{}",
            self.repo_path(),
            self.branch.replace('/', "%2F")
        )
    }

    fn rules_path(&self) -> String {
        format!(
            "{}/rules/branches/{}",
            self.repo_path(),
            self.branch.replace('/', "%2F")
        )
    }
}

fn segment_byte(x: u8) -> bool {
    x.is_ascii_alphanumeric() || matches!(x, b'.' | b'_' | b'-')
}

fn oid_is_exact(oid: &str) -> bool {
    oid.len() == 40
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && oid.bytes().any(|b| b != b'0')
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VisibleGithubRules {
    Unavailable,
    Metadata(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnverifiedGithubRuleReason {
    ReadUnavailable,
    RepositoryBinding,
    ReferenceBinding,
    ReferenceChanged,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GithubRuleFacts {
    target: GithubRuleTarget,
    observed_oid: String,
    visible_rules: VisibleGithubRules,
}

impl GithubRuleFacts {
    pub const fn repository_id(&self) -> u64 {
        self.target.repository_id
    }

    pub fn rule_ref(&self) -> &str {
        &self.target.rule_ref
    }

    pub fn observed_oid(&self) -> &str {
        &self.observed_oid
    }

    pub fn expected_authority_oid(&self) -> &str {
        &self.target.expected_authority_oid
    }

    pub fn matches_expected_authority(&self) -> bool {
        self.observed_oid == self.target.expected_authority_oid
    }

    pub const fn visible_rules(&self) -> VisibleGithubRules {
        self.visible_rules
    }

    pub const fn host_evidence(&self) -> HostEvidence {
        HostEvidence::Unverified
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GithubRuleObservation {
    Unverified(UnverifiedGithubRuleReason),
    Observed(GithubRuleFacts),
}

impl GithubRuleObservation {
    pub const fn host_evidence(&self) -> HostEvidence {
        HostEvidence::Unverified
    }
}

fn repository_matches(target: &GithubRuleTarget, record: &Value) -> bool {
    record["id"].as_u64() == Some(target.repository_id)
        && record["full_name"]
            .as_str()
            .is_some_and(|id| id.eq_ignore_ascii_case(&target.project))
}

fn observed_oid<'a>(target: &GithubRuleTarget, record: &'a Value) -> Option<&'a str> {
    let oid = record.pointer("/object/sha")?.as_str()?;
    (record["ref"].as_str()? == target.rule_ref
        && record.pointer("/object/type")?.as_str()? == "commit"
        && oid_is_exact(oid))
    .then_some(oid)
}

fn read_observations(
    target: &GithubRuleTarget,
    repository_before: &Value,
    reference_before: &Value,
    rules: Option<&Value>,
    reference_after: &Value,
    repository_after: &Value,
) -> GithubRuleObservation {
    use UnverifiedGithubRuleReason as Reason;
    if !repository_matches(target, repository_before)
        || !repository_matches(target, repository_after)
    {
        return GithubRuleObservation::Unverified(Reason::RepositoryBinding);
    }
    let (Some(before), Some(after)) = (
        observed_oid(target, reference_before),
        observed_oid(target, reference_after),
    ) else {
        return GithubRuleObservation::Unverified(Reason::ReferenceBinding);
    };
    if before != after {
        return GithubRuleObservation::Unverified(Reason::ReferenceChanged);
    }
    let visible = rules
        .and_then(Value::as_array)
        .filter(|rules| {
            rules.iter().all(|rule| {
                rule["type"].as_str().is_some_and(|kind| !kind.is_empty())
                    && rule["ruleset_id"].as_u64().is_some_and(|id| id != 0)
            })
        })
        .map_or(VisibleGithubRules::Unavailable, |rules| {
            VisibleGithubRules::Metadata(rules.len())
        });
    GithubRuleObservation::Observed(GithubRuleFacts {
        target: target.clone(),
        observed_oid: after.to_owned(),
        visible_rules: visible,
    })
}

pub struct GithubRuleReadOnly<'a> {
    trusted_gh: &'a Path,
}

impl<'a> GithubRuleReadOnly<'a> {
    pub fn new(trusted_gh: &'a Path) -> Option<Self> {
        trusted_gh.is_absolute().then_some(Self { trusted_gh })
    }

    fn command(&self, path: &str) -> Command {
        let mut command = Command::new(self.trusted_gh);
        command
            .args([
                "api",
                "--hostname",
                "github.com",
                "--method",
                "GET",
                "--header",
                "Accept: application/vnd.github+json",
                "--header",
                "X-GitHub-Api-Version: 2026-03-10",
                "--header",
                "Cache-Control: no-cache",
                path,
            ])
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GH_DEBUG");
        command
    }

    pub fn observe(&self, target: &GithubRuleTarget, budget: Duration) -> GithubRuleObservation {
        let deadline = Instant::now() + budget.min(Duration::from_secs(20));
        self.observe_with(target, |path| {
            let result = run_bounded_probe(
                self.command(path),
                deadline.saturating_duration_since(Instant::now()),
                1024 * 1024,
                8192,
            )
            .ok()?;
            if !result.status.success() {
                return None;
            }
            serde_json::from_slice(&result.stdout).ok()
        })
    }

    fn observe_with(
        &self,
        target: &GithubRuleTarget,
        mut get: impl FnMut(&str) -> Option<Value>,
    ) -> GithubRuleObservation {
        use UnverifiedGithubRuleReason as Reason;
        let unavailable = GithubRuleObservation::Unverified(Reason::ReadUnavailable);
        let repo_path = target.repo_path();
        let ref_path = target.ref_path();
        let Some(repository_before) = get(&repo_path) else {
            return unavailable;
        };
        if !repository_matches(target, &repository_before) {
            return GithubRuleObservation::Unverified(Reason::RepositoryBinding);
        }
        let Some(reference_before) = get(&ref_path) else {
            return unavailable;
        };
        if observed_oid(target, &reference_before).is_none() {
            return GithubRuleObservation::Unverified(Reason::ReferenceBinding);
        }
        let rules = get(&target.rules_path());
        let Some(reference_after) = get(&ref_path) else {
            return unavailable;
        };
        let Some(repository_after) = get(&repo_path) else {
            return unavailable;
        };
        read_observations(
            target,
            &repository_before,
            &reference_before,
            rules.as_ref(),
            &reference_after,
            &repository_after,
        )
    }
}

#[cfg(test)]
mod tests;
