use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use syn::{Attribute, Expr, Item, Lit, Meta, Path as SynPath, Token, punctuated::Punctuated};

const SCHEMA: &str = "crates/cockpit-cli/src/dispatch/command_schema.rs";
const BASELINE: &str =
    "crates/cockpit-cli/src/repository_gate_inventory/cli_workflow_legacy_shapes.tsv";
const PROOFS: &str = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_proofs.rs";
const NATIVE: &str = "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/native_gates.rs";
const PREFIX: &str = "cli-workflow-shape|";
const REVIEWED_BASELINE: &str = "5e24f56b027c8ec32c71c60e7d440e6981248d6ccbff6ec7ced5a46a911fd616";

#[path = "cli_workflow_shape_rule.rs"]
mod rule;
use crate::{
    cli_workflow_exact_evidence, cli_workflow_shape_admission, cli_workflow_shape_retirement,
};

type Shapes = BTreeMap<String, String>;

fn digest(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn clap_derive(attrs: &[Attribute], names: &[&str]) -> Result<bool> {
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("derive")) {
        let paths = attr.parse_args_with(Punctuated::<SynPath, Token![,]>::parse_terminated)?;
        if paths.iter().any(|path| {
            path.segments
                .last()
                .is_some_and(|segment| names.iter().any(|name| segment.ident == *name))
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn normalize(attrs: &mut Vec<Attribute>) -> Result<()> {
    let mut normalized = Vec::new();
    for attr in attrs.drain(..) {
        let names = ["arg", "command", "value", "group"];
        if names.iter().any(|name| attr.path().is_ident(name)) {
            let mut controls =
                attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
            controls = controls
                .into_iter()
                .filter(|meta| {
                    ![
                        "about",
                        "long_about",
                        "short_about",
                        "help",
                        "long_help",
                        "before_help",
                        "before_long_help",
                        "after_help",
                        "after_long_help",
                        "help_heading",
                        "display_order",
                    ]
                    .iter()
                    .any(|name| meta.path().is_ident(name))
                })
                .collect();
            if !controls.is_empty() {
                let name = attr.path();
                normalized.push(syn::parse_quote!(#[#name(#controls)]));
            }
        } else if !attr.path().is_ident("doc") && !attr.path().is_ident("derive") {
            normalized.push(attr);
        }
    }
    *attrs = normalized;
    Ok(())
}

fn shape_inventory(source: &str) -> Result<Shapes> {
    let mut shapes = Shapes::new();
    let mut insert = |key: String, tokens: syn::ExprMacro| -> Result<()> {
        ensure!(
            shapes
                .insert(key.clone(), digest(tokens.mac.tokens.to_string()))
                .is_none(),
            "duplicate CLI workflow shape: {key}"
        );
        Ok(())
    };
    for item in syn::parse_file(source)
        .context("parse authoritative CLI workflow schema")?
        .items
    {
        match item {
            Item::Enum(mut item) if clap_derive(&item.attrs, &["Subcommand", "ValueEnum"])? => {
                normalize(&mut item.attrs)?;
                let variants = std::mem::take(&mut item.variants);
                insert(item.ident.to_string(), syn::parse_quote!(shape!(#item)))?;
                for mut variant in variants {
                    normalize(&mut variant.attrs)?;
                    for field in &mut variant.fields {
                        normalize(&mut field.attrs)?;
                    }
                    insert(
                        format!("{}::{}", item.ident, variant.ident),
                        syn::parse_quote!(shape!(#variant)),
                    )?;
                }
            }
            Item::Struct(mut item) if clap_derive(&item.attrs, &["Parser", "Args"])? => {
                normalize(&mut item.attrs)?;
                for field in &mut item.fields {
                    normalize(&mut field.attrs)?;
                }
                insert(item.ident.to_string(), syn::parse_quote!(shape!(#item)))?;
            }
            _ => {}
        }
    }
    ensure!(
        shapes.contains_key("Cli") && shapes.contains_key("CommandKind"),
        "missing authoritative CLI root or command enum"
    );
    Ok(shapes)
}

pub(super) fn read(path: &Path, relative: &str) -> Result<String> {
    fs::read_to_string(path.join(relative))
        .with_context(|| format!("read CLI workflow inventory input: {relative}"))
}

fn baseline(source: &str) -> Result<Shapes> {
    let mut shapes = Shapes::new();
    for line in source.lines() {
        let (key, hash) = line
            .split_once('\t')
            .context("invalid reviewed CLI legacy shape")?;
        ensure!(
            !key.is_empty() && hash.len() == 64 && shapes.insert(key.into(), hash.into()).is_none(),
            "invalid or duplicate reviewed CLI legacy shape: {key}"
        );
    }
    Ok(shapes)
}

fn unreference(expr: &Expr) -> &Expr {
    match expr {
        Expr::Reference(reference) => &reference.expr,
        _ => expr,
    }
}

fn text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(expr) if let Lit::Str(literal) = &expr.lit => Some(literal.value()),
        _ => None,
    }
}

fn array(expr: &Expr) -> Option<&syn::ExprArray> {
    match unreference(expr) {
        Expr::Array(array) => Some(array),
        _ => None,
    }
}

fn const_expr<'a>(file: &'a syn::File, id: &str) -> Option<&'a Expr> {
    file.items.iter().find_map(|item| match item {
        Item::Const(item) if item.ident == id => Some(item.expr.as_ref()),
        _ => None,
    })
}

pub(super) fn proof_registered(file: &syn::File, proof: &str) -> bool {
    const_expr(file, "PROOF_IMPACT")
        .and_then(array)
        .is_some_and(|rows| {
            rows.elems.iter().any(|row| {
                let Expr::Tuple(row) = row else { return false };
                let Some(Expr::Path(reference)) = row.elems.iter().nth(1).map(unreference) else {
                    return false;
                };
                let Some(symbol) = reference.path.get_ident() else {
                    return false;
                };
                let Some(Expr::Struct(proof_spec)) = const_expr(file, &symbol.to_string()) else {
                    return false;
                };
                let field = |name: &str| {
                    proof_spec
                        .fields
                        .iter()
                        .find_map(|field| match &field.member {
                            syn::Member::Named(member) if member == name => text(&field.expr),
                            _ => None,
                        })
                };
                field("path").as_deref() == Some(proof)
                    && ["positive", "negative", "assertion"]
                        .iter()
                        .all(|name| field(name).is_some_and(|value| !value.is_empty()))
            })
        })
}

fn target_name(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(super) fn exact_native_registered(
    file: &syn::File,
    gate: &str,
    selector: &str,
    command: &Value,
) -> bool {
    let Some(command) = command.as_array() else {
        return false;
    };
    let Some(command) = command
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    if !command.starts_with(&["cargo", "test"]) {
        return false;
    }
    let mut segments = command[2..].splitn(2, |arg| *arg == "--");
    let Some(cargo) = segments.next() else {
        return false;
    };
    let Some(args) = segments.next() else {
        return false;
    };
    let mut cargo = cargo.iter().copied();
    let mut locked = false;
    let mut package = false;
    let mut target = false;
    let mut offline = false;
    while let Some(flag) = cargo.next() {
        match flag {
            "--locked" if !locked => locked = true,
            "--offline" if !offline => offline = true,
            "-p" if !package && cargo.next().is_some_and(target_name) => package = true,
            "--lib" if !target => target = true,
            "--test" | "--bin" if !target && cargo.next().is_some_and(target_name) => target = true,
            _ => return false,
        }
    }
    if !(locked && package && target) {
        return false;
    }
    if args.iter().filter(|arg| **arg == "--exact").count() != 1
        || args
            .iter()
            .any(|arg| arg.starts_with('-') && *arg != "--exact")
    {
        return false;
    }
    let selectors = args
        .iter()
        .copied()
        .filter(|arg| *arg != "--exact")
        .collect::<Vec<_>>();
    selectors
        .iter()
        .filter(|candidate| **candidate == selector)
        .count()
        == 1
        && const_expr(file, "GATES")
            .and_then(array)
            .is_some_and(|gates| {
                gates.elems.iter().any(|row| {
                    let Expr::Tuple(row) = row else { return false };
                    row.elems.first().and_then(text).as_deref() == Some(gate)
                        && row
                            .elems
                            .iter()
                            .nth(1)
                            .and_then(array)
                            .and_then(|values| {
                                values.elems.iter().map(text).collect::<Option<Vec<_>>>()
                            })
                            .is_some_and(|registered| registered == selectors)
                })
            })
}

enum Enrollment {
    Current(String),
    Retired { sha: String, exact_evidence: bool },
}

type Enrollments = BTreeMap<String, Enrollment>;

fn gate_enrollments(
    manifest: &Value,
    native: &syn::File,
    proofs: &syn::File,
) -> Result<Enrollments> {
    let mut patterns = Enrollments::new();
    for row in manifest["gates"]
        .as_array()
        .context("CLI workflow requires canonical gate rows")?
    {
        let id = row["id"].as_str().context("missing CLI workflow gate ID")?;
        for entry in row["covers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let Some(entry) = entry.strip_prefix(PREFIX) else {
                continue;
            };
            let [key, shape, selector, proof] = entry
                .split('|')
                .collect::<Vec<_>>()
                .try_into()
                .map_err(|_| anyhow::anyhow!("{id}: invalid CLI workflow registration"))?;
            let retired = shape.strip_prefix("retired:");
            let sha = retired.unwrap_or(shape);
            ensure!(
                sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "{id}: invalid CLI shape digest"
            );
            let native_exact = exact_native_registered(native, id, selector, &row["command"]);
            let formal_registered = proof_registered(proofs, proof);
            let exact_evidence = cli_workflow_exact_evidence!(native_exact, formal_registered);
            ensure!(
                exact_evidence,
                "{id}: CLI workflow {key} requires {}",
                if native_exact {
                    "a registered positive/negative Verus proof"
                } else {
                    "an exact native selector"
                }
            );
            let Some(inputs) = row["impactInputs"].as_array() else {
                bail!("{id}: missing CLI workflow impact inputs")
            };
            ensure!(
                [SCHEMA, proof]
                    .iter()
                    .all(|path| inputs.iter().any(|input| input.as_str() == Some(path))),
                "{id}: CLI workflow {key} must bind authoritative schema and proof inputs"
            );
            ensure!(
                patterns
                    .insert(
                        key.into(),
                        if retired.is_some() {
                            Enrollment::Retired {
                                sha: sha.into(),
                                exact_evidence,
                            }
                        } else {
                            Enrollment::Current(sha.into())
                        }
                    )
                    .is_none(),
                "duplicate CLI workflow enrollment: {key}"
            );
        }
    }
    Ok(patterns)
}

fn check_shapes(
    shapes: &Shapes,
    legacy: &Shapes,
    registered: &Enrollments,
    reviewed: bool,
) -> Result<()> {
    for (key, hash) in shapes {
        let binding = registered.get(key).map(
            |registered| matches!(registered, Enrollment::Current(current) if current == hash),
        );
        ensure!(
            cli_workflow_shape_admission!(reviewed, legacy.get(key) == Some(hash), binding),
            "CLI workflow shape requires exact Gate + Verus enrollment: {key} ({hash})"
        );
    }
    for (key, enrollment) in registered {
        match enrollment {
            Enrollment::Current(_) => ensure!(
                shapes.contains_key(key),
                "registered CLI workflow shape absent: {key}"
            ),
            Enrollment::Retired {
                sha,
                exact_evidence,
            } => ensure!(
                cli_workflow_shape_retirement!(
                    reviewed,
                    !shapes.contains_key(key),
                    legacy.get(key) == Some(sha),
                    *exact_evidence
                ),
                "CLI workflow retirement must name an absent exact reviewed shape: {key}"
            ),
        }
    }
    for key in legacy.keys() {
        ensure!(
            shapes.contains_key(key) || registered.contains_key(key),
            "registered CLI workflow shape absent: {key}; restore it or register exact retired shape evidence"
        );
    }
    Ok(())
}

pub(super) fn check(repo: &Path, manifest: &Value) -> Result<()> {
    let source = read(repo, SCHEMA)?;
    let reviewed = read(repo, BASELINE)?.replace("\r\n", "\n");
    let baseline_reviewed = digest(&reviewed) == REVIEWED_BASELINE;
    ensure!(
        baseline_reviewed,
        "reviewed legacy CLI workflow shapes changed independently of the verifier"
    );
    let native =
        syn::parse_file(&read(repo, NATIVE)?).context("parse exact native gate registrations")?;
    let proofs =
        syn::parse_file(&read(repo, PROOFS)?).context("parse formal proof impact registrations")?;
    check_shapes(
        &shape_inventory(&source)?,
        &baseline(&reviewed)?,
        &gate_enrollments(manifest, &native, &proofs)?,
        baseline_reviewed,
    )
}

pub(super) fn check_historical_artifact_handoff(repo: &Path, manifest: &Value) -> Result<()> {
    let native =
        syn::parse_file(&read(repo, NATIVE)?).context("parse exact native gate registrations")?;
    let proofs =
        syn::parse_file(&read(repo, PROOFS)?).context("parse formal proof impact registrations")?;
    super::historical_artifact_handoff::check(repo, manifest, &native, &proofs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ACTUAL_SCHEMA: &str = include_str!("../dispatch/command_schema.rs");
    const ACTUAL_BASELINE: &str = include_str!("cli_workflow_legacy_shapes.tsv");

    fn reject(repo: &Path, manifest: &Value, expected: &str) {
        let failure = check(repo, manifest).expect_err("candidate should remain unregistered");
        assert!(format!("{failure:#}").contains(expected), "{failure:#}");
    }

    fn write(repo: &Path, relative: &str, data: &str) {
        let path = repo.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    #[test]
    fn authoritative_cli_shape_gate_requires_exact_registrations_for_top_level_and_mode() {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path();
        write(repo, SCHEMA, ACTUAL_SCHEMA);
        write(repo, BASELINE, ACTUAL_BASELINE);
        let runtime_source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let native = read(&runtime_source, NATIVE).unwrap();
        let native_declaration = "const GATES: &[(&str, &[&str])] = &[";
        assert!(native.contains(native_declaration));
        write(
            repo,
            NATIVE,
            &native.replacen(
                native_declaration,
                &format!(
                    r#"{native_declaration}
                    ("ci_hci_synthetic_cli_shape", &["native_test", "read_only_control"]),"#
                ),
                1,
            ),
        );
        let proof = "crates/cockpit-repository/tests/formal/fixture.rs";
        let proof_impact = "const PROOF_IMPACT: &[(&str, &ProofRegistration, &[&str])] = &[";
        let registered_proofs = read(&runtime_source, PROOFS).unwrap();
        assert!(registered_proofs.contains(proof_impact));
        let proof_registration = format!(
            r#"{}
            const FIXTURE: ProofRegistration = ProofRegistration {{
                path: "{proof}", positive: "fixture::covered",
                negative: "fixture::wrong", assertion: "assert(allowed)",
            }};
        "#,
            registered_proofs.replacen(
                proof_impact,
                &format!(r#"{proof_impact}("fixture", &FIXTURE, &["{SCHEMA}"]),"#),
                1,
            ),
        );
        write(repo, PROOFS, &proof_registration);
        let current_enrollment: Value = serde_json::from_str(
            &read(&runtime_source, "tests/ci/repository_gate_manifest.json").unwrap(),
        )
        .unwrap();
        let with_gate = |gate| {
            let mut manifest = current_enrollment.clone();
            manifest["gates"].as_array_mut().unwrap().push(gate);
            manifest
        };
        check(repo, &current_enrollment).unwrap();
        let read_only_help = ACTUAL_SCHEMA.replacen(
            "Inspect repository identity, integration and Runtime capabilities without modifying them",
            "Read-only report about repository identity",
            1,
        );
        assert_ne!(read_only_help, ACTUAL_SCHEMA);
        write(repo, SCHEMA, &read_only_help);
        check(repo, &current_enrollment).unwrap();

        let added = ACTUAL_SCHEMA.replacen(
            "enum CommandKind {",
            "enum CommandKind { SyntheticMarker,",
            1,
        );
        let modified = ACTUAL_SCHEMA.replacen(
            "    Inspect {",
            "    Inspect { #[arg(long)] simulate: bool,",
            1,
        );
        for (changed, key) in [
            (added, "CommandKind::SyntheticMarker"),
            (modified, "CommandKind::Inspect"),
        ] {
            assert_ne!(changed, ACTUAL_SCHEMA);
            write(repo, SCHEMA, &changed);
            reject(repo, &current_enrollment, key);
            let hash = shape_inventory(&changed).unwrap().remove(key).unwrap();
            let mut enrolled = with_gate(json!({
                "id": "ci_hci_synthetic_cli_shape",
                "covers": [format!("{PREFIX}{key}|{hash}|native_test|{proof}")],
                "command": ["cargo", "test", "--locked", "-p", "cockpit-cli", "--lib", "--",
                    "native_test", "read_only_control", "--exact"],
                "impactInputs": [SCHEMA, proof]
            }));
            let synthetic_index = enrolled["gates"].as_array().unwrap().len() - 1;
            check(repo, &enrolled).unwrap();

            enrolled["gates"][synthetic_index]["command"]
                .as_array_mut()
                .unwrap()
                .insert(3, json!("--no-run"));
            reject(repo, &enrolled, "requires an exact native selector");
            enrolled["gates"][synthetic_index]["command"]
                .as_array_mut()
                .unwrap()
                .remove(3);
            enrolled["gates"][synthetic_index]["command"][8] = json!("unregistered_other_selector");
            reject(repo, &enrolled, "requires an exact native selector");
            enrolled["gates"][synthetic_index]["command"][8] = json!("read_only_control");
            write(
                repo,
                PROOFS,
                &proof_registration.replace("&FIXTURE,", "&NOT_ENROLLED,"),
            );
            reject(
                repo,
                &enrolled,
                "requires a registered positive/negative Verus proof",
            );
            write(repo, PROOFS, &proof_registration);
            enrolled["gates"][synthetic_index]["impactInputs"] = json!([proof]);
            reject(
                repo,
                &enrolled,
                "must bind authoritative schema and proof inputs",
            );

            write(repo, BASELINE, &format!("{ACTUAL_BASELINE}{key}\t{hash}\n"));
            reject(
                repo,
                &current_enrollment,
                "reviewed legacy CLI workflow shapes changed",
            );
            write(repo, BASELINE, ACTUAL_BASELINE);
        }

        let key = "CommandKind::Inspect";
        let mut parsed = syn::parse_file(ACTUAL_SCHEMA).unwrap();
        for item in &mut parsed.items {
            if let Item::Enum(item) = item
                && item.ident == "CommandKind"
            {
                item.variants = std::mem::take(&mut item.variants)
                    .into_iter()
                    .filter(|variant| variant.ident != "Inspect")
                    .collect();
            }
        }
        let removed: syn::ExprMacro = syn::parse_quote!(shape!(#parsed));
        write(repo, SCHEMA, &removed.mac.tokens.to_string());
        reject(
            repo,
            &current_enrollment,
            "restore it or register exact retired shape evidence",
        );
        let known_hash = baseline(ACTUAL_BASELINE).unwrap().remove(key).unwrap();
        let retired = |key: &str, hash: &str| {
            with_gate(json!({
                "id": "ci_hci_synthetic_cli_shape",
                "covers": [format!("{PREFIX}{key}|retired:{hash}|native_test|{proof}")],
                "command": ["cargo", "test", "--locked", "-p", "cockpit-cli", "--lib", "--",
                    "native_test", "read_only_control", "--exact"],
                "impactInputs": [SCHEMA, proof]
            }))
        };
        check(repo, &retired(key, &known_hash)).unwrap();
        reject(
            repo,
            &retired("CommandKind::NeverKnown", &known_hash),
            "must name an absent exact reviewed shape",
        );
        reject(
            repo,
            &retired(key, &"f".repeat(64)),
            "must name an absent exact reviewed shape",
        );
        write(repo, SCHEMA, ACTUAL_SCHEMA);
        reject(
            repo,
            &retired(key, &known_hash),
            "requires exact Gate + Verus enrollment",
        );
    }
}
