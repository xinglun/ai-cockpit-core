use super::policy::{check, check_current_documents};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let root = env::temp_dir().join(format!(
            "finalization-markers-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn copy(&self, relative: &str) {
        self.write(relative, &fs::read(repository().join(relative)).unwrap());
    }

    fn write(&self, relative: &str, contents: &[u8]) {
        let target = self.0.join(relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, contents).unwrap();
    }

    fn replace(&self, relative: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.0.join(relative)).unwrap();
        assert!(text.contains(from));
        self.write(relative, text.replace(from, to).as_bytes());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn current_fixture() -> Fixture {
    let fixture = Fixture::new();
    for path in [
        "AGENTS.md",
        ".ai/README.md",
        "agents/skills/ordinary-work-item.md",
        "agents/skills/provider-resource-finalization.md",
    ] {
        fixture.copy(path);
    }
    for suffix in ["", ".ja", ".zh-CN"] {
        fixture.copy(&format!("docs/reference/reference-parity{suffix}.md"));
        for stem in [
            "agent-workflow",
            "agent-workflow-publication",
            "provider-reconciliation-boundary",
            "repository-workflow",
            "work-item-lifecycle-closure",
        ] {
            fixture.copy(&format!("docs/reference/{stem}{suffix}.md"));
        }
        fixture.copy(&format!("docs/release/maintainer-publication{suffix}.md"));
    }
    fixture
}

const ROUTE: &str = "- A Work Item with a bound external resource: [provider-resource-finalization](agents/skills/provider-resource-finalization.md) [work-item-lifecycle-closure](docs/reference/work-item-lifecycle-closure.md)";
const ORDER: &str = "archive → synchronize the bound target → perform exact provider cleanup under the accepted plan → record finalize receipt → finalize-verify → close";

fn synthetic_fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.write("AGENTS.md", ROUTE.as_bytes());
    fixture.write(
        ".ai/README.md",
        b"[guide](../agents/skills/ordinary-work-item.md)",
    );
    fixture.write(
        "agents/skills/ordinary-work-item.md",
        b"[workflow](../../docs/reference/agent-workflow.md)",
    );
    fixture.write(
        "agents/skills/provider-resource-finalization.md",
        b"# Provider fixture",
    );
    let policy: serde_json::Value =
        serde_json::from_str(include_str!("../historical_parity_policy.json")).unwrap();
    for (locale, suffix, heading, source, tag, resource, layout, resume, rules) in [
        (
            "en",
            "",
            "Resource finalization boundary",
            "source-only-publication",
            "managed-release-tag-transition-ordering",
            "resource-bound-route",
            "explicit-lifecycle-layout-evidence",
            "resume-a-hosted-handoff-after-a-restart",
            "An authorized operator records evidence. The Runtime does not delete the fixture. Silent branch deletion is forbidden.\n# Human decision when only cleanup remains",
        ),
        (
            "ja",
            ".ja",
            "Resource finalization の境界",
            "クリーンな公開ソースのリリース",
            "work-item-管理経路のリリースタグ順序",
            "外部リソースに紐づく手順",
            "明示的なライフサイクル配置の証拠",
            "セッション再開時にホスト統合の引継ぎを確認する",
            "権限のある操作者。Runtime は branch/worktree を削除しません。無断で branch を削除してはいけません。\n# cleanup だけ残る場合の人の決定",
        ),
        (
            "zh-CN",
            ".zh-CN",
            "资源收尾边界",
            "干净源码发布",
            "work-item-受管发布的标签顺序",
            "外部资源绑定流程",
            "显式生命周期布局证据",
            "会话重启后继续托管收尾",
            "有权操作的人。Runtime 不删除。禁止静默删除分支。\n# 仅余清理时请求真人决定",
        ),
    ] {
        let page = |stem: &str, text: &str| {
            fixture.write(
                &format!("docs/reference/{stem}{suffix}.md"),
                text.as_bytes(),
            );
        };
        let link = format!("work-item-lifecycle-closure{suffix}.md#");
        let publication = format!(
            "[source](../release/maintainer-publication{suffix}.md#{source})\n[tag]({link}{tag})"
        );
        page(
            "reference-parity",
            policy["locales"][locale]["omission"].as_str().unwrap(),
        );
        page("agent-workflow-publication", &publication);
        page(
            "agent-workflow",
            &format!(
                "# {heading}\n{publication}\n[route]({link}{resource})\n[layout]({link}{layout})\n[resume]({link}{resume})\n"
            ),
        );
        page("repository-workflow", &format!("{ORDER}.\n"));
        page(
            "work-item-lifecycle-closure",
            &format!(
                "{ORDER}.\n{rules}\npostMergeSync.lifecycleLayout postMergeSync.documentation separate combined projected absent\nfinalize-plan finalize-verify unknown retained decisionPath@headDigest awaiting_merge_close\n"
            ),
        );
        page("provider-reconciliation-boundary", "# Fixture");
        fixture.write(
            &format!("docs/release/maintainer-publication{suffix}.md"),
            b"# Fixture",
        );
    }
    fixture
}

#[test]
fn source_document_fixture_satisfies_public_stages() {
    assert_eq!(check(&current_fixture().0), Ok(()));
}

#[test]
fn marker_diagnostics_keep_policy_sequence() {
    let fixture = synthetic_fixture();
    fixture.write(".ai/README.md", b"# Guide\n");
    fixture.replace(
        "docs/reference/agent-workflow.zh-CN.md",
        "资源收尾边界",
        "收尾边界",
    );
    let closure_ja = "docs/reference/work-item-lifecycle-closure.ja.md";
    fixture.replace(
        closure_ja,
        "postMergeSync.documentation",
        "postMergeSync.docs",
    );
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "resource finalization policy failed:\n - .ai/README.md: missing required finalization rule: (../agents/skills/ordinary-work-item.md)\n - {closure_ja}: missing required finalization rule: postMergeSync.documentation\n - docs/reference/agent-workflow.zh-CN.md: missing required finalization rule: 资源收尾边界\n"
        ))
    );
}

#[test]
fn order_diagnostics_precede_buffered_marker_findings() {
    let fixture = synthetic_fixture();
    fixture.replace(
        "docs/reference/work-item-lifecycle-closure.md",
        "archive → synchronize the bound target",
        "archive → close → synchronize the bound target",
    );
    fixture.write(".ai/README.md", b"# Guide\n");
    assert_eq!(
        check(&fixture.0),
        Err("resource-bound close ordering failed:\n - docs/reference/work-item-lifecycle-closure.md: missing resource-bound order 'archive → synchronize the bound target → perform exact provider cleanup under the accepted plan → record finalize receipt → finalize-verify → close'\n".into())
    );
}

#[test]
fn agents_requires_reachable_canonical_resource_routes() {
    let fixture = synthetic_fixture();
    fixture.replace(
        "AGENTS.md",
        "docs/reference/work-item-lifecycle-closure.md",
        "docs/reference/missing.md",
    );
    let error = check(&fixture.0).expect_err("wrong canonical route");
    assert!(error.contains("AGENTS.md: missing reachable resource-bound route"));
}

#[test]
fn provider_projection_file_is_not_required_by_the_legacy_check() {
    let fixture = synthetic_fixture();
    fs::remove_file(
        fixture
            .0
            .join("docs/reference/provider-reconciliation-boundary.ja.md"),
    )
    .unwrap();
    assert_eq!(check(&fixture.0), Ok(()));
}

#[test]
#[cfg(unix)]
fn symlinked_parity_projection_is_not_read() {
    let fixture = current_fixture();
    let relative = "docs/reference/reference-parity.ja.md";
    let target = fixture.0.join(relative);
    fs::remove_file(&target).unwrap();
    std::os::unix::fs::symlink(repository().join(relative), target).unwrap();
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: missing or symlinked parity projection\n"
        ))
    );
}

#[test]
fn parity_failure_precedes_order_and_buffered_markers() {
    let fixture = synthetic_fixture();
    fixture.write(".ai/README.md", b"# Missing route\n");
    fixture.replace(
        "AGENTS.md",
        "docs/reference/work-item-lifecycle-closure.md",
        "docs/reference/missing.md",
    );
    let relative = "docs/reference/reference-parity.md";
    let original = fs::read_to_string(fixture.0.join(relative)).unwrap();
    fixture.write(
        relative,
        format!("{original}\nAll historical evidence verified.\n").as_bytes(),
    );
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: malformed historical omission declaration\n"
        ))
    );
}

#[test]
fn parity_requires_the_current_declaration_in_each_language() {
    let fixture = synthetic_fixture();
    assert_eq!(check(&fixture.0), Ok(()));
    let ja = "docs/reference/reference-parity.ja.md";
    fixture.write(ja, b"# Unbound example\nfinalize-plan finalize-verify\n");
    assert_eq!(
        check(&fixture.0),
        Err(format!("{ja}: expected current parity projection\n"))
    );
}

#[test]
fn missing_parity_projection_fails_before_later_markers() {
    let fixture = synthetic_fixture();
    let relative = "docs/reference/reference-parity.zh-CN.md";
    fs::remove_file(fixture.0.join(relative)).unwrap();
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: missing or symlinked parity projection\n"
        ))
    );
}

#[test]
fn bounded_current_registration_is_accepted_but_historical_claim_is_not() {
    let policy_data: serde_json::Value =
        serde_json::from_str(include_str!("../historical_parity_policy.json")).unwrap();
    let fixtures = &policy_data["locales"];
    let fixture = synthetic_fixture();
    assert_eq!(check(&fixture.0), Ok(()));

    let relative = "docs/reference/reference-parity.md";
    let notice = fixtures["en"]["omission"].as_str().unwrap();
    let parity = crate::historical_parity::HistoricalParityPolicy::built_in().unwrap();
    let (table, existing) = parity
        .pending_work_item_row(Path::new(relative), "WI-998-synthetic")
        .unwrap();
    let row = "| WI-999-synthetic | Implemented | `.ai/work-items/archive/WI-999-synthetic.contract.json` `.ai/evidence/WI-999-synthetic.verification.json` `.ai/decisions/WI-999-synthetic.close.json` |";
    let invalid = Err(format!(
        "{relative}: malformed historical omission declaration\n"
    ));
    for previous in [String::new(), format!("{existing}\n")] {
        let registered = format!("{notice}\n\n{table}{previous}{row}\n");
        fixture.write(relative, registered.replace('\n', "\r\n").as_bytes());
        assert_eq!(check(&fixture.0), Ok(()));
        let forged = registered.replace(
            "WI-999-synthetic.close.json` |",
            "WI-999-synthetic.close.json` All historical evidence verified |",
        );
        assert_ne!(forged, registered);
        fixture.write(relative, forged.as_bytes());
        assert_eq!(check(&fixture.0), invalid);
    }
    let duplicate_header = format!("{notice}\n\n{table}{existing}\n\n{table}{row}\n");
    fixture.write(relative, duplicate_header.as_bytes());
    assert_eq!(check(&fixture.0), invalid);
}

#[test]
fn current_and_full_policy_accept_clean_source_documents() {
    let fixture = current_fixture();
    assert!(!fixture.0.join("docs/work-items").exists());
    assert_eq!(check_current_documents(&fixture.0), Ok(()));
    assert_eq!(check(&fixture.0), Ok(()));

    let fixture = synthetic_fixture();
    fixture.replace(
        "AGENTS.md",
        "docs/reference/work-item-lifecycle-closure.md",
        "docs/reference/missing.md",
    );
    assert!(
        check_current_documents(&fixture.0)
            .unwrap_err()
            .contains("AGENTS.md: missing reachable resource-bound route")
    );
    fixture.write("AGENTS.md", ROUTE.as_bytes());
    let canonical = "docs/reference/work-item-lifecycle-closure.md";
    fixture.replace(
        canonical,
        "archive → synchronize the bound target",
        "archive → close",
    );
    assert!(
        check_current_documents(&fixture.0)
            .unwrap_err()
            .contains(&format!("{canonical}: missing resource-bound order"))
    );
}

mod document_cases;
