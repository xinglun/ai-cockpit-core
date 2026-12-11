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

const AUTHORIZATION: [&str; 3] = [
    "docs/reference/agent-workflow-authorized-verification.md",
    "docs/reference/agent-workflow-authorized-verification.ja.md",
    "docs/reference/agent-workflow-authorized-verification.zh-CN.md",
];

const COMMAND_WORKFLOWS: [&str; 3] = [
    "docs/reference/command-workflows.md",
    "docs/reference/command-workflows.ja.md",
    "docs/reference/command-workflows.zh-CN.md",
];

const COMMANDS: [&str; 3] = [
    "docs/reference/commands.md",
    "docs/reference/commands.ja.md",
    "docs/reference/commands.zh-CN.md",
];

const CONTRACT_FIELDS: [&str; 3] = [
    "docs/reference/contract-fields.md",
    "docs/reference/contract-fields.ja.md",
    "docs/reference/contract-fields.zh-CN.md",
];

const PROVIDER_BOUNDARY: [&str; 3] = [
    "docs/reference/provider-reconciliation-boundary.md",
    "docs/reference/provider-reconciliation-boundary.ja.md",
    "docs/reference/provider-reconciliation-boundary.zh-CN.md",
];

const BOUNDED_TASK: [&str; 3] = [
    "Bounded task authorization",
    "範囲を限定したタスク認可",
    "限定任务授权",
];

const BATCH_LIFECYCLE: [&str; 3] = [
    "Append-only batch authorization lifecycle",
    "追記専用の一括認可ライフサイクル",
    "追加式批量授权生命周期",
];

const DELEGATED_PLAN: [&str; 3] = [
    "Complete initial plans and explicit delegated development review",
    "完全な開始計画と明示的な委任開発レビュー",
    "完整起项与显式受托开发审阅",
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

const UPGRADE: [Section; 3] = sections(
    [
        "docs/reference/upgrade.md",
        "docs/reference/upgrade.ja.md",
        "docs/reference/upgrade.zh-CN.md",
    ],
    ["Runtime upgrade", "Runtime upgrade", "Runtime 升级"],
);
const UPGRADE_NAVIGATION: Section = Section {
    path: "docs/upgrade.md",
    heading: "Upgrade",
};

const RULES: &[Rule] = &[
    Rule {
        id: "runtime.upgrade",
        owner: UPGRADE,
        delegates: &[],
    },
    Rule {
        id: "authorization.bounded-task",
        owner: sections(AUTHORIZATION, BOUNDED_TASK),
        delegates: &[
            sections(WORKFLOW, BOUNDED_TASK),
            sections(COMMAND_WORKFLOWS, BOUNDED_TASK),
            sections(COMMANDS, BOUNDED_TASK),
            sections(CONTRACT_FIELDS, BOUNDED_TASK),
        ],
    },
    Rule {
        id: "authorization.batch-lifecycle",
        owner: sections(COMMAND_WORKFLOWS, BATCH_LIFECYCLE),
        delegates: &[sections(COMMANDS, BATCH_LIFECYCLE)],
    },
    Rule {
        id: "authorization.delegated-development-plan",
        owner: sections(COMMAND_WORKFLOWS, DELEGATED_PLAN),
        delegates: &[
            sections(COMMANDS, DELEGATED_PLAN),
            sections(CONTRACT_FIELDS, DELEGATED_PLAN),
        ],
    },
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
        delegates: &[
            sections(WORKFLOW, LAYOUT),
            sections(PROVIDER_BOUNDARY, LAYOUT),
        ],
    },
];

pub(super) fn check(root: &Path, findings: &mut Vec<String>) {
    rule_authority::check(root, RULES, findings);
    rule_authority::check_compatibility_entry(root, UPGRADE_NAVIGATION, UPGRADE[0], findings);
}

pub(super) fn check_declared_rules(path: &Path, text: &str, findings: &mut Vec<String>) {
    rule_authority::check_declared_rules(path, text, RULES, findings);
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
