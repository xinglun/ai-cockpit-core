use super::{array, read, text, unreference};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};
use syn::{Expr, File, Item, Lit, Meta, UseTree};

#[path = "formal_verus_inventory.rs"]
mod formal_verus_inventory;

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

pub(in super::super) fn require_decision(
    repo: &Path,
    need: &super::super::FormalDecisionCoverage,
) -> Result<()> {
    use anyhow::ensure;
    const DIR: &str = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal";
    let entry = format!("{DIR}/intake_proofs.rs");
    let parse = |entry: &str| -> Result<File> { Ok(syn::parse_file(&read(repo, entry)?)?) };
    let intake = parse(&entry)?;
    let modules = declared_modules(repo, Path::new(&entry), &intake);
    let imports = named_imports(&intake, &modules);
    let spec = |name| format!("missing exact formal preflight registration: {name}");
    let rows = proof_const(&intake, "PROOF_IMPACT", false)
        .and_then(array)
        .with_context(|| spec("PROOF_IMPACT"))?;
    let mut family_rows = rows.elems.iter().filter_map(|row| match row {
        Expr::Tuple(row)
            if row.elems.len() == 3
                && row.elems.first().and_then(text).as_deref() == Some(need.family) =>
        {
            Some(row)
        }
        _ => None,
    });
    let family = family_rows.next().with_context(|| spec(need.family))?;
    ensure!(
        family_rows.next().is_none(),
        "duplicate formal preflight family: {}",
        need.family
    );
    let positive_ref = &family.elems[1];
    let (_, positive) = resolve_entry_symbol(positive_ref, &intake, &modules, &imports)
        .with_context(|| spec(need.family))?;
    ensure!(
        registered_path(positive).as_deref() == Some(need.root),
        "{}",
        spec(need.root)
    );
    let (_, scope) = resolve_entry_symbol(&family.elems[2], &intake, &modules, &imports)
        .with_context(|| spec(need.source))?;
    let contains = |expr, needle| {
        array(expr).is_some_and(|array| {
            array
                .elems
                .iter()
                .filter(|elm| text(elm).as_deref() == Some(needle))
                .count()
                == 1
        })
    };
    ensure!(contains(scope, need.source), "{}", spec(need.source));
    let custody_module = modules
        .get("intake_bound_files")
        .with_context(|| spec("intake_bound_files"))?;
    let custody =
        proof_const(custody_module, "BOUND_FILES", true).with_context(|| spec("BOUND_FILES"))?;
    let custody_root_count = array(custody)
        .into_iter()
        .flat_map(|rows| &rows.elems)
        .filter(|expr| {
            if text(expr).as_deref() == Some(need.root) {
                return true;
            }
            let Expr::Field(path) = expr else {
                return false;
            };
            matches!(&path.member, syn::Member::Named(name) if name == "path")
                && custody_module.items.iter().any(|item| {
                    matches!(item, Item::Use(import)
                if import.attrs.is_empty() && import.leading_colon.is_none()
                    && matches!(&import.tree, UseTree::Path(path)
                        if path.ident == "super" && matches!(&*path.tree, UseTree::Glob(_))))
                })
                && resolve_entry_symbol(&path.base, &intake, &modules, &imports)
                    .and_then(|(_, proof)| registered_path(proof))
                    .as_deref()
                    == Some(need.root)
        })
        .count();
    ensure!(
        contains(custody, need.source) && custody_root_count == 1,
        "missing commit-bound formal preflight source or root: {} / {}",
        need.source,
        need.root
    );
    for path in [need.root, need.source] {
        ensure!(
            repo.join(path)
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.is_file()),
            "missing regular formal preflight input: {path}"
        );
    }
    let negative_rows = modules
        .get("intake_negative_registry")
        .and_then(|file| proof_const(file, "ADDITIONAL_NEGATIVES", true))
        .and_then(array)
        .with_context(|| spec(need.negative))?;
    let mut matches = negative_rows.elems.iter().filter_map(|row| match row {
        Expr::Tuple(row)
            if row.elems.len() == 3
                && (text(&row.elems[0]).as_deref() == Some(need.cfg)
                    || text(&row.elems[1]).as_deref() == Some(need.negative)) =>
        {
            Some(row)
        }
        _ => None,
    });
    let row = matches.next().with_context(|| spec(need.negative))?;
    let (module, symbol) = need.negative_spec;
    ensure!(
        matches.next().is_none()
            && text(&row.elems[0]).as_deref() == Some(need.cfg)
            && text(&row.elems[1]).as_deref() == Some(need.negative)
            && exact_path(&row.elems[2]) == Some((module.to_owned(), Some(symbol.to_owned()))),
        "{}",
        spec(need.negative)
    );
    let (_, negative) = resolve_entry_symbol(&row.elems[2], &intake, &modules, &imports)
        .with_context(|| spec(need.negative))?;
    let Expr::Struct(negative) = negative else {
        anyhow::bail!("{}", spec(need.negative))
    };
    let field = |name: &str| {
        negative
            .fields
            .iter()
            .find_map(|field| match &field.member {
                syn::Member::Named(member) if member == name => Some(&field.expr),
                _ => None,
            })
    };
    let same_root = match field("path") {
        Some(Expr::Field(path))
            if matches!(&path.member, syn::Member::Named(name) if name == "path")
                && exact_path(positive_ref)
                    .and_then(|(base, qualified)| {
                        qualified.or_else(|| {
                            imports
                                .get(&base)?
                                .as_ref()
                                .filter(|(owner, _)| owner == module)
                                .map(|(_, name)| name.clone())
                        })
                    })
                    .is_some_and(|name| exact_path(&path.base) == Some((name, None))) =>
        {
            true
        }
        Some(path) => text(path).as_deref() == Some(need.root),
        None => false,
    };
    ensure!(
        negative.path.is_ident("ProofRegistration")
            && negative.rest.is_none()
            && same_root
            && field("assertion").and_then(text).as_deref() == Some(need.assertion)
            && field("positive").and_then(text).as_deref() == Some(need.positive_fn)
            && field("negative").and_then(text).as_deref() == Some(need.negative_fn),
        "{}",
        spec(need.negative)
    );
    formal_verus_inventory::require(
        repo,
        need.root,
        field("positive")
            .and_then(text)
            .as_deref()
            .context("formal positive function missing from registration")?,
        field("negative")
            .and_then(text)
            .as_deref()
            .context("formal negative function missing from registration")?,
        need.cfg,
    )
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
            vis.path.is_ident("super")
                || vis.path.is_ident("crate")
                || (vis.path.segments.len() == 2
                    && vis
                        .path
                        .segments
                        .iter()
                        .all(|part| part.ident == "super" && part.arguments.is_empty()))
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
