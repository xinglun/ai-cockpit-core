use crate::historical_parity::HistoricalParityPolicy;
use std::{fs, path::Path};

const WORKFLOW: [&str; 3] = [
    "docs/reference/agent-workflow.md",
    "docs/reference/agent-workflow.ja.md",
    "docs/reference/agent-workflow.zh-CN.md",
];

const PARITY: [&str; 3] = [
    "docs/reference/reference-parity.md",
    "docs/reference/reference-parity.ja.md",
    "docs/reference/reference-parity.zh-CN.md",
];

const PROVIDER: [&str; 3] = [
    "docs/reference/provider-reconciliation-boundary.md",
    "docs/reference/provider-reconciliation-boundary.zh-CN.md",
    "docs/reference/provider-reconciliation-boundary.ja.md",
];

const ENTRY_README: &str = ".ai/README.md";
const ORDINARY_GUIDE: &str = "agents/skills/ordinary-work-item.md";
const PROVIDER_GUIDE: &str = "agents/skills/provider-resource-finalization.md";
const CANONICAL_CLOSURE: &str = "docs/reference/work-item-lifecycle-closure.md";
const ORDERING: [&str; 11] = [
    "AGENTS.md",
    ENTRY_README,
    WORKFLOW[0],
    WORKFLOW[1],
    WORKFLOW[2],
    "docs/reference/repository-workflow.md",
    "docs/reference/repository-workflow.ja.md",
    "docs/reference/repository-workflow.zh-CN.md",
    CANONICAL_CLOSURE,
    "docs/reference/work-item-lifecycle-closure.ja.md",
    "docs/reference/work-item-lifecycle-closure.zh-CN.md",
];

const EXPECTED_ORDER: &str = "archive → synchronize the bound target → perform exact provider cleanup under the accepted plan → record finalize receipt → finalize-verify → close";

const CLOSURE_RULES: [&[&str]; 3] = [
    &[
        "An authorized operator",
        "The Runtime does not delete the",
        "Silent branch deletion is forbidden.",
        "Human decision when only cleanup remains",
    ],
    &[
        "権限のある操作者",
        "Runtime は branch/worktree を削除しません。",
        "無断で branch を削除してはいけません。",
        "cleanup だけ残る場合の人の決定",
    ],
    &[
        "有权操作的人",
        "Runtime 不删除",
        "禁止静默删除分支。",
        "仅余清理时请求真人决定",
    ],
];

const SOURCE_ROUTES: [(&str, &str, &str, &str, &str, &str); 3] = [
    (
        "",
        "Source-only publication",
        "Managed release-tag transition ordering",
        "Resource finalization boundary",
        "Resource-bound route",
        "Explicit lifecycle layout evidence",
    ),
    (
        ".ja",
        "クリーンな公開ソースのリリース",
        "Work Item 管理経路のリリースタグ順序",
        "Resource finalization の境界",
        "外部リソースに紐づく手順",
        "明示的なライフサイクル配置の証拠",
    ),
    (
        ".zh-CN",
        "干净源码发布",
        "Work Item 受管发布的标签顺序",
        "资源收尾边界",
        "外部资源绑定流程",
        "显式生命周期布局证据",
    ),
];

const HANDOFF_HEADINGS: [&str; 3] = [
    "Resume a hosted handoff after a restart",
    "セッション再開時にホスト統合の引継ぎを確認する",
    "会话重启后继续托管收尾",
];

fn heading_anchor(heading: &str) -> String {
    heading.to_lowercase().replace(' ', "-")
}

fn regular_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
}

struct MarkerAudit<'a> {
    root: &'a Path,
    findings: Vec<String>,
}

impl MarkerAudit<'_> {
    fn require_files(&mut self) {
        for path in WORKFLOW
            .into_iter()
            .chain(PARITY)
            .chain(ORDERING)
            .chain([ORDINARY_GUIDE])
        {
            if !regular_file(&self.root.join(path)) {
                self.findings
                    .push(format!("missing or symlinked policy file: {path}"));
            }
        }
    }

    fn require_markers(&mut self, paths: impl IntoIterator<Item = &'static str>, markers: &[&str]) {
        for relative in paths {
            let path = self.root.join(relative);
            if !regular_file(&path) {
                continue;
            }
            let contents = fs::read(&path);
            if let Err(error) = &contents {
                self.findings
                    .push(format!("cannot read policy file {relative}: {error}"));
            }
            for marker in markers {
                if !contents.as_ref().is_ok_and(|contents| {
                    contents
                        .windows(marker.len())
                        .any(|window| window == marker.as_bytes())
                }) {
                    self.findings.push(format!(
                        "{relative}: missing required finalization rule: {marker}"
                    ));
                }
            }
        }
    }

    fn require_workflow_markers(&mut self) {
        self.require_markers(
            [ENTRY_README],
            &["(../agents/skills/ordinary-work-item.md)"],
        );
        self.require_markers(
            [ORDINARY_GUIDE],
            &["(../../docs/reference/agent-workflow.md"],
        );
        let layout_fields = [
            "postMergeSync.lifecycleLayout",
            "postMergeSync.documentation",
            "separate",
            "combined",
            "projected",
            "absent",
        ];
        self.require_markers(PROVIDER, &layout_fields);
        for (index, (suffix, source, tag, workflow_resource, resource, layout)) in
            SOURCE_ROUTES.into_iter().enumerate()
        {
            let workflow = WORKFLOW[index];
            let publication = format!("docs/reference/agent-workflow-publication{suffix}.md");
            let closure = ORDERING[8 + index];
            let source_link = format!(
                "../release/distribution{suffix}.md#{}",
                heading_anchor(source)
            );
            let closure_link = |heading| {
                format!(
                    "work-item-lifecycle-closure{suffix}.md#{}",
                    heading_anchor(heading)
                )
            };
            self.require_markers([workflow], &[workflow_resource]);
            for (relative, links) in [
                (
                    workflow,
                    vec![
                        source_link.clone(),
                        closure_link(tag),
                        closure_link(resource),
                        closure_link(layout),
                        closure_link(HANDOFF_HEADINGS[index]),
                    ],
                ),
                (publication.as_str(), vec![source_link, closure_link(tag)]),
            ] {
                for link in links {
                    self.require_navigation_link(relative, &link);
                }
            }
            self.require_markers([closure], &layout_fields);
            self.require_markers(
                [closure],
                &[
                    "finalize-plan",
                    "finalize-verify",
                    "unknown",
                    "retained",
                    "decisionPath@headDigest",
                    "awaiting_merge_close",
                ],
            );
            self.require_markers([closure], CLOSURE_RULES[index]);
        }
    }

    fn require_navigation_link(&mut self, relative: &str, link: &str) {
        let path = self.root.join(relative);
        if !regular_file(&path)
            || !fs::read_to_string(path).is_ok_and(|text| text.contains(&format!("]({link})")))
        {
            self.findings
                .push(format!("{relative}: must link to {link}"));
        }
    }
}

fn policy_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch)
}

fn historical_parity_policy() -> Result<HistoricalParityPolicy, String> {
    let path = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/historical_parity_policy.json"
    ));
    if !regular_file(path) {
        return Err(format!(
            "historical parity policy is not a regular file: {}\n",
            path.display()
        ));
    }
    let bytes = fs::read(path)
        .map_err(|error| format!("cannot read historical parity policy: {error}\n"))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("cannot parse historical parity policy: {error}\n"))
}

fn check_parity_projections(root: &Path) -> Result<(), String> {
    let policy = historical_parity_policy()?;
    for relative in PARITY {
        let projection = root.join(relative);
        if !regular_file(&projection) {
            return Err(format!(
                "{relative}: missing or symlinked parity projection\n"
            ));
        }
        let text = fs::read_to_string(projection)
            .map_err(|error| format!("{relative}: cannot read parity projection: {error}\n"))?
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let text = text.trim_matches(policy_whitespace);
        let document = Path::new(relative);
        if policy.is_omission(document, text) {
            continue;
        }
        if policy.mentions_omission_heading(document, text) {
            return Err(format!(
                "{relative}: malformed historical omission declaration\n"
            ));
        }
        return Err(format!("{relative}: expected current parity projection\n"));
    }
    Ok(())
}

fn order_findings(root: &Path) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    let mut ordering = ORDERING.into_iter();
    let paths = ordering.by_ref().take(2).collect::<Vec<_>>();
    for relative in paths.into_iter().chain([ORDINARY_GUIDE]).chain(ordering) {
        let text = fs::read_to_string(root.join(relative))
            .map_err(|error| format!("{relative}: cannot read ordering projection: {error}\n"))?;
        let normalized = text
            .split(policy_whitespace)
            .filter(|token| !token.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if relative == "AGENTS.md" {
            let route = text
                .lines()
                .find(|line| line.starts_with("- A Work Item with a bound external resource: "));
            for (label, target) in [
                ("provider-resource-finalization", PROVIDER_GUIDE),
                ("work-item-lifecycle-closure", CANONICAL_CLOSURE),
            ] {
                let link = format!("[{label}]({target})");
                if !route.is_some_and(|line| line.contains(&link))
                    || !regular_file(&root.join(target))
                {
                    findings.push(format!(
                        "{relative}: missing reachable resource-bound route {link}"
                    ));
                }
            }
        } else if !matches!(relative, ENTRY_README | ORDINARY_GUIDE)
            && !WORKFLOW.contains(&relative)
            && !normalized.contains(EXPECTED_ORDER)
        {
            findings.push(format!(
                "{relative}: missing resource-bound order '{EXPECTED_ORDER}'"
            ));
        }
        let claim = super::claims::instruction_scopes(&text).find_map(|scope| {
            super::claims::route_clauses(&scope)
                .into_iter()
                .find_map(|clause| {
                    let clause = clause.split_whitespace().collect::<Vec<_>>().join(" ");
                    super::claims::direct_close_claim(&clause, true)
                        .or_else(|| super::claims::contextual_close_claim(&clause))
                        .or_else(|| super::claims::direct_close_claim(&clause, false))
                        .or_else(|| super::claims::localized_contextual_close_claim(&clause))
                        .map(str::to_owned)
                })
        });
        if let Some(claim) = claim {
            let tail = claim
                .char_indices()
                .rev()
                .nth(399)
                .map_or(claim.as_str(), |(start, _)| &claim[start..]);
            findings.push(format!(
                "{relative}: contradictory close cleanup claim: {tail}"
            ));
        }
        if text
            .split_inclusive(['.', '!', '?', '。', '！', '？'])
            .any(|sentence| {
                let sentence = sentence.split_whitespace().collect::<Vec<_>>().join(" ");
                super::claims::finalize_cleanup_claim(&sentence)
            })
        {
            findings.push(format!(
                "{relative}: finalize must record cleanup evidence, not perform provider deletion"
            ));
        }
    }
    Ok(findings)
}

fn reject_findings(heading: &str, findings: &[String]) -> Result<(), String> {
    if findings.is_empty() {
        return Ok(());
    }
    let mut report = format!("{heading}:\n");
    for finding in findings {
        report.push_str(" - ");
        report.push_str(finding);
        report.push('\n');
    }
    Err(report)
}

pub fn check(root: &Path) -> Result<(), String> {
    let mut audit = MarkerAudit {
        root,
        findings: Vec::new(),
    };
    audit.require_files();
    audit.require_workflow_markers();
    check_parity_projections(root)?;
    reject_findings(
        "resource-bound close ordering failed",
        &order_findings(root)?,
    )?;
    reject_findings("resource finalization policy failed", &audit.findings)
}

pub fn check_current_documents(root: &Path) -> Result<(), String> {
    check(root)
}
