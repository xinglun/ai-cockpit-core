use super::*;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;

struct Fixture {
    directory: tempfile::TempDir,
    baseline: String,
}

fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

fn legacy_gate() -> Value {
    json!({"id":"legacy","command":["old"],"impactInputs":["src/a.rs"]})
}

fn witness(id: &str, command: &str, obligation: &str) -> Value {
    json!({"id":id,"command":[command],"responsibility":{
        "territory":"physical_witness",
        "q1PureRule":"no","q2CallRoute":"no","q3AlreadyProven":"no",
        "q4PhysicalFact":"yes","q5TrustedStructure":"no","q6Neither":"no",
        "obligationId":obligation,
        "inputEvidence":"observed_physical_environment",
        "subject":"an observed file replacement"}})
}

impl Fixture {
    fn write(&self, path: &str, content: &str) {
        let path = self.directory.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn manifest(&self, gates: &[Value]) {
        self.write(MANIFEST, &json!({ "gates": gates }).to_string());
    }

    fn commit(&self) -> String {
        run(self.directory.path(), &["add", "-A"]).unwrap();
        run(
            self.directory.path(),
            &["commit", "-qm", "step", "--allow-empty"],
        )
        .unwrap();
        let head = run(self.directory.path(), &["rev-parse", "HEAD"]).unwrap();
        String::from_utf8(head).unwrap().trim().to_owned()
    }

    fn tree(&self, revision: &str) -> String {
        let tree = run(
            self.directory.path(),
            &["rev-parse", &format!("{revision}^{{tree}}")],
        )
        .unwrap();
        String::from_utf8(tree).unwrap().trim().to_owned()
    }

    fn accept_baseline(&self, revision: &str, previous: Option<&str>) {
        self.write("tests/ci/guardrail/reviews/baseline.md", "reviewed");
        self.write(
            BASELINE,
            &json!({"schemaVersion":1,"revision":revision,"tree":self.tree(revision),
                "previous":previous,"classificationDueUnix":100,
                "acceptance":{"reviewer":"other","independentOfImplementer":true,
                    "contentDigest":self.tree(revision),
                    "report":"tests/ci/guardrail/reviews/baseline.md"}})
            .to_string(),
        );
    }

    /// A repository whose first commit is an accepted baseline.
    fn new() -> Self {
        let mut fixture = Self {
            directory: tempfile::tempdir().unwrap(),
            baseline: String::new(),
        };
        run(fixture.directory.path(), &["init", "-q"]).unwrap();
        fixture.write("src/a.rs", "one");
        fixture.manifest(&[legacy_gate()]);
        fixture.baseline = fixture.commit();
        fixture.accept_baseline(&fixture.baseline, None);
        fixture.commit();
        fixture
    }

    fn decision(&self, paths: &[&str], extra: Value) -> Decision {
        let mut value = json!({"id":"d1","baseline":self.baseline,"requirement":"r",
            "paths":paths,
            "obligations":[{"kind":"not_required","reason":"test"}]});
        for (key, item) in extra.as_object().unwrap() {
            value[key] = item.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    fn record(&self, mut decision: Decision) {
        decision.acceptance = Some(Acceptance {
            reviewer: "other".into(),
            independent_of_implementer: true,
            content_digest: decision.plan_digest().unwrap(),
            report: "r".into(),
        });
        self.save(&decision);
    }

    fn save(&self, decision: &Decision) {
        self.write(
            &format!("{DECISIONS}{}.json", decision.id),
            &serde_json::to_string(decision).unwrap(),
        );
    }

    fn judge_at(&self, now: u64) -> Result<Vec<String>, String> {
        let head = self.commit();
        let root = self.directory.path().to_path_buf();
        evaluate(&move |args| run(&root, args), &head, now).map(|report| report.violations)
    }

    fn judge(&self) -> Vec<String> {
        self.judge_at(50).unwrap()
    }
}

fn refused(violations: &[String], needle: &str) {
    assert!(
        violations.iter().any(|item| item.contains(needle)),
        "{needle}: {violations:?}"
    );
}

#[test]
fn an_unplanned_source_change_is_refused_and_an_accepted_plan_admits_it() {
    let fixture = Fixture::new();
    assert!(fixture.judge().is_empty());
    fixture.write("src/a.rs", "two");
    fixture.write("src/new.rs", "new");
    fixture.write("docs/note.md", "documents need no decision");
    refused(&fixture.judge(), "src/new.rs: changed without");
    let decision = fixture.decision(&["src/a.rs", "src/new.rs"], json!({}));
    fixture.save(&decision);
    refused(&fixture.judge(), "no independent acceptance");
    fixture.record(decision);
    assert_eq!(fixture.judge(), Vec::<String>::new());
}

#[test]
fn a_plan_edited_after_acceptance_or_not_implemented_is_refused() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "two");
    let mut decision = fixture.decision(&["src/a.rs"], json!({}));
    fixture.record(decision.clone());
    assert!(fixture.judge().is_empty());
    decision.acceptance = Some(Acceptance {
        reviewer: "other".into(),
        independent_of_implementer: true,
        content_digest: decision.plan_digest().unwrap(),
        report: "r".into(),
    });
    decision.paths.push("src/never.rs".into());
    fixture.save(&decision);
    let violations = fixture.judge();
    refused(&violations, "no independent acceptance");
    refused(&violations, "did not change");
}

#[test]
fn a_changed_pure_rule_needs_a_proof_of_that_file() {
    let fixture = Fixture::new();
    let rule_path = "crates/x/src/pay_rule.rs";
    let formal = "crates/x/tests/formal/pay.rs";
    fixture.write(rule_path, "rule");
    fixture.write(formal, "#[path = \"../../src/other_rule.rs\"]");
    let plan = |fixture: &Fixture| {
        fixture.decision(
            &[rule_path, formal],
            json!({"obligations":[{"kind":"verus_proof","reason":"r","evidence":[formal]}]}),
        )
    };
    fixture.record(plan(&fixture));
    refused(&fixture.judge(), "no proof of this file");
    fixture.write(formal, "#[path = \"../../src/pay_rule.rs\"]");
    assert_eq!(fixture.judge(), Vec::<String>::new());
}

#[test]
fn gates_are_admitted_only_for_a_unique_accepted_real_fact() {
    let fixture = Fixture::new();
    let added = witness("native", "probe", "REPLACE_V1");
    let plan = |fixture: &Fixture, row: &Value| {
        fixture.decision(
            &[MANIFEST],
            json!({"gates":[{"id":row["id"],"registrationDigest":registration_digest(row)}]}),
        )
    };
    fixture.manifest(&[legacy_gate(), added.clone()]);
    fixture.record(fixture.decision(&[MANIFEST], json!({})));
    refused(&fixture.judge(), "accepted: false");
    fixture.record(plan(&fixture, &added));
    assert_eq!(fixture.judge(), Vec::<String>::new());

    let mut duplicate = witness("native", "old", "REPLACE_V1");
    fixture.manifest(&[legacy_gate(), duplicate.clone()]);
    fixture.record(plan(&fixture, &duplicate));
    refused(&fixture.judge(), "unique: false");

    duplicate = added.clone();
    duplicate["responsibility"]["q1PureRule"] = json!("unknown");
    fixture.manifest(&[legacy_gate(), duplicate.clone()]);
    fixture.record(plan(&fixture, &duplicate));
    refused(&fixture.judge(), "not admitted");

    duplicate = added.clone();
    duplicate["responsibility"]["inputEvidence"] = json!("constructed_domain_state");
    fixture.manifest(&[legacy_gate(), duplicate.clone()]);
    fixture.record(plan(&fixture, &duplicate));
    refused(&fixture.judge(), "not admitted");

    fixture.manifest(&[legacy_gate(), json!({"id":"bare","command":["x"]})]);
    fixture.record(fixture.decision(&[MANIFEST], json!({})));
    refused(&fixture.judge(), "without a valid responsibility");
}

#[test]
fn frozen_gates_cannot_be_renamed_rescoped_removed_or_left_unclassified_forever() {
    let fixture = Fixture::new();
    refused(&fixture.judge_at(101).unwrap(), "classification is overdue");

    let mut renamed = legacy_gate();
    renamed["id"] = json!("renamed");
    fixture.manifest(&[renamed]);
    fixture.record(fixture.decision(&[MANIFEST], json!({})));
    let violations = fixture.judge();
    refused(&violations, "gate renamed: new or changed");
    refused(&violations, "gate legacy: removed");

    let mut narrowed = legacy_gate();
    narrowed["impactInputs"] = json!([]);
    fixture.manifest(&[narrowed.clone()]);
    let correction = json!({"scopeCorrections":["legacy"]});
    fixture.record(fixture.decision(&[MANIFEST], correction.clone()));
    refused(&fixture.judge(), "gate legacy: new or changed");
    fs::remove_file(fixture.directory.path().join("src/a.rs")).unwrap();
    fixture.record(fixture.decision(&[MANIFEST, "src/a.rs"], correction));
    assert_eq!(fixture.judge(), Vec::<String>::new());

    fixture.manifest(&[]);
    fixture.record(fixture.decision(
        &[MANIFEST, "src/a.rs"],
        json!({"retiredGates":[{"id":"legacy","requirementWithdrawn":"feature removed"}]}),
    ));
    assert_eq!(fixture.judge(), Vec::<String>::new());
}

#[test]
fn a_baseline_must_be_accepted_and_chain_to_the_one_before_it() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "unreviewed");
    let next = fixture.commit();
    fixture.accept_baseline(&next, None);
    assert!(fixture.judge_at(50).unwrap_err().contains("predecessor"));
    // Moving the baseline does not absorb a change that had no decision.
    fixture.accept_baseline(&next, Some(&fixture.baseline));
    assert!(fixture.judge_at(50).unwrap_err().contains("did not pass"));

    let planned = Fixture::new();
    planned.write("src/a.rs", "reviewed");
    planned.record(planned.decision(&["src/a.rs"], json!({})));
    let next = planned.commit();
    planned.accept_baseline(&next, Some(&planned.baseline));
    assert_eq!(planned.judge_at(50), Ok(Vec::new()));

    let forged = Fixture::new();
    forged.write(
        BASELINE,
        &json!({"schemaVersion":1,"revision":forged.baseline,"tree":forged.tree(&forged.baseline),
            "previous":null,"classificationDueUnix":100,
            "acceptance":{"reviewer":"me","independentOfImplementer":false,
                "contentDigest":forged.tree(&forged.baseline),
                "report":"tests/ci/guardrail/reviews/baseline.md"}})
        .to_string(),
    );
    assert!(forged.judge_at(50).is_err());
}

#[test]
fn a_new_baseline_cannot_postpone_classification_or_revive_a_retired_id() {
    let fixture = Fixture::new();
    fixture.manifest(&[]);
    fixture.record(fixture.decision(
        &[MANIFEST],
        json!({"retiredGates":[{"id":"legacy","requirementWithdrawn":"feature removed"}]}),
    ));
    let next = fixture.commit();
    fixture.accept_baseline(&next, Some(&fixture.baseline));
    fixture.manifest(&[legacy_gate()]);
    refused(&fixture.judge(), "reuses the ID");

    fixture.accept_baseline(&next, Some(&fixture.baseline));
    let path = fixture.directory.path().join(BASELINE);
    let postponed = fs::read_to_string(&path).unwrap().replace(
        "\"classificationDueUnix\":100",
        "\"classificationDueUnix\":200",
    );
    fs::write(path, postponed).unwrap();
    assert!(fixture.judge_at(50).unwrap_err().contains("postpones"));
}
