pub use crate::github_dispatch_identity::{
    DiagnosticRequestScope, DiagnosticSourceFacts, DiagnosticWorkflow, DispatchIdentity,
    LexicalOwnerObservation, ManagedOwnerContext, ObservedRunPhase, full_workflow_revision,
    observe_owner_context,
};
use crate::github_dispatch_identity::{
    exact_diagnostic_source, matches_workflow_dispatch, same_human_actor,
};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, num::NonZeroU64};

#[derive(Deserialize)]
struct Actor {
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Repository {
    id: NonZeroU64,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub struct GitHubDispatchObservation {
    id: NonZeroU64,
    run_attempt: NonZeroU64,
    event: String,
    path: String,
    head_branch: String,
    head_sha: String,
    repository: Repository,
    actor: Actor,
    triggering_actor: Actor,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl GitHubDispatchObservation {
    pub fn matches_dispatch(&self, expected: DispatchIdentity<'_>) -> bool {
        self.matches_dispatch_path(expected, &self.path)
    }

    fn matches_dispatch_path(&self, expected: DispatchIdentity<'_>, path: &str) -> bool {
        matches_workflow_dispatch(
            DispatchIdentity {
                repository_id: self.repository.id,
                run_id: self.id,
                attempt: self.run_attempt,
                workflow_path: path,
                default_branch: &self.head_branch,
                dispatched_head: &self.head_sha,
            },
            &self.event,
            expected,
        )
    }

    fn matches_diagnostic_dispatch(&self, expected: DispatchIdentity<'_>) -> bool {
        let actual_path = self
            .path
            .split_once('@')
            .map_or(Some(self.path.as_str()), |(path, reference)| {
                (reference == expected.default_branch).then_some(path)
            });
        actual_path.is_some_and(|path| self.matches_dispatch_path(expected, path))
    }

    pub fn matches_human_actor(&self, actor: &str) -> bool {
        same_human_actor(
            (&self.actor.login, &self.actor.kind),
            (&self.triggering_actor.login, &self.triggering_actor.kind),
            actor,
        )
    }

    fn observed_phase(&self) -> ObservedRunPhase {
        match (
            self.extra.get("status").and_then(Value::as_str),
            self.extra.get("conclusion"),
        ) {
            (Some("in_progress"), Some(Value::Null)) => ObservedRunPhase::InProgress,
            (Some("completed"), Some(value)) if value.as_str() == Some("success") => {
                ObservedRunPhase::CompletedSuccess
            }
            _ => ObservedRunPhase::Other,
        }
    }
}

#[derive(Clone, Copy)]
pub struct DiagnosticDispatchExpectation<'a> {
    pub provider_identity: DispatchIdentity<'a>,
    pub workflow: DiagnosticWorkflow,
    pub managed_context: ManagedOwnerContext<'a>,
    pub source: DiagnosticSourceFacts<'a>,
    pub phase: ObservedRunPhase,
    pub scope: DiagnosticRequestScope,
}

#[derive(Debug, Eq, PartialEq)]
pub enum DiagnosticObservationMismatch {
    NotTestOnly,
    DispatchIdentity,
    Owner,
    SourceIdentity,
    Phase,
}

pub fn compare_test_only_provider_observation(
    observed: &GitHubDispatchObservation,
    expected: DiagnosticDispatchExpectation<'_>,
) -> Result<(), DiagnosticObservationMismatch> {
    use DiagnosticObservationMismatch as Mismatch;

    if expected.scope != DiagnosticRequestScope::TestsOnly {
        return Err(Mismatch::NotTestOnly);
    }
    let context = expected.managed_context;
    let route = observe_owner_context(
        context,
        expected.workflow,
        expected.provider_identity.default_branch,
    )
    .ok_or(Mismatch::DispatchIdentity)?;
    if !route.matches_workflow_route
        || expected.provider_identity.workflow_path != expected.workflow.path()
        || !full_workflow_revision(expected.provider_identity.dispatched_head)
        || !observed.matches_diagnostic_dispatch(expected.provider_identity)
        || observed
            .repository
            .extra
            .get("full_name")
            .and_then(Value::as_str)
            != Some(context.repository)
    {
        return Err(Mismatch::DispatchIdentity);
    }
    if !route.matches_owner
        || !observed.matches_human_actor(context.owner)
        || observed
            .repository
            .extra
            .get("owner")
            .and_then(|owner| owner.get("login"))
            .and_then(Value::as_str)
            != Some(context.owner)
    {
        return Err(Mismatch::Owner);
    }
    if !exact_diagnostic_source(expected.source) {
        return Err(Mismatch::SourceIdentity);
    }
    if expected.phase == ObservedRunPhase::Other || observed.observed_phase() != expected.phase {
        return Err(Mismatch::Phase);
    }
    Ok(())
}

#[cfg(test)]
#[path = "github_dispatch_observation_tests.rs"]
mod tests;

pub fn match_release_tests_attempt_readback(
    attempt_document: &[u8],
    attempt_jobs_document: &[u8],
    actual_attempt_request: (NonZeroU64, NonZeroU64),
    expected: DiagnosticDispatchExpectation<'_>,
    expected_job: crate::github_release_test_attempt::ExpectedJob<'_>,
) -> Result<crate::github_release_test_attempt::MatchingCompletedJob, &'static str> {
    use crate::github_release_test_attempt as readback;

    if attempt_document.len() > 128 * 1024
        || attempt_jobs_document.len() > 128 * 1024
        || expected.workflow != DiagnosticWorkflow::FullReleaseTests
        || expected.phase != ObservedRunPhase::CompletedSuccess
        || expected_job.run != expected.provider_identity.run_id
        || expected_job.attempt != expected.provider_identity.attempt
        || expected_job.approved_controller_sha != expected.source.expected_workflow_sha
        || expected_job.approved_controller_sha != expected.provider_identity.dispatched_head
    {
        return Err("wrong or oversized Release tests-only readback");
    }
    let run: GitHubDispatchObservation = serde_json::from_slice(attempt_document)
        .map_err(|_| "malformed GitHub run attempt response")?;
    compare_test_only_provider_observation(&run, expected)
        .map_err(|_| "unmatched GitHub run attempt response")?;

    #[derive(Deserialize)]
    struct Step<'a> {
        name: &'a str,
        number: NonZeroU64,
        status: &'a str,
        conclusion: Option<&'a str>,
    }

    #[derive(Deserialize)]
    struct Job<'a> {
        id: NonZeroU64,
        run_id: NonZeroU64,
        head_sha: &'a str,
        workflow_name: &'a str,
        name: &'a str,
        labels: Vec<&'a str>,
        status: &'a str,
        conclusion: Option<&'a str>,
        #[serde(borrow)]
        steps: Vec<Step<'a>>,
    }

    #[derive(Deserialize)]
    struct Page<'a> {
        total_count: usize,
        #[serde(borrow)]
        jobs: Vec<Job<'a>>,
    }

    let page: Page<'_> = serde_json::from_slice(attempt_jobs_document)
        .map_err(|_| "malformed GitHub run attempt jobs response")?;
    let [job] = page.jobs.as_slice() else {
        return Err("missing exact sole diagnostic job");
    };
    let steps = job
        .steps
        .iter()
        .map(|step| readback::Step {
            name: step.name,
            number: step.number,
            completed_successfully: step.status == "completed"
                && step.conclusion == Some("success"),
        })
        .collect::<Vec<_>>();
    readback::match_completed_job(
        expected_job,
        actual_attempt_request,
        page.total_count,
        &[readback::Job {
            id: job.id,
            run: job.run_id,
            head_sha: job.head_sha,
            workflow: job.workflow_name,
            name: job.name,
            labels: &job.labels,
            completed_successfully: job.status == "completed" && job.conclusion == Some("success"),
            steps: &steps,
        }],
    )
    .map_err(|_| "GitHub Release tests-only job or terminal is incomplete or foreign")
}
