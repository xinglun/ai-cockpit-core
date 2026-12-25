use anyhow::{Context, Result, ensure};
use std::path::Path;
use syn::parse::{ParseStream, Parser};
use syn::{Attribute, Ident, Item, MacroDelimiter, Token, Visibility, braced, parenthesized};

pub(super) fn require(
    repo: &Path,
    source: &str,
    positive: &str,
    negative: &str,
    cfg: &str,
) -> Result<()> {
    let stem = Path::new(source).file_stem().and_then(|stem| stem.to_str());
    let module_leaf = |registered: &str| -> Result<String> {
        let (module, leaf) = registered.rsplit_once("::").with_context(|| {
            format!("formal preflight function lacks a source module: {registered}")
        })?;
        ensure!(
            Some(module) == stem,
            "formal preflight function is outside its registered source module: {registered}"
        );
        Ok(leaf.to_owned())
    };
    let positive_leaf = module_leaf(positive)?;
    let negative_leaf = module_leaf(negative)?;
    let parsed = syn::parse_file(&super::read(repo, source)?)
        .with_context(|| format!("parse formal preflight proof root: {source}"))?;
    let mut positive_matches = Vec::new();
    let mut negative_matches = Vec::new();
    let scan = |input: ParseStream<'_>| -> syn::Result<Vec<(Ident, Vec<Attribute>, bool)>> {
        let mut functions = Vec::new();
        let mut attrs = Vec::new();
        while !input.is_empty() {
            attrs.extend(input.call(Attribute::parse_outer)?);
            input.parse::<Visibility>()?;
            if input.peek(Ident) {
                let marker = input.fork().parse::<Ident>()?;
                if marker == "proof" || marker == "spec" || marker == "exec" {
                    input.parse::<Ident>()?;
                    attrs.extend(input.call(Attribute::parse_outer)?);
                }
            }
            if !input.peek(Token![fn]) {
                if input.peek(syn::token::Brace) || input.peek(Token![;]) {
                    attrs.clear();
                }
                if !input.is_empty() {
                    consume_tree(input)?;
                }
                continue;
            }
            input.parse::<Token![fn]>()?;
            let name = input.parse::<Ident>()?;
            let args;
            parenthesized!(args in input);
            while !args.is_empty() {
                consume_tree(&args)?;
            }
            while !input.peek(syn::token::Brace) {
                consume_tree(input)?;
            }
            let body;
            braced!(body in input);
            let has_body = !body.is_empty();
            while !body.is_empty() {
                consume_tree(&body)?;
            }
            functions.push((name, std::mem::take(&mut attrs), has_body));
        }
        Ok(functions)
    };
    for item in parsed.items {
        let Item::Macro(item) = item else { continue };
        if item.ident.is_some()
            || !item.attrs.is_empty()
            || !item.mac.path.is_ident("verus")
            || !matches!(item.mac.delimiter, MacroDelimiter::Brace(_))
        {
            continue;
        }
        for (name, attrs, has_body) in scan
            .parse2(item.mac.tokens)
            .with_context(|| format!("read formal preflight definitions from verus! in {source}"))?
        {
            if name == positive_leaf {
                positive_matches.push(has_body && attrs.is_empty());
            } else if name == negative_leaf {
                let exact_cfg = match attrs.as_slice() {
                    [attr] if attr.path().is_ident("cfg") => {
                        attr.parse_args::<Ident>().is_ok_and(|arg| arg == cfg)
                    }
                    _ => false,
                };
                negative_matches.push(has_body && exact_cfg);
            }
        }
    }
    ensure!(
        positive_matches == [true],
        "missing or ineligible formal preflight positive function: {positive} in {source}"
    );
    ensure!(
        negative_matches == [true],
        "missing or ineligible formal preflight negative function: {negative} in {source}"
    );
    Ok(())
}

fn consume_tree(input: ParseStream<'_>) -> syn::Result<()> {
    input.step(|cursor| {
        cursor
            .token_tree()
            .map(|(_, rest)| ((), rest))
            .ok_or_else(|| cursor.error("incomplete Verus function declaration"))
    })
}
