use super::reviewed_module_sources;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{Item, Visibility};

const LIB: &str = "crates/cockpit-release/src/lib.rs";
const OWNER: &str = "crates/cockpit-release/src/version_consistency.rs";
pub(super) const POLICY: &str =
    "crates/cockpit-release/src/version_consistency/candidate_policy.rs";
const RULE: &str = "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs";
const POLICY_DIGEST: &str = "6bdad1938e3532ed085b8416aca372d8fe1b0768d182727a5e90ceac7f35e280";

fn fail(path: &str, detail: &str) -> String {
    format!("{path}: exact proved candidate version source binding: {detail}")
}

fn read_source(repo: &Path, path: &str) -> Result<Vec<u8>, String> {
    reviewed_module_sources::require_regular_module(repo, path)?;
    fs::read(repo.join(path)).map_err(|error| fail(path, &error.to_string()))
}

fn parse_source(path: &str, source: &[u8]) -> Result<syn::File, String> {
    let text = std::str::from_utf8(source).map_err(|error| fail(path, &error.to_string()))?;
    syn::parse_file(text).map_err(|error| fail(path, &error.to_string()))
}

fn require_local_module(
    path: &str,
    parsed: &syn::File,
    name: &str,
    public: bool,
) -> Result<(), String> {
    let mut declarations = parsed.items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == name => Some(module),
        _ => None,
    });
    let exact = declarations.next().is_some_and(|module| {
        module.attrs.is_empty()
            && module.content.is_none()
            && if public {
                matches!(module.vis, Visibility::Public(_))
            } else {
                matches!(module.vis, Visibility::Inherited)
            }
    });
    if !exact || declarations.next().is_some() {
        return Err(fail(
            path,
            &format!("expected one unconditional standard local {name} module"),
        ));
    }
    Ok(())
}

fn validate_policy(repo: &Path) -> Result<(), String> {
    let lib = parse_source(LIB, &read_source(repo, LIB)?)?;
    require_local_module(LIB, &lib, "version_consistency", true)?;
    let owner = parse_source(OWNER, &read_source(repo, OWNER)?)?;
    require_local_module(OWNER, &owner, "candidate_policy", false)?;
    require_local_module(OWNER, &owner, "candidate_version_rule", false)?;
    let policy = read_source(repo, POLICY)?;
    if format!("{:x}", Sha256::digest(policy)) != POLICY_DIGEST {
        return Err(fail(
            POLICY,
            "candidate manifest and lock input/callback binding changed; independent source review required",
        ));
    }
    Ok(())
}

fn validate_rule(repo: &Path) -> Result<(), String> {
    let parsed = parse_source(RULE, &read_source(repo, RULE)?)?;
    let scope = [
        "version_consistency".to_owned(),
        "candidate_version_rule".to_owned(),
    ];
    let mut found = BTreeSet::new();
    for item in parsed.items {
        if let Item::Macro(item) = item {
            let name = item
                .ident
                .as_ref()
                .ok_or_else(|| fail(RULE, "unexpected macro source"))?;
            if !reviewed_module_sources::reviewed_macro(RULE, &scope, &item)
                || !found.insert(name.to_string())
            {
                return Err(fail(RULE, "unreviewed or duplicate rule macro"));
            }
        }
    }
    if found != reviewed_module_sources::reviewed_macro_names(RULE, &scope) {
        return Err(fail(RULE, "exact rule macro inventory changed"));
    }
    Ok(())
}

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    validate_policy(repo)?;
    validate_rule(repo)
}

#[cfg(test)]
mod tests {
    use super::super::{RELEASE_WORKTREE_OWNERSHIP, check_source_at};
    use super::*;

    fn write(root: &Path, path: &str, source: &[u8]) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }

    fn fixture() -> tempfile::TempDir {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = tempfile::tempdir().unwrap();
        write(root.path(), LIB, b"pub mod version_consistency;");
        write(
            root.path(),
            OWNER,
            b"mod candidate_policy; mod candidate_version_rule;",
        );
        for path in [POLICY, RULE] {
            write(root.path(), path, &fs::read(repo.join(path)).unwrap());
        }
        validate(root.path()).unwrap();
        root
    }

    #[test]
    fn candidate_version_rule_imports_only_the_two_sibling_macros_at_the_actual_policy() {
        let scope = ["version_consistency", "candidate_policy"];
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let actual = fs::read_to_string(repo.join(POLICY)).unwrap();
        assert!(check_source_at(&actual, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(POLICY)).is_ok());
        let exact = "use super::candidate_version_rule::{candidate_lock_package_stale, candidate_manifest_version};";
        assert!(check_source_at(exact, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(POLICY)).is_ok());
        let aggregate = "use super::candidate_version_rule::{candidate_lock_fields, candidate_lock_nonempty_field, candidate_lock_scan};";
        assert!(
            check_source_at(aggregate, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(POLICY)).is_ok()
        );
        assert!(
            check_source_at(aggregate, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(RULE)).is_err()
        );
        assert!(
            check_source_at(
                aggregate,
                RELEASE_WORKTREE_OWNERSHIP,
                &["version_consistency", "observation"],
                Some(POLICY)
            )
            .is_err()
        );
        for source in [
            "use super::candidate_version_rule::other;",
            "use super::candidate_version_rule::candidate_lock_scan as alias;",
            "use super::candidate_version_rule::candidate_lock_fields as alias;",
            "use super::candidate_version_rule::candidate_lock_nonempty_field as alias;",
            "mod nested { use super::candidate_version_rule::candidate_lock_scan; }",
            "fn decide() { super::candidate_version_rule::candidate_lock_scan!(); }",
            "use super::candidate_version_rule::*;",
            "use super::candidate_version_rule;",
            "use super::candidate_version_rule as alias;",
            "use super::candidate_version_rule::candidate_manifest_version as alias;",
            "use crate::version_consistency::candidate_version_rule::candidate_manifest_version;",
            "fn decide() { super::candidate_version_rule::candidate_manifest_version!(); }",
            "mod nested { use super::candidate_version_rule::candidate_manifest_version; }",
        ] {
            assert!(
                check_source_at(source, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(POLICY)).is_err(),
                "{source}"
            );
        }
        assert!(
            check_source_at(
                exact,
                RELEASE_WORKTREE_OWNERSHIP,
                &["version_consistency", "observation"],
                Some(POLICY)
            )
            .is_err()
        );
        assert!(check_source_at(exact, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(RULE)).is_err());
        assert!(check_source_at(exact, RELEASE_WORKTREE_OWNERSHIP, &scope, None).is_err());
    }

    #[test]
    fn candidate_version_policy_raw_input_extraction_and_callbacks_fail_closed() {
        let root = fixture();
        let original = fs::read_to_string(root.path().join(POLICY)).unwrap();
        for (before, after) in [
            (
                "read(CandidateVersionFile::WorkspaceManifest)",
                "read(CandidateVersionFile::WorkspaceLock)",
            ),
            (
                "read(CandidateVersionFile::WorkspaceLock)",
                "read(CandidateVersionFile::WorkspaceManifest)",
            ),
            (".get(\"workspace\")", ".get(\"package\")"),
            ("workspace.get(\"package\")", "workspace.get(\"version\")"),
            ("package.get(\"version\")", "package.get(\"name\")"),
            ("wanted,\n        \"\",", "tag,\n        \"\","),
            ("wanted,\n        \"\",", "wanted,\n        \"0\","),
            (
                "|left: &str, right: &str| left == right",
                "|left: &str, right: &str| left != right",
            ),
            ("field(\"name\")", "field(\"version\")"),
            ("field(\"version\")", "field(\"name\")"),
            ("name.as_bytes(),", "version.as_bytes(),"),
            (
                "version,\n            wanted,",
                "wanted,\n            wanted,",
            ),
            ("name.len() >= minimum", "name.len() > minimum"),
            ("name[index]", "name[0]"),
            ("if !exact_version {", "if exact_version {"),
            ("stale.insert(name);", "stale.insert(\"unrelated\");"),
            (
                "collect_stale_lock_packages(packages, wanted)?",
                "collect_stale_lock_packages(&[], wanted)?",
            ),
            (
                "|value: &str| value.is_empty()",
                "|value: &str| !value.is_empty()",
            ),
            (
                "package.get(key).and_then(toml::Value::as_str)",
                "package.get(\"name\").and_then(toml::Value::as_str)",
            ),
        ] {
            let changed = original.replacen(before, after, 1);
            assert_ne!(original, changed, "mutation did not affect {before}");
            write(root.path(), POLICY, changed.as_bytes());
            validate_rule(root.path()).unwrap();
            assert!(
                validate_policy(root.path()).is_err(),
                "caller mutation accepted: {before}"
            );
            write(root.path(), POLICY, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }

    #[test]
    fn candidate_standard_module_shape_and_exact_rule_inventory_reject_substitution() {
        let root = fixture();
        for altered in [
            "#[path = \"alternate.rs\"] pub mod version_consistency;",
            "#[cfg_attr(test, path = \"alternate.rs\")] pub mod version_consistency;",
            "pub mod version_consistency {}",
        ] {
            write(root.path(), LIB, altered.as_bytes());
            assert!(validate_policy(root.path()).is_err());
        }
        write(root.path(), LIB, b"pub mod version_consistency;");
        for altered in [
            "mod candidate_policy; #[path = \"candidate_version_rule.rs\"] mod candidate_version_rule;",
            "mod candidate_policy; mod candidate_version_rule {}",
            "mod candidate_policy; mod impostor;",
            "mod candidate_policy; mod candidate_version_rule; mod candidate_version_rule;",
            "#[cfg_attr(test, path = \"alternate.rs\")] mod candidate_policy; mod candidate_version_rule;",
        ] {
            write(root.path(), OWNER, altered.as_bytes());
            assert!(validate_policy(root.path()).is_err());
        }
        write(
            root.path(),
            OWNER,
            b"mod candidate_policy; mod candidate_version_rule;",
        );
        let original = fs::read_to_string(root.path().join(RULE)).unwrap();
        for changed in [
            original.replacen("!($equal)(version, $empty)", "($equal)(version, $empty)", 1),
            original.replacen("b'-'", "b'_'", 1),
            original.replacen(
                "if $select(name, version, $wanted) {",
                "if $select(name, version, $wanted) && $index == 0 {",
                1,
            ),
            original.replacen(
                "$insert(&mut $stale, name);",
                "$insert(&mut $stale, version);",
                1,
            ),
            original.replacen(
                "Some(value) if !($empty)(value)",
                "Some(value) if ($empty)(value)",
                1,
            ),
            original.replacen("let name = match $name", "let name = match $version", 1),
            original.replacen(
                "let version = match $version",
                "let version = match $name",
                1,
            ),
            original.replacen(
                "!($equal)($version, $wanted)",
                "($equal)($version, $wanted)",
                1,
            ),
            original.replacen(
                "macro_rules! candidate_manifest_version",
                "#[cfg_attr(test, allow(unused_macros))] macro_rules! candidate_manifest_version",
                1,
            ),
        ] {
            assert_ne!(changed, original);
            write(root.path(), RULE, changed.as_bytes());
            validate_policy(root.path()).unwrap();
            assert!(validate_rule(root.path()).is_err());
        }
        write(root.path(), RULE, original.as_bytes());
        validate(root.path()).unwrap();
    }
}
