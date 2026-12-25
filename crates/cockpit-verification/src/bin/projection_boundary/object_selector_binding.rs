use super::reviewed_module_sources;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{Item, Visibility};

const LIB: &str = "crates/cockpit-core/src/lib.rs";
const OWNER: &str = "crates/cockpit-core/src/governance.rs";
const OBJECT: &str = "crates/cockpit-core/src/governance/object_execution.rs";
const DRAFT: &str = "crates/cockpit-core/src/governance/project_rule_draft.rs";
const CERTIFICATE: &str =
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate.rs";
const HOST: &str = "crates/cockpit-core/src/governance/governance_assurance.rs";
const OBJECT_RULE: &str = "crates/cockpit-core/src/governance/object_execution/rule.rs";
const SCOPE_RULE: &str = "crates/cockpit-core/src/governance/object_execution/scope_rule.rs";
const SELECTOR_RULE: &str =
    "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs";
const CERTIFICATE_RULE: &str =
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs";
const HOST_RULE: &str = "crates/cockpit-core/src/governance/governance_assurance/rule.rs";
const ACCEPTANCE: &str = "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_cases.rs";
const ACCEPTANCE_RULE: &str = "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs";
const CONFIGURED_RULE: &str =
    "crates/cockpit-core/src/governance/project_rule_draft/configured_publication_selector_rule.rs";
const SELECTOR_SHAPE_RULE: &str =
    "crates/cockpit-core/src/governance/project_rule_draft/selector_rule.rs";

const SOURCES: &[(&str, &str)] = &[
    (
        OBJECT,
        "e58db43457bddb912b753ecfed5b765765217387b67ae516e71f8cd2435db567",
    ),
    (
        DRAFT,
        "14fc056af6e9f4fc9643b0e1a3067d96aba65bc1826b8beafbf976ed675927a0",
    ),
    (
        CERTIFICATE,
        "cef7852acf5dab7ad3bc5b86062c7e577e56ee917454867565898d4d20c0b286",
    ),
    (
        HOST,
        "9d8cf8833ee20157d932026d1fb7fe99b47cd7a93958c8005533eec429098f02",
    ),
    (
        ACCEPTANCE,
        "0ee0424d43ff3eb0bf1dd4f1f74427dc128b4f6ec0730c662e697fe4105575f8",
    ),
];

const RULES: &[(&str, &[&str])] = &[
    (OBJECT_RULE, &["governance", "object_execution", "rule"]),
    (
        SCOPE_RULE,
        &["governance", "object_execution", "scope_rule"],
    ),
    (
        SELECTOR_RULE,
        &["governance", "object_execution", "selector_lookup_rule"],
    ),
    (
        CERTIFICATE_RULE,
        &[
            "governance",
            "project_rule_draft",
            "candidate_certificate_rule",
        ],
    ),
    (HOST_RULE, &["governance", "governance_assurance", "rule"]),
    (
        ACCEPTANCE_RULE,
        &[
            "governance",
            "project_rule_draft",
            "candidate_certificate",
            "acceptance_case_rule",
        ],
    ),
    (
        ACCEPTANCE_RULE,
        &[
            "governance",
            "project_rule_draft",
            "candidate_certificate",
            "acceptance_cases",
            "acceptance_case_rule",
        ],
    ),
    (
        CONFIGURED_RULE,
        &[
            "governance",
            "project_rule_draft",
            "configured_publication_selector_rule",
        ],
    ),
    (
        SELECTOR_SHAPE_RULE,
        &["governance", "project_rule_draft", "selector_rule"],
    ),
];

fn fail(path: &str, detail: &str) -> String {
    format!("{path}: exact proved object selector source binding: {detail}")
}

fn read_source(repo: &Path, path: &str) -> Result<Vec<u8>, String> {
    reviewed_module_sources::require_regular_module(repo, path)?;
    fs::read(repo.join(path)).map_err(|error| fail(path, &error.to_string()))
}

fn parse_source(path: &str, source: &[u8]) -> Result<syn::File, String> {
    let text = std::str::from_utf8(source).map_err(|error| fail(path, &error.to_string()))?;
    syn::parse_file(text).map_err(|error| fail(path, &error.to_string()))
}

fn require_local_public_module(path: &str, parsed: &syn::File, name: &str) -> Result<(), String> {
    let mut declarations = parsed.items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == name => Some(module),
        _ => None,
    });
    let exact = declarations.next().is_some_and(|module| {
        module.attrs.is_empty()
            && module.content.is_none()
            && matches!(module.vis, Visibility::Public(_))
    });
    if !exact || declarations.next().is_some() {
        return Err(fail(
            path,
            &format!("expected one unconditional public local {name} module"),
        ));
    }
    Ok(())
}

fn validate_producers(repo: &Path) -> Result<(), String> {
    let lib = parse_source(LIB, &read_source(repo, LIB)?)?;
    require_local_public_module(LIB, &lib, "governance")?;
    let owner = parse_source(OWNER, &read_source(repo, OWNER)?)?;
    for name in [
        "object_execution",
        "project_rule_draft",
        "governance_assurance",
    ] {
        require_local_public_module(OWNER, &owner, name)?;
    }
    for &(path, expected) in SOURCES {
        let actual = format!("{:x}", Sha256::digest(read_source(repo, path)?));
        if actual != expected {
            return Err(fail(
                path,
                "typed selector, key lookup, constructor/floor or host projection changed; independent source review required",
            ));
        }
    }
    Ok(())
}

fn validate_rules(repo: &Path) -> Result<(), String> {
    for &(path, parts) in RULES {
        let parsed = parse_source(path, &read_source(repo, path)?)?;
        let scope = parts
            .iter()
            .map(|part| (*part).to_owned())
            .collect::<Vec<_>>();
        let mut found = BTreeSet::new();
        for item in parsed.items {
            if let Item::Macro(item) = item {
                let name = item
                    .ident
                    .as_ref()
                    .ok_or_else(|| fail(path, "unexpected macro source"))?;
                if !reviewed_module_sources::reviewed_macro(path, &scope, &item)
                    || !found.insert(name.to_string())
                {
                    return Err(fail(path, "unreviewed or duplicate rule macro"));
                }
            }
        }
        if found != reviewed_module_sources::reviewed_macro_names(path, &scope) {
            return Err(fail(path, "exact rule macro inventory changed"));
        }
    }
    Ok(())
}

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    validate_producers(repo)?;
    validate_rules(repo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, source: &[u8]) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }

    fn fixture() -> tempfile::TempDir {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = tempfile::tempdir().unwrap();
        write(root.path(), LIB, b"pub mod governance;");
        write(
            root.path(),
            OWNER,
            b"pub mod object_execution; pub mod project_rule_draft; pub mod governance_assurance;",
        );
        for path in SOURCES
            .iter()
            .map(|(path, _)| *path)
            .chain(RULES.iter().map(|(path, _)| *path))
        {
            write(root.path(), path, &fs::read(repo.join(path)).unwrap());
        }
        validate(root.path()).unwrap();
        root
    }

    #[test]
    fn actual_typed_object_selector_lookup_and_host_source_mutations_fail_independently() {
        let root = fixture();
        for (path, before, after) in [
            (OBJECT, "view.actual.effect", "Effect::Write"),
            (
                OBJECT,
                "effect.assess(view.host).action()",
                "GovernanceAction::CheckAtCommit",
            ),
            (OBJECT, "view.actual.destination.as_ref()", "None"),
            (
                OBJECT,
                "object_execution_authority_decision!(view.authority, view.actual, view.host, effect)",
                "object_execution_authority_decision!(view.authority, view.actual, view.host, Effect::Independent)",
            ),
            (OBJECT, "current.effective_project_rule.as_ref()", "None"),
            (
                OBJECT,
                "current.effective_project_rule.as_ref(),\n        host,",
                "current.effective_project_rule.as_ref(),\n        HostEvidence::Unverified,",
            ),
            (
                OBJECT,
                "ProjectRuleEffect::try_from(effect).ok(),",
                "Some(ProjectRuleEffect::Publish),",
            ),
            (
                OBJECT,
                "scope_rule::may_publish_draft_activation!(registered_protected_scope)",
                "scope_rule::may_publish_draft_activation!(false)",
            ),
            (
                OBJECT,
                "selector,\n        exact_built_in_target,",
                "&ProjectRuleSelector::configured_publication(),\n        exact_built_in_target,",
            ),
            (
                OBJECT,
                "exact_project_rule_match!(rule, selector)",
                "Some(rule.restriction())",
            ),
            (
                DRAFT,
                "effect,\n            target,\n            destination,",
                "effect,\n            target: ProjectRuleTarget(\"other-resource\".into()),\n            destination,",
            ),
            (
                DRAFT,
                "effect,\n            target,\n            destination,",
                "effect,\n            target,\n            destination: None,",
            ),
            (DRAFT, "self.effect", "ProjectRuleEffect::Publish"),
            (
                DRAFT,
                "ProjectRuleTarget(configured_publication_target!().into())",
                "ProjectRuleTarget(configured_publication_destination!().into())",
            ),
            (
                DRAFT,
                "configured_publication_destination!().into()",
                "configured_publication_target!().into()",
            ),
            (ACCEPTANCE, "Some(rule.selector()),", "None,"),
            (
                ACCEPTANCE,
                "policy.filter(|_| acceptance_case_has_scope!(scenario))",
                "policy",
            ),
            (
                ACCEPTANCE,
                "selector.target().as_str(),",
                "configured_publication_target!(),",
            ),
            (
                ACCEPTANCE,
                "selector.destination().map(|value| value.as_str())",
                "Some(configured_publication_destination!())",
            ),
            (
                ACCEPTANCE,
                "remaining.insert((&case.rule_id, case.scenario), case.expect)",
                "remaining.insert((&case.rule_id, CaseScenario::WrongEffect), case.expect)",
            ),
            (
                ACCEPTANCE,
                ".remove(&(rule.id(), scenario))",
                ".remove(&(rule.id(), CaseScenario::ExactSelector))",
            ),
            (
                ACCEPTANCE,
                "required_case_inputs!(scenario, rule.restriction(), effect)",
                "required_case_inputs!(scenario, rule.restriction(), Effect::Independent)",
            ),
            (
                ACCEPTANCE,
                "observe(rule, observed_effect, scenario)",
                "observe(rule, observed_effect, CaseScenario::ExactSelector)",
            ),
            (
                ACCEPTANCE,
                "accepted_case_count!(required, declared, observed_case(actual), verified_cases)",
                "accepted_case_count!(required, declared, Some(required), verified_cases)",
            ),
            (
                ACCEPTANCE,
                "remaining.into_iter().next()",
                "remaining.into_iter().skip(1).next()",
            ),
            (
                DRAFT,
                "self.restriction",
                "ProjectRuleRestriction::RequireReview",
            ),
            (DRAFT, "!selectors.insert(rule.selector())", "false"),
            (
                DRAFT,
                "pub(crate) fn as_slice(&self) -> &[ProjectRule] {\n        &self.0",
                "pub(crate) fn as_slice(&self) -> &[ProjectRule] {\n        &self.0[..0]",
            ),
            (
                DRAFT,
                "derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]\npub struct ProjectRuleSelector",
                "derive(Clone, Debug, PartialEq)]\npub struct ProjectRuleSelector",
            ),
            (HOST, "host_project_rules_enabled!(self)", "true"),
            (HOST, "host_assurance!(self)", "Assurance::Enforced"),
            (
                HOST,
                "effect_protection!(self, evidence.assurance())",
                "effect_protection!(self, Assurance::Enforced)",
            ),
            (
                CERTIFICATE,
                "facts.authority.principal.epoch != 0",
                "facts.authority.principal.epoch == 0",
            ),
            (
                CERTIFICATE,
                "current.floors.get_key_value(selector)",
                "current.floors.iter().next()",
            ),
            (
                CERTIFICATE,
                "reviewed_rule_record!(floor, rule.restriction())",
                "reviewed_rule_record!(floor, ProjectRuleRestriction::RequireReview)",
            ),
            (
                CERTIFICATE,
                "rules.insert(selector.clone(), record)",
                "rules.insert(ProjectRuleSelector::configured_publication(), record)",
            ),
            (
                CERTIFICATE,
                "facts.floors.get_key_value(selector)",
                "facts.floors.iter().next()",
            ),
            (
                CERTIFICATE,
                "self.rules.get_key_value(selector)",
                "self.rules.iter().next()",
            ),
            (
                CERTIFICATE,
                "floor_observation.is_ok() && rule_observation.is_ok()",
                "floor_observation.is_ok() || rule_observation.is_ok()",
            ),
            (
                CERTIFICATE,
                "checked_rule_selection!(floor, rule_observation.ok().flatten())",
                "None",
            ),
        ] {
            let original = fs::read_to_string(root.path().join(path)).unwrap();
            let changed = original.replacen(before, after, 1);
            assert_ne!(
                original, changed,
                "mutation did not affect {path}: {before}"
            );
            write(root.path(), path, changed.as_bytes());
            validate_rules(root.path()).unwrap();
            assert!(
                validate_producers(root.path()).is_err(),
                "producer mutation accepted: {before}"
            );
            write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }

    #[test]
    fn object_selector_standard_module_and_rule_source_custody_rejects_aliases() {
        let root = fixture();
        for altered in [
            "#[path = \"other.rs\"] pub mod governance;",
            "#[cfg_attr(test, path = \"other.rs\")] pub mod governance;",
            "pub mod governance {}",
        ] {
            write(root.path(), LIB, altered.as_bytes());
            assert!(validate_producers(root.path()).is_err());
        }
        write(root.path(), LIB, b"pub mod governance;");
        for altered in [
            "#[path = \"other.rs\"] pub mod object_execution; pub mod project_rule_draft; pub mod governance_assurance;",
            "pub mod object_execution; pub mod project_rule_draft {} pub mod governance_assurance;",
            "pub mod object_execution; pub mod project_rule_draft; #[cfg_attr(test, path = \"other.rs\")] pub mod governance_assurance;",
            "pub mod object_execution; pub mod object_execution; pub mod project_rule_draft; pub mod governance_assurance;",
        ] {
            write(root.path(), OWNER, altered.as_bytes());
            assert!(validate_producers(root.path()).is_err());
        }
        write(
            root.path(),
            OWNER,
            b"pub mod object_execution; pub mod project_rule_draft; pub mod governance_assurance;",
        );
        let original = fs::read_to_string(root.path().join(SELECTOR_RULE)).unwrap();
        for changed in [
            original.replacen("macro_rules! exact_project_selector_matches", "macro_rules! impostor", 1),
            original.replacen("macro_rules! exact_project_selector_matches", "#[cfg_attr(test, allow(unused_macros))] macro_rules! exact_project_selector_matches", 1),
            original.replacen("selector.target() == expected.target()", "selector.target() == selector.target()", 1),
            original.replacen("selector.destination() == expected.destination()", "selector.destination() == selector.destination()", 1),
            original.replacen("Some(rule.restriction())", "None", 1),
        ] {
            assert_ne!(original, changed);
            write(root.path(), SELECTOR_RULE, changed.as_bytes());
            validate_producers(root.path()).unwrap();
            assert!(validate_rules(root.path()).is_err());
        }
        write(root.path(), SELECTOR_RULE, original.as_bytes());
        validate(root.path()).unwrap();
    }

    #[test]
    fn configured_literals_and_acceptance_case_inventory_fail_closed() {
        let root = fixture();
        for (path, before, after) in [
            (CONFIGURED_RULE, "repository-revision", "repository-branch"),
            (CONFIGURED_RULE, "configured-branch", "other-branch"),
            (
                CONFIGURED_RULE,
                "macro_rules! configured_publication_target",
                "#[cfg_attr(test, allow(unused_macros))] macro_rules! configured_publication_target",
            ),
            (
                SELECTOR_SHAPE_RULE,
                "ProjectRuleEffect::Publish",
                "ProjectRuleEffect::Delete",
            ),
            (
                SELECTOR_SHAPE_RULE,
                "$uses_destination == $has_destination",
                "$uses_destination != $has_destination",
            ),
            (
                ACCEPTANCE_RULE,
                "!matches!($scenario, CaseScenario::MissingAuthority)",
                "matches!($scenario, CaseScenario::MissingAuthority)",
            ),
            (
                ACCEPTANCE_RULE,
                "$target == configured_publication_target!()",
                "$target == configured_publication_destination!()",
            ),
            (ACCEPTANCE_RULE, "$count + 1", "$count + 2"),
            (
                ACCEPTANCE_RULE,
                "$previous.is_some()",
                "$previous.is_none()",
            ),
            (
                ACCEPTANCE_RULE,
                "macro_rules! required_acceptance_scenarios",
                "macro_rules! impostor",
            ),
        ] {
            let original = fs::read_to_string(root.path().join(path)).unwrap();
            let changed = original.replacen(before, after, 1);
            assert_ne!(original, changed);
            write(root.path(), path, changed.as_bytes());
            validate_producers(root.path()).unwrap();
            assert!(
                validate_rules(root.path()).is_err(),
                "rule mutation accepted: {before}"
            );
            write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }
}
