use super::reviewed_module_sources;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{Item, Visibility};

const LIB: &str = "crates/cockpit-repository/src/lib.rs";
const GOVERNANCE: &str = "crates/cockpit-repository/src/governance.rs";
const RUNTIME: &str = "crates/cockpit-repository/src/governance/runtime.rs";
const MANAGED: &str = "crates/cockpit-repository/src/governance/runtime/managed_project_effect.rs";
const SESSION: &str = "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session.rs";
const EVIDENCE: &str = "crates/cockpit-repository/src/governance/runtime/evidence_observation.rs";
const COORDINATION: &str = "crates/cockpit-repository/src/coordination_store.rs";
const EVIDENCE_RULE: &str =
    "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs";
const SELECTION: &str = "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs";
const DRIFT: &str = "crates/cockpit-repository/src/environment_drift_record_rule.rs";
const REGISTRATION: &str = "crates/cockpit-repository/src/coordination_registration_route_rule.rs";
const IMPACT: &str = "crates/cockpit-repository/src/coordination_impact_binding_rule.rs";

const PRODUCERS: &[(&str, &str)] = &[
    (
        SESSION,
        "461b5f0d11d4880434b64a1fa10a312301c180387b4d03e8853f3b00509ccd2a",
    ),
    (
        EVIDENCE,
        "b71ae562d3dfeb071a8e8944118829af0eabca030f2997e7374885da35361119",
    ),
    (
        COORDINATION,
        "015375415d0e9e00c74a659939c2a7ef9a6952280abc546904cfc48277ecda02",
    ),
];

const STANDARD: &[(&str, &str, bool)] = &[
    (LIB, "governance", true),
    (LIB, "coordination_store", false),
    (GOVERNANCE, "runtime", false),
    (RUNTIME, "evidence_observation", true),
    (RUNTIME, "managed_project_effect", true),
    (MANAGED, "configured_policy_session", false),
    (SESSION, "selection_rule", false),
];

const RULES: &[(&str, &str)] = &[
    (
        EVIDENCE_RULE,
        "governance::runtime::evidence_observation_rule",
    ),
    (
        EVIDENCE_RULE,
        "governance::runtime::evidence_observation::rule",
    ),
    (
        SELECTION,
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
    ),
    (DRIFT, "coordination_store::environment_drift_record_rule"),
    (
        REGISTRATION,
        "coordination_store::coordination_registration_route_rule",
    ),
    (
        IMPACT,
        "coordination_store::coordination_impact_binding_rule",
    ),
];

fn fail(path: &str, detail: &str) -> String {
    format!("{path}: exact runtime observation binding: {detail}")
}

fn read(repo: &Path, path: &str) -> Result<Vec<u8>, String> {
    reviewed_module_sources::require_regular_module(repo, path)?;
    fs::read(repo.join(path)).map_err(|error| fail(path, &error.to_string()))
}

fn parse(repo: &Path, path: &str) -> Result<syn::File, String> {
    let bytes = read(repo, path)?;
    let source = std::str::from_utf8(&bytes).map_err(|error| fail(path, &error.to_string()))?;
    syn::parse_file(source).map_err(|error| fail(path, &error.to_string()))
}

fn validate_producers(repo: &Path) -> Result<(), String> {
    for &(path, name, public) in STANDARD {
        let parsed = parse(repo, path)?;
        let mut modules = parsed.items.iter().filter_map(|item| match item {
            Item::Mod(module) if module.ident == name => Some(module),
            _ => None,
        });
        let module = modules.next().ok_or_else(|| fail(path, "missing module"))?;
        let visible = if public {
            matches!(module.vis, Visibility::Public(_))
        } else {
            matches!(module.vis, Visibility::Inherited)
        };
        if module.content.is_some()
            || !module.attrs.is_empty()
            || !visible
            || modules.next().is_some()
        {
            return Err(fail(path, "expected unique canonical module declaration"));
        }
    }
    for &(path, digest) in PRODUCERS {
        if format!("{:x}", Sha256::digest(read(repo, path)?)) != digest {
            return Err(fail(
                path,
                "exact evidence grammar/identity/digest or generation/replay producer changed; independent source review required",
            ));
        }
    }
    Ok(())
}

fn validate_rules(repo: &Path) -> Result<(), String> {
    for &(path, scope) in RULES {
        let scope = scope.split("::").map(str::to_owned).collect::<Vec<_>>();
        let mut names = BTreeSet::new();
        for item in parse(repo, path)?.items {
            if let Item::Macro(item) = item {
                let name = item
                    .ident
                    .as_ref()
                    .ok_or_else(|| fail(path, "unexpected macro"))?;
                if !reviewed_module_sources::reviewed_macro(path, &scope, &item)
                    || !names.insert(name.to_string())
                {
                    return Err(fail(path, "unreviewed or duplicate rule macro"));
                }
            }
        }
        if names != reviewed_module_sources::reviewed_macro_names(path, &scope) {
            return Err(fail(path, "exact reviewed macro inventory changed"));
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

    fn write(repo: &Path, path: &str, bytes: &[u8]) {
        let file = repo.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    fn fixture() -> tempfile::TempDir {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = tempfile::tempdir().unwrap();
        for path in STANDARD
            .iter()
            .map(|(path, _, _)| *path)
            .chain(PRODUCERS.iter().map(|(path, _)| *path))
            .chain(RULES.iter().map(|(path, _)| *path))
        {
            write(root.path(), path, &fs::read(repo.join(path)).unwrap());
        }
        validate(root.path()).unwrap();
        root
    }

    #[test]
    fn actual_runtime_observation_producers_reject_independent_identity_mutations() {
        let root = fixture();
        for (path, before, after) in [
            (
                EVIDENCE,
                "path.starts_with(prefix)",
                "path.contains(prefix)",
            ),
            (EVIDENCE, "relative.split('/')", "relative.split('\\\\')"),
            (
                EVIDENCE,
                "!scalar_whitespace(first)",
                "scalar_whitespace(first)",
            ),
            (
                EVIDENCE,
                "!scalar_whitespace(last)",
                "scalar_whitespace(last)",
            ),
            (EVIDENCE, "part.chars().any(scalar_control)", "false"),
            (
                SESSION,
                "current.endpoint => synced.endpoint",
                "current.endpoint => current.endpoint",
            ),
            (
                SESSION,
                "synced.rule_digest(), current.rule_digest()",
                "current.rule_digest(), current.rule_digest()",
            ),
            (
                SESSION,
                "self.enrollment_lost.store(true, Ordering::Release)",
                "self.enrollment_lost.store(false, Ordering::Release)",
            ),
            (SESSION, "endpoint => held.endpoint", "endpoint => endpoint"),
            (
                SESSION,
                "local.as_ref() => held.rule_digest()",
                "local.as_ref() => local.as_ref()",
            ),
            (SESSION, "Some(rules_digest)", "None"),
            (
                COORDINATION,
                "stored == requested",
                "stored.starts_with(requested)",
            ),
            (
                COORDINATION,
                "registration.work_item_id.as_str() => work_item_id",
                "work_item_id => work_item_id",
            ),
            (
                COORDINATION,
                "registration_update_route!(&existing => &registration)",
                "registration_update_route!(&registration => &registration)",
            ),
            (
                COORDINATION,
                "binding => registration",
                "binding => other_registration",
            ),
            (
                COORDINATION,
                "previous_digest => observed.environment_digest",
                "previous_digest => previous_digest",
            ),
            (
                COORDINATION,
                "registration.generation != request.expected_generation",
                "registration.generation == request.expected_generation",
            ),
            (
                COORDINATION,
                "may_record_bound_impact!(&event, &registration => &observed_digests)",
                "may_record_bound_impact!(&event, &event => &observed_digests)",
            ),
            (
                COORDINATION,
                "may_record_bound_impact!(&event, &registration => &observed_digests)",
                "may_record_bound_impact!(&event, &registration => &event.evidence_digests)",
            ),
            (
                COORDINATION,
                "self.observed_event_evidence_digests(&event, &registration)?",
                "event.evidence_digests.clone()",
            ),
            (
                COORDINATION,
                "digests.insert(reference.clone(), Digest::sha256_bytes(&bytes));",
                "digests.insert(event.event_id.clone(), Digest::sha256_bytes(&bytes));",
            ),
            (
                COORDINATION,
                "digests.insert(reference.clone(), Digest::sha256_bytes(&bytes));",
                "digests.insert(reference.clone(), Digest::sha256_bytes(&[]));",
            ),
            (COORDINATION, "if !admitted {", "if false {"),
        ] {
            let original = fs::read_to_string(root.path().join(path)).unwrap();
            let changed = original.replacen(before, after, 1);
            assert_ne!(original, changed, "mutation must change {path}: {before}");
            write(root.path(), path, changed.as_bytes());
            validate_rules(root.path()).unwrap();
            assert!(
                validate_producers(root.path()).is_err(),
                "producer mutation passed: {before}"
            );
            write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }

    #[test]
    fn runtime_observation_rule_tokens_and_module_paths_fail_closed() {
        let root = fixture();
        for (path, before, after) in [
            (EVIDENCE_RULE, "9..=13", "9..=12"),
            (EVIDENCE_RULE, "127..=159", "127..=158"),
            (EVIDENCE_RULE, "&& ($canonical)", "|| ($canonical)"),
            (
                SELECTION,
                "Some($held) if ($identity_equal)",
                "Some($held) if !($identity_equal)",
            ),
            (
                SELECTION,
                "Some($observed) if ($digest_equal)",
                "Some($observed) if !($digest_equal)",
            ),
            (
                SELECTION,
                "RefreshAdmission::EnrollmentLost",
                "RefreshAdmission::Adopt",
            ),
            (
                DRIFT,
                "$binding.provider_generation == $registration.generation",
                "$binding.provider_generation >= $registration.generation",
            ),
            (
                DRIFT,
                "(!same_digest, same_digest && $previous.is_some())",
                "(same_digest, same_digest && $previous.is_some())",
            ),
            (DRIFT, "$left == $right", "$left != $right"),
            (REGISTRATION, "($equal)($stored, $requested)", "true"),
            (IMPACT, "PartialEq::eq", "PartialEq::ne"),
            (
                IMPACT,
                "($equal)(&$source.work_item_id, &registration.work_item_id)",
                "($equal)(&$source.work_item_id, &$source.work_item_id)",
            ),
            (
                IMPACT,
                "($equal)(&$source.repository_id, &registration.repository_id)",
                "($equal)(&$source.repository_id, &$source.repository_id)",
            ),
            (
                IMPACT,
                "$source.generation == registration.generation",
                "$source.generation <= registration.generation",
            ),
            (IMPACT, "($empty || $matches)", "($empty || true)"),
            (
                IMPACT,
                "&source.evidence_digests == digests",
                "&source.evidence_digests == &source.evidence_digests",
            ),
        ] {
            let original = fs::read_to_string(root.path().join(path)).unwrap();
            let changed = original.replacen(before, after, 1);
            assert_ne!(original, changed, "mutation must change {path}: {before}");
            write(root.path(), path, changed.as_bytes());
            validate_producers(root.path()).unwrap();
            assert!(
                validate_rules(root.path()).is_err(),
                "macro mutation passed: {before}"
            );
            write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
        let original = fs::read_to_string(root.path().join(RUNTIME)).unwrap();
        let altered = original.replace(
            "pub mod evidence_observation;",
            "#[cfg_attr(test, path = \"alternate.rs\")] pub mod evidence_observation;",
        );
        assert_ne!(original, altered);
        write(root.path(), RUNTIME, altered.as_bytes());
        assert!(validate_producers(root.path()).is_err());
    }
}
