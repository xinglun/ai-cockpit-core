#[test]
fn first_start_and_workflow_guidance_remain_in_canonical_documents() {
    let workflow = include_str!("../../../docs/reference/agent-workflow.md");
    let workflow_flat = workflow.split_whitespace().collect::<Vec<_>>().join(" ");
    let commands = include_str!("../../../docs/reference/commands.md");
    let commands_flat = commands.split_whitespace().collect::<Vec<_>>().join(" ");
    let outcome_report = include_str!("../../../docs/reference/outcome-report.md");
    let outcome_report_flat = outcome_report
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(commands.contains("active conversation language"));
    assert!(commands.contains("--language en|zh|zh-CN|ja"));
    assert!(outcome_report_flat.contains(
        "The CLI adapter must pass the active conversation language with `--language en|zh|ja`"
    ));
    assert!(outcome_report_flat.contains(
        "The adapter must set `language` to the active conversation's `en`, `zh`, or `ja`"
    ));
    assert!(
        workflow_flat
            .contains("start → preflight → checkpoint → verify → finish → archive → close")
    );
    assert!(workflow_flat.contains("Start from the development base admitted by the Runtime"));
    assert!(workflow_flat.contains(
        "use a dedicated linked task worktree, not the primary checkout or the integration branch"
    ));
    assert!(workflow_flat.contains("local merge cannot replace required hosted review"));
    let publication = include_str!("../../../docs/reference/agent-workflow-publication.md")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(publication.contains("../release/maintainer-publication.md#source-only-publication"));
    assert!(
        publication
            .contains("work-item-lifecycle-closure.md#managed-release-tag-transition-ordering")
    );
    let closure = include_str!("../../../docs/reference/work-item-lifecycle-closure.md");
    assert!(closure.contains("An authorized operator checks the exact merged PR"));
    assert!(closure.contains("Silent branch deletion is forbidden."));
    assert!(closure.contains("`finalize` records cleanup evidence; `finalize-verify` revalidates"));
    assert!(closure.contains("`decisionPath@headDigest`"));
    assert!(
        workflow_flat.contains("Preserve worktree identity if delivery or cleanup is unconfirmed")
    );
    assert!(workflow_flat.contains("status=completed` plus `humanStatusColor=green"));
    assert!(commands_flat.contains(
        "Follow the predecessor's reported exit for any still-dependent work. A separate Work Item must pass its own entry checks."
    ));
    assert!(
        workflow_flat
            .contains("Create a successor only when scope, authority, or base genuinely differs")
    );
    assert!(workflow.contains("agent-workflow-authorized-verification.md"));
    let authorized =
        include_str!("../../../docs/reference/agent-workflow-authorized-verification.md");
    assert!(authorized.contains("It reads canonical validation and current `safeActions`"));
    assert!(workflow_flat.contains("human-facing request, not approval"));
}
