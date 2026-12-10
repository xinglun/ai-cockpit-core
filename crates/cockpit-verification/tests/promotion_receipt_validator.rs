use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static FIXTURE_ID: AtomicU64 = AtomicU64::new(0);
const BOUND_ROUTE: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const OTHER_ROUTE: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cockpit-promotion-receipt-{}-{}",
            std::process::id(),
            FIXTURE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create private fixture directory");
        Self(path)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).expect("write promotion receipt fixture");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn canonical_receipt() -> Value {
    json!({
        "schemaVersion": 1,
        "kind": "repository_gate_receipt",
        "gateId": "docs_closed_work_item_promotion",
        "state": "passed",
        "exitCode": 0,
        "command": ["cargo", "run", "--locked", "--offline", "--quiet", "-p", "cockpit-repository", "--bin", "cockpit-promotion-evidence-input", "--", ".", "--check-all"],
        "route": {"receiptDigest": BOUND_ROUTE},
    })
}

fn run(path: &Path, expected: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-validate-promotion-receipt"))
        .arg(path)
        .arg(expected)
        .output()
        .expect("run Rust receipt validator")
}

fn assert_rejected(path: &Path, expected: &str, diagnostic: &str) {
    let result = run(path, expected);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains(diagnostic),
        "{result:?}"
    );
    assert!(result.stdout.is_empty());
}

#[test]
fn canonical_receipt_with_bound_or_unrequested_route_is_silent_and_read_only() {
    let fixture = Fixture::new();
    let original = canonical_receipt().to_string();
    let path = fixture.write("exact.json", &original);
    for digest in [BOUND_ROUTE, ""] {
        let output = run(&path, digest);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
        assert_eq!(
            fs::read(&path).expect("reread unchanged receipt"),
            original.as_bytes()
        );
    }
    assert_rejected(&path, OTHER_ROUTE, "route identity is stale");
}

#[test]
fn wrong_gate_command_result_and_route_cannot_certify_promotion() {
    let fixture = Fixture::new();
    let receipt = canonical_receipt();
    for (field, value, diagnostic) in [
        ("schemaVersion", json!(true), "schema is invalid"),
        ("kind", json!("alternate"), "schema is invalid"),
        ("gateId", json!("other"), "gate identity is invalid"),
        ("state", json!("failed"), "gate did not pass"),
        ("exitCode", json!(1), "gate did not pass"),
        (
            "command",
            json!(["echo", "passed"]),
            "command is not canonical",
        ),
        ("route", json!(null), "route identity is missing"),
    ] {
        let mut modified = receipt.clone();
        modified[field] = value;
        let path = fixture.write(field, modified.to_string());
        assert_rejected(&path, "", diagnostic);
    }
}

#[test]
fn missing_nonregular_or_malformed_receipts_fail() {
    let fixture = Fixture::new();
    let malformed = fixture.write("malformed.json", "{invalid");
    let not_object = fixture.write("array.json", "[42]");
    let invalid_utf8 = fixture.write("nonutf8.json", [0xff]);
    assert_rejected(
        &fixture.0.join("missing.json"),
        "",
        "invalid promotion receipt",
    );
    assert_rejected(&fixture.0, "", "regular non-symlink file");
    assert_rejected(&malformed, "", "invalid promotion receipt");
    assert_rejected(&invalid_utf8, "", "invalid promotion receipt");
    assert_rejected(&not_object, "", "receipt must be an object");
}

#[cfg(unix)]
#[test]
fn symlink_to_valid_regular_receipt_is_not_accepted() {
    let fixture = Fixture::new();
    let receipt = fixture.write("actual.json", canonical_receipt().to_string());
    let link = fixture.0.join("indirect.json");
    std::os::unix::fs::symlink(&receipt, &link).expect("link fixture");
    assert_rejected(&link, "", "regular non-symlink file");
}
