use cockpit_core::{Digest, file_size_policy::FileSizeDisposition};
use cockpit_protocol::{RepositoryFileSizeFinding, RepositoryFileSizeReport};
use serde_json::{Value, json};
use std::fmt::Write;

fn empty_report() -> RepositoryFileSizeReport {
    RepositoryFileSizeReport {
        candidate: "sample-new".into(),
        comparison_base: "sample-old".into(),
        policy_digest: Digest::sha256_bytes(b"sample-policy"),
        unavailable: None,
        blocked: 0,
        warnings: 0,
        advisory_red: 0,
        grandfathered: 0,
        findings: Vec::new(),
    }
}

fn empty_json() -> Value {
    json!({
        "candidate": "sample-new",
        "comparisonBase": "sample-old",
        "policyDigest": "sha256:ddaec80166e494c3f6b160d8de0e69fd515c844aa66ab4c8cc167a50a8c0ad16",
        "blocked": 0,
        "warnings": 0,
        "advisoryRed": 0,
        "grandfathered": 0,
        "findings": [],
    })
}

fn assert_readback(report: &RepositoryFileSizeReport, expected: Value, text: &str) {
    let encoded = serde_json::to_value(report).unwrap();
    assert_eq!(encoded, expected);
    let decoded: RepositoryFileSizeReport = serde_json::from_value(encoded).unwrap();
    assert_eq!(&decoded, report);
    assert_eq!(decoded.to_string(), text);
}

#[test]
fn complete_empty_report_keeps_comparison_identity() {
    assert_readback(
        &empty_report(),
        empty_json(),
        "file-size check: 0 warnings, 0 reported red, 0 existing debt; not blocked",
    );
}

#[test]
fn unavailable_report_preserves_reason_without_finding_claims() {
    let report = RepositoryFileSizeReport {
        unavailable: Some("sample inventory unavailable".into()),
        ..empty_report()
    };
    let mut expected = empty_json();
    expected["unavailable"] = json!("sample inventory unavailable");
    assert_readback(
        &report,
        expected,
        "file-size check unavailable; not blocked (report-only): sample inventory unavailable",
    );
}

#[test]
fn advisory_totals_survive_a_bounded_visible_list() {
    // Ten warnings are visible. Two more contribute to the supplied total only.
    let mut report = RepositoryFileSizeReport {
        warnings: 12,
        advisory_red: 6,
        grandfathered: 4,
        ..empty_report()
    };
    let mut findings = Vec::new();
    let mut text =
        String::from("file-size check: 12 warnings, 6 reported red, 4 existing debt; not blocked");
    for i in 0..20_u64 {
        let (bytes, disposition, wire, label) = match i {
            0..=9 => (810 + i, FileSizeDisposition::Yellow, "yellow", "Yellow"),
            10..=15 => (
                1010 + i,
                FileSizeDisposition::RedReported,
                "red_reported",
                "RedReported",
            ),
            _ => (
                1200 + i,
                FileSizeDisposition::RedGrandfathered,
                "red_grandfathered",
                "RedGrandfathered",
            ),
        };
        report.findings.push(RepositoryFileSizeFinding {
            path: format!("src/item_{i:02}.rs"),
            bytes,
            limit_bytes: 1000,
            green_max_bytes: 799,
            disposition,
        });
        findings.push(json!({
            "path": format!("src/item_{i:02}.rs"),
            "bytes": bytes,
            "limitBytes": 1000,
            "greenMaxBytes": 799,
            "disposition": wire,
        }));
        write!(
            text,
            "; src/item_{i:02}.rs: {bytes} bytes (limit 1000, green <= 799, {label})"
        )
        .unwrap();
    }
    let mut expected = empty_json();
    expected["warnings"] = json!(12);
    expected["advisoryRed"] = json!(6);
    expected["grandfathered"] = json!(4);
    expected["findings"] = Value::Array(findings);
    assert_readback(&report, expected, &text);
}
