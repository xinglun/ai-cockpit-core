use std::fs;

fn repository_file(name: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(name)).expect("versioned Agent guidance")
}

#[test]
fn versioned_agent_rules_keep_readiness_and_terminal_boundaries_visible() {
    let first_start = repository_file("docs/reference/agent-first-start.md");
    let workflow = repository_file("docs/reference/agent-workflow.md");
    let outcome = repository_file("docs/reference/outcome-report.md");
    let combined = format!("{first_start}\n{workflow}\n{outcome}");
    let normalized = combined.split_whitespace().collect::<Vec<_>>().join(" ");
    for required in [
        "current Work Item",
        "Before `start` or `work-item new`, read `status.readiness`.",
        "An unclosed archive, existing source edits, detached HEAD, or a mismatch with the admitted base can block a new Work Item.",
        "An ambiguous or invalid base does not grant readiness.",
        "Recovery successors remain explicit continuations.",
        "Outcome: 🟢",
        "status=completed",
        "humanStatusColor=green",
        "successor",
        "scope",
        "authority",
        "base",
    ] {
        assert!(
            normalized.contains(required),
            "missing Agent rule: {required}"
        );
    }
}

#[test]
fn versioned_terminality_rule_is_available_without_runtime_templates() {
    let first_start = repository_file("docs/reference/agent-first-start.md");
    let workflow = repository_file("docs/reference/agent-workflow.md");
    let outcome = repository_file("docs/reference/outcome-report.md");
    let combined = format!("{first_start}\n{workflow}\n{outcome}");
    let normalized = combined.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(normalized.contains("Resolve an in-scope defect in the current Work Item by amending and revalidating its Contract."));
    assert!(
        normalized
            .contains("Create a successor only when scope, authority, or base genuinely differs")
    );
    assert!(normalized.contains("direct human-visible delivery"));
    assert!(normalized.contains(
        "A missing, folded-only, stale, contradictory, or malformed Outcome fails closed"
    ));
}
