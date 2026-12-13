use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;
use syn::{Expr, Item, Stmt, visit::Visit};

use super::cli_workflow_inventory::{exact_native_registered, read};

const RULE: &str = "crates/cockpit-repository/src/archived_reopen/artifact_handoff_rule.rs";
const PROOF: &str = "crates/cockpit-repository/tests/formal/historical_artifact_handoff.rs";
const REOPEN: &str = "crates/cockpit-repository/src/archived_reopen.rs";
const FINISH: &str = "crates/cockpit-repository/src/lifecycle/finish_reopen_predecessor.rs";
const CONTRACTS: &[(&str, &str, usize, usize)] = &[
    (REOPEN, "reopen_with_hook", 2, 0),
    (FINISH, "verified_predecessor", 1, 1),
];
const EVIDENCE: &[(&str, &str)] = &[
    (
        "ci_hci_reopened_finish_legacy",
        "reopened_report_without_exact_current_custody_is_preserved",
    ),
    (
        "ci_hci_reopened_finish_modern",
        "archived_reopen::strict_delegated::tests::modern_reopened_finish_recovers_after_required_verification",
    ),
    (
        "ci_hci_reopened_finish_modern",
        "archived_reopen::strict_delegated::tests::strict_reopen_preserves_archive_when_captured_artifact_changes_after_final_readback",
    ),
    (
        "ci_hci_strict_delegated_reopen_mcp",
        "delegated_reopen_mcp_uses_only_the_host_observer_and_exact_decision_bytes",
    ),
    (
        "ci_hci_delegated_reopen_cli",
        "tests::delegated_reopen_cli_routes_only_the_embedded_authorized_observer",
    ),
];

fn custody_macro(expr: &Expr) -> bool {
    matches!(expr, Expr::Macro(invocation) if invocation.mac.path.segments.last().is_some_and(|segment| segment.ident == "historical_artifact_reusable"))
}

#[derive(Default)]
struct ProtectedUses {
    refusals: usize,
    optional_custody: usize,
}

impl<'ast> Visit<'ast> for ProtectedUses {
    fn visit_expr_if(&mut self, branch: &'ast syn::ExprIf) {
        if matches!(branch.cond.as_ref(), Expr::Unary(negated) if matches!(negated.op, syn::UnOp::Not(_)) && custody_macro(&negated.expr))
            && matches!(
                branch.then_branch.stmts.last(),
                Some(Stmt::Expr(Expr::Return(_), _))
            )
        {
            self.refusals += 1;
        }
        syn::visit::visit_expr_if(self, branch);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "then_some" && custody_macro(&call.receiver) {
            self.optional_custody += 1;
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

fn check_body(source: &str, name: &str, refused: usize, custody: usize) -> Result<()> {
    let file = syn::parse_file(source).context("parse artifact handoff consumer")?;
    let handler = file.items.iter().find_map(|item| match item {
        Item::Fn(function) if function.sig.ident == name => Some(function),
        _ => None,
    });
    let mut observed = ProtectedUses::default();
    if let Some(handler) = handler {
        observed.visit_block(&handler.block);
    }
    ensure!(
        observed.refusals >= refused && observed.optional_custody >= custody,
        "historical artifact handoff guard missing from {name}"
    );
    Ok(())
}

pub(super) fn check(
    repo: &Path,
    manifest: &Value,
    native: &syn::File,
    proofs: &super::cli_workflow_inventory::formal_registration::FormalRegistrations,
) -> Result<()> {
    for &(path, name, refused, custody) in CONTRACTS {
        check_body(&read(repo, path)?, name, refused, custody)?;
    }
    ensure!(
        proofs.contains(PROOF),
        "historical artifact handoff requires a registered Verus proof"
    );
    let rows = manifest["gates"]
        .as_array()
        .context("historical artifact handoff requires gate rows")?;
    for &(id, selector) in EVIDENCE {
        let row = rows.iter().find(|row| row["id"] == id);
        ensure!(
            row.is_some_and(|row| {
                exact_native_registered(native, id, selector, &row["command"])
                    && row["impactInputs"].as_array().is_some_and(|inputs| {
                        [RULE, PROOF, REOPEN, FINISH]
                            .iter()
                            .all(|path| inputs.iter().any(|input| input.as_str() == Some(path)))
                    })
            }),
            "historical artifact handoff requires exact gate and impact bindings: {id}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_handoff_sites_reject_detached_or_missing_guards() {
        for &(path, name, refused, custody) in CONTRACTS {
            let source = read(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .as_path(),
                path,
            )
            .unwrap();
            check_body(&source, name, refused, custody).unwrap();
            let missing = source.replacen(
                "if !historical_artifact_reusable!(",
                "if !detached_custody_rule!(",
                1,
            );
            assert!(
                check_body(&missing, name, refused, custody)
                    .unwrap_err()
                    .to_string()
                    .contains("handoff guard missing")
            );
        }
    }

    #[test]
    fn detached_macro_is_not_an_admission_check() {
        let detached = "fn adopt() -> Option<()> { let _ = historical_artifact_reusable!(true, true, true); Some(()) }";
        assert!(check_body(detached, "adopt", 1, 0).is_err());
    }
    #[test]
    fn production_gate_rejects_an_omitted_evidence_binding() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest_bytes = read(&root, "tests/ci/repository_gate_manifest.json").unwrap();
        let mut manifest: Value = serde_json::from_str(&manifest_bytes).unwrap();
        let check = |manifest: &Value| {
            super::super::cli_workflow_inventory::check_historical_artifact_handoff(&root, manifest)
        };
        check(&manifest).unwrap();
        let rows = manifest["gates"].as_array_mut().unwrap();
        rows.retain(|row| row["id"] != "ci_hci_reopened_finish_modern");
        let refusal = check(&manifest).unwrap_err();
        assert!(
            refusal
                .to_string()
                .contains("requires exact gate and impact bindings: ci_hci_reopened_finish_modern")
        );
    }
}
