#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishedPage {
    Commands,
    OutcomeReport,
    Workflow,
    Publication,
    Closure,
    AuthorizedVerification,
}

#[derive(Clone, Copy, Debug)]
pub struct PublishedPages<'a> {
    pub workflow: &'a str,
    pub commands: &'a str,
    pub outcome_report: &'a str,
    pub publication: &'a str,
    pub closure: &'a str,
    pub authorized: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublishedPageFailure {
    pub ordinal: usize,
    pub page: PublishedPage,
}

pub fn check_published_pages(pages: PublishedPages<'_>) -> Result<(), PublishedPageFailure> {
    use PublishedPage::{
        AuthorizedVerification, Closure, Commands, OutcomeReport, Publication, Workflow,
    };
    let PublishedPages {
        workflow,
        commands,
        outcome_report,
        publication,
        closure,
        authorized,
    } = pages;
    let workflow_flat = workflow.split_whitespace().collect::<Vec<_>>().join(" ");
    let commands_flat = commands.split_whitespace().collect::<Vec<_>>().join(" ");
    let outcome_report_flat = outcome_report
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let publication = publication.split_whitespace().collect::<Vec<_>>().join(" ");
    let predicates = [
        (
            Commands,
            commands.contains("active conversation language"),
        ),
        (Commands, commands.contains("--language en|zh|zh-CN|ja")),
        (
            OutcomeReport,
            outcome_report_flat.contains(
                "The CLI adapter must pass the active conversation language with `--language en|zh|ja`",
            ),
        ),
        (
            OutcomeReport,
            outcome_report_flat.contains(
                "The adapter must set `language` to the active conversation's `en`, `zh`, or `ja`",
            ),
        ),
        (
            Workflow,
            workflow_flat
                .contains("start → preflight → checkpoint → verify → finish → archive → close"),
        ),
        (
            Workflow,
            workflow_flat.contains("Start from the development base admitted by the Runtime"),
        ),
        (
            Workflow,
            workflow_flat.contains(
                "use a dedicated linked task worktree, not the primary checkout or the integration branch",
            ),
        ),
        (
            Workflow,
            workflow_flat.contains("local merge cannot replace required hosted review"),
        ),
        (
            Publication,
            publication.contains("../release/maintainer-publication.md#source-only-publication"),
        ),
        (
            Publication,
            publication
                .contains("work-item-lifecycle-closure.md#managed-release-tag-transition-ordering"),
        ),
        (
            Closure,
            closure.contains("An authorized operator checks the exact merged PR"),
        ),
        (
            Closure,
            closure.contains("Silent branch deletion is forbidden."),
        ),
        (
            Closure,
            closure.contains("`finalize` records cleanup evidence; `finalize-verify` revalidates"),
        ),
        (Closure, closure.contains("`decisionPath@headDigest`")),
        (
            Workflow,
            workflow_flat
                .contains("Preserve worktree identity if delivery or cleanup is unconfirmed"),
        ),
        (
            Workflow,
            workflow_flat.contains("status=completed` plus `humanStatusColor=green"),
        ),
        (
            Commands,
            commands_flat.contains(
                "Follow the predecessor's reported exit for any still-dependent work. A separate Work Item must pass its own entry checks.",
            ),
        ),
        (
            Workflow,
            workflow_flat
                .contains("Create a successor only when scope, authority, or base genuinely differs"),
        ),
        (
            Workflow,
            workflow.contains("agent-workflow-authorized-verification.md"),
        ),
        (
            AuthorizedVerification,
            authorized.contains("It reads canonical validation and current `safeActions`"),
        ),
        (
            Workflow,
            workflow_flat.contains("human-facing request, not approval"),
        ),
    ];
    match predicates.iter().position(|(_, holds)| !holds) {
        None => Ok(()),
        Some(index) => Err(PublishedPageFailure {
            ordinal: index + 1,
            page: predicates[index].0,
        }),
    }
}
