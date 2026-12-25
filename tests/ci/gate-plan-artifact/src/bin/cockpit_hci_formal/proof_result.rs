use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::process::Output;

#[path = "../../../../../../crates/cockpit-protocol/src/strict_json.rs"]
pub(super) mod strict_json;

#[path = "proof_assertion_span.rs"]
mod proof_assertion_span;

#[cfg(test)]
pub(super) fn has_registered_assertion(source: &str, cfg: &str, proof: &ProofRegistration) -> bool {
    proof_assertion_span::has_registered_assertion(source, cfg, proof)
}

#[cfg(test)]
pub(super) fn fixture_diagnostic(source: &str, cfg: &str, proof: &ProofRegistration) -> String {
    proof_assertion_span::fixture_diagnostic(source, cfg, proof)
}

pub(super) struct ProofRegistration {
    pub(super) path: &'static str,
    pub(super) positive: &'static str,
    pub(super) negative: &'static str,
    pub(super) assertion: &'static str,
}

pub(super) struct ExpectedVerifier<'a> {
    pub(super) version: &'a str,
    pub(super) commit: &'a str,
    pub(super) os: &'a str,
    pub(super) toolchain: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProofExpectation {
    VerifiedWholeCrate,
    RegisteredAssertionRejected,
}

#[derive(Debug)]
pub(super) struct ValidatedProofResult {
    verification_results: Value,
    verifier: Value,
    verdict: ProofExpectation,
    object_receipt: Value,
}

impl ValidatedProofResult {
    pub(super) fn into_formal_report(self) -> Value {
        json!({
            "results": self.verification_results,
            "verifier": self.verifier,
            "expectedAssertionRejected": self.verdict == ProofExpectation::RegisteredAssertionRejected,
            "objectReceipt": self.object_receipt,
        })
    }
}

pub(super) fn validate<'a>(
    output: &Output,
    expectation: ProofExpectation,
    expected_verifier: ExpectedVerifier<'_>,
    proof: &ProofRegistration,
    proof_source: &str,
    negative_cfg: Option<&str>,
    additional_positives: impl IntoIterator<Item = &'a str>,
) -> Result<ValidatedProofResult> {
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    strict_json::reject_duplicate_json_keys(&output.stdout)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("no Verus verification result: {diagnostic}"))?;
    let json: Value = serde_json::from_slice(&output.stdout)
        .with_context(|| format!("no Verus verification result: {diagnostic}"))?;
    let version = &json["verus"];
    ensure!(
        version["version"] == expected_verifier.version
            && version["commit"] == expected_verifier.commit
            && version["platform"]["os"] == expected_verifier.os
            && version["platform"]["arch"] == "x86_64"
            && version["toolchain"]
                .as_str()
                .and_then(|name| name.split_ascii_whitespace().next())
                == Some(expected_verifier.toolchain),
        "wrong Verus version, platform, or Rust toolchain"
    );
    let result = &json["verification-results"];
    ensure!(
        result["is-verifying-entire-crate"] == true
            && result["encountered-vir-error"] == false
            && result["encountered-error"]
                == (expectation == ProofExpectation::RegisteredAssertionRejected)
            && result["verified"]
                .as_u64()
                .is_some_and(|verified| verified > 0)
            && json["func-details"][proof.positive].is_object(),
        "missing exact governance proof verification for {}: {diagnostic}",
        proof.path
    );
    let mut verified_symbols = BTreeSet::new();
    if expectation == ProofExpectation::RegisteredAssertionRejected {
        ensure!(
            output.status.code() == Some(1)
                && result["success"] == false
                && result["errors"] == 1
                && json["func-details"][proof.negative].is_object()
                && negative_cfg.is_some_and(|cfg| proof_assertion_span::matches(
                    &diagnostic,
                    proof_source,
                    cfg,
                    proof,
                )),
            "the deliberate contradiction for {} was not rejected at its assertion: {diagnostic}",
            proof.path
        );
    } else {
        ensure!(
            output.status.success() && result["success"] == true && result["errors"] == 0,
            "governance proof failed: {diagnostic}"
        );
        verified_symbols.insert(proof.positive.to_owned());
        for positive in additional_positives {
            ensure!(
                json["func-details"][positive].is_object(),
                "missing exact positive governance theorem {} in {}",
                positive,
                proof.path
            );
            verified_symbols.insert(positive.to_owned());
        }
    }
    let rejected = expectation == ProofExpectation::RegisteredAssertionRejected;
    let object_receipt = json!({
        "presentPositiveOrSpecSymbols": verified_symbols,
        "rejectedSymbol": rejected.then_some(proof.negative),
        "expectedAssertion": rejected.then_some(proof.assertion),
        "stdoutSha256": format!("sha256:{:x}", Sha256::digest(&output.stdout)),
        "stderrSha256": format!("sha256:{:x}", Sha256::digest(&output.stderr)),
    });
    Ok(ValidatedProofResult {
        verification_results: result.clone(),
        verifier: version.clone(),
        verdict: expectation,
        object_receipt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;
    use std::process::ExitStatus;

    fn fixture_status(raw: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            ExitStatus::from_raw(raw)
        }
        #[cfg(windows)]
        {
            ExitStatus::from_raw((raw >> 8) as u32)
        }
    }

    const PROFILE: ExpectedVerifier<'static> = ExpectedVerifier {
        version: "fixture-verus",
        commit: "fixture-source-revision",
        os: "linux",
        toolchain: "fixture-host-toolchain",
    };
    const PROOF: ProofRegistration = ProofRegistration {
        path: "fixture/formal.rs",
        positive: "sample::validated",
        negative: "sample::contradiction",
        assertion: "assert(sample_condition)",
    };
    const SOURCE: &str = r#"verus! {
    #[cfg(cockpit_verus_negative)]
    fn contradiction() {
        assert(sample_condition);
    }
    #[cfg(cockpit_verus_negative_additional)]
    fn additional_contradiction() {
        assert(additional_sample_condition);
    }
    fn other() {
        assert(sample_condition);
    }
}"#;
    const ADDITIONAL: ProofRegistration = ProofRegistration {
        path: PROOF.path,
        positive: "sample::additional_validated",
        negative: "sample::additional_contradiction",
        assertion: "assert(additional_sample_condition)",
    };

    fn report(positive: bool) -> Value {
        json!({
            "verus": {
                "version": PROFILE.version, "commit": PROFILE.commit,
                "platform": {"os": PROFILE.os, "arch": "x86_64"},
                "toolchain": format!("{} fixture second token", PROFILE.toolchain)
            },
            "verification-results": {
                "is-verifying-entire-crate": true, "encountered-vir-error": false,
                "encountered-error": !positive, "success": positive, "verified": 2, "errors": if positive { 0 } else { 1 },
            },
            "func-details": {
                (PROOF.positive): {},
                (PROOF.negative): {},
                (ADDITIONAL.positive): {},
                (ADDITIONAL.negative): {},
            },
        })
    }

    fn parse(
        report: &Value,
        raw_exit: i32,
        stderr: &str,
        expectation: ProofExpectation,
        registration: &ProofRegistration,
    ) -> Result<Value> {
        validate(
            &Output {
                status: fixture_status(raw_exit),
                stdout: serde_json::to_vec(report).unwrap(),
                stderr: stderr.as_bytes().to_vec(),
            },
            expectation,
            PROFILE,
            registration,
            SOURCE,
            (expectation == ProofExpectation::RegisteredAssertionRejected)
                .then_some(cfg(registration)),
            [ADDITIONAL.positive],
        )
        .map(ValidatedProofResult::into_formal_report)
    }

    fn cfg(registration: &ProofRegistration) -> &'static str {
        if registration.negative == PROOF.negative {
            "cockpit_verus_negative"
        } else {
            "cockpit_verus_negative_additional"
        }
    }

    fn formal_wire(
        report: &Value,
        expected_rejection: bool,
        registration: &ProofRegistration,
        stderr: &str,
    ) -> Value {
        let mut symbols = BTreeSet::new();
        if !expected_rejection {
            symbols.insert(registration.positive);
            symbols.insert(ADDITIONAL.positive);
        }
        json!({
            "results": report["verification-results"],
            "verifier": report["verus"],
            "expectedAssertionRejected": expected_rejection,
            "objectReceipt": {
                "presentPositiveOrSpecSymbols": symbols,
                "rejectedSymbol": expected_rejection.then_some(registration.negative),
                "expectedAssertion": expected_rejection.then_some(registration.assertion),
                "stdoutSha256": format!("sha256:{:x}", Sha256::digest(serde_json::to_vec(report).unwrap())),
                "stderrSha256": format!("sha256:{:x}", Sha256::digest(stderr.as_bytes())),
            },
        })
    }

    #[test]
    fn actual_verifier_status_and_unambiguous_json_are_required() {
        let mut positive = report(true);
        positive["verification-results"]["encountered-error"] = json!(true);
        assert!(
            parse(
                &positive,
                0,
                "",
                ProofExpectation::VerifiedWholeCrate,
                &PROOF
            )
            .is_err()
        );
        let mut negative = report(false);
        negative["verification-results"]["encountered-error"] = json!(false);
        let diagnostic = fixture_diagnostic(SOURCE, cfg(&PROOF), &PROOF);
        assert!(
            parse(
                &negative,
                1 << 8,
                &diagnostic,
                ProofExpectation::RegisteredAssertionRejected,
                &PROOF
            )
            .is_err()
        );
        let raw = serde_json::to_string(&report(true))
            .unwrap()
            .replace("\"success\":true", "\"success\":true,\"success\":true");
        assert!(
            validate(
                &Output {
                    status: fixture_status(0),
                    stdout: raw.into_bytes(),
                    stderr: Vec::new()
                },
                ProofExpectation::VerifiedWholeCrate,
                PROFILE,
                &PROOF,
                SOURCE,
                None,
                [ADDITIONAL.positive]
            )
            .is_err()
        );
    }

    #[test]
    fn helper_preserves_formal_positive_wire_and_requires_whole_crate_and_every_theorem() {
        let positive = report(true);
        assert_eq!(
            parse(
                &positive,
                0,
                "",
                ProofExpectation::VerifiedWholeCrate,
                &PROOF
            )
            .unwrap(),
            formal_wire(&positive, false, &PROOF, "")
        );
        for (field, value) in [
            ("is-verifying-entire-crate", json!(false)),
            ("encountered-vir-error", json!(true)),
            ("verified", json!(0)),
            ("success", json!(false)),
            ("errors", json!(1)),
        ] {
            let mut malformed = positive.clone();
            malformed["verification-results"][field] = value;
            assert!(
                parse(
                    &malformed,
                    0,
                    "",
                    ProofExpectation::VerifiedWholeCrate,
                    &PROOF
                )
                .is_err(),
                "{field}"
            );
        }
        let mut missing_primary = positive.clone();
        missing_primary["func-details"]
            .as_object_mut()
            .unwrap()
            .remove(PROOF.positive);
        assert!(
            parse(
                &missing_primary,
                0,
                "",
                ProofExpectation::VerifiedWholeCrate,
                &PROOF
            )
            .is_err()
        );
        let mut missing_extra = positive.clone();
        missing_extra["func-details"][ADDITIONAL.positive] = json!(null);
        assert_eq!(
            parse(
                &missing_extra,
                0,
                "",
                ProofExpectation::VerifiedWholeCrate,
                &PROOF
            )
            .unwrap_err()
            .to_string(),
            format!(
                "missing exact positive governance theorem {} in {}",
                ADDITIONAL.positive, PROOF.path
            )
        );
    }

    #[test]
    fn helper_preserves_each_registered_negative_and_rejects_crossed_or_tool_failure() {
        let negative = report(false);
        for registration in [&PROOF, &ADDITIONAL] {
            let diagnostic = fixture_diagnostic(SOURCE, cfg(registration), registration);
            assert_eq!(
                parse(
                    &negative,
                    256,
                    &diagnostic,
                    ProofExpectation::RegisteredAssertionRejected,
                    registration
                )
                .unwrap(),
                formal_wire(&negative, true, registration, &diagnostic)
            );
            for (raw_exit, stderr) in [
                (0, diagnostic.as_str()),
                (512, diagnostic.as_str()),
                (256, "error: assertion failed\nassert(wrong)"),
                (256, registration.assertion),
            ] {
                assert!(
                    parse(
                        &negative,
                        raw_exit,
                        stderr,
                        ProofExpectation::RegisteredAssertionRejected,
                        registration
                    )
                    .is_err()
                );
            }
            let mut missing = negative.clone();
            missing["func-details"]
                .as_object_mut()
                .unwrap()
                .remove(registration.negative);
            assert!(
                parse(
                    &missing,
                    256,
                    &diagnostic,
                    ProofExpectation::RegisteredAssertionRejected,
                    registration
                )
                .is_err()
            );
            let mut wrong_count = negative.clone();
            wrong_count["verification-results"]["errors"] = json!(2);
            assert!(
                parse(
                    &wrong_count,
                    256,
                    &diagnostic,
                    ProofExpectation::RegisteredAssertionRejected,
                    registration
                )
                .is_err()
            );
        }
        let diagnostic = fixture_diagnostic(SOURCE, cfg(&ADDITIONAL), &ADDITIONAL);
        assert!(
            parse(
                &negative,
                256,
                &diagnostic,
                ProofExpectation::RegisteredAssertionRejected,
                &PROOF
            )
            .is_err()
        );
    }

    #[test]
    fn same_assertion_at_an_unrelated_diagnostic_span_cannot_certify_counterexample() {
        let negative = report(false);
        for diagnostic in [
            "error: assertion failed\n --> fixture/other.rs:4:16\n  |\n4 |         assert(sample_condition);\n  |        ^ assertion failed",
            "error: assertion failed\n --> fixture/formal.rs:11:16\n  |\n11 |         assert(sample_condition);\n  |        ^ assertion failed",
            "error: assertion failed\n --> fixture/formal.rs:4:1\n  |\n4 |         assert(sample_condition);\n  |        ^ assertion failed",
        ] {
            assert!(
                parse(
                    &negative,
                    256,
                    diagnostic,
                    ProofExpectation::RegisteredAssertionRejected,
                    &PROOF,
                )
                .is_err(),
                "unrelated span certified the registered counterexample: {diagnostic}",
            );
        }
    }

    #[test]
    fn helper_refuses_wrong_pinned_verifier_and_malformed_capture() {
        let positive = report(true);
        assert!(
            parse(
                &positive,
                0,
                "",
                ProofExpectation::VerifiedWholeCrate,
                &PROOF
            )
            .is_ok()
        );
        for field in ["version", "commit", "toolchain"] {
            let mut changed = positive.clone();
            changed["verus"][field] = json!("wrong");
            assert_eq!(
                parse(
                    &changed,
                    0,
                    "",
                    ProofExpectation::VerifiedWholeCrate,
                    &PROOF
                )
                .unwrap_err()
                .to_string(),
                "wrong Verus version, platform, or Rust toolchain"
            );
        }
        let mut architecture = positive.clone();
        architecture["verus"]["platform"]["arch"] = json!("aarch64");
        assert!(
            parse(
                &architecture,
                0,
                "",
                ProofExpectation::VerifiedWholeCrate,
                &PROOF
            )
            .is_err()
        );
        let output = Output {
            status: fixture_status(0),
            stdout: b"{".to_vec(),
            stderr: Vec::new(),
        };
        assert!(
            validate(
                &output,
                ProofExpectation::VerifiedWholeCrate,
                PROFILE,
                &PROOF,
                SOURCE,
                None,
                []
            )
            .unwrap_err()
            .to_string()
            .starts_with("no Verus verification result")
        );
    }
}
