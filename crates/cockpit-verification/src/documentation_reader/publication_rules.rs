use super::rule_authority::{self, Rule, Section};
use std::path::Path;

const RELEASE: [&str; 3] = [
    "docs/release/distribution.md",
    "docs/release/distribution.ja.md",
    "docs/release/distribution.zh-CN.md",
];

const CLOSURE: [&str; 3] = [
    "docs/reference/work-item-lifecycle-closure.md",
    "docs/reference/work-item-lifecycle-closure.ja.md",
    "docs/reference/work-item-lifecycle-closure.zh-CN.md",
];

const WORKFLOW: [&str; 3] = [
    "docs/reference/agent-workflow.md",
    "docs/reference/agent-workflow.ja.md",
    "docs/reference/agent-workflow.zh-CN.md",
];

const PUBLICATION: [&str; 3] = [
    "docs/reference/agent-workflow-publication.md",
    "docs/reference/agent-workflow-publication.ja.md",
    "docs/reference/agent-workflow-publication.zh-CN.md",
];

const SOURCE_RELEASE: [&str; 3] = [
    "Source-only publication",
    "クリーンな公開ソースのリリース",
    "干净源码发布",
];

const RESOURCE_CLOSURE: [&str; 3] = [
    "Resource-bound route",
    "外部リソースに紐づく手順",
    "外部资源绑定流程",
];
const RESOURCE_ENTRY: [&str; 3] = [
    "Resource finalization boundary",
    "Resource finalization の境界",
    "资源收尾边界",
];

const MANAGED_TAG: [&str; 3] = [
    "Managed release-tag transition ordering",
    "Work Item 管理経路のリリースタグ順序",
    "Work Item 受管发布的标签顺序",
];

const HANDOFF: [&str; 3] = [
    "Resume a hosted handoff after a restart",
    "セッション再開時にホスト統合の引継ぎを確認する",
    "会话重启后继续托管收尾",
];

const LAYOUT: [&str; 3] = [
    "Explicit lifecycle layout evidence",
    "明示的なライフサイクル配置の証拠",
    "显式生命周期布局证据",
];

const fn sections(paths: [&'static str; 3], headings: [&'static str; 3]) -> [Section; 3] {
    [
        Section {
            path: paths[0],
            heading: headings[0],
        },
        Section {
            path: paths[1],
            heading: headings[1],
        },
        Section {
            path: paths[2],
            heading: headings[2],
        },
    ]
}

const RULES: &[Rule] = &[
    Rule {
        id: "release.clean-source",
        owner: sections(RELEASE, SOURCE_RELEASE),
        delegates: &[
            sections(WORKFLOW, SOURCE_RELEASE),
            sections(PUBLICATION, SOURCE_RELEASE),
        ],
    },
    Rule {
        id: "work-item.resource-finalization",
        owner: sections(CLOSURE, RESOURCE_CLOSURE),
        delegates: &[sections(WORKFLOW, RESOURCE_ENTRY)],
    },
    Rule {
        id: "work-item.managed-release-tag",
        owner: sections(CLOSURE, MANAGED_TAG),
        delegates: &[
            sections(WORKFLOW, MANAGED_TAG),
            sections(PUBLICATION, MANAGED_TAG),
        ],
    },
    Rule {
        id: "work-item.hosted-handoff",
        owner: sections(CLOSURE, HANDOFF),
        delegates: &[sections(WORKFLOW, HANDOFF)],
    },
    Rule {
        id: "work-item.lifecycle-layout",
        owner: sections(CLOSURE, LAYOUT),
        delegates: &[sections(WORKFLOW, LAYOUT)],
    },
];

pub(super) fn check(root: &Path, findings: &mut Vec<String>) {
    rule_authority::check(root, RULES, findings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_publication_and_closure_have_one_authority_each() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut findings = Vec::new();
        check(&root, &mut findings);
        assert!(findings.is_empty(), "{}", findings.join("\n"));
    }
}
