use super::*;
use std::collections::BTreeMap;

const OWN: [Section; 3] = [
    Section {
        path: "owner.md",
        heading: "Rule One",
    },
    Section {
        path: "owner.ja.md",
        heading: "規則",
    },
    Section {
        path: "owner.zh-CN.md",
        heading: "规则",
    },
];
const OLD: [Section; 3] = [
    Section {
        path: "old.md",
        heading: "Old rule",
    },
    Section {
        path: "old.ja.md",
        heading: "旧規則",
    },
    Section {
        path: "old.zh-CN.md",
        heading: "旧规则",
    },
];
const RULE: Rule = Rule {
    id: "rule-one",
    owner: OWN,
    delegates: &[OLD],
};

fn run(rules: &[Rule], edit: impl FnOnce(&mut BTreeMap<&str, String>)) -> Vec<String> {
    let mut docs = BTreeMap::new();
    for (owner, link) in OWN.into_iter().zip(OLD) {
        docs.insert(
            owner.path,
            format!(
                "## {}\n\nRule ID: `rule-one`\n\nThe normative rule.\n",
                owner.heading
            ),
        );
        let anchor = owner.heading.to_lowercase().replace(' ', "-");
        docs.insert(
            link.path,
            format!(
                "## {}\n\n[Read the rule]({}#{anchor})\n",
                link.heading, owner.path
            ),
        );
    }
    edit(&mut docs);
    let mut findings = vec![];
    check_loaded(
        rules,
        |path| docs.get(path).cloned().ok_or("missing".into()),
        &mut findings,
    );
    findings
}

#[test]
fn accepts_one_trilingual_authority_and_delegating_anchors() {
    assert!(run(&[RULE], |_| {}).is_empty());
}

#[test]
fn rejects_missing_duplicate_and_fenced_authority() {
    for (bad, expected) in [
        (
            "## Other\nRule ID: `rule-one`\nActual rule.",
            "missing owner heading",
        ),
        (
            "## Rule One\nRule ID: `rule-one`\n",
            "missing normative text",
        ),
        (
            "## Rule One\n\n~~~\nRule ID: `rule-one`\n~~~\n",
            "missing authority marker",
        ),
        (
            "## Rule One\nRule ID: `rule-one`\nActual rule.\n## Other\nRule ID: `rule-one`\nSecond rule.",
            "duplicate authority marker",
        ),
        (
            "## Rule One\nRule ID: `rule-two`\nActual rule.",
            "unregistered",
        ),
    ] {
        let findings = run(&[RULE], |root| {
            root.insert("owner.md", bad.into());
        });
        assert!(
            findings.iter().any(|finding| finding.contains(expected)),
            "{expected}: {findings:?}"
        );
    }
    assert!(
        run(&[RULE, RULE], |_| {})
            .iter()
            .any(|x| x.contains("duplicate rule ID"))
    );
}

#[test]
fn rejects_wrong_locale_fragment_and_unmarked_prose_in_a_navigation_stub() {
    for bad in [
        "## Old rule\n\n[Read](owner.ja.md#規則)\n",
        "## Old rule\n\n[Read](owner.md#wrong-fragment)\n",
        "## Old rule\n\n[Read](owner.md#rule-one)\n\nA second version of the rule.\n",
        "## Old rule\n\n[Read](owner.md#rule-one)\n\n### Extra guidance\n\nA second version of the rule.\n",
    ] {
        assert!(
            run(&[RULE], |root| {
                root.insert("old.md", bad.into());
            })
            .iter()
            .any(|finding| finding.contains("delegate directly to")),
            "{bad}"
        );
    }
}

#[test]
fn accepts_registered_nested_navigation_and_rejects_the_same_unregistered_subsection() {
    const SECOND_OWN: [Section; 3] = [
        Section {
            path: OWN[0].path,
            heading: "Second rule",
        },
        Section {
            path: OWN[1].path,
            heading: "第二規則",
        },
        Section {
            path: OWN[2].path,
            heading: "第二规则",
        },
    ];
    const SECOND_OLD: [Section; 3] = [
        Section {
            path: OLD[0].path,
            heading: "Another old rule",
        },
        Section {
            path: OLD[1].path,
            heading: "別の規則",
        },
        Section {
            path: OLD[2].path,
            heading: "另一个旧规则",
        },
    ];
    const SECOND: Rule = Rule {
        id: "rule-two",
        owner: SECOND_OWN,
        delegates: &[SECOND_OLD],
    };
    let edit = |docs: &mut BTreeMap<&str, String>| {
        for (owner, old) in SECOND_OWN.into_iter().zip(SECOND_OLD) {
            docs.get_mut(owner.path).unwrap().push_str(&format!(
                "\n## {}\n\nRule ID: `rule-two`\n\nSecond normative rule.\n",
                owner.heading
            ));
            docs.get_mut(old.path).unwrap().push_str(&format!(
                "\n### {}\n\n[Read the second rule]({}#{})\n",
                old.heading,
                owner.path,
                anchor(owner.heading)
            ));
        }
    };
    assert!(run(&[RULE, SECOND], edit).is_empty());
    assert!(
        run(&[RULE], edit)
            .iter()
            .any(|finding| finding.contains("delegate directly to"))
    );
}

#[test]
fn declaration_in_an_unregistered_page_is_red_but_a_fenced_example_is_not_authority() {
    let mut findings = Vec::new();
    let page = Path::new("not-in-the-registry.md");
    check_declared_rules(
        page,
        "## Example\n\n```md\nRule ID: `rule-one`\n```\n",
        &[RULE],
        &[],
        &mut findings,
    );
    assert!(findings.is_empty());
    check_declared_rules(
        page,
        "## Second owner\n\nRule ID: `rule-one`\n",
        &[RULE],
        &[],
        &mut findings,
    );
    assert!(findings[0].contains("outside its registered owner section"));
}

#[test]
fn compatibility_page_cannot_restate_a_rule_or_claim_authority() {
    let from = Section {
        path: "docs/upgrade.md",
        heading: "Upgrade",
    };
    let owner = Section {
        path: "docs/reference/upgrade.md",
        heading: "Runtime upgrade",
    };
    let legacy = "---\nauthor: Ray\nauthority: navigation\ncapabilityClaims: [runtime_upgrade]\n---\n\n# Upgrade\n\n[Guide](reference/upgrade.md#runtime-upgrade)\n";
    assert!(is_compatibility_navigation(legacy, from, owner));
    for bad in [
        legacy.replace("authority: navigation", "authority: canonical"),
        legacy.replace(
            "authority: navigation",
            "authority: navigation\nauthority: canonical",
        ),
        legacy.replace("upgrade.md#", "upgrade.ja.md#"),
        legacy.replace("#runtime-upgrade", "#upgrade"),
        legacy.replace("[Guide]", "    [Guide]"),
        format!("{legacy}\n# Independent rule\nKeep an unverified binary.\n"),
    ] {
        assert!(!is_compatibility_navigation(&bad, from, owner), "{bad}");
    }
}

#[test]
fn preview_requires_one_owner_per_locale_but_not_for_existing_sources() {
    let preview = PreviewRule {
        id: "sensitive-action-protection",
        owners: [
            "docs/capabilities.md",
            "docs/capabilities.ja.md",
            "docs/capabilities.zh-CN.md",
        ],
    };
    let section = "## Protection\n\nRule ID: `sensitive-action-protection`\n\nDesign preview, not yet a verified capability.\n";
    let mut pages = [
        Ok("Existing page".to_owned()),
        Ok(String::new()),
        Ok(String::new()),
    ];
    let mut findings = Vec::new();
    check_preview_pages(&preview, &pages, &mut findings);
    assert!(findings.is_empty());

    pages[0] = Ok(section.to_owned());
    check_preview_pages(&preview, &pages, &mut findings);
    assert_eq!(findings.len(), 2);

    findings.clear();
    let pages = [
        Ok(section.to_owned()),
        Ok(section.replace("Protection", "設計プレビュー")),
        Ok(section.replace("Protection", "设计预览")),
    ];
    check_preview_pages(&preview, &pages, &mut findings);
    assert!(findings.is_empty());

    let duplicated = [
        Ok(format!("{section}\n{section}")),
        pages[1].clone(),
        pages[2].clone(),
    ];
    check_preview_pages(&preview, &duplicated, &mut findings);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].contains("docs/capabilities.md"));
}

#[test]
fn a_reader_intro_link_does_not_create_a_competing_owner() {
    let preview = PreviewRule {
        id: "sensitive-action-protection",
        owners: [
            "docs/capabilities.md",
            "docs/capabilities.ja.md",
            "docs/capabilities.zh-CN.md",
        ],
    };
    let mut findings = Vec::new();
    let readme = Path::new("README.md");
    let content = "# Introduction\n\n[See design preview](docs/capabilities.md#protection)\n";
    check_declared_rules(
        readme,
        content,
        &[],
        std::slice::from_ref(&preview),
        &mut findings,
    );
    assert!(findings.is_empty());
    let competitor =
        format!("{content}\n## Another owner\n\nRule ID: `sensitive-action-protection`\n");
    check_declared_rules(readme, &competitor, &[], &[preview], &mut findings);
    assert_eq!(findings.len(), 1);
    assert!(findings[0].contains("outside its registered owner section"));
}
