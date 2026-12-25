use proc_macro2::{TokenStream, TokenTree};
use std::collections::{BTreeMap, BTreeSet};

fn reject_unbound_includes(tokens: TokenStream) -> Result<(), String> {
    let tokens: Vec<_> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(group) => reject_unbound_includes(group.stream())?,
            TokenTree::Ident(name)
                if ["include", "include_str", "include_bytes"]
                    .iter()
                    .any(|kind| name == kind)
                    && matches!(tokens.get(index + 1), Some(TokenTree::Punct(punct)) if punct.as_char() == '!') =>
            {
                return Err(format!("unbound formal source macro: {name}"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn normalize(root: &str, relative: &str) -> Result<String, String> {
    if relative.is_empty() || relative.starts_with('/') || relative.contains(['\\', ':', '\0']) {
        return Err("unsupported formal module path".into());
    }
    let mut parts: Vec<_> = root.split('/').collect();
    for part in relative.split('/') {
        match part {
            "." => {}
            ".." => {
                parts.pop().ok_or("formal module escapes source")?;
            }
            "" => return Err("empty component in formal module path".into()),
            value => parts.push(value),
        }
    }
    if parts.is_empty() {
        return Err("formal module path is empty".into());
    }
    Ok(parts.join("/"))
}

pub(crate) fn direct_modules(path: &str, source: &str) -> Result<BTreeMap<String, String>, String> {
    let (root, _) = path
        .rsplit_once('/')
        .ok_or("formal root has no directory")?;
    reject_unbound_includes(
        source
            .parse::<TokenStream>()
            .map_err(|error| error.to_string())?,
    )?;
    let parsed = syn::parse_file(source).map_err(|error| error.to_string())?;
    let mut inputs = BTreeMap::new();
    for item in parsed.items {
        let syn::Item::Mod(module) = item else {
            continue;
        };
        let native_test_only = module.content.is_some()
            && matches!(module.attrs.as_slice(), [attr] if attr.path().is_ident("cfg")
                && attr.parse_args::<syn::Ident>().is_ok_and(|name| name == "test"));
        if native_test_only {
            continue;
        }
        if module.content.is_some()
            || module
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("cfg_attr") || attr.path().is_ident("cfg"))
        {
            return Err(format!("unsupported formal module shape: {}", module.ident));
        }
        let paths: Vec<_> = module
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("path"))
            .collect();
        let [attribute] = paths.as_slice() else {
            return Err(format!("unbound external proof module {}", module.ident));
        };
        let syn::Meta::NameValue(value) = &attribute.meta else {
            return Err("invalid shared rule path attribute".into());
        };
        let syn::Expr::Lit(expression) = &value.value else {
            return Err("nonliteral shared rule path".into());
        };
        let syn::Lit::Str(literal) = &expression.lit else {
            return Err("non-string shared rule path".into());
        };
        if inputs
            .insert(module.ident.to_string(), normalize(root, &literal.value())?)
            .is_some()
        {
            return Err(format!("duplicate formal module: {}", module.ident));
        }
    }
    Ok(inputs)
}

#[allow(dead_code)]
pub(crate) fn direct_inputs(path: &str, source: &str) -> Result<BTreeSet<String>, String> {
    Ok(direct_modules(path, source)?.into_values().collect())
}
