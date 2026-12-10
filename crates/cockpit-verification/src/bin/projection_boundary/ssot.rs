use cockpit_verification::{
    gate_plan::GateManifest,
    incremental_impact::{
        ChangeKind, ChangedPath, GateInputs, SelectionMode, select_development_gates,
    },
};
use proc_macro2::{TokenStream, TokenTree};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{
    Arm, Expr, Ident, Lit, LitStr, Pat, Token, parse::Parser, punctuated::Punctuated, visit::Visit,
};

const PROTOCOL: &str = "crates/cockpit-protocol/src/resource_finalization.rs";
const PROJECTIONS: &[&str] = &[
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/outcome_render/presentation.rs",
    "crates/cockpit-repository/src/status_projection.rs",
];

const CONTRACT: &str = "crates/cockpit-protocol/src/work_item_contract.rs";
const ARCHIVE_INPUTS: &[(&str, &[&str])] = &[
    ("ci_hci_ordinary_archive_manifest_origin", &[CONTRACT]),
    ("ci_hci_protected_archive_historical_authority", &[CONTRACT]),
    (
        "ci_hci_historical_material_finalization_advisory",
        &[
            CONTRACT,
            "crates/cockpit-repository/src/material_review.rs",
            "crates/cockpit-repository/src/material_source_inventory.rs",
        ],
    ),
];

struct WireCodes {
    variants: BTreeSet<String>,
    names: BTreeSet<String>,
    historical_reasons: BTreeSet<String>,
}

fn read_rust(root: &Path, path: &str) -> Result<syn::File, String> {
    syn::parse_file(&super::read(root, path)?).map_err(|error| format!("{path}: {error}"))
}

fn wire_codes(protocol: &syn::File) -> Result<WireCodes, String> {
    let mut definitions = protocol.items.iter().filter_map(|item| match item {
        syn::Item::Macro(item) if item.mac.path.is_ident("finalization_error_codes") => {
            Some(item.mac.tokens.clone())
        }
        _ => None,
    });
    let tokens = definitions
        .next()
        .ok_or("missing protocol FinalizationErrorCode declaration")?;
    if definitions.next().is_some() {
        return Err("multiple protocol FinalizationErrorCode declarations".into());
    }
    let entry = |input: syn::parse::ParseStream<'_>| -> syn::Result<(Ident, LitStr)> {
        let variant = input.parse()?;
        input.parse::<Token![=>]>()?;
        Ok((variant, input.parse()?))
    };
    let mut codes = WireCodes {
        variants: BTreeSet::new(),
        names: BTreeSet::new(),
        historical_reasons: BTreeSet::new(),
    };
    for (variant, name) in (|input: syn::parse::ParseStream<'_>| {
        Punctuated::<_, Token![,]>::parse_terminated_with(input, entry)
    })
    .parse2(tokens)
    .map_err(|error| format!("invalid protocol FinalizationErrorCode declaration: {error}"))?
    {
        let variant = variant.to_string();
        let name = name.value();
        if !codes.variants.insert(variant.clone()) || !codes.names.insert(name.clone()) {
            return Err(format!(
                "duplicate protocol FinalizationErrorCode variant or wire name: {variant} / {name}"
            ));
        }
        if matches!(
            variant.as_str(),
            "HistoricalMaterialRecipeUnsupported" | "HistoricalArchiveAuthorityUnavailable"
        ) {
            codes.historical_reasons.insert(name);
        }
    }
    if codes.historical_reasons.len() != 2 {
        return Err("missing historical FinalizationErrorCode variants".into());
    }
    Ok(codes)
}

fn string(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(expr) => match &expr.lit {
            Lit::Str(text) => Some(text.value()),
            _ => None,
        },
        Expr::Block(expr) => match expr.block.stmts.as_slice() {
            [syn::Stmt::Expr(expr, None)] => string(expr),
            _ => None,
        },
        Expr::Paren(expr) => string(&expr.expr),
        _ => None,
    }
}

impl WireCodes {
    fn variant_path(&self, path: &syn::Path) -> bool {
        let mut segments = path.segments.iter().rev();
        matches!(
            (segments.next(), segments.next()),
            (Some(variant), Some(owner))
                if owner.ident == "FinalizationErrorCode"
                    && self.variants.contains(&variant.ident.to_string())
        )
    }

    fn variant_expr(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Path(expr) => self.variant_path(&expr.path),
            Expr::Call(expr) if matches!(expr.func.as_ref(), Expr::Path(path) if path.path.segments.last().is_some_and(|part| part.ident == "Some")) => {
                expr.args
                    .first()
                    .is_some_and(|expr| self.variant_expr(expr))
            }
            Expr::Block(expr) => match expr.block.stmts.as_slice() {
                [syn::Stmt::Expr(expr, None)] => self.variant_expr(expr),
                _ => false,
            },
            Expr::Paren(expr) => self.variant_expr(&expr.expr),
            _ => false,
        }
    }

    fn literal_to_variant(&self, pattern: &Pat) -> bool {
        match pattern {
            Pat::Lit(lit) => {
                matches!(&lit.lit, Lit::Str(text) if self.names.contains(&text.value()))
            }
            Pat::Or(patterns) => patterns
                .cases
                .iter()
                .any(|pattern| self.literal_to_variant(pattern)),
            Pat::Paren(pattern) => self.literal_to_variant(&pattern.pat),
            _ => false,
        }
    }

    fn variant_to_literal(&self, pattern: &Pat) -> bool {
        match pattern {
            Pat::Path(path) => self.variant_path(&path.path),
            Pat::Or(patterns) => patterns
                .cases
                .iter()
                .any(|pattern| self.variant_to_literal(pattern)),
            Pat::Paren(pattern) => self.variant_to_literal(&pattern.pat),
            _ => false,
        }
    }
}

struct Projection<'a> {
    codes: &'a WireCodes,
    duplicated_mapping: bool,
    duplicated_reason: Option<String>,
}

impl Projection<'_> {
    fn literal(&mut self, text: &LitStr) {
        let value = text.value();
        if self.codes.historical_reasons.contains(&value) {
            self.duplicated_reason = Some(value);
        }
    }

    fn tokens(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Group(group) => self.tokens(group.stream()),
                TokenTree::Literal(literal) => {
                    if let Ok(text) =
                        syn::parse2::<LitStr>(TokenStream::from(TokenTree::Literal(literal)))
                    {
                        self.literal(&text);
                    }
                }
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Projection<'_> {
    fn visit_arm(&mut self, arm: &'ast Arm) {
        if (self.codes.literal_to_variant(&arm.pat) && self.codes.variant_expr(&arm.body))
            || (self.codes.variant_to_literal(&arm.pat)
                && string(&arm.body).is_some_and(|value| self.codes.names.contains(&value)))
        {
            self.duplicated_mapping = true;
        }
        syn::visit::visit_arm(self, arm);
    }

    fn visit_lit_str(&mut self, text: &'ast LitStr) {
        self.literal(text);
    }

    fn visit_macro(&mut self, item: &'ast syn::Macro) {
        self.tokens(item.tokens.clone());
        syn::visit::visit_macro(self, item);
    }
}

fn check_projection(root: &Path, path: &str, codes: &WireCodes) -> Result<(), String> {
    let mut projection = Projection {
        codes,
        duplicated_mapping: false,
        duplicated_reason: None,
    };
    projection.visit_file(&read_rust(root, path)?);
    if projection.duplicated_mapping {
        return Err(format!(
            "{path}: competing FinalizationErrorCode wire mapping; use the protocol conversion"
        ));
    }
    if let Some(reason) = projection.duplicated_reason {
        return Err(format!(
            "{path}: competing FinalizationErrorCode historical reason {reason:?}; use the protocol projection"
        ));
    }
    Ok(())
}

fn check_archive_inputs(root: &Path) -> Result<(), String> {
    let manifest_path = "tests/ci/repository_gate_manifest.json";
    let manifest: GateManifest = serde_json::from_str(&super::read(root, manifest_path)?)
        .map_err(|error| format!("{manifest_path}: {error}"))?;
    for (id, required) in ARCHIVE_INPUTS {
        let mut matching = manifest.gates.iter().filter(|gate| gate.id == *id);
        let gate = matching
            .next()
            .ok_or_else(|| format!("{manifest_path}: missing archive gate {id}"))?;
        if matching.next().is_some() || gate.category != "ci" {
            return Err(format!("{manifest_path}: invalid archive gate {id}"));
        }
        let input = GateInputs {
            id: gate.id.clone(),
            input_patterns: gate.impact_inputs.clone().unwrap_or_default(),
            depends_on: Vec::new(),
            always_run: false,
        };
        for path in *required {
            let metadata = fs::symlink_metadata(root.join(path))
                .map_err(|error| format!("{path}: {error}"))?;
            if !metadata.is_file() {
                return Err(format!("{path}: expected regular archive input"));
            }
            let selected = select_development_gates(
                std::slice::from_ref(&input),
                &[ChangedPath {
                    path: (*path).into(),
                    kind: ChangeKind::Modified,
                }],
                false,
            );
            if selected.mode != SelectionMode::Incremental || selected.gate_ids != [*id] {
                return Err(format!("{manifest_path}: {id} does not cover {path}"));
            }
        }
    }
    Ok(())
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    let codes = wire_codes(&read_rust(root, PROTOCOL)?)?;
    for path in PROJECTIONS {
        check_projection(root, path, &codes)?;
    }
    check_archive_inputs(root)
}
