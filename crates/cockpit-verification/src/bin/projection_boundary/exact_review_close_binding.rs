use super::reviewed_module_sources;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{Item, Visibility};

const AGENT: &str = "crates/cockpit-agent/src/superseded_review.rs";
const PROTOCOL: &str = "crates/cockpit-protocol/src/superseded_review.rs";
const AGENT_LIB: &str = "crates/cockpit-agent/src/lib.rs";
const PROTOCOL_LIB: &str = "crates/cockpit-protocol/src/lib.rs";
const AGENT_RULE: &str = "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs";
const PROTOCOL_RULE: &str = "crates/cockpit-protocol/src/superseded_review_identity_rule.rs";

const PRODUCERS: &[(&str, &str, &str)] = &[
    (
        AGENT_LIB,
        AGENT,
        "edc6fda08856cf976a8b55042720d3f860ce0352331d9d1a5788e2b8249c2d56",
    ),
    (
        PROTOCOL_LIB,
        PROTOCOL,
        "50d1920af67aea4527183933691a88059abe2279caa2b57758d68b10cda34f00",
    ),
];

const RULES: &[(&str, &[&str])] = &[
    (AGENT_RULE, &["superseded_review", "exact_close_rule"]),
    (
        PROTOCOL_RULE,
        &["superseded_review", "superseded_review_identity_rule"],
    ),
];

fn fail(path: &str, detail: &str) -> String {
    format!("{path}: exact proved review close source binding: {detail}")
}

fn read_source(repo: &Path, path: &str) -> Result<Vec<u8>, String> {
    reviewed_module_sources::require_regular_module(repo, path)?;
    fs::read(repo.join(path)).map_err(|error| fail(path, &error.to_string()))
}

fn validate_attachment(path: &str, source: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(source).map_err(|error| fail(path, &error.to_string()))?;
    let parsed = syn::parse_file(text).map_err(|error| fail(path, &error.to_string()))?;
    let mut declarations = parsed.items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == "superseded_review" => Some(module),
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
            "expected one unconditional public local superseded_review module",
        ));
    }
    Ok(())
}

fn validate_producers(repo: &Path) -> Result<(), String> {
    for &(owner, producer, expected) in PRODUCERS {
        validate_attachment(owner, &read_source(repo, owner)?)?;
        let source = read_source(repo, producer)?;
        let current = format!("{:x}", Sha256::digest(source));
        if current != expected {
            return Err(fail(
                producer,
                "review identity extraction, observations or equality callback changed; independent source review required",
            ));
        }
    }
    Ok(())
}

fn validate_rule(repo: &Path, path: &str, parts: &[&str]) -> Result<(), String> {
    let source = read_source(repo, path)?;
    let text = std::str::from_utf8(&source).map_err(|error| fail(path, &error.to_string()))?;
    let parsed = syn::parse_file(text).map_err(|error| fail(path, &error.to_string()))?;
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
    Ok(())
}

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    validate_producers(repo)?;
    for &(path, scope) in RULES {
        validate_rule(repo, path, scope)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_write(root: &Path, path: &str, source: &[u8]) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }

    fn fixture() -> tempfile::TempDir {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = tempfile::tempdir().unwrap();
        for &(owner, producer, _) in PRODUCERS {
            fixture_write(root.path(), owner, b"pub mod superseded_review;");
            fixture_write(
                root.path(),
                producer,
                &fs::read(repo.join(producer)).unwrap(),
            );
        }
        for &(path, _) in RULES {
            fixture_write(root.path(), path, &fs::read(repo.join(path)).unwrap());
        }
        validate(root.path()).unwrap();
        root
    }

    #[test]
    fn all_identity_fields_callbacks_and_observations_are_independently_pinned() {
        let root = fixture();
        for (path, before, after) in [
            (
                AGENT,
                "provider: review.provider()",
                "provider: ReviewProvider::Github",
            ),
            (
                AGENT,
                "origin: review.origin().as_bytes()",
                "origin: review.project().as_bytes()",
            ),
            (
                AGENT,
                "project: review.project().as_bytes()",
                "project: review.origin().as_bytes()",
            ),
            (AGENT, "number: review.number()", "number: 0"),
            (
                AGENT,
                "url: review.url().as_bytes()",
                "url: review.project().as_bytes()",
            ),
            (AGENT, "left == right", "left.len() == right.len()"),
            (
                AGENT,
                "exact_identity_bytes_equal(left.as_bytes(), right.as_bytes())",
                "left.eq_ignore_ascii_case(right)",
            ),
            (
                AGENT,
                "host.observe(target).filter(|observation|",
                "host.observe(old).filter(|observation|",
            ),
            (AGENT, "review_identity(target),", "review_identity(old),"),
            (
                AGENT,
                "let Some(before) = exact(old)",
                "let Some(before) = host.observe(old)",
            ),
            (
                AGENT,
                "exact(successor).map(|result| result.state)",
                "host.observe(successor).map(|result| result.state)",
            ),
            (
                AGENT,
                "let Some(rechecked) = exact(old)",
                "let Some(rechecked) = host.observe(old)",
            ),
            (
                AGENT,
                "let closed = exact(old).is_some_and",
                "let closed = host.observe(old).is_some_and",
            ),
            (
                AGENT,
                "let Some(initial) = host.observe(old).filter(|observation| {\n        review_target_matches!(\n            review_identity(&observation.target),\n            review_identity(old),",
                "let Some(initial) = host.observe(old).filter(|observation| {\n        review_target_matches!(\n            review_identity(&observation.target),\n            review_identity(&observation.target),",
            ),
            (
                AGENT,
                "review_identity(&value.target),",
                "review_identity(old),",
            ),
            (
                AGENT,
                "review_identity(&observation.target),",
                "review_identity(old),",
            ),
            (
                PROTOCOL,
                "other.project.as_bytes(),",
                "self.project.as_bytes(),",
            ),
            (PROTOCOL, "left == right", "left.len() == right.len()"),
            (PROTOCOL, "left.len() == right.len()", "true"),
            (PROTOCOL, "&self.url", "&self.project"),
        ] {
            let original = fs::read_to_string(root.path().join(path)).unwrap();
            let changed = original.replacen(before, after, 1);
            assert_ne!(
                original, changed,
                "mutation did not affect {path}: {before}"
            );
            fixture_write(root.path(), path, changed.as_bytes());
            for &(rule, scope) in RULES {
                validate_rule(root.path(), rule, scope).unwrap();
            }
            assert!(
                validate_producers(root.path()).is_err(),
                "producer mutation accepted: {before}"
            );
            fixture_write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }

    #[test]
    fn parent_and_protocol_child_have_exact_paths_names_and_attributes() {
        let root = fixture();
        for owner in [AGENT_LIB, PROTOCOL_LIB] {
            for replacement in [
                "#[path = \"other.rs\"] pub mod superseded_review;",
                "#[cfg_attr(test, path = \"other.rs\")] pub mod superseded_review;",
                "pub mod superseded_review {}",
                "pub mod renamed_review;",
                "pub mod superseded_review; pub mod superseded_review;",
            ] {
                fixture_write(root.path(), owner, replacement.as_bytes());
                assert!(validate_producers(root.path()).is_err(), "{replacement}");
            }
            fixture_write(root.path(), owner, b"pub mod superseded_review;");
        }
        for (source, accepted) in [
            (
                "#[path = \"superseded_review_identity_rule.rs\"] mod superseded_review_identity_rule;",
                true,
            ),
            (
                "#[path = \"other.rs\"] mod superseded_review_identity_rule;",
                false,
            ),
            (
                "#[path = \"superseded_review_identity_rule.rs\"] mod impostor;",
                false,
            ),
            (
                "#[cfg_attr(test, path = \"other.rs\")] #[path = \"superseded_review_identity_rule.rs\"] mod superseded_review_identity_rule;",
                false,
            ),
        ] {
            let item: syn::ItemMod = syn::parse_str(source).unwrap();
            assert_eq!(
                reviewed_module_sources::explicit_child(PROTOCOL, &item)
                    == Some((PROTOCOL_RULE, "superseded_review_identity_rule")),
                accepted,
                "{source}"
            );
        }
    }

    #[test]
    fn protocol_macro_names_attributes_and_scope_do_not_allow_substitution() {
        let root = fixture();
        let original = fs::read_to_string(root.path().join(PROTOCOL_RULE)).unwrap();
        for changed in [
            original.replacen("macro_rules! hosted_review_ascii_fold", "macro_rules! different_fold", 1),
            original.replacen("macro_rules! hosted_review_ascii_fold", "#[cfg_attr(test, allow(unused_macros))] macro_rules! hosted_review_ascii_fold", 1),
            original.replacen("b'Z'", "b'Y'", 1),
            original.replacen("32u8", "31u8", 1),
            original.replacen("$ascii_equal(left_project, right_project)", "$exact_equal(left_project, right_project)", 1),
            original.replacen("$exact_equal(left_origin, right_origin) && $exact_equal(left_project, right_project)", "$exact_equal(left_origin, right_origin) && $ascii_equal(left_project, right_project)", 1),
        ] {
            assert_ne!(original, changed);
            fixture_write(root.path(), PROTOCOL_RULE, changed.as_bytes());
            validate_producers(root.path()).unwrap();
            assert!(validate_rule(root.path(), PROTOCOL_RULE, RULES[1].1).is_err());
        }
        fixture_write(root.path(), PROTOCOL_RULE, original.as_bytes());
        assert!(validate_rule(root.path(), PROTOCOL_RULE, &["superseded_review"]).is_err());
        validate(root.path()).unwrap();
    }
}
