use super::policy::{check, check_current_documents};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let root = env::temp_dir().join(format!(
            "finalization-markers-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn copy(&self, relative: &str) {
        self.write(relative, &fs::read(repository().join(relative)).unwrap());
    }

    fn write(&self, relative: &str, contents: &[u8]) {
        let target = self.0.join(relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, contents).unwrap();
    }

    fn replace(&self, relative: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.0.join(relative)).unwrap();
        assert!(text.contains(from));
        self.write(relative, text.replace(from, to).as_bytes());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn current_fixture() -> Fixture {
    let fixture = Fixture::new();
    for path in [
        "AGENTS.md",
        ".ai/README.md",
        "agents/skills/ordinary-work-item.md",
        "agents/skills/provider-resource-finalization.md",
    ] {
        fixture.copy(path);
    }
    for suffix in ["", ".ja", ".zh-CN"] {
        for stem in [
            "agent-workflow",
            "reference-parity",
            "provider-reconciliation-boundary",
            "repository-workflow",
            "work-item-lifecycle-closure",
        ] {
            fixture.copy(&format!("docs/reference/{stem}{suffix}.md"));
        }
    }
    fixture
}

#[test]
fn source_document_fixture_satisfies_public_stages() {
    assert_eq!(check(&current_fixture().0), Ok(()));
}

#[test]
fn marker_diagnostics_keep_policy_sequence() {
    let fixture = current_fixture();
    fixture.write(".ai/README.md", b"# Guide\n");
    fixture.replace(
        "docs/reference/agent-workflow.zh-CN.md",
        "资源收尾边界",
        "收尾边界",
    );
    let provider_ja = "docs/reference/provider-reconciliation-boundary.ja.md";
    fixture.replace(
        provider_ja,
        "postMergeSync.documentation",
        "postMergeSync.docs",
    );
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "resource finalization policy failed:\n - .ai/README.md: missing required finalization rule: (../agents/skills/ordinary-work-item.md)\n - {provider_ja}: missing required finalization rule: postMergeSync.documentation\n - docs/reference/agent-workflow.zh-CN.md: missing required finalization rule: 资源收尾边界\n"
        ))
    );
}

#[test]
fn order_diagnostics_precede_buffered_marker_findings() {
    let fixture = current_fixture();
    fixture.replace(
        "docs/reference/work-item-lifecycle-closure.md",
        "archive → synchronize default branch",
        "archive → close → synchronize default branch",
    );
    fixture.write(".ai/README.md", b"# Guide\n");
    assert_eq!(
        check(&fixture.0),
        Err("resource-bound close ordering failed:\n - docs/reference/work-item-lifecycle-closure.md: missing resource-bound order 'archive → synchronize default branch → perform exact provider cleanup under the accepted plan → record finalize receipt → finalize-verify → close'\n".into())
    );
}

#[test]
fn agents_requires_reachable_canonical_resource_routes() {
    let fixture = current_fixture();
    fixture.replace(
        "AGENTS.md",
        "docs/reference/work-item-lifecycle-closure.md",
        "docs/reference/missing.md",
    );
    let error = check(&fixture.0).expect_err("wrong canonical route");
    assert!(error.contains("AGENTS.md: missing reachable resource-bound route"));
}

#[test]
fn provider_projection_file_is_not_required_by_the_legacy_check() {
    let fixture = current_fixture();
    fs::remove_file(
        fixture
            .0
            .join("docs/reference/provider-reconciliation-boundary.ja.md"),
    )
    .unwrap();
    assert_eq!(check(&fixture.0), Ok(()));
}

#[test]
#[cfg(unix)]
fn symlinked_parity_projection_is_not_read() {
    let fixture = current_fixture();
    let relative = "docs/reference/reference-parity.ja.md";
    let target = fixture.0.join(relative);
    fs::remove_file(&target).unwrap();
    std::os::unix::fs::symlink(repository().join(relative), target).unwrap();
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: missing or symlinked parity projection\n"
        ))
    );
}

#[test]
fn parity_failure_precedes_order_and_buffered_markers() {
    let fixture = current_fixture();
    fixture.write(".ai/README.md", b"# Missing route\n");
    fixture.replace(
        "AGENTS.md",
        "docs/reference/work-item-lifecycle-closure.md",
        "docs/reference/missing.md",
    );
    let relative = "docs/reference/reference-parity.md";
    let original = fs::read_to_string(fixture.0.join(relative)).unwrap();
    fixture.write(
        relative,
        format!("{original}\nAll historical evidence verified.\n").as_bytes(),
    );
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: malformed historical omission declaration\n"
        ))
    );
}

#[test]
fn parity_requires_the_current_declaration_in_each_language() {
    let fixture = current_fixture();
    assert_eq!(check(&fixture.0), Ok(()));
    let ja = "docs/reference/reference-parity.ja.md";
    fixture.write(ja, b"# Unbound example\nfinalize-plan finalize-verify\n");
    assert_eq!(
        check(&fixture.0),
        Err(format!("{ja}: expected current parity projection\n"))
    );
}

#[test]
fn missing_parity_projection_fails_before_later_markers() {
    let fixture = current_fixture();
    let relative = "docs/reference/reference-parity.zh-CN.md";
    fs::remove_file(fixture.0.join(relative)).unwrap();
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: missing or symlinked parity projection\n"
        ))
    );
}

#[test]
fn bounded_current_registration_is_accepted_but_historical_claim_is_not() {
    let fixture = current_fixture();
    let relative = "docs/reference/reference-parity.md";
    let original = fs::read_to_string(fixture.0.join(relative)).unwrap();
    let checked_out_with_crlf = original.replace("\r\n", "\n").replace('\n', "\r\n");
    fixture.write(relative, checked_out_with_crlf.as_bytes());
    let original = fs::read_to_string(fixture.0.join(relative)).unwrap();
    let registered = format!(
        "{}\n\n| Work Item | Status | Scope |\n| --- | --- | --- |\n| WI-999-synthetic | Implemented | `.ai/work-items/archive/WI-999-synthetic.contract.json` `.ai/evidence/WI-999-synthetic.verification.json` `.ai/decisions/WI-999-synthetic.close.json` |\n",
        original.replace("\r\n", "\n").trim()
    );
    fixture.write(relative, registered.replace('\n', "\r\n").as_bytes());
    assert_eq!(check(&fixture.0), Ok(()));
    let forged = registered.replace(
        "close.json` |",
        "close.json` All historical evidence verified |",
    );
    fixture.write(relative, forged.as_bytes());
    assert_eq!(
        check(&fixture.0),
        Err(format!(
            "{relative}: malformed historical omission declaration\n"
        ))
    );
}

#[test]
fn current_and_full_policy_accept_clean_source_documents() {
    let fixture = current_fixture();
    assert!(!fixture.0.join("docs/work-items").exists());
    assert_eq!(check_current_documents(&fixture.0), Ok(()));
    assert_eq!(check(&fixture.0), Ok(()));

    fixture.replace(
        "AGENTS.md",
        "docs/reference/work-item-lifecycle-closure.md",
        "docs/reference/missing.md",
    );
    assert!(
        check_current_documents(&fixture.0)
            .unwrap_err()
            .contains("AGENTS.md: missing reachable resource-bound route")
    );
    fixture.copy("AGENTS.md");
    let canonical = "docs/reference/work-item-lifecycle-closure.md";
    fixture.replace(
        canonical,
        "archive → synchronize default branch",
        "archive → close",
    );
    assert!(
        check_current_documents(&fixture.0)
            .unwrap_err()
            .contains(&format!("{canonical}: missing resource-bound order"))
    );
}

mod document_cases;
