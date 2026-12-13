use super::{array, read, text, unreference};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};
use syn::{Expr, File, Item, Lit, Meta, UseTree};

pub(in super::super) struct FormalRegistrations(BTreeSet<String>);

impl FormalRegistrations {
    pub(in super::super) fn read(repo: &Path, entry: &str) -> Result<Self> {
        let main = syn::parse_file(&read(repo, entry)?)
            .context("parse formal proof impact registrations")?;
        let modules = declared_modules(repo, Path::new(entry), &main);
        let imports = named_imports(&main, &modules);
        let mut paths = BTreeSet::new();
        if let Some(rows) = proof_const(&main, "PROOF_IMPACT", false).and_then(array) {
            for row in &rows.elems {
                let (owner, row) = match row {
                    Expr::Tuple(_) => (None, row),
                    _ => match resolve_entry_symbol(row, &main, &modules, &imports) {
                        Some(resolved) => resolved,
                        None => continue,
                    },
                };
                let Expr::Tuple(row) = row else { continue };
                if row.elems.len() != 3 {
                    continue;
                }
                let Some(proof) = row.elems.iter().nth(1) else {
                    continue;
                };
                let spec = if let Some(owner) = owner {
                    let Some((name, None)) = exact_path(proof) else {
                        continue;
                    };
                    proof_const(owner, &name, false)
                } else {
                    resolve_entry_symbol(proof, &main, &modules, &imports)
                        .map(|(_, expression)| expression)
                };
                if let Some(path) = spec.and_then(registered_path) {
                    paths.insert(path);
                }
            }
        }
        Ok(Self(paths))
    }

    pub(in super::super) fn contains(&self, proof: &str) -> bool {
        self.0.contains(proof)
    }
}

fn exact_path(expr: &Expr) -> Option<(String, Option<String>)> {
    let Expr::Path(path) = unreference(expr) else {
        return None;
    };
    if path.qself.is_some()
        || path.path.leading_colon.is_some()
        || path
            .path
            .segments
            .iter()
            .any(|segment| !segment.arguments.is_empty())
    {
        return None;
    }
    let mut segments = path.path.segments.iter();
    let first = segments.next()?.ident.to_string();
    let second = segments.next().map(|segment| segment.ident.to_string());
    segments.next().is_none().then_some((first, second))
}

fn resolve_entry_symbol<'a>(
    expr: &Expr,
    main: &'a File,
    modules: &'a BTreeMap<String, File>,
    imports: &Imports,
) -> Option<(Option<&'a File>, &'a Expr)> {
    let (first, second) = exact_path(expr)?;
    if let Some(symbol) = second {
        let owner = modules.get(&first)?;
        return Some((Some(owner), proof_const(owner, &symbol, true)?));
    }
    if let Some(expr) = proof_const(main, &first, false) {
        return Some((None, expr));
    }
    let (module, symbol) = imports.get(&first)?.as_ref()?;
    let owner = modules.get(module)?;
    Some((Some(owner), proof_const(owner, symbol, true)?))
}

fn proof_const<'a>(file: &'a File, name: &str, sibling: bool) -> Option<&'a Expr> {
    let mut matching = file.items.iter().filter_map(|item| match item {
        Item::Const(item) if item.ident == name => Some(item),
        _ => None,
    });
    let item = matching.next()?;
    let has_conditional = item
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"));
    let visible_from_parent = match &item.vis {
        syn::Visibility::Public(_) => true,
        syn::Visibility::Restricted(vis) => {
            vis.path.is_ident("super") || vis.path.is_ident("crate")
        }
        syn::Visibility::Inherited => false,
    };
    (!has_conditional && matching.next().is_none() && (!sibling || visible_from_parent))
        .then_some(item.expr.as_ref())
}

fn declared_modules(repo: &Path, entry: &Path, main: &File) -> BTreeMap<String, File> {
    let mut modules = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for item in &main.items {
        let Item::Mod(module) = item else { continue };
        let symbol = module.ident.to_string();
        if !seen.insert(symbol.clone()) {
            modules.remove(&symbol);
            continue;
        }
        if module.content.is_some() || module.attrs.len() != 1 {
            continue;
        }
        let Meta::NameValue(attr) = &module.attrs[0].meta else {
            continue;
        };
        if !attr.path.is_ident("path") {
            continue;
        }
        let Expr::Lit(value) = &attr.value else {
            continue;
        };
        let Lit::Str(name) = &value.lit else { continue };
        let name = name.value();
        let leaf = Path::new(&name);
        let mut components = leaf.components();
        if !matches!(components.next(), Some(Component::Normal(_)))
            || components.next().is_some()
            || leaf.extension().is_none_or(|extension| extension != "rs")
        {
            continue;
        }
        let relative = entry.with_file_name(leaf);
        if !repo
            .join(&relative)
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file())
        {
            continue;
        }
        let source = relative.to_str().and_then(|path| read(repo, path).ok());
        if let Some(file) = source.and_then(|source| syn::parse_file(&source).ok()) {
            modules.insert(symbol, file);
        }
    }
    modules
}

type Imports = BTreeMap<String, Option<(String, String)>>;

fn named_imports(main: &File, modules: &BTreeMap<String, File>) -> Imports {
    let mut imports = Imports::new();
    for item in &main.items {
        let Item::Use(import) = item else { continue };
        if import.leading_colon.is_some() || !import.attrs.is_empty() {
            continue;
        }
        let UseTree::Path(path) = &import.tree else {
            continue;
        };
        let module = path.ident.to_string();
        if !modules.contains_key(&module) {
            continue;
        }
        let trees = match path.tree.as_ref() {
            UseTree::Group(group) => group.items.iter().collect::<Vec<_>>(),
            tree => vec![tree],
        };
        for tree in trees {
            let (symbol, local) = match tree {
                UseTree::Name(name) => (name.ident.to_string(), name.ident.to_string()),
                UseTree::Rename(rename) => (rename.ident.to_string(), rename.rename.to_string()),
                _ => continue,
            };
            imports
                .entry(local)
                .and_modify(|slot| *slot = None)
                .or_insert_with(|| Some((module.clone(), symbol)));
        }
    }
    imports
}

fn registered_path(expr: &Expr) -> Option<String> {
    let Expr::Struct(proof) = expr else {
        return None;
    };
    if !proof.path.is_ident("ProofRegistration") || proof.rest.is_some() {
        return None;
    }
    let field = |name: &str| {
        proof.fields.iter().find_map(|field| match &field.member {
            syn::Member::Named(member) if member == name => text(&field.expr),
            _ => None,
        })
    };
    ["positive", "negative", "assertion"]
        .iter()
        .all(|name| field(name).is_some_and(|value| !value.is_empty()))
        .then(|| field("path"))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn proof_impact_resolves_only_declared_exact_proof_specs() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let entry = "inventory.rs";
        let proof_path = "tests/formal/selected.rs";
        let module = format!(
            r#"
            pub(super) const SELECTED: ProofRegistration = ProofRegistration {{
                path: "{proof_path}", positive: "runs", negative: "rejects", assertion: "assert(allowed)",
            }};
            pub(super) const UNUSED: ProofRegistration = ProofRegistration {{
                path: "tests/formal/unused.rs", positive: "runs", negative: "rejects", assertion: "assert(allowed)",
            }};
        "#
        );
        fs::write(root.join("proofs.rs"), &module).unwrap();
        fs::write(root.join("other.rs"), &module).unwrap();
        let source = |import: &str, bind: &str| {
            format!(
                r#"
                #[path = "proofs.rs"]
                mod proofs;
                #[path = "other.rs"]
                mod other;
                {import}
                const PROOF_IMPACT: &[(&str, &ProofRegistration, &[&str])] =
                    &[("exact", &{bind}, &[])];
            "#
            )
        };
        for (import, bind, expected) in [
            ("use proofs::{SELECTED};", "SELECTED", true),
            ("use proofs::SELECTED as ALIAS;", "ALIAS", true),
            ("", "proofs::SELECTED", true),
            ("", "SELECTED", false),
            (
                "use proofs::SELECTED; use other::SELECTED;",
                "SELECTED",
                false,
            ),
            ("use proofs::SELECTED;", "undeclared::SELECTED", false),
        ] {
            fs::write(root.join(entry), source(import, bind)).unwrap();
            let specs = FormalRegistrations::read(root, entry).unwrap();
            assert_eq!(specs.contains(proof_path), expected, "{import} {bind}");
            assert!(!specs.contains("tests/formal/unused.rs"));
        }
        fs::write(root.join(entry), source("", "proofs::SELECTED")).unwrap();
        fs::write(
            root.join("proofs.rs"),
            module.replace("negative: \"rejects\"", "negative: \"\""),
        )
        .unwrap();
        assert!(
            !FormalRegistrations::read(root, entry)
                .unwrap()
                .contains(proof_path)
        );
        for hidden in [
            module.replace("pub(super) const SELECTED", "const SELECTED"),
            module.replace(
                "pub(super) const SELECTED",
                "#[cfg(disabled)] pub(super) const SELECTED",
            ),
            module.replace("pub(super) const SELECTED", "pub(self) const SELECTED"),
        ] {
            fs::write(root.join("proofs.rs"), hidden).unwrap();
            assert!(
                !FormalRegistrations::read(root, entry)
                    .unwrap()
                    .contains(proof_path)
            );
        }
        fs::remove_file(root.join("proofs.rs")).unwrap();
        assert!(
            !FormalRegistrations::read(root, entry)
                .unwrap()
                .contains(proof_path)
        );
    }
    #[test]
    fn split_impact_entry_keeps_its_own_scope_and_rejects_duplicate_owners() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let entry = "inventory.rs";
        let registered = "tests/formal/selected.rs";
        let source = |bind: &str, additional: &str, import: &str| {
            format!(
                r#"
            #[path = "proofs.rs"]
            mod proofs;
            #[path = "orphan.rs"]
            mod orphan;
            {additional}
            {import}
            const PROOF_IMPACT: &[(&str, &ProofRegistration, &[&str])] =
                &[{bind}];
        "#
            )
        };
        let shape = r#"
            const PRIVATE: ProofRegistration = ProofRegistration {
                path: "tests/formal/selected.rs", positive: "pos", negative: "neg", assertion: "assert(allowed)",
            };
            pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) =
                ("selected", &PRIVATE, &[]);
        "#;
        fs::write(root.join("proofs.rs"), shape).unwrap();
        fs::write(
            root.join("orphan.rs"),
            shape.replace("tests/formal/selected.rs", "tests/formal/orphan.rs"),
        )
        .unwrap();
        for (bind, additional, import, expected) in [
            ("proofs::ENTRY", "", "", true),
            ("ENTRY", "", "use proofs::ENTRY;", true),
            ("(\"wrong\", &proofs::PRIVATE, &[])", "", "", false),
            ("ENTRY", "", "", false),
            ("missing::ENTRY", "", "", false),
            (
                "proofs::ENTRY",
                "#[path = \"orphan.rs\"] mod proofs;",
                "",
                false,
            ),
        ] {
            fs::write(root.join(entry), source(bind, additional, import)).unwrap();
            let specs = FormalRegistrations::read(root, entry).unwrap();
            assert_eq!(specs.contains(registered), expected, "{bind} {additional}");
            assert!(!specs.contains("tests/formal/orphan.rs"));
        }
    }
}
