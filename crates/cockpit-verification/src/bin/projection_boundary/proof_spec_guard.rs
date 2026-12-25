#[path = "proof_spec_guard/acceptance_guard.rs"]
pub(super) mod acceptance_guard;
#[path = "../../formal_proof_inventory.rs"]
mod formal_proof_inventory;
use formal_proof_inventory::ProofKind;

#[path = "proof_spec_guard/review_binding.rs"]
pub(super) mod review_binding;
#[path = "proof_spec_guard/review_ledger.rs"]
pub(super) mod review_ledger;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProofInventory {
    roots: usize,
    objects: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RootBinding {
    digest: String,
    objects: BTreeMap<String, ProofKind>,
    shared_rules: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProofBaseline {
    roots: BTreeMap<String, RootBinding>,
}

fn directory(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(format!("not a regular directory: {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn entries(path: &Path) -> Result<Vec<fs::DirEntry>, String> {
    fs::read_dir(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

#[path = "../../formal_dependency_paths.rs"]
mod formal_dependency_paths;

type ReviewedRootInputs = (
    BTreeMap<String, formal_proof_inventory::ProofInputShape>,
    BTreeMap<String, String>,
);

fn review_root(root: &Path, proof_path: &str, source: &str) -> Result<ReviewedRootInputs, String> {
    fn visit(
        root: &Path,
        path: &str,
        source: &str,
        scope: &str,
        visited: &mut std::collections::BTreeSet<String>,
        shapes: &mut BTreeMap<String, formal_proof_inventory::ProofInputShape>,
        rules: &mut BTreeMap<String, String>,
    ) -> Result<(), String> {
        if !visited.insert(path.to_owned()) {
            return Err(format!("cyclic formal shared module: {path}"));
        }
        for (name, mut shape) in formal_proof_inventory::review_input_shapes(source, scope)? {
            if name.contains("::") {
                shape.review_source = Some(path.to_owned());
            }
            if shapes.insert(name.clone(), shape).is_some() {
                return Err(format!("duplicate qualified review object: {name}"));
            }
        }
        for (module, relative) in formal_dependency_paths::direct_modules(path, source)? {
            let included = root.join(&relative);
            let meta =
                fs::symlink_metadata(&included).map_err(|error| format!("{relative}: {error}"))?;
            if !meta.is_file()
                || included.canonicalize().map_err(|error| error.to_string())? != included
            {
                return Err(format!("non-regular or aliased shared rule: {relative}"));
            }
            let bytes = fs::read(&included).map_err(|error| format!("{relative}: {error}"))?;
            let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
            if rules
                .insert(relative.clone(), digest.clone())
                .is_some_and(|old| old != digest)
            {
                return Err(format!("inconsistent shared module: {relative}"));
            }
            let text =
                std::str::from_utf8(&bytes).map_err(|error| format!("{relative}: {error}"))?;
            let scope = if scope.is_empty() {
                module
            } else {
                format!("{scope}::{module}")
            };
            visit(root, &relative, text, &scope, visited, shapes, rules)?;
        }
        visited.remove(path);
        Ok(())
    }
    let mut shapes = BTreeMap::new();
    let mut rules = BTreeMap::new();
    visit(
        root,
        proof_path,
        source,
        "",
        &mut std::collections::BTreeSet::new(),
        &mut shapes,
        &mut rules,
    )?;
    Ok((shapes, rules))
}

pub(super) fn snapshot(root: &Path) -> Result<ProofBaseline, String> {
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let crates = root.join("crates");
    if !directory(&crates)? {
        return Err("missing crates directory".into());
    }
    let mut roots = BTreeMap::new();
    for krate in entries(&crates)? {
        let krate = krate.path();
        if !directory(&krate)? {
            return Err(format!("missing crate directory: {}", krate.display()));
        }
        let tests = krate.join("tests");
        if !directory(&tests)? {
            continue;
        }
        let formal = tests.join("formal");
        if !directory(&formal)? {
            continue;
        }
        for entry in entries(&formal)? {
            let path = entry.path();
            if !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
            {
                return Err(format!("non-regular Verus root: {}", path.display()));
            }
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .map_err(|error| error.to_string())?
                .components()
                .map(|component| component.as_os_str().to_str().ok_or("non-UTF8 proof path"))
                .collect::<Result<Vec<_>, _>>()?
                .join("/");
            let bytes = fs::read(&path).map_err(|error| format!("{relative}: {error}"))?;
            let text =
                std::str::from_utf8(&bytes).map_err(|error| format!("{relative}: {error}"))?;
            let (shapes, shared_rules) = review_root(&root, &relative, text)
                .map_err(|error| format!("{relative}: {error}"))?;
            let objects = shapes
                .into_iter()
                .map(|(name, shape)| (name, shape.kind))
                .collect();
            let negative_phases = formal_proof_inventory::negative_cases(text)?;
            let mut phases = std::collections::BTreeSet::new();
            if negative_phases
                .iter()
                .any(|(phase, _)| !phases.insert(phase))
            {
                return Err(format!("duplicate negative phase in {relative}"));
            }
            roots.insert(
                relative,
                RootBinding {
                    digest: format!("sha256:{:x}", Sha256::digest(bytes)),
                    objects,
                    shared_rules,
                },
            );
        }
    }
    Ok(ProofBaseline { roots })
}

pub(super) fn inventory(root: &Path) -> Result<ProofInventory, String> {
    let baseline = snapshot(root)?;
    if baseline.roots.is_empty() {
        return Err("no Verus proof roots".into());
    }
    Ok(ProofInventory {
        roots: baseline.roots.len(),
        objects: baseline.roots.values().map(|root| root.objects.len()).sum(),
    })
}

pub(super) fn decode_trusted_baseline(
    bytes: &[u8],
    expected_digest: &str,
) -> Result<ProofBaseline, String> {
    let actual = format!("sha256:{:x}", Sha256::digest(bytes));
    if actual != expected_digest {
        return Err("trusted proof baseline digest mismatch".into());
    }
    cockpit_protocol::strict_json::reject_duplicate_json_keys(bytes)?;
    let baseline: ProofBaseline =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if baseline.roots.is_empty() || baseline.roots.values().any(|root| root.objects.is_empty()) {
        return Err("empty trusted proof baseline or obligation set".into());
    }
    Ok(baseline)
}

pub(super) fn compare_baseline(
    trusted: &ProofBaseline,
    candidate: &ProofBaseline,
) -> Result<(), String> {
    if trusted.roots.is_empty() {
        return Err("no trusted Verus proof baseline".into());
    }
    let mut findings = Vec::new();
    for (path, old) in &trusted.roots {
        match candidate.roots.get(path) {
            None => findings.push(format!("missing protected proof root {path}")),
            Some(new) if old != new => {
                findings.push(format!("changed protected proof root {path}"));
                for (rule, digest) in &old.shared_rules {
                    if new.shared_rules.get(rule) != Some(digest) {
                        findings.push(format!("{path}: changed or missing shared rule {rule}"));
                    }
                }
                for rule in new.shared_rules.keys() {
                    if !old.shared_rules.contains_key(rule) {
                        findings.push(format!("{path}: unapproved shared rule {rule}"));
                    }
                }
                for (name, kind) in &old.objects {
                    if new.objects.get(name) != Some(kind) {
                        findings.push(format!(
                            "{path}::{name}: missing or changed obligation kind"
                        ));
                    }
                }
                for name in new.objects.keys() {
                    if !old.objects.contains_key(name) {
                        findings.push(format!("{path}::{name}: unapproved new obligation"));
                    }
                }
            }
            _ => {}
        }
    }
    for path in candidate.roots.keys() {
        if !trusted.roots.contains_key(path) {
            findings.push(format!("unapproved proof root {path}"));
        }
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(findings.join("\n"))
    }
}

#[cfg(test)]
pub(super) fn compare(trusted: &Path, candidate: &Path) -> Result<(), String> {
    compare_baseline(&snapshot(trusted)?, &snapshot(candidate)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const RELATIVE: &str = "crates/fixture/tests/formal/exact_id.rs";
    const BASE: &str = r#"verus! {
        fn exact_id(id: u64) -> (allowed: bool)
            ensures allowed == (id == 42)
        { id == 42 }
        #[cfg(cockpit_verus_negative)]
        fn wrong_id_cannot_pass() { assert(exact_id(43)); }
        spec fn within_scope(id: u64) -> bool { id == 42 }
    }"#;

    fn fixture(source: &str) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(RELATIVE);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
        root
    }

    #[test]
    fn exact_solver_object_names_include_generic_and_spec_helpers() {
        let input = BASE.replace("fn exact_id(id: u64)", "fn exact_id<T>(id: u64)");
        let symbols = formal_proof_inventory::exact_positive_symbols(RELATIVE, &input).unwrap();
        assert_eq!(symbols, ["exact_id::exact_id", "exact_id::within_scope"]);
    }

    #[test]
    fn generic_proof_declaration_is_inventory_bound() {
        let root = fixture(&BASE.replace("fn exact_id(id: u64)", "fn exact_id<T>(id: u64)"));
        assert_eq!(
            inventory(root.path()).unwrap(),
            ProofInventory {
                roots: 1,
                objects: 3
            }
        );
    }

    #[test]
    fn baseline_inventory_counts_positive_negative_and_spec_objects() {
        let root = fixture(BASE);
        assert_eq!(
            inventory(root.path()).unwrap(),
            ProofInventory {
                roots: 1,
                objects: 3
            }
        );
    }

    #[test]
    fn transitive_included_verus_methods_are_review_objects_not_silent_source_hashes() {
        let source = format!("#[path = \"../../src/helper.rs\"]\nmod helper;\n{BASE}");
        let root = fixture(&source);
        let helper = root.path().join("crates/fixture/src/helper.rs");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        fs::write(
            &helper,
            r#"#[path = "nested.rs"] mod nested; verus! {
            struct Model<'a> { value: &'a u64 }
            impl<'a> Model<'a> {
                pub fn value(&self) -> (out: u64) ensures out == *self.value, { *self.value }
            }
            pub proof fn bound_model() {}
        }"#,
        )
        .unwrap();
        let nested = helper.with_file_name("nested.rs");
        fs::write(
            &nested,
            "verus! { pub spec fn exact_value(value: u64) -> bool { value == 42 } }",
        )
        .unwrap();
        let baseline = snapshot(root.path()).unwrap();
        let objects = &baseline.roots[RELATIVE].objects;
        assert_eq!(
            objects.get("helper::Model::value"),
            Some(&ProofKind::Positive)
        );
        assert_eq!(
            objects.get("helper::bound_model"),
            Some(&ProofKind::Positive)
        );
        assert_eq!(
            objects.get("helper::nested::exact_value"),
            Some(&ProofKind::Spec)
        );
        assert_eq!(objects.len(), 6);
        assert!(
            baseline.roots[RELATIVE]
                .shared_rules
                .contains_key("crates/fixture/src/nested.rs")
        );
        fs::write(
            &helper,
            r#"#[path = "nested.rs"] mod nested; verus! {
            struct Model<'a> { value: &'a u64 }
            impl<'a> Model<'a> {
                pub fn value(&self) -> (out: u64) ensures out >= 0, { *self.value }
            }
            pub proof fn bound_model() {}
        }"#,
        )
        .unwrap();
        let changed = snapshot(root.path()).unwrap();
        assert!(compare_baseline(&baseline, &changed).is_err());
    }

    #[test]
    fn exact_non_solver_native_test_module_does_not_hide_formal_objects() {
        let source = format!("#[path = \"../../src/helper.rs\"]\nmod helper;\n{BASE}");
        let root = fixture(&source);
        let path = root.path().join("crates/fixture/src/helper.rs");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "#[cfg(test)] mod tests { #[test] fn native_only() {} }",
        )
        .unwrap();
        assert_eq!(
            snapshot(root.path()).unwrap().roots[RELATIVE].objects.len(),
            3
        );
        let root = fixture(&BASE.replace("cockpit_verus_negative", "test"));
        assert!(snapshot(root.path()).is_err());
    }

    #[test]
    fn conditional_included_verus_objects_fail_closed() {
        let source = format!("#[path = \"../../src/helper.rs\"]\nmod helper;\n{BASE}");
        let root = fixture(&source);
        let path = root.path().join("crates/fixture/src/helper.rs");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for unsupported in [
            "verus! { #[cfg(hidden)] proof fn hidden() {} }",
            "macro_rules! hidden { () => { verus! { proof fn hidden() {} } } }",
            "verus! { mod hidden; }",
            "verus! { #[cfg_attr(hidden, allow(dead_code))] impl Model { fn hidden(&self) {} } }",
            "verus! { impl Trait for Model { fn hidden(&self) {} } }",
        ] {
            fs::write(&path, unsupported).unwrap();
            assert!(snapshot(root.path()).is_err(), "{unsupported}");
        }
    }

    #[test]
    fn unchanged_candidate_is_admitted_to_baseline_comparison() {
        let trusted = fixture(BASE);
        let candidate = fixture(BASE);
        assert_eq!(compare(trusted.path(), candidate.path()), Ok(()));
    }

    #[test]
    fn candidate_cannot_weaken_exact_business_spec_or_change_negative_case() {
        let trusted = fixture(BASE);
        for change in [
            BASE.replace("id == 42", "id >= 0"),
            BASE.replace(
                "ensures allowed == (id == 42)",
                "requires id == 42 ensures allowed",
            ),
            BASE.replace("assert(exact_id(43))", "assert(false)"),
            BASE.replace("fn wrong_id_cannot_pass()", "fn some_other_case()"),
            BASE.replace("{ id == 42 }", "{ assume(id == 42); true }"),
        ] {
            let candidate = fixture(&change);
            let error = compare(trusted.path(), candidate.path()).unwrap_err();
            assert!(error.contains(RELATIVE), "{error}");
        }
    }

    #[test]
    fn candidate_replacing_baseline_cannot_manufacture_approval() {
        let trusted = fixture(BASE);
        let initial = serde_json::to_vec(&snapshot(trusted.path()).unwrap()).unwrap();
        let expected = format!("sha256:{:x}", Sha256::digest(&initial));
        assert!(decode_trusted_baseline(&initial, &expected).is_ok());
        let weakened = fixture(&BASE.replace("id == 42", "id >= 0"));
        let forged = serde_json::to_vec(&snapshot(weakened.path()).unwrap()).unwrap();
        assert!(
            decode_trusted_baseline(&forged, &expected)
                .unwrap_err()
                .contains("digest")
        );
        let duplicate = b"{\"roots\":{},\"roots\":{}}";
        let duplicate_digest = format!("sha256:{:x}", Sha256::digest(duplicate));
        assert!(decode_trusted_baseline(duplicate, &duplicate_digest).is_err());
    }

    #[test]
    fn changing_a_shared_rule_cannot_preserve_the_protected_baseline() {
        let source = format!("#[path = \"../../src/rule.rs\"]\nmod rule;\n{BASE}");
        let trusted = fixture(&source);
        let candidate = fixture(&source);
        let relative = "crates/fixture/src/rule.rs";
        for (root, rule) in [
            (
                &trusted,
                "macro_rules! permit { ($id:expr) => { $id == 42 }; }",
            ),
            (
                &candidate,
                "macro_rules! permit { ($id:expr) => { $id >= 0 }; }",
            ),
        ] {
            let path = root.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, rule).unwrap();
        }
        assert!(
            compare(trusted.path(), candidate.path())
                .unwrap_err()
                .contains(relative)
        );
    }

    #[test]
    fn removed_or_added_proof_root_is_not_silently_accepted() {
        let trusted = fixture(BASE);
        let candidate = fixture(BASE);
        fs::remove_file(candidate.path().join(RELATIVE)).unwrap();
        assert!(
            compare(trusted.path(), candidate.path())
                .unwrap_err()
                .contains(RELATIVE)
        );
        fs::write(candidate.path().join(RELATIVE), BASE).unwrap();
        let new = "crates/fixture/tests/formal/another.rs";
        fs::write(candidate.path().join(new), BASE).unwrap();
        assert!(
            compare(trusted.path(), candidate.path())
                .unwrap_err()
                .contains(new)
        );
    }
}
