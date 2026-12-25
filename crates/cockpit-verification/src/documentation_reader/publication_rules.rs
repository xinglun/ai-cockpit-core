use super::rule_authority::{self, Rule, Section};
use std::path::Path;

const SENSITIVE_ACTION_PREVIEW: rule_authority::PreviewRule = rule_authority::PreviewRule {
    id: "sensitive-action-protection",
    owners: [
        "docs/capabilities.md",
        "docs/capabilities.ja.md",
        "docs/capabilities.zh-CN.md",
    ],
};

const RELEASE: [&str; 3] = [
    "docs/release/maintainer-publication.md",
    "docs/release/maintainer-publication.ja.md",
    "docs/release/maintainer-publication.zh-CN.md",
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

const READER_INSTALLATION_ROUTES: [&str; 5] = [
    "getting-started/README",
    "getting-started/installation",
    "getting-started/installation-security",
    "release/distribution",
    "release/installation-examples",
];

const DEVELOPER_MARKERS: &[&str] = &[
    "cargo install",
    "cargo uninstall",
    "rustup",
    "brew tap",
    "brew untap",
    "$TAP/ai-cockpit",
    "OWNER/REPOSITORY",
    "<exact-archive-filename>",
    "v<version>",
    "#build-and-install-from-source",
    "#ソースから-build--install",
    "#从源码构建和安装",
];

const MAINTAINER_MARKERS: &[&str] = &[
    "git tag -a",
    "gh workflow run",
    "source_only_preview",
    "__candidate-preflight",
    "staged_adopter_acceptance",
    "Rule ID: release.clean-source",
];

const UNVERIFIED_MARKERS: &[&str] = &[
    "brew install",
    "gh release download",
    "Get-FileHash",
    "sha256sum ",
    "shasum -a 256",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReaderPublication {
    Pending,
    Declared,
}

fn check_reader_text(
    route: &str,
    suffix: &str,
    path: &Path,
    text: &str,
    publication: ReaderPublication,
    findings: &mut Vec<String>,
) {
    for marker in DEVELOPER_MARKERS.iter().chain(MAINTAINER_MARKERS).chain(
        if publication == ReaderPublication::Pending {
            UNVERIFIED_MARKERS
        } else {
            &[]
        },
    ) {
        if text.contains(marker) {
            findings.push(format!(
                "{}: reader installation must not contain {marker:?}",
                path.display()
            ));
        }
    }
    if route != "release/installation-examples" || publication != ReaderPublication::Pending {
        return;
    }
    let windows = match suffix {
        ".ja" => {
            "Windows のインストーラーは、公開済みのリリースで動作確認できた後にダウンロードリンクを掲載します。"
        }
        ".zh-CN" => "Windows 安装程序下载链接将在公开发布后验证，通过后会更新在这里。",
        _ => {
            "The Windows installer download link will be added here after that installer has been verified against a public release."
        }
    };
    if text.matches(windows).count() != 1 {
        findings.push(format!(
            "{}: Windows needs one pending installer-download notice",
            path.display()
        ));
    }
    for platform in ["macOS", "Linux"] {
        let placeholder = match suffix {
            ".ja" => format!(
                "{platform} のインストールコマンドは、公開済みのリリースで確認できた後にここに掲載します。"
            ),
            ".zh-CN" => format!("{platform} 安装命令待公开发布后验证，通过后会更新在这里。"),
            _ => format!(
                "The {platform} installation command will be added here after it has been verified against a public release."
            ),
        };
        if text.matches(&placeholder).count() != 1 {
            findings.push(format!(
                "{}: {platform} needs one pending public-installation notice",
                path.display()
            ));
        }
    }
}

fn check_reader_routes(root: &Path, findings: &mut Vec<String>) {
    let declaration = root.join(super::current_release_documentation::DECLARATION);
    let publication = if declaration
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file())
    {
        ReaderPublication::Declared
    } else {
        ReaderPublication::Pending
    };
    for suffix in ["", ".ja", ".zh-CN"] {
        for route in READER_INSTALLATION_ROUTES {
            let relative = format!("docs/{route}{suffix}.md");
            let path = Path::new(&relative);
            match std::fs::read_to_string(root.join(path)) {
                Ok(text) => check_reader_text(route, suffix, path, &text, publication, findings),
                Err(error) => findings.push(format!(
                    "{relative}: cannot read installation guidance: {error}"
                )),
            }
        }
    }
}

pub(super) fn check(root: &Path, findings: &mut Vec<String>) {
    rule_authority::check(root, RULES, findings);
    rule_authority::check_preview_family(root, &SENSITIVE_ACTION_PREVIEW, findings);
    rule_authority::check_compatibility_entry(root, UPGRADE_NAVIGATION, UPGRADE[0], findings);
    check_reader_routes(root, findings);
}

pub(super) fn check_declared_rules(path: &Path, text: &str, findings: &mut Vec<String>) {
    rule_authority::check_declared_rules(path, text, RULES, &[SENSITIVE_ACTION_PREVIEW], findings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_rules_distinguish_unpublished_commands_from_permanent_maintenance_boundaries() {
        let mut findings = Vec::new();
        let path = Path::new("docs/getting-started/installation.md");
        let route = "getting-started/installation";
        check_reader_text(
            route,
            "",
            path,
            "brew install xinglun/tap/ai-cockpit",
            ReaderPublication::Pending,
            &mut findings,
        );
        assert_eq!(findings.len(), 1);
        findings.clear();
        check_reader_text(
            route,
            "",
            path,
            "brew install xinglun/tap/ai-cockpit",
            ReaderPublication::Declared,
            &mut findings,
        );
        assert!(findings.is_empty());
        check_reader_text(
            route,
            "",
            path,
            "git tag -a
cargo install cockpit-cli",
            ReaderPublication::Declared,
            &mut findings,
        );
        assert_eq!(findings.len(), 2);
    }

    #[test]
    fn pending_installer_download_cannot_be_replaced_by_a_windows_console_command() {
        let path = Path::new("docs/release/installation-examples.md");
        let mut findings = Vec::new();
        let incomplete = "The macOS installation command will be added here after it has been verified against a public release.
The Linux installation command will be added here after it has been verified against a public release.
Get-FileHash";
        check_reader_text(
            "release/installation-examples",
            "",
            path,
            incomplete,
            ReaderPublication::Pending,
            &mut findings,
        );
        assert_eq!(findings.len(), 2);
        assert!(
            findings
                .iter()
                .any(|issue| issue.contains("pending installer-download notice"))
        );
    }

    #[test]
    fn source_publication_and_closure_have_one_authority_each() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut findings = Vec::new();
        check(&root, &mut findings);
        assert!(findings.is_empty(), "{}", findings.join("\n"));
    }
}
