use std::num::NonZeroU64;

#[derive(Clone, Copy)]
pub struct DispatchIdentity<'a> {
    pub repository_id: NonZeroU64,
    pub run_id: NonZeroU64,
    pub attempt: NonZeroU64,
    pub workflow_path: &'a str,
    pub default_branch: &'a str,
    pub dispatched_head: &'a str,
}

pub fn matches_workflow_dispatch(
    observed: DispatchIdentity<'_>,
    event: &str,
    expected: DispatchIdentity<'_>,
) -> bool {
    observed.repository_id == expected.repository_id
        && observed.run_id == expected.run_id
        && observed.attempt == expected.attempt
        && event == "workflow_dispatch"
        && observed.workflow_path == expected.workflow_path
        && observed.default_branch == expected.default_branch
        && observed.dispatched_head == expected.dispatched_head
}

pub fn same_human_actor(
    actor: (&str, &str),
    triggering_actor: (&str, &str),
    expected: &str,
) -> bool {
    actor == (expected, "User") && triggering_actor == (expected, "User")
}

pub fn full_workflow_revision(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticWorkflow {
    SingleCaseCi,
    FullReleaseTests,
}

impl DiagnosticWorkflow {
    pub const fn path(self) -> &'static str {
        match self {
            Self::SingleCaseCi => ".github/workflows/verification-ci.yml",
            Self::FullReleaseTests => ".github/workflows/release-verification.yml",
        }
    }
}

#[derive(Clone, Copy)]
pub struct ManagedOwnerContext<'a> {
    pub repository: &'a str,
    pub event: &'a str,
    pub reference: &'a str,
    pub workflow_reference: &'a str,
    pub owner: &'a str,
    pub actor: &'a str,
    pub triggering_actor: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LexicalOwnerObservation {
    pub matches_workflow_route: bool,
    pub matches_owner: bool,
}

pub fn observe_owner_context(
    context: ManagedOwnerContext<'_>,
    workflow: DiagnosticWorkflow,
    default_branch: &str,
) -> Option<LexicalOwnerObservation> {
    let (owner, repository) = context.repository.split_once('/')?;
    let is_component = |part: &str| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    let reference = format!("refs/heads/{default_branch}");
    let matches_workflow_route = is_component(owner)
        && is_component(repository)
        && context.event == "workflow_dispatch"
        && context.reference == reference
        && context.workflow_reference
            == format!("{}/{}@{reference}", context.repository, workflow.path());
    Some(LexicalOwnerObservation {
        matches_workflow_route,
        matches_owner: owner == context.owner
            && context.actor == owner
            && context.triggering_actor == owner,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticRequestScope {
    TestsOnly,
    IncludesPublication,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedRunPhase {
    InProgress,
    CompletedSuccess,
    Other,
}

#[derive(Clone, Copy)]
pub struct DiagnosticSourceFacts<'a> {
    pub expected_workflow_sha: &'a str,
    pub observed_workflow_sha: &'a str,
    pub expected_workflow_blob: &'a str,
    pub observed_workflow_blob: &'a str,
    pub candidate_sha: &'a str,
    pub observed_candidate_sha: &'a str,
    pub expected_candidate_tree: &'a str,
    pub observed_candidate_tree: &'a str,
}

pub fn exact_diagnostic_source(facts: DiagnosticSourceFacts<'_>) -> bool {
    [
        facts.expected_workflow_sha,
        facts.expected_workflow_blob,
        facts.candidate_sha,
        facts.expected_candidate_tree,
    ]
    .into_iter()
    .all(full_workflow_revision)
        && facts.observed_workflow_sha == facts.expected_workflow_sha
        && facts.observed_workflow_blob == facts.expected_workflow_blob
        && facts.observed_candidate_sha == facts.candidate_sha
        && facts.observed_candidate_tree == facts.expected_candidate_tree
}

#[cfg(test)]
#[path = "github_dispatch_identity_tests.rs"]
mod tests;
