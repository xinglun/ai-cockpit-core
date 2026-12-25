use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProofKind {
    Positive,
    Counterexample,
    Spec,
}

fn is_ident(token: Option<&TokenTree>, value: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(name)) if name == value)
}

fn parameter_group_index(tokens: &[TokenTree], mut cursor: usize) -> Option<usize> {
    if matches!(tokens.get(cursor), Some(TokenTree::Punct(punct)) if punct.as_char() == '<') {
        let mut depth: usize = 0;
        loop {
            match tokens.get(cursor) {
                Some(TokenTree::Punct(punct)) if punct.as_char() == '<' => depth += 1,
                Some(TokenTree::Punct(punct)) if punct.as_char() == '>' => {
                    if matches!(cursor.checked_sub(1).and_then(|previous| tokens.get(previous)), Some(TokenTree::Punct(previous)) if previous.as_char() == '-')
                    {
                        cursor += 1;
                        continue;
                    }
                    let next = depth.checked_sub(1)?;
                    depth = next;
                    if depth == 0 {
                        cursor += 1;
                        break;
                    }
                }
                Some(_) => {}
                None => return None,
            }
            cursor += 1;
        }
    }
    match tokens.get(cursor) {
        Some(TokenTree::Group(args)) if args.delimiter() == Delimiter::Parenthesis => Some(cursor),
        _ => None,
    }
}

fn parameter_group(tokens: &[TokenTree], cursor: usize) -> Option<&Group> {
    let index = parameter_group_index(tokens, cursor)?;
    match tokens.get(index) {
        Some(TokenTree::Group(group)) => Some(group),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ProofInputShape {
    pub(crate) kind: ProofKind,
    pub(crate) parameter_count: usize,
    pub(crate) boolean_parameters: Vec<String>,
    pub(crate) unclassified_parameters: usize,
    pub(crate) projected_boolean_only: bool,
    pub(crate) raw_parameters: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) review_source: Option<String>,
}

fn input_shape(kind: ProofKind, group: &Group) -> ProofInputShape {
    let tokens: Vec<_> = group.stream().into_iter().collect();
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut angle_depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        if let TokenTree::Punct(punct) = token {
            match punct.as_char() {
                '<' => angle_depth = angle_depth.saturating_add(1),
                '>' if !matches!(index.checked_sub(1).and_then(|previous| tokens.get(previous)), Some(TokenTree::Punct(previous)) if previous.as_char() == '-') => {
                    angle_depth = angle_depth.saturating_sub(1)
                }
                ',' if angle_depth == 0 => {
                    if index != start {
                        ranges.push(&tokens[start..index]);
                    }
                    start = index + 1;
                }
                _ => {}
            }
        }
    }
    if start < tokens.len() {
        ranges.push(&tokens[start..]);
    }
    let mut boolean_parameters = Vec::new();
    let mut unclassified_parameters = usize::from(angle_depth != 0);
    for parameter in &ranges {
        let Some(colon) = parameter
            .iter()
            .position(|token| matches!(token, TokenTree::Punct(punct) if punct.as_char() == ':'))
        else {
            unclassified_parameters += 1;
            continue;
        };
        let ty = &parameter[colon + 1..];
        if ty.is_empty() || colon == 0 {
            unclassified_parameters += 1;
        } else if ty.len() == 1 && is_ident(ty.first(), "bool") {
            let binding: proc_macro2::TokenStream = parameter[..colon].iter().cloned().collect();
            boolean_parameters.push(binding.to_string());
        }
    }
    let parameter_count = ranges.len();
    let projected_boolean_only = parameter_count != 0
        && unclassified_parameters == 0
        && parameter_count == boolean_parameters.len();
    ProofInputShape {
        kind,
        parameter_count,
        boolean_parameters,
        unclassified_parameters,
        projected_boolean_only,
        raw_parameters: group.stream().to_string(),
        review_source: None,
    }
}

fn parse_entries(
    text: &str,
) -> Result<BTreeMap<String, (ProofInputShape, Option<String>)>, String> {
    let file = syn::parse_file(text).map_err(|error| error.to_string())?;
    let macros: Vec<_> = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Macro(item) if item.mac.path.is_ident("verus") => Some(item),
            _ => None,
        })
        .collect();
    let [item] = macros.as_slice() else {
        return Err("expected exactly one Verus proof root".into());
    };
    if !item.attrs.is_empty() || !matches!(item.mac.delimiter, syn::MacroDelimiter::Brace(_)) {
        return Err("unsupported Verus root shape".into());
    }
    let entries = parse_token_entries(&item.mac.tokens.clone().into_iter().collect::<Vec<_>>())?;
    if entries.is_empty() {
        return Err("Verus proof root contains no objects".into());
    }
    Ok(entries)
}

fn parse_token_entries(
    tokens: &[TokenTree],
) -> Result<BTreeMap<String, (ProofInputShape, Option<String>)>, String> {
    let mut objects = BTreeMap::new();
    for (index, token) in tokens.iter().enumerate() {
        if !is_ident(Some(token), "fn") {
            continue;
        }
        let Some(TokenTree::Ident(name)) = tokens.get(index + 1) else {
            return Err("unnamed Verus function".into());
        };
        let Some(parameters) = parameter_group(tokens, index + 2) else {
            return Err(format!("unsupported Verus declaration: {name}"));
        };
        let mut start = index;
        let mut kind = ProofKind::Positive;
        let mut negative_cfg = None;
        while start > 0 {
            let previous = &tokens[start - 1];
            if is_ident(Some(previous), "spec") {
                kind = ProofKind::Spec;
                start -= 1;
            } else if ["proof", "exec", "pub", "open", "closed"]
                .iter()
                .any(|mode| is_ident(Some(previous), mode))
            {
                start -= 1;
            } else if start >= 2
                && matches!(previous, TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis)
                && is_ident(tokens.get(start - 2), "pub")
            {
                start -= 2;
            } else {
                break;
            }
        }
        while start >= 2 {
            match (&tokens[start - 2], &tokens[start - 1]) {
                (TokenTree::Punct(pound), TokenTree::Group(attribute))
                    if pound.as_char() == '#' && attribute.delimiter() == Delimiter::Bracket =>
                {
                    let attribute_tokens: Vec<_> = attribute.stream().into_iter().collect();
                    if is_ident(attribute_tokens.first(), "cfg_attr") {
                        return Err(format!("unsupported conditional proof declaration: {name}"));
                    }
                    if is_ident(attribute_tokens.first(), "cfg") {
                        let [_, TokenTree::Group(group)] = attribute_tokens.as_slice() else {
                            return Err(format!("invalid negative cfg: {name}"));
                        };
                        let cfg: Vec<_> = group.stream().into_iter().collect();
                        let [TokenTree::Ident(cfg)] = cfg.as_slice() else {
                            return Err(format!(
                                "negative cfg must be a single named phase: {name}"
                            ));
                        };
                        if group.delimiter() != Delimiter::Parenthesis
                            || cfg == "test"
                            || negative_cfg.replace(cfg.to_string()).is_some()
                        {
                            return Err(format!("multiple or invalid negative phases: {name}"));
                        }
                        kind = ProofKind::Counterexample;
                    }
                    start -= 2;
                }
                _ => break,
            }
        }
        if objects
            .insert(
                name.to_string(),
                (input_shape(kind, parameters), negative_cfg),
            )
            .is_some()
        {
            return Err(format!("duplicate Verus object: {name}"));
        }
    }
    Ok(objects)
}

fn contains_hidden_declaration(tokens: &[TokenTree]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        (is_ident(Some(token), "fn") && matches!(tokens.get(index + 1), Some(TokenTree::Ident(_))))
            || (is_ident(Some(token), "verus")
                && matches!(tokens.get(index + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!'))
            || matches!(token, TokenTree::Group(group)
                if contains_hidden_declaration(&group.stream().into_iter().collect::<Vec<_>>()))
    })
}

fn conditional_before(tokens: &[TokenTree], mut start: usize) -> bool {
    loop {
        if start > 0
            && ["pub", "open", "closed", "unsafe"]
                .iter()
                .any(|name| is_ident(tokens.get(start - 1), name))
        {
            start -= 1;
        } else if start >= 2
            && matches!(tokens.get(start - 1), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis)
            && is_ident(tokens.get(start - 2), "pub")
        {
            start -= 2;
        } else {
            break;
        }
    }
    while start >= 2 {
        match (&tokens[start - 2], &tokens[start - 1]) {
            (TokenTree::Punct(pound), TokenTree::Group(attribute))
                if pound.as_char() == '#' && attribute.delimiter() == Delimiter::Bracket =>
            {
                let attr: Vec<_> = attribute.stream().into_iter().collect();
                if is_ident(attr.first(), "cfg") || is_ident(attr.first(), "cfg_attr") {
                    return true;
                }
                start -= 2;
            }
            _ => break,
        }
    }
    false
}

fn collect_review_objects(
    tokens: &[TokenTree],
    scope: &str,
    objects: &mut BTreeMap<String, ProofInputShape>,
) -> Result<(), String> {
    for (index, token) in tokens.iter().enumerate() {
        if is_ident(Some(token), "mod")
            && matches!(tokens.get(index + 1), Some(TokenTree::Ident(_)))
            && !matches!(tokens.get(index + 2), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace)
        {
            return Err(format!("unsupported out-of-line Verus module in {scope}"));
        }
    }
    for (name, (shape, cfg)) in parse_token_entries(tokens)? {
        if !scope.is_empty() && cfg.is_some() {
            return Err(format!(
                "unsupported conditional included Verus object: {scope}::{name}"
            ));
        }
        let name = if scope.is_empty() {
            name
        } else {
            format!("{scope}::{name}")
        };
        if objects.insert(name.clone(), shape).is_some() {
            return Err(format!("duplicate qualified Verus review object: {name}"));
        }
    }
    for (index, token) in tokens.iter().enumerate() {
        let TokenTree::Group(group) = token else {
            continue;
        };
        let child: Vec<_> = group.stream().into_iter().collect();
        if !contains_hidden_declaration(&child) {
            continue;
        }
        if group.delimiter() != Delimiter::Brace || index < 2 {
            return Err(format!("unsupported hidden Verus declaration in {scope}"));
        }
        let (container, name) = if is_ident(tokens.get(index - 2), "mod") {
            let Some(TokenTree::Ident(name)) = tokens.get(index - 1) else {
                return Err(format!("unsupported nested Verus module in {scope}"));
            };
            (index - 2, name.to_string())
        } else {
            let Some(start) = (0..index).rev().take_while(|at| {
                !matches!(&tokens[*at], TokenTree::Group(group) if group.delimiter() == Delimiter::Brace)
                    && !matches!(&tokens[*at], TokenTree::Punct(punct) if punct.as_char() == ';')
            }).find(|at| is_ident(tokens.get(*at), "impl")) else {
                return Err(format!("unsupported nested Verus declaration in {scope}"));
            };
            let header: proc_macro2::TokenStream = tokens[start..index]
                .iter()
                .cloned()
                .chain([TokenTree::Group(Group::new(
                    Delimiter::Brace,
                    proc_macro2::TokenStream::new(),
                ))])
                .collect();
            let declaration: syn::ItemImpl = syn::parse2(header)
                .map_err(|_| format!("unsupported Verus implementation header in {scope}"))?;
            let syn::Type::Path(ty) = declaration.self_ty.as_ref() else {
                return Err(format!(
                    "unsupported Verus implementation target in {scope}"
                ));
            };
            if declaration.trait_.is_some() || ty.qself.is_some() || ty.path.leading_colon.is_some()
            {
                return Err(format!(
                    "unsupported Verus trait or qualified implementation in {scope}"
                ));
            }
            let name = ty
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>()
                .join("::");
            (start, name)
        };
        if conditional_before(tokens, container) {
            return Err(format!("unsupported conditional Verus container: {name}"));
        }
        let scope = if scope.is_empty() {
            name
        } else {
            format!("{scope}::{name}")
        };
        collect_review_objects(&child, &scope, objects)?;
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn review_input_shapes(
    text: &str,
    scope: &str,
) -> Result<BTreeMap<String, ProofInputShape>, String> {
    fn count_verus(tokens: &[TokenTree]) -> usize {
        tokens.iter().enumerate().map(|(index, token)| {
            if let TokenTree::Group(group) = token {
                count_verus(&group.stream().into_iter().collect::<Vec<_>>())
            } else {
                usize::from(is_ident(Some(token), "verus")
                    && matches!(tokens.get(index + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!'))
            }
        }).sum()
    }
    let tokens: proc_macro2::TokenStream = text
        .parse()
        .map_err(|error: proc_macro2::LexError| error.to_string())?;
    let macro_count = count_verus(&tokens.into_iter().collect::<Vec<_>>());
    let file = syn::parse_file(text).map_err(|error| error.to_string())?;
    let mut objects = BTreeMap::new();
    let mut found = false;
    for item in file.items {
        let syn::Item::Macro(item) = item else {
            continue;
        };
        if !item.mac.path.is_ident("verus") {
            let tokens: Vec<_> = item.mac.tokens.into_iter().collect();
            if contains_hidden_declaration(&tokens) {
                return Err("unsupported macro-generated formal declaration".into());
            }
            continue;
        }
        if found
            || !item.attrs.is_empty()
            || !matches!(item.mac.delimiter, syn::MacroDelimiter::Brace(_))
        {
            return Err("unsupported Verus review root shape".into());
        }
        found = true;
        let tokens: Vec<_> = item.mac.tokens.into_iter().collect();
        collect_review_objects(&tokens, scope, &mut objects)?;
    }
    if macro_count != usize::from(found) {
        return Err("unsupported hidden or generated Verus macro".into());
    }
    if scope.is_empty() && (!found || objects.is_empty()) {
        return Err("Verus proof root contains no objects".into());
    }
    Ok(objects)
}

pub(crate) fn parse_input_shapes(text: &str) -> Result<BTreeMap<String, ProofInputShape>, String> {
    Ok(parse_entries(text)?
        .into_iter()
        .map(|(name, (shape, _))| (name, shape))
        .collect())
}

pub(crate) fn parse_objects(text: &str) -> Result<BTreeMap<String, ProofKind>, String> {
    Ok(parse_input_shapes(text)?
        .into_iter()
        .map(|(name, shape)| (name, shape.kind))
        .collect())
}

pub(crate) fn negative_cases(
    text: &str,
) -> Result<std::collections::BTreeSet<(String, String)>, String> {
    Ok(parse_entries(text)?
        .into_iter()
        .filter_map(|(name, (_, cfg))| cfg.map(|phase| (phase, name)))
        .collect())
}

pub(crate) fn exact_positive_symbols(root: &str, source: &str) -> Result<Vec<String>, String> {
    let stem = std::path::Path::new(root)
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("invalid proof root name")?;
    Ok(parse_objects(source)?
        .into_iter()
        .filter(|(_, kind)| *kind != ProofKind::Counterexample)
        .map(|(name, _)| format!("{stem}::{name}"))
        .collect())
}

#[allow(dead_code)]
pub(crate) struct AssertionSpan<'a> {
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) source_line: &'a str,
    pub(crate) multiline: bool,
}

fn assertion_ident(token: Option<&TokenTree>, name: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(value)) if value == name)
}

fn cfg_matches(token: &TokenTree, cfg: &str) -> bool {
    let TokenTree::Group(attribute) = token else {
        return false;
    };
    let tokens: Vec<_> = attribute.stream().into_iter().collect();
    matches!(tokens.as_slice(), [TokenTree::Ident(name), TokenTree::Group(argument)]
        if attribute.delimiter() == Delimiter::Bracket && name == "cfg"
        && argument.delimiter() == Delimiter::Parenthesis
        && matches!(argument.stream().into_iter().collect::<Vec<_>>().as_slice(),
            [TokenTree::Ident(value)] if value == cfg))
}

fn negative_body(source: &str, cfg: &str, symbol: &str) -> Result<Group, String> {
    let parsed = syn::parse_file(source).map_err(|error| error.to_string())?;
    let mut roots = parsed.items.iter().filter_map(|item| match item {
        syn::Item::Macro(item) if item.mac.path.is_ident("verus") => Some(item),
        _ => None,
    });
    let root = roots.next().ok_or("missing Verus root")?;
    if roots.next().is_some() {
        return Err("ambiguous Verus root".into());
    }
    let tokens: Vec<_> = root.mac.tokens.clone().into_iter().collect();
    let qualified = symbol
        .rsplit_once("::")
        .ok_or("unqualified negative symbol")?;
    let mut found = None;
    for (index, token) in tokens.iter().enumerate() {
        if !matches!(token, TokenTree::Punct(pound) if pound.as_char() == '#')
            || !tokens
                .get(index + 1)
                .is_some_and(|token| cfg_matches(token, cfg))
        {
            continue;
        }
        let mut cursor = index + 2;
        while ["proof", "exec", "pub"]
            .iter()
            .any(|mode| assertion_ident(tokens.get(cursor), mode))
        {
            cursor += 1;
        }
        if !assertion_ident(tokens.get(cursor), "fn")
            || !assertion_ident(tokens.get(cursor + 1), qualified.1)
        {
            return Err(format!(
                "wrong negative function for configured phase {cfg}"
            ));
        }
        let parameters = parameter_group_index(&tokens, cursor + 2)
            .ok_or("missing negative function parameters")?;
        let Some(TokenTree::Group(body)) = tokens.get(parameters + 1) else {
            return Err("missing negative function body".into());
        };
        if body.delimiter() != Delimiter::Brace || found.is_some() {
            return Err(format!(
                "ambiguous or unsupported negative function for {cfg}"
            ));
        }
        found = Some(body.clone());
    }
    found.ok_or_else(|| "missing expected negative function".into())
}

#[derive(Debug, PartialEq, Eq)]
enum AssertionToken {
    Ident(String),
    Literal(String),
    Punct(char, proc_macro2::Spacing),
    Open(Delimiter),
    Close(Delimiter),
}

fn flatten_assertion_tokens(tokens: &[TokenTree], flattened: &mut Vec<AssertionToken>) {
    for token in tokens {
        match token {
            TokenTree::Ident(name) => flattened.push(AssertionToken::Ident(name.to_string())),
            TokenTree::Literal(literal) => {
                flattened.push(AssertionToken::Literal(literal.to_string()))
            }
            TokenTree::Punct(punct) => {
                flattened.push(AssertionToken::Punct(punct.as_char(), punct.spacing()))
            }
            TokenTree::Group(group) => {
                flattened.push(AssertionToken::Open(group.delimiter()));
                flatten_assertion_tokens(
                    &group.stream().into_iter().collect::<Vec<_>>(),
                    flattened,
                );
                flattened.push(AssertionToken::Close(group.delimiter()));
            }
        }
    }
}

fn assertion_token_prefix(source: &str) -> Result<Vec<AssertionToken>, String> {
    fn flattened(source: &str) -> Option<Vec<AssertionToken>> {
        let stream = source.parse::<TokenStream>().ok()?;
        let mut tokens = Vec::new();
        flatten_assertion_tokens(&stream.into_iter().collect::<Vec<_>>(), &mut tokens);
        (!tokens.is_empty()).then_some(tokens)
    }
    if let Some(tokens) = flattened(source) {
        return Ok(tokens);
    }
    let mut candidates = vec![String::new()];
    for _ in 0..6 {
        let mut next = Vec::new();
        let mut matched = None;
        for prefix in candidates {
            for closing in [')', ']', '}'] {
                let suffix = format!("{prefix}{closing}");
                if let Some(mut tokens) = flattened(&format!("{source}{suffix}")) {
                    let mut exact = true;
                    for closing in suffix.chars().rev() {
                        let delimiter = match closing {
                            ')' => Delimiter::Parenthesis,
                            ']' => Delimiter::Bracket,
                            '}' => Delimiter::Brace,
                            _ => unreachable!(),
                        };
                        if tokens.pop() != Some(AssertionToken::Close(delimiter)) {
                            exact = false;
                            break;
                        }
                    }
                    if exact && !tokens.is_empty() && matched.replace(tokens).is_some() {
                        return Err("ambiguous registered assertion token prefix".into());
                    }
                }
                next.push(suffix);
            }
        }
        if let Some(tokens) = matched {
            return Ok(tokens);
        }
        candidates = next;
    }
    Err("unsupported registered assertion token prefix".into())
}

fn contains_assertion_tokens(tokens: &[TokenTree], literal: &[AssertionToken]) -> bool {
    let mut flattened = Vec::new();
    flatten_assertion_tokens(tokens, &mut flattened);
    flattened
        .windows(literal.len())
        .any(|candidate| candidate == literal)
}

fn matching_assertions<'a>(
    stream: TokenStream,
    lines: &[&'a str],
    literal: &str,
    literal_tokens: &[AssertionToken],
    found: &mut Vec<AssertionSpan<'a>>,
) {
    let tokens: Vec<_> = stream.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        if let TokenTree::Group(group) = token {
            matching_assertions(group.stream(), lines, literal, literal_tokens, found);
        }
        if !assertion_ident(Some(token), "assert") {
            continue;
        }
        let Some(TokenTree::Group(expression)) = tokens.get(index + 1) else {
            continue;
        };
        if expression.delimiter() != Delimiter::Parenthesis {
            continue;
        }
        let assertion_end = if matches!(tokens.get(index + 2), Some(TokenTree::Punct(semicolon)) if semicolon.as_char() == ';')
        {
            index + 3
        } else {
            index + 2
        };
        if !contains_assertion_tokens(&tokens[index..assertion_end], literal_tokens) {
            continue;
        }
        let start = token.span().start();
        let end = match tokens.get(index + 2) {
            Some(TokenTree::Punct(semicolon)) if semicolon.as_char() == ';' => {
                semicolon.span().end()
            }
            _ => expression.span_close().end(),
        };
        let Some(first) = expression.stream().into_iter().next() else {
            continue;
        };
        let position = first.span().start();
        let Some(line) = lines.get(start.line.saturating_sub(1)) else {
            continue;
        };
        let extent = if end.line == start.line {
            end.column.saturating_sub(start.column)
        } else {
            line.chars().count().saturating_sub(start.column)
        };
        let assertion: String = line.chars().skip(start.column).take(extent).collect();
        if position.line == start.line {
            for _ in assertion.match_indices(literal) {
                found.push(AssertionSpan {
                    line: position.line,
                    column: position.column + 1,
                    source_line: line,
                    multiline: end.line > start.line,
                });
            }
        }
    }
}

pub(crate) fn exact_registered_assertion<'a>(
    source: &'a str,
    cfg: &str,
    negative_symbol: &str,
    assertion: &str,
) -> Result<AssertionSpan<'a>, String> {
    if assertion.is_empty() {
        return Err("empty registered assertion".into());
    }
    let body = negative_body(source, cfg, negative_symbol)?;
    let literal_tokens = assertion_token_prefix(assertion)?;
    let lines: Vec<_> = source.lines().collect();
    let mut found = Vec::new();
    matching_assertions(
        body.stream(),
        &lines,
        assertion,
        &literal_tokens,
        &mut found,
    );
    if found.len() != 1 {
        return Err("missing or ambiguous registered assertion".into());
    }
    Ok(found.pop().unwrap())
}

#[cfg(test)]
mod input_shape_tests {
    use super::*;

    #[test]
    fn same_cfg_helper_cannot_mask_or_supply_registered_assertion() {
        let source = r#"#[cfg(cockpit_verus_negative)]
macro_rules! helper { () => { assert(false); } }
verus! {
    #[cfg(cockpit_verus_negative)]
    fn negative() {
        assert(false);
    }
}"#;
        let cfg = "cockpit_verus_negative";
        let symbol = "fixture::negative";
        let span = exact_registered_assertion(source, cfg, symbol, "assert(false)").unwrap();
        assert_eq!(span.line, 6);
        assert_eq!(span.column, 16);
        let generic = source.replace("fn negative()", "fn negative<T>()");
        let generic_span =
            exact_registered_assertion(&generic, cfg, symbol, "assert(false)").unwrap();
        assert_eq!(
            (generic_span.line, generic_span.column),
            (span.line, span.column)
        );
        let missing = source.replace("        assert(false);", "        assert(true);");
        assert!(exact_registered_assertion(&missing, cfg, symbol, "assert(false)").is_err());
        for decoy in [
            "        assert(true /* assert(false) */);",
            r#"        assert("assert(false)" == "");"#,
        ] {
            let decoy = source.replace("        assert(false);", decoy);
            assert!(exact_registered_assertion(&decoy, cfg, symbol, "assert(false)").is_err());
        }
        let duplicate = source.replace(
            "        assert(false);",
            "        assert(false); assert(false);",
        );
        assert!(exact_registered_assertion(&duplicate, cfg, symbol, "assert(false)").is_err());
        assert!(
            exact_registered_assertion(source, cfg, "fixture::helper", "assert(false)").is_err()
        );
    }

    #[test]
    fn registered_multiline_token_prefix_is_exact_and_does_not_match_string() {
        let multiline = r#"verus! {
    #[cfg(cockpit_verus_negative)]
    fn negative() {
        assert(matches!(planned, ScopeRuleDecision::Compatible)
            && false);
    }
}"#;
        let prefix = "assert(matches!(planned, ScopeRuleDecision::Compatible)";
        assert!(
            exact_registered_assertion(
                multiline,
                "cockpit_verus_negative",
                "fixture::negative",
                prefix
            )
            .is_ok()
        );
        let decoy = multiline.replace(
            "assert(matches!(planned, ScopeRuleDecision::Compatible)",
            r#"assert("assert(matches!(planned, ScopeRuleDecision::Compatible)" == """#,
        );
        assert!(
            exact_registered_assertion(
                &decoy,
                "cockpit_verus_negative",
                "fixture::negative",
                prefix
            )
            .is_err()
        );
    }

    #[test]
    fn formal_input_inventory_distinguishes_projected_flags_from_typed_data() {
        let shapes = parse_input_shapes(
            r#"verus! {
            proof fn projected(a: bool, b: bool) {}
            proof fn typed<T>(wanted: Seq<u8>, observed: Option<T>, current: bool) {}
            proof fn no_input() {}
            #[cfg(cockpit_verus_negative)] proof fn counterexample() { assert(false); }
        }"#,
        )
        .unwrap();
        let projected = &shapes["projected"];
        assert_eq!(projected.kind, ProofKind::Positive);
        assert_eq!(projected.parameter_count, 2);
        assert_eq!(projected.boolean_parameters, ["a", "b"]);
        assert!(projected.projected_boolean_only);
        let typed = &shapes["typed"];
        assert_eq!(typed.parameter_count, 3);
        assert_eq!(typed.boolean_parameters, ["current"]);
        assert!(!typed.projected_boolean_only);
        assert_eq!(shapes["no_input"].parameter_count, 0);
        assert!(!shapes["no_input"].projected_boolean_only);
        assert_eq!(shapes["counterexample"].kind, ProofKind::Counterexample);
    }
}
