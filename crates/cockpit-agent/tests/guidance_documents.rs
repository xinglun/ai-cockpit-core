use cockpit_agent::published_pages::{
    PublishedPage, PublishedPageFailure, PublishedPages, check_published_pages,
};

#[test]
fn first_start_and_workflow_guidance_remain_in_canonical_documents() {
    let pages = PublishedPages {
        workflow: include_str!("../../../docs/reference/agent-workflow.md"),
        commands: include_str!("../../../docs/reference/commands.md"),
        outcome_report: include_str!("../../../docs/reference/outcome-report.md"),
        publication: include_str!("../../../docs/reference/agent-workflow-publication.md"),
        closure: include_str!("../../../docs/reference/work-item-lifecycle-closure.md"),
        authorized: include_str!(
            "../../../docs/reference/agent-workflow-authorized-verification.md"
        ),
    };
    assert_eq!(check_published_pages(pages), Ok(()));
}

const SYNTHETIC: [(PublishedPage, bool, &str); 21] = {
    use PublishedPage::{
        AuthorizedVerification, Closure, Commands, OutcomeReport, Publication, Workflow,
    };
    const RAW: bool = true;
    const FLAT: bool = false;
    [
        (Commands, RAW, "active conversation language"),
        (Commands, RAW, "--language en|zh|zh-CN|ja"),
        (
            OutcomeReport,
            FLAT,
            "The CLI adapter must pass the active conversation language with `--language en|zh|ja`",
        ),
        (
            OutcomeReport,
            FLAT,
            "The adapter must set `language` to the active conversation's `en`, `zh`, or `ja`",
        ),
        (
            Workflow,
            FLAT,
            "start → preflight → checkpoint → verify → finish → archive → close",
        ),
        (
            Workflow,
            FLAT,
            "Start from the development base admitted by the Runtime",
        ),
        (
            Workflow,
            FLAT,
            "use a dedicated linked task worktree, not the primary checkout or the integration branch",
        ),
        (
            Workflow,
            FLAT,
            "local merge cannot replace required hosted review",
        ),
        (
            Publication,
            FLAT,
            "../release/maintainer-publication.md#source-only-publication",
        ),
        (
            Publication,
            FLAT,
            "work-item-lifecycle-closure.md#managed-release-tag-transition-ordering",
        ),
        (
            Closure,
            RAW,
            "An authorized operator checks the exact merged PR",
        ),
        (Closure, RAW, "Silent branch deletion is forbidden."),
        (
            Closure,
            RAW,
            "`finalize` records cleanup evidence; `finalize-verify` revalidates",
        ),
        (Closure, RAW, "`decisionPath@headDigest`"),
        (
            Workflow,
            FLAT,
            "Preserve worktree identity if delivery or cleanup is unconfirmed",
        ),
        (
            Workflow,
            FLAT,
            "status=completed` plus `humanStatusColor=green",
        ),
        (
            Commands,
            FLAT,
            "Follow the predecessor's reported exit for any still-dependent work. A separate Work Item must pass its own entry checks.",
        ),
        (
            Workflow,
            FLAT,
            "Create a successor only when scope, authority, or base genuinely differs",
        ),
        (Workflow, RAW, "agent-workflow-authorized-verification.md"),
        (
            AuthorizedVerification,
            RAW,
            "It reads canonical validation and current `safeActions`",
        ),
        (Workflow, FLAT, "human-facing request, not approval"),
    ]
};

fn check_synthetic(fragment: impl Fn(usize, &str) -> String) -> Result<(), PublishedPageFailure> {
    let page = |wanted: PublishedPage| {
        SYNTHETIC
            .iter()
            .enumerate()
            .filter(|(_, (page, _, _))| *page == wanted)
            .map(|(index, (_, _, text))| fragment(index, text))
            .collect::<Vec<_>>()
            .join("\n")
    };
    check_published_pages(PublishedPages {
        workflow: &page(PublishedPage::Workflow),
        commands: &page(PublishedPage::Commands),
        outcome_report: &page(PublishedPage::OutcomeReport),
        publication: &page(PublishedPage::Publication),
        closure: &page(PublishedPage::Closure),
        authorized: &page(PublishedPage::AuthorizedVerification),
    })
}

fn failure(index: usize) -> Result<(), PublishedPageFailure> {
    Err(PublishedPageFailure {
        ordinal: index + 1,
        page: SYNTHETIC[index].0,
    })
}

#[test]
fn synthetic_pages_report_the_first_failing_predicate_and_its_page() {
    assert_eq!(check_synthetic(|_, text| text.to_owned()), Ok(()));

    for broken in 0..SYNTHETIC.len() {
        let result = check_synthetic(|index, text| {
            if index == broken {
                "removed".to_owned()
            } else {
                text.to_owned()
            }
        });
        assert_eq!(result, failure(broken));
    }

    for first in 0..SYNTHETIC.len() {
        for second in first + 1..SYNTHETIC.len() {
            let result = check_synthetic(|index, text| {
                if index == first || index == second {
                    "removed".to_owned()
                } else {
                    text.to_owned()
                }
            });
            assert_eq!(result, failure(first));
        }
    }

    for (wrapped, (_, raw, literal)) in SYNTHETIC.iter().enumerate() {
        if !literal.contains(' ') {
            continue;
        }
        let result = check_synthetic(|index, text| {
            if index == wrapped {
                text.replacen(' ', "\r\n  ", 1)
            } else {
                text.to_owned()
            }
        });
        let expected = if *raw { failure(wrapped) } else { Ok(()) };
        assert_eq!(result, expected, "wrapped predicate {}", wrapped + 1);
    }
}
