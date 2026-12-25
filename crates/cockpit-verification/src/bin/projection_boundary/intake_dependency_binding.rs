use super::reviewed_module_sources;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{Item, ItemMod, Visibility};

const CORE_LIB: &str = "crates/cockpit-core/src/lib.rs";
const CORE_OWNER: &str = "crates/cockpit-core/src/governance.rs";
const REPOSITORY_LIB: &str = "crates/cockpit-repository/src/lib.rs";
const PROJECT: &str = "crates/cockpit-repository/src/project_governance.rs";
const INTAKE: &str = "crates/cockpit-repository/src/repository_facade/work_item_intake.rs";
const COLLABORATION: &str = "crates/cockpit-repository/src/collaboration.rs";
const DEPENDENCY: &str = "crates/cockpit-repository/src/collaboration/dependency_cycle.rs";
const INTAKE_RULE: &str = "crates/cockpit-core/src/governance/work_item_intake_rule.rs";
const DEPENDENCY_RULE: &str =
    "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs";
const DEPENDENCY_WITNESS_RULE: &str =
    "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs";

const SOURCES: &[(&str, &str)] = &[
    (
        PROJECT,
        "b78beef88b45ede6eef8a19e372fc286e03d6fdd71fa1cf1bb0ef10fc183f514",
    ),
    (
        INTAKE,
        "ae48ee9cc24ecc80be9fb5dfe5e6dc8e92d4eec6b936f1983879685a06ff5f60",
    ),
    (
        COLLABORATION,
        "661d5fd2d18d003936bb25e5d948850aa238f3d9e3f68383beb7d8f8c73f5477",
    ),
    (
        DEPENDENCY,
        "0e8572942add17c70884496dbee608e10996aa9ebc0b62961bf2ec54d80bc779",
    ),
];

const RULES: &[(&str, &[&str])] = &[
    (INTAKE_RULE, &["governance", "work_item_intake_rule"]),
    (DEPENDENCY_RULE, &["collaboration", "dependency_cycle_rule"]),
    (
        DEPENDENCY_RULE,
        &["collaboration", "dependency_cycle", "rule"],
    ),
    (
        DEPENDENCY_WITNESS_RULE,
        &["collaboration", "dependency_cycle", "witness_walk_rule"],
    ),
];

fn fail(path: &str, detail: &str) -> String {
    format!("{path}: exact proved intake/dependency source binding: {detail}")
}

fn read_source(repo: &Path, path: &str) -> Result<Vec<u8>, String> {
    reviewed_module_sources::require_regular_module(repo, path)?;
    fs::read(repo.join(path)).map_err(|error| fail(path, &error.to_string()))
}

fn parse_source(path: &str, source: &[u8]) -> Result<syn::File, String> {
    let text = std::str::from_utf8(source).map_err(|error| fail(path, &error.to_string()))?;
    syn::parse_file(text).map_err(|error| fail(path, &error.to_string()))
}

fn exact_module<'a>(
    path: &str,
    parsed: &'a syn::File,
    name: &str,
    public: bool,
) -> Result<&'a ItemMod, String> {
    let mut declarations = parsed.items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == name => Some(module),
        _ => None,
    });
    let first = declarations
        .next()
        .ok_or_else(|| fail(path, &format!("missing {name} module")))?;
    let visible = if public {
        matches!(first.vis, Visibility::Public(_))
    } else {
        matches!(first.vis, Visibility::Inherited)
    };
    if first.content.is_some() || !visible || declarations.next().is_some() {
        return Err(fail(
            path,
            &format!("expected one exact local {name} module"),
        ));
    }
    Ok(first)
}

fn validate_producers(repo: &Path) -> Result<(), String> {
    let core_lib = parse_source(CORE_LIB, &read_source(repo, CORE_LIB)?)?;
    let core_owner = parse_source(CORE_OWNER, &read_source(repo, CORE_OWNER)?)?;
    let repository_lib = parse_source(REPOSITORY_LIB, &read_source(repo, REPOSITORY_LIB)?)?;
    for (path, parsed, name, public) in [
        (CORE_LIB, &core_lib, "governance", true),
        (CORE_OWNER, &core_owner, "work_item_intake_rule", true),
        (REPOSITORY_LIB, &repository_lib, "project_governance", false),
        (REPOSITORY_LIB, &repository_lib, "collaboration", false),
    ] {
        if !exact_module(path, parsed, name, public)?.attrs.is_empty() {
            return Err(fail(path, "unexpected standard module attribute"));
        }
    }
    let intake = exact_module(REPOSITORY_LIB, &repository_lib, "work_item_intake", false)?;
    if !matches!(intake.attrs.as_slice(), [attribute]
        if attribute.path().is_ident("path") &&
            matches!(&attribute.meta, syn::Meta::NameValue(name)
                if matches!(&name.value, syn::Expr::Lit(value)
                    if matches!(&value.lit, syn::Lit::Str(path)
                        if path.value() == "repository_facade/work_item_intake.rs"))))
    {
        return Err(fail(
            REPOSITORY_LIB,
            "work item intake module must keep exact local path",
        ));
    }
    for &(path, expected) in SOURCES {
        let actual = format!("{:x}", Sha256::digest(read_source(repo, path)?));
        if actual != expected {
            return Err(fail(
                path,
                "intake identity/readback or dependency consumer/graph binding changed; independent source review required",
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
        write(root.path(), CORE_LIB, b"pub mod governance;");
        write(root.path(), CORE_OWNER, b"pub mod work_item_intake_rule;");
        write(root.path(), REPOSITORY_LIB,
            b"mod project_governance; mod collaboration; #[path = \"repository_facade/work_item_intake.rs\"] mod work_item_intake;");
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
    fn intake_and_dependency_actual_native_identity_consumers_are_independently_bound() {
        let root = fixture();
        for (path, before, after) in [
            (
                PROJECT,
                "fs::canonicalize(&snapshot.root)",
                "fs::canonicalize(&root)",
            ),
            (
                PROJECT,
                "root_binding, root, snapshot_root",
                "root_binding, root, root",
            ),
            (
                PROJECT,
                "canonical_matching_snapshot_root(root, snapshot)?;",
                "let _ = root;",
            ),
            (
                PROJECT,
                "expected_snapshot_digest.to_string().as_str()",
                "snapshot",
            ),
            (
                PROJECT,
                "Some(repository),\n        Some(snapshot),\n        expected_repository_id,",
                "Some(repository),\n        Some(snapshot),\n        repository,",
            ),
            (
                PROJECT,
                "document.operation_mappings.get_key_value(operation)",
                "document.operation_mappings.iter().next()",
            ),
            (
                PROJECT,
                "mapping_key, operation, key.as_str()",
                "mapping_key, key.as_str(), key.as_str()",
            ),
            (
                PROJECT,
                "&document.non_capabilities",
                "&document.capabilities",
            ),
            (
                PROJECT,
                "pin.require_current()?;\n    let Some(document)",
                "let Some(document)",
            ),
            (INTAKE, "operation.as_str()", "\"other-operation\""),
            (INTAKE, "1 => Ok(())", "0 | 1 => Ok(())"),
            (
                DEPENDENCY,
                "members.len(),\n            anchor,\n            &graph[anchor],",
                "ids.len(),\n            anchor,\n            &graph[anchor],",
            ),
            (DEPENDENCY, "&graph[anchor],", "&graph[0],"),
            (
                DEPENDENCY,
                "outgoing.binary_search(&node).is_ok()",
                "outgoing.binary_search(&0).is_ok()",
            ),
            (DEPENDENCY, "targets.sort_unstable()", "targets.reverse()"),
            (
                DEPENDENCY,
                "dependency_index_discovery!(\n                &cycle_anchor,\n                consumer,\n                provider,",
                "dependency_index_discovery!(\n                &cycle_anchor,\n                provider,\n                consumer,",
            ),
            (
                COLLABORATION,
                "let selected = action.outcomes.iter().cloned().collect::<BTreeSet<_>>();",
                "let selected = BTreeSet::new();",
            ),
            (
                COLLABORATION,
                "key.provider_work_item_id == provider",
                "key.provider_work_item_id.starts_with(provider)",
            ),
            (
                COLLABORATION,
                ".strip_prefix(UPSTREAM_CYCLE_BLOCKER)?",
                ".strip_prefix(CYCLE_MEMBER_BLOCKER)?",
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
                "consumer mutation accepted: {before}"
            );
            write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }

    #[test]
    fn exported_intake_and_dependency_child_keep_exact_source_and_token_custody() {
        let root = fixture();
        for altered in [
            "mod project_governance; mod collaboration; #[path = \"other.rs\"] mod work_item_intake;",
            "mod project_governance; mod collaboration; #[cfg_attr(test, path = \"other.rs\")] #[path = \"repository_facade/work_item_intake.rs\"] mod work_item_intake;",
            "#[path = \"other.rs\"] mod project_governance; mod collaboration; #[path = \"repository_facade/work_item_intake.rs\"] mod work_item_intake;",
        ] {
            write(root.path(), REPOSITORY_LIB, altered.as_bytes());
            assert!(validate_producers(root.path()).is_err());
        }
        write(root.path(), REPOSITORY_LIB,
            b"mod project_governance; mod collaboration; #[path = \"repository_facade/work_item_intake.rs\"] mod work_item_intake;");
        for (path, before, after) in [
            (
                INTAKE_RULE,
                "#[macro_export]",
                "#[macro_export(local_inner_macros)]",
            ),
            (
                INTAKE_RULE,
                "$root == $snapshot_root",
                "$root != $snapshot_root",
            ),
            (
                INTAKE_RULE,
                "repository == $expected_repository && snapshot == $expected_snapshot",
                "repository == $expected_repository || snapshot == $expected_snapshot",
            ),
            (INTAKE_RULE, "$operation == $key", "$operation != $key"),
            (DEPENDENCY_RULE, "$members > 1", "$members >= 1"),
            (DEPENDENCY_RULE, "None => false", "None => true"),
        ] {
            let original = fs::read_to_string(root.path().join(path)).unwrap();
            let changed = original.replacen(before, after, 1);
            assert_ne!(original, changed);
            write(root.path(), path, changed.as_bytes());
            validate_producers(root.path()).unwrap();
            assert!(validate_rules(root.path()).is_err());
            write(root.path(), path, original.as_bytes());
            validate(root.path()).unwrap();
        }
    }
}
