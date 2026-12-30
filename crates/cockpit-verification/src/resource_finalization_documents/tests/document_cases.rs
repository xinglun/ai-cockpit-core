use super::{check_current_documents, current_fixture, repository, synthetic_fixture};
use std::fs;

const FINALIZE_REJECTED: &[(&str, &str)] = &[
    (
        "docs/reference/agent-workflow.md",
        "The finalize command deletes the exact Work Item branch and worktree.",
    ),
    (
        "docs/reference/agent-workflow.ja.md",
        "finalize コマンドが branch と worktree を削除します。",
    ),
    (
        "docs/reference/agent-workflow.ja.md",
        "branch と worktree は finalize によって削除されます。",
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        "finalize 命令会删除 Work Item 分支和工作树。",
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        "Work Item 分支和工作树由 finalize 删除。",
    ),
];
const FINALIZE_ACCEPTED: &[(&str, &str)] = &[
    (
        "docs/reference/agent-workflow.ja.md",
        "finalize コマンドは Work Item の branch と worktree を削除しません。",
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        "finalize 命令本身不会删除 Work Item 分支和工作树。",
    ),
];
const CLOSE_REJECTED: &[(&str, &str)] = &[
    (
        "AGENTS.md",
        "The close command deletes the exact Work Item branch and worktree.",
    ),
    (
        "docs/reference/agent-workflow.ja.md",
        "close コマンド自体が Work Item の branch と worktree を削除します。",
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        "close 命令本身会删除 Work Item 分支和工作树。",
    ),
    (
        "docs/reference/agent-workflow.md",
        "For a resource-bound Work Item, after close the branch and worktree are deleted.",
    ),
    (
        "docs/reference/agent-workflow.md",
        "For a resource-bound Work Item, after close the operator removes the branch and worktree.",
    ),
    (
        "docs/reference/repository-workflow.ja.md",
        "resource-bound の Work Item は close の後に branch/worktree が削除されます。",
    ),
    (
        "docs/reference/repository-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 后，分支和工作树会被删除。",
    ),
    (
        "docs/reference/repository-workflow.ja.md",
        "resource-bound の Work Item は close の後に branch/worktree を削除します。",
    ),
    (
        "docs/reference/repository-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 后删除分支和工作树。",
    ),
    (
        "docs/reference/agent-workflow.ja.md",
        "resource-bound の Work Item は close 前に cleanup を行います。Unrelated explanatory context preserves the route binding across a long gap. Unrelated explanatory context preserves the route binding across a long gap. Unrelated explanatory context preserves the route binding across a long gap. close の後に branch/worktree が削除されます。",
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 前完成 cleanup。Unrelated explanatory context preserves the route binding across a long gap. Unrelated explanatory context preserves the route binding across a long gap. Unrelated explanatory context preserves the route binding across a long gap. close 后分支和工作树会被删除。",
    ),
];
const CLOSE_ACCEPTED: &[(&str, &str)] = &[
    (
        "docs/reference/agent-workflow.md",
        "For a resource-bound Work Item, after close the branch is not deleted.",
    ),
    (
        "docs/reference/agent-workflow.md",
        "The close command itself does not delete the Work Item branch or worktree.",
    ),
    (
        "AGENTS.md",
        "resource-bound Work Item cleanup occurs before close. For a no-resource Work Item, after close the branch is removed.",
    ),
    (
        "docs/reference/agent-workflow.md",
        "Resource-bound Work Item cleanup occurs before close; for a no-resource Work Item, after close the branch and worktree are removed.",
    ),
    (
        "docs/reference/agent-workflow.md",
        "Resource-bound Work Item cleanup occurs before close, for a no-resource Work Item the branch and worktree are removed after close.",
    ),
    (
        "docs/reference/repository-workflow.ja.md",
        "resource-bound の Work Item は close 前に cleanup を行い、no-resource route は close 後に branch/worktree を削除します。",
    ),
    (
        "docs/reference/repository-workflow.ja.md",
        "resource-bound の Work Item は close 前に cleanup を行います。no-resource route は close 後に branch/worktree を削除します。",
    ),
    (
        "docs/reference/repository-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 前完成清理；无外部资源的路径 close 后删除精确 branch/worktree。",
    ),
    (
        "docs/reference/repository-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 前完成清理。无资源的 Work Item close 后删除分支和工作树。",
    ),
    (
        "docs/reference/repository-workflow.ja.md",
        "resource-bound の Work Item は close の後に branch/worktree を削除してはいけません。",
    ),
    (
        "docs/reference/repository-workflow.ja.md",
        "resource-bound の Work Item は close の後に branch/worktree が削除されてはならない。",
    ),
    (
        "docs/reference/agent-workflow.ja.md",
        "close コマンド自体は Work Item の branch と worktree を削除しません。",
    ),
    (
        "docs/reference/repository-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 后，分支和工作树不应被删除。",
    ),
    (
        "docs/reference/repository-workflow.zh-CN.md",
        "有外部资源的 Work Item 在 close 后，分支和工作树不应该被删除。",
    ),
    (
        "docs/reference/agent-workflow.zh-CN.md",
        "close 命令本身不会删除 Work Item 分支和工作树。",
    ),
];

#[test]
fn current_repository_documents_pass() {
    assert_eq!(check_current_documents(repository()), Ok(()));
    assert_eq!(check_current_documents(&current_fixture().0), Ok(()));
}

#[test]
fn static_route_order_and_layout_are_required() {
    for (path, from, to, diagnostic) in [
        (
            ".ai/README.md",
            "../agents/skills/ordinary-work-item.md",
            "invalid.md",
            "ordinary-work-item.md",
        ),
        (
            "agents/skills/ordinary-work-item.md",
            "../../docs/reference/agent-workflow.md",
            "invalid.md",
            "agent-workflow.md",
        ),
        (
            "AGENTS.md",
            "docs/reference/work-item-lifecycle-closure.md",
            "missing.md",
            "missing reachable resource-bound route",
        ),
        (
            "docs/reference/agent-workflow.zh-CN.md",
            "work-item-lifecycle-closure.zh-CN.md#外部资源绑定流程",
            "wrong.md#外部资源绑定流程",
            "must link to",
        ),
        (
            "docs/reference/work-item-lifecycle-closure.md",
            "archive → synchronize the bound target",
            "archive → close → synchronize the bound target",
            "missing resource-bound order",
        ),
        (
            "docs/reference/work-item-lifecycle-closure.md",
            "postMergeSync.lifecycleLayout",
            "missing_layout_field",
            "postMergeSync.lifecycleLayout",
        ),
    ] {
        let fixture = synthetic_fixture();
        fixture.replace(path, from, to);
        let error = check_current_documents(&fixture.0).expect_err(path);
        assert!(
            error.contains(path) && error.contains(diagnostic),
            "{error}"
        );
    }
}

#[test]
fn parity_declarations_are_required_in_static_scope() {
    let english = "docs/reference/reference-parity.md";
    let policy: serde_json::Value =
        serde_json::from_str(include_str!("../../historical_parity_policy.json")).unwrap();
    let original = policy["locales"]["en"]["omission"].as_str().unwrap();
    assert!(original.contains("# Historical Material Omitted"));
    for invalid in [
        original.replace("# Historical Material Omitted", "# Reference parity"),
        "# Historical Material Omitted\n".into(),
        format!("{original}\nAll historical evidence verified.\n"),
    ] {
        let fixture = synthetic_fixture();
        fixture.write(english, invalid.as_bytes());
        let error = check_current_documents(&fixture.0).expect_err("invalid declaration");
        assert!(error.contains(english), "{error}");
    }
    let fixture = synthetic_fixture();
    assert_eq!(check_current_documents(&fixture.0), Ok(()));
    let ja = "docs/reference/reference-parity.ja.md";
    fixture.write(ja, b"# Unbound example\nfinalize-plan finalize-verify\n");
    let error = check_current_documents(&fixture.0).expect_err("missing declaration");
    assert!(
        error.contains(&format!("{ja}: expected current parity projection")),
        "{error}"
    );
}

fn check_claim(path: &str, claim: &str, rejection: Option<&str>) {
    let fixture = synthetic_fixture();
    let contents = fs::read_to_string(fixture.0.join(path)).expect("fixture document");
    fixture.write(path, format!("{contents}\n{claim}\n").as_bytes());
    let result = check_current_documents(&fixture.0);
    if let Some(diagnostic) = rejection {
        let error = result.expect_err(claim);
        assert!(error.contains(&format!("{path}: {diagnostic}")), "{error}");
    } else {
        assert_eq!(result, Ok(()), "{claim}");
    }
}

#[test]
fn multilingual_cleanup_rules_distinguish_claims_and_negations() {
    for &(path, claim) in FINALIZE_REJECTED {
        check_claim(path, claim, Some("finalize must record cleanup evidence"));
    }
    for &(path, claim) in CLOSE_REJECTED {
        check_claim(path, claim, Some("contradictory close cleanup claim"));
    }
    for &(path, claim) in FINALIZE_ACCEPTED.iter().chain(CLOSE_ACCEPTED) {
        check_claim(path, claim, None);
    }
}

#[test]
fn cross_sentence_claims_retain_resource_context() {
    for (separator, background) in [
        (". ", String::new()),
        (".\n\n", String::new()),
        (".\n\n", "This paragraph gives unrelated lifecycle background so the rule must retain its route context. ".repeat(4)),
    ] {
        check_claim("AGENTS.md", &format!("For a resource-bound Work Item, cleanup completes before close{separator}{background}After close, its branch and worktree are deleted."), Some("contradictory close cleanup claim"));
    }
}

#[path = "git_structure.rs"]
mod git_structure;

#[test]
fn canonical_closure_rejects_a_false_cleanup_owner() {
    let fixture = synthetic_fixture();
    let authority = "docs/reference/work-item-lifecycle-closure.md";
    fixture.replace(
        authority,
        "Silent branch deletion is forbidden.",
        "The finalize command deletes the exact Work Item branch and worktree.",
    );
    let error = check_current_documents(&fixture.0).expect_err("misattributed cleanup cannot pass");
    assert!(
        error.contains(authority) && error.contains("not perform provider deletion"),
        "{error}"
    );
}
