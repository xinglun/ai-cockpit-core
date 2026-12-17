use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::process::Output;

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
}

impl ValidatedProofResult {
    pub(super) fn into_formal_report(self) -> Value {
        json!({
            "results": self.verification_results,
            "verifier": self.verifier,
            "expectedAssertionRejected": self.verdict == ProofExpectation::RegisteredAssertionRejected,
        })
    }
}

pub(super) fn validate(
    output: &Output,
    expectation: ProofExpectation,
    expected_verifier: ExpectedVerifier<'_>,
    proof: &ProofRegistration,
    additional_positives: impl IntoIterator<Item = &'static str>,
) -> Result<ValidatedProofResult> {
    let diagnostic = String::from_utf8_lossy(&output.stderr);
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
            && result["verified"]
                .as_u64()
                .is_some_and(|verified| verified > 0)
            && json["func-details"].get(proof.positive).is_some(),
        "missing exact governance proof verification for {}: {diagnostic}",
        proof.path
    );
    if expectation == ProofExpectation::RegisteredAssertionRejected {
        ensure!(
            output.status.code() == Some(1)
                && result["success"] == false
                && result["errors"] == 1
                && json["func-details"].get(proof.negative).is_some()
                && diagnostic.contains("error: assertion failed")
                && diagnostic.contains(proof.assertion),
            "the deliberate contradiction for {} was not rejected at its assertion: {diagnostic}",
            proof.path
        );
    } else {
        ensure!(
            output.status.success() && result["success"] == true && result["errors"] == 0,
            "governance proof failed: {diagnostic}"
        );
        for positive in additional_positives {
            ensure!(
                json["func-details"][positive].is_object(),
                "missing exact positive governance theorem {} in {}",
                positive,
                proof.path
            );
        }
    }
    Ok(ValidatedProofResult {
        verification_results: result.clone(),
        verifier: version.clone(),
        verdict: expectation,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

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
                "success": positive, "verified": 2, "errors": if positive { 0 } else { 1 },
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
                status: ExitStatus::from_raw(raw_exit),
                stdout: serde_json::to_vec(report).unwrap(),
                stderr: stderr.as_bytes().to_vec(),
            },
            expectation,
            PROFILE,
            registration,
            [ADDITIONAL.positive],
        )
        .map(ValidatedProofResult::into_formal_report)
    }

    fn formal_wire(report: &Value, expected_rejection: bool) -> Value {
        json!({
            "results": report["verification-results"],
            "verifier": report["verus"],
            "expectedAssertionRejected": expected_rejection,
        })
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
            formal_wire(&positive, false)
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
            let diagnostic = format!("error: assertion failed\n{}", registration.assertion);
            assert_eq!(
                parse(
                    &negative,
                    256,
                    &diagnostic,
                    ProofExpectation::RegisteredAssertionRejected,
                    registration
                )
                .unwrap(),
                formal_wire(&negative, true)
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
        let diagnostic = format!("error: assertion failed\n{}", ADDITIONAL.assertion);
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
            status: ExitStatus::from_raw(0),
            stdout: b"{".to_vec(),
            stderr: Vec::new(),
        };
        assert!(
            validate(
                &output,
                ProofExpectation::VerifiedWholeCrate,
                PROFILE,
                &PROOF,
                []
            )
            .unwrap_err()
            .to_string()
            .starts_with("no Verus verification result")
        );
    }
}
