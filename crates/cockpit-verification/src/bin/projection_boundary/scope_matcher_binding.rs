use super::reviewed_module_sources;
use std::{collections::BTreeSet, fs, path::Path};
use syn::{
    Expr, ExprMethodCall, FnArg, GenericArgument, Item, ItemMod, Pat, PathArguments, ReturnType,
    Stmt, Type, UseTree, Visibility,
};

const LIB: &str = "crates/cockpit-core/src/lib.rs";
const RULE: &str = "crates/cockpit-core/src/scope_path_classification.rs";
const RULE_MODULE: &str = "scope_path_classification";
const MATCHER: &str = "filename_component_glob_matches";
const MATCHER_MACROS: &[&str] = &[
    "filename_glob_execute",
    "filename_glob_native",
    "filename_glob_step",
    "filename_glob_trailing_star",
];

fn fail(detail: &str) -> String {
    format!("{LIB}: exact proved filename matcher binding: {detail}")
}

fn unique_module<'a>(items: &'a [Item], name: &str) -> Result<&'a ItemMod, String> {
    let mut found = items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == name => Some(module),
        _ => None,
    });
    let module = found.next().ok_or_else(|| fail("missing module"))?;
    if !module.attrs.is_empty() || found.next().is_some() {
        return Err(fail("module must be unique and unconditional"));
    }
    Ok(module)
}

fn plain_ident(pattern: &Pat, name: &str) -> bool {
    matches!(pattern, Pat::Ident(ident) if ident.attrs.is_empty() && ident.ident == name
        && ident.by_ref.is_none() && ident.mutability.is_none() && ident.subpat.is_none())
}

fn plain_type(kind: &Type, name: &str) -> bool {
    matches!(kind, Type::Path(path) if path.qself.is_none() && path.path.is_ident(name))
}

fn plain_path(expression: &Expr, name: &str) -> bool {
    matches!(expression, Expr::Path(path) if path.attrs.is_empty() && path.qself.is_none() && path.path.is_ident(name))
}

fn method<'a>(expression: &'a Expr, name: &str) -> Option<&'a ExprMethodCall> {
    match expression {
        Expr::MethodCall(call)
            if call.attrs.is_empty() && call.method == name && call.args.is_empty() =>
        {
            Some(call)
        }
        _ => None,
    }
}

fn chars_vector(expression: &Expr, name: &str) -> bool {
    let Some(collect) = method(expression, "collect") else {
        return false;
    };
    let Some(chars) = method(&collect.receiver, "chars") else {
        return false;
    };
    let Some(generic) = &collect.turbofish else {
        return false;
    };
    let Some(GenericArgument::Type(Type::Path(vector))) = generic.args.first() else {
        return false;
    };
    let segments = &vector.path.segments;
    chars.turbofish.is_none()
        && plain_path(&chars.receiver, name)
        && generic.args.len() == 1
        && vector.qself.is_none()
        && vector.path.leading_colon.is_some()
        && segments.len() == 3
        && segments[0].ident == "std"
        && matches!(segments[0].arguments, PathArguments::None)
        && segments[1].ident == "vec"
        && matches!(segments[1].arguments, PathArguments::None)
        && segments[2].ident == "Vec"
        && matches!(&segments[2].arguments, PathArguments::AngleBracketed(args)
            if args.args.len() == 1 && matches!(args.args.first(), Some(GenericArgument::Type(Type::Infer(_)))))
}

fn vector_slice(expression: &Expr, name: &str) -> bool {
    method(expression, "as_slice")
        .is_some_and(|call| call.turbofish.is_none() && plain_path(&call.receiver, name))
}

fn local(statement: &Stmt, name: &str, expression: fn(&Expr, &str) -> bool) -> bool {
    matches!(statement, Stmt::Local(local) if local.attrs.is_empty() && plain_ident(&local.pat, name)
        && local.init.as_ref().is_some_and(|init| init.diverge.is_none() && expression(&init.expr, name)))
}

fn import_leaves(
    tree: &UseTree,
    prefix: &mut Vec<String>,
    leaves: &mut Vec<(Vec<String>, String)>,
) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            import_leaves(&path.tree, prefix, leaves);
            prefix.pop();
        }
        UseTree::Name(name) => {
            let mut path = prefix.clone();
            path.push(name.ident.to_string());
            leaves.push((path, name.ident.to_string()));
        }
        UseTree::Rename(rename) => {
            let mut path = prefix.clone();
            path.push(rename.ident.to_string());
            leaves.push((path, rename.rename.to_string()));
        }
        UseTree::Group(group) => {
            for tree in &group.items {
                import_leaves(tree, prefix, leaves);
            }
        }
        UseTree::Glob(_) => leaves.push((prefix.clone(), "*".to_owned())),
    }
}

fn shadowed(items: &[Item]) -> bool {
    items.iter().any(|item| {
        matches!(item, Item::Macro(item) if item.ident.as_ref()
        .is_some_and(|name| MATCHER_MACROS.iter().any(|expected| name == *expected)))
    })
}

fn validate_adapter(source: &str) -> Result<(), String> {
    let lib = syn::parse_file(source).map_err(|error| fail(&error.to_string()))?;
    let shared_module = unique_module(&lib.items, RULE_MODULE)?;
    if shared_module.content.is_some()
        || !matches!(shared_module.vis, Visibility::Inherited)
        || shadowed(&lib.items)
    {
        return Err(fail(
            "expected local shared rule module without macro shadowing",
        ));
    }
    let owner = unique_module(&lib.items, "authorized_scope")?;
    let (_, items) = owner
        .content
        .as_ref()
        .ok_or_else(|| fail("expected inline authorized_scope owner"))?;
    if shadowed(items) {
        return Err(fail("matcher macro shadowed"));
    }
    let mut seen_imports = BTreeSet::new();
    for item in items {
        if let Item::Use(import) = item {
            let mut leaves = Vec::new();
            import_leaves(&import.tree, &mut Vec::new(), &mut leaves);
            for (path, alias) in leaves {
                if MATCHER_MACROS.contains(&alias.as_str())
                    && (!import.attrs.is_empty()
                        || import.leading_colon.is_some()
                        || path != ["super", RULE_MODULE, alias.as_str()]
                        || !seen_imports.insert(alias))
                {
                    return Err(fail("matcher must import the exact shared macros once"));
                }
            }
        }
    }
    if seen_imports.len() != MATCHER_MACROS.len() {
        return Err(fail("shared matcher macro import missing"));
    }
    let mut functions = items.iter().filter_map(|item| match item {
        Item::Fn(function) if function.sig.ident == MATCHER => Some(function),
        _ => None,
    });
    let function = functions
        .next()
        .ok_or_else(|| fail("missing matcher adapter"))?;
    let signature = &function.sig;
    if functions.next().is_some()
        || !function.attrs.is_empty()
        || !matches!(function.vis, Visibility::Inherited)
        || signature.constness.is_some()
        || signature.asyncness.is_some()
        || signature.unsafety.is_some()
        || signature.abi.is_some()
        || signature.variadic.is_some()
        || !signature.generics.params.is_empty()
        || signature.generics.where_clause.is_some()
        || signature.inputs.len() != 2
        || !matches!(&signature.output, ReturnType::Type(_, kind) if plain_type(kind,"bool"))
    {
        return Err(fail("matcher adapter signature changed"));
    }
    for (input, expected) in signature.inputs.iter().zip(["pattern", "value"]) {
        if !matches!(input, FnArg::Typed(arg) if arg.attrs.is_empty() && plain_ident(&arg.pat,expected)
            && matches!(arg.ty.as_ref(), Type::Reference(reference) if reference.lifetime.is_none()
            && reference.mutability.is_none() && plain_type(&reference.elem,"str")))
        {
            return Err(fail("matcher adapter inputs changed"));
        }
    }
    let [p, v, ps, vs, result] = function.block.stmts.as_slice() else {
        return Err(fail("matcher adapter body changed"));
    };
    if !local(p, "pattern", chars_vector)
        || !local(v, "value", chars_vector)
        || !local(ps, "pattern", vector_slice)
        || !local(vs, "value", vector_slice)
    {
        return Err(fail("matcher must preserve exact Unicode character slices"));
    }
    let Stmt::Expr(Expr::Macro(call), None) = result else {
        return Err(fail("matcher must return the proved loop result"));
    };
    if !call.attrs.is_empty()
        || !call.mac.path.is_ident("filename_glob_execute")
        || !matches!(call.mac.delimiter, syn::MacroDelimiter::Paren(_))
        || call.mac.tokens.to_string() != "pattern , value"
    {
        return Err(fail(
            "matcher must invoke the exact proved loop with original operands",
        ));
    }
    Ok(())
}

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    for path in [LIB, RULE] {
        reviewed_module_sources::require_regular_module(repo, path)?;
    }
    validate_adapter(
        &fs::read_to_string(repo.join(LIB)).map_err(|error| fail(&error.to_string()))?,
    )?;
    let source = fs::read_to_string(repo.join(RULE)).map_err(|error| fail(&error.to_string()))?;
    let parsed = syn::parse_file(&source).map_err(|error| fail(&error.to_string()))?;
    let scope = [RULE_MODULE.to_owned()];
    let mut found = BTreeSet::new();
    for item in parsed.items {
        if let Item::Macro(item) = item {
            let name = item
                .ident
                .as_ref()
                .ok_or_else(|| fail("unexpected generated scope rule source"))?
                .to_string();
            if !reviewed_module_sources::reviewed_macro(RULE, &scope, &item) || !found.insert(name)
            {
                return Err(fail("unreviewed or duplicate shared scope rule macro"));
            }
        }
    }
    if found != reviewed_module_sources::reviewed_macro_names(RULE, &scope)
        || !MATCHER_MACROS.iter().all(|name| found.contains(*name))
    {
        return Err(fail("shared scope rule macro inventory changed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const ADAPTER: &str = r#"
        mod scope_path_classification;
        pub mod authorized_scope {
            use super::scope_path_classification::{filename_glob_execute,filename_glob_native,filename_glob_step,filename_glob_trailing_star};
            fn filename_component_glob_matches(pattern: &str, value: &str) -> bool {
                let pattern = pattern.chars().collect::<::std::vec::Vec<_>>();
                let value = value.chars().collect::<::std::vec::Vec<_>>();
                let pattern = pattern.as_slice();
                let value = value.as_slice();
                filename_glob_execute!(pattern, value)
            }
        }
    "#;

    #[test]
    fn exact_proved_matcher_adapter_rejects_bypass_and_substitution() {
        assert!(validate_adapter(ADAPTER).is_ok());
        for (before, after) in [
            (
                "mod scope_path_classification;",
                "#[cfg(test)] mod scope_path_classification;",
            ),
            (
                "mod scope_path_classification;",
                "mod scope_path_classification {}",
            ),
            ("pattern.chars()", "pattern.bytes()"),
            (
                "let value = value.as_slice();",
                "let value = pattern.as_slice();",
            ),
            (
                "filename_glob_execute!(pattern, value)",
                "filename_glob_execute!(value, pattern)",
            ),
            ("filename_glob_execute!(pattern, value)", "true"),
            (
                "filename_glob_execute!(pattern, value)",
                "if pattern.is_empty() { return true; } filename_glob_execute!(pattern, value)",
            ),
            (
                "pub mod authorized_scope {",
                "pub mod authorized_scope { macro_rules! filename_glob_execute { ($p:expr,$v:expr) => { true }; }",
            ),
            (
                "filename_glob_execute,filename_glob_native",
                "filename_glob_execute as other,filename_glob_native",
            ),
            ("::std::vec::Vec<_>", "Vec<_>"),
        ] {
            assert!(
                validate_adapter(&ADAPTER.replace(before, after)).is_err(),
                "accepted mutation: {after}"
            );
        }
    }
    #[test]
    fn full_matcher_binding_rejects_mutated_registered_loop() {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path();
        fs::create_dir_all(repo.join(LIB).parent().unwrap()).unwrap();
        fs::write(repo.join(LIB), ADAPTER).unwrap();
        let source = include_str!("../../../../cockpit-core/src/scope_path_classification.rs");
        fs::write(repo.join(RULE), source).unwrap();
        assert!(validate(repo).is_ok());
        let changed = source.replace("$saved = nd;", "$saved = nv;");
        assert_ne!(source, changed);
        fs::write(repo.join(RULE), changed).unwrap();
        assert!(
            validate(repo)
                .unwrap_err()
                .contains("unreviewed or duplicate shared scope rule macro")
        );
    }
}
