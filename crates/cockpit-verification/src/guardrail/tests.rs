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

fn ledger_entry(id: &str) -> Value {
    json!({"id":id,"class":"outside_domain","rule":"r","evidence":[],
        "replacement":"new proof needed","retirementCondition":"after the proof",
        "questions":{"q1":"yes"}})
}

fn witness(id: &str, command: &str, obligation: &str) -> Value {
    json!({"id":id,"command":[command],"responsibility":{
        "territory":"physical_witness",
        "q1PureRule":"no","q2CallRoute":"no","q3AlreadyProven":"no",
        "q4PhysicalFact":"yes","q5TrustedStructure":"no","q6Neither":"no",
        "obligationId":obligation,
        "inputEvidence":"observed_physical_environment",
        "subject":"an observed file replacement"},
        "nativeEvidence":[{"platform":"linux","reason":"real file system"}]})
}

impl Fixture {
    fn write(&self, path: &str, content: &str) {
        let path = self.directory.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn manifest(&self, gates: &[Value]) {
        self.write(MANIFEST, &json!({ "gates": gates }).to_string());
        let entries: Vec<_> = gates
            .iter()
            .filter(|row| row["responsibility"].is_null())
            .map(|row| ledger_entry(row["id"].as_str().unwrap()))
            .collect();
        self.ledger(&entries);
    }

    fn ledger(&self, gates: &[Value]) {
        self.write(
            LEDGER,
            &json!({"schemaVersion":1,"gates":gates}).to_string(),
        );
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
                "previous":previous,
                "acceptance":{"reviewer":"other","independentOfImplementer":true,
                    "contentDigest":self.tree(revision),
                    "report":"tests/ci/guardrail/reviews/baseline.md"}})
            .to_string(),
        );
    }

    fn initial_tree() -> Self {
        let fixture = Self {
            directory: tempfile::tempdir().unwrap(),
            baseline: String::new(),
        };
        run(fixture.directory.path(), &["init", "-q"]).unwrap();
        fixture.write("src/a.rs", "one");
        fixture.manifest(&[legacy_gate()]);
        fixture
    }

    fn new() -> Self {
        let mut fixture = Self::initial_tree();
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

    fn accept(&self, mut decision: Decision) -> Decision {
        decision.acceptance = Some(Acceptance {
            reviewer: "other".into(),
            independent_of_implementer: true,
            content_digest: decision.plan_digest().unwrap(),
            report: "r".into(),
        });
        self.save(&decision);
        decision
    }

    fn plan(&self, decision: Decision) -> Decision {
        let mut decision = self.accept(decision);
        decision.plan_revision = Some(self.commit());
        decision
    }

    fn record(&self, mut decision: Decision) -> Decision {
        let head = self.commit();
        decision.contents = decision
            .paths
            .iter()
            .map(|path| {
                let listing = run(
                    self.directory.path(),
                    &["ls-tree", "--full-tree", &head, "--", path],
                )
                .unwrap();
                let id = String::from_utf8(listing).unwrap();
                let id = id.split_once('\t').map(|(meta, _)| {
                    let mut meta = meta.split(' ');
                    let mode = meta.next().unwrap();
                    format!("{mode} {}", meta.nth(1).unwrap())
                });
                (path.clone(), id)
            })
            .collect();
        self.accept(decision)
    }

    fn save(&self, decision: &Decision) {
        self.write(
            &format!("{DECISIONS}{}.json", decision.id),
            &serde_json::to_string(decision).unwrap(),
        );
    }

    fn change(&self, paths: &[&str], extra: Value, apply: impl FnOnce(&Self)) -> Decision {
        let planned = self.plan(self.decision(paths, extra));
        apply(self);
        self.record(planned)
    }

    fn judge_at(&self, releasing: bool) -> Result<Vec<String>, String> {
        let head = self.commit();
        let root = self.directory.path().to_path_buf();
        evaluate(&move |args| run(&root, args), &head, releasing).map(|report| report.violations)
    }

    fn judge(&self) -> Vec<String> {
        self.judge_at(false).unwrap()
    }
}

fn refused(violations: &[String], needle: &str) {
    assert!(
        violations.iter().any(|item| item.contains(needle)),
        "{needle}: {violations:?}"
    );
}

#[test]
fn only_content_that_was_planned_first_and_accepted_is_admitted() {
    let fixture = Fixture::new();
    assert!(fixture.judge().is_empty());
    fixture.write("docs/note.md", "documents need no decision");
    assert!(fixture.judge().is_empty());
    fixture.change(&["src/a.rs", "src/new.rs"], json!({}), |f| {
        f.write("src/a.rs", "two");
        f.write("src/new.rs", "new");
    });
    assert_eq!(fixture.judge(), Vec::<String>::new());
    fixture.write("src/a.rs", "three");
    refused(&fixture.judge(), "accepted this content");
    fixture.write("src/other.rs", "unplanned");
    refused(&fixture.judge(), "src/other.rs: changed without");

    let late = Fixture::new();
    late.write("src/a.rs", "two");
    let planned = late.plan(late.decision(&["src/a.rs"], json!({})));
    late.record(planned);
    refused(&late.judge(), "planned first");
}

#[test]
fn documents_that_are_compiled_or_linked_are_sources() {
    let fixture = Fixture::new();
    fixture.write("docs/impl.rs", "code");
    refused(&fixture.judge(), "docs/impl.rs: changed without");

    let compiled = Fixture::new();
    compiled.write("src/a.rs", "include_str!(\"../docs/table.md\")");
    compiled.write("docs/table.md", "rows");
    refused(&compiled.judge(), "docs/table.md: changed without");

    let records = Fixture::new();
    records.write("tests/ci/guardrail/h_rule.rs", "not a record");
    refused(&records.judge(), "h_rule.rs: changed without");
}

#[test]
fn a_changed_pure_rule_needs_a_registered_proof_of_that_file() {
    let rule_path = "crates/x/src/pay_rule.rs";
    let formal = "crates/x/tests/formal/pay.rs";
    let registry = format!("{PROOF_REGISTRY}/intake.rs");
    let notes = "crates/x/tests/formal/notes.md";
    let attempt = |evidence: &str, registered: bool, proof: &str| {
        let fixture = Fixture::new();
        fixture.change(
            &[rule_path, formal, &registry, notes],
            json!({"obligations":[{"kind":"verus_proof","reason":"r","evidence":[evidence]}]}),
            |f| {
                f.write(rule_path, "rule");
                f.write(formal, proof);
                f.write(notes, "#[path = \"../../src/pay_rule.rs\"]");
                let listed = if registered { evidence } else { "" };
                f.write(&registry, &format!("\"{listed}\""));
            },
        );
        fixture.judge()
    };
    let good = "#[path = \"../../src/pay_rule.rs\"]\nmod rule;";
    assert_eq!(attempt(formal, true, good), Vec::<String>::new());
    refused(&attempt(formal, false, good), "no registered proof");
    refused(&attempt(notes, true, good), "no registered proof");
    refused(
        &attempt(formal, true, "// #[path = \"../../src/pay_rule.rs\"]"),
        "no registered proof",
    );
}

#[test]
fn renaming_a_proven_rule_away_needs_the_proof_of_its_successor() {
    let mut fixture = Fixture::initial_tree();
    fixture.write("crates/x/src/pay.rs", "rule");
    fixture.write(
        "crates/x/tests/formal/pay.rs",
        "#[path = \"../../src/pay.rs\"]\nmod rule;",
    );
    fixture.write("tests/ci/guardrail/reviews/baseline.md", "reviewed");
    fixture.baseline = fixture.commit();
    fixture.accept_baseline(&fixture.baseline, None);
    fixture.change(
        &["crates/x/src/pay.rs", "crates/x/src/policy.rs"],
        json!({}),
        |f| {
            fs::remove_file(f.directory.path().join("crates/x/src/pay.rs")).unwrap();
            f.write("crates/x/src/policy.rs", "relaxed rule");
        },
    );
    refused(
        &fixture.judge(),
        "pay.rs: changed pure rule has no registered proof",
    );
}

fn admission(row: &Value) -> Vec<String> {
    let fixture = Fixture::new();
    fixture.change(
        &[MANIFEST],
        json!({"gates":[{"id":row["id"],"registrationDigest":registration_digest(row)}]}),
        |f| f.manifest(&[legacy_gate(), row.clone()]),
    );
    fixture.judge()
}

#[test]
fn gates_are_admitted_only_for_a_unique_accepted_real_fact() {
    let added = witness("native", "probe", "REPLACE_V1");
    assert_eq!(admission(&added), Vec::<String>::new());
    refused(
        &admission(&witness("native", "old", "REPLACE_V1")),
        "unique: false",
    );
    let mut quiet = witness("native", "old", "REPLACE_V1");
    quiet["command"] = json!(["old", "--quiet"]);
    refused(&admission(&quiet), "unique: false");

    for (field, value) in [
        ("q1PureRule", "unknown"),
        ("inputEvidence", "constructed_domain_state"),
    ] {
        let mut row = added.clone();
        row["responsibility"][field] = json!(value);
        refused(&admission(&row), "not admitted");
    }
    let mut unobserved = added.clone();
    unobserved.as_object_mut().unwrap().remove("nativeEvidence");
    refused(&admission(&unobserved), "nothing runs that observes");
    refused(
        &admission(&json!({"id":"bare","command":["x"]})),
        "without a valid responsibility",
    );
    let unaccepted = Fixture::new();
    unaccepted.change(&[MANIFEST], json!({}), |f| {
        f.manifest(&[legacy_gate(), added.clone()]);
    });
    refused(&unaccepted.judge(), "accepted: false");
}

#[test]
fn frozen_gates_cannot_be_renamed_released_or_left_out_of_the_ledger() {
    let fixture = Fixture::new();
    refused(&fixture.judge_at(true).unwrap(), "cannot be released");
    fixture.change(&[MANIFEST, LEDGER], json!({}), |f| {
        let mut renamed = legacy_gate();
        renamed["id"] = json!("renamed");
        f.manifest(&[renamed]);
    });
    let violations = fixture.judge();
    refused(&violations, "gate renamed: new or changed");
    refused(&violations, "gate legacy: removed");

    for (entries, needle) in [
        (vec![], "missing from the migration ledger"),
        (
            vec![ledger_entry("legacy"), ledger_entry("ghost")],
            "unknown gate ghost",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.change(&[LEDGER], json!({}), |f| f.ledger(&entries));
        refused(&fixture.judge(), needle);
    }
    let edited = Fixture::new();
    edited.ledger(&[]);
    refused(&edited.judge(), "ledger.json: changed without");
}

#[test]
fn a_glob_that_still_matches_cannot_be_dropped() {
    let narrowed = |keep_file: bool| {
        let mut fixture = Fixture::initial_tree();
        let mut wide = legacy_gate();
        wide["impactInputs"] = json!(["src/m/**"]);
        fixture.write("src/m/x.rs", "x");
        fixture.manifest(&[wide]);
        fixture.write("tests/ci/guardrail/reviews/baseline.md", "reviewed");
        fixture.baseline = fixture.commit();
        fixture.accept_baseline(&fixture.baseline, None);
        let paths: &[&str] = if keep_file {
            &[MANIFEST]
        } else {
            &[MANIFEST, "src/m/x.rs"]
        };
        fixture.change(paths, json!({"scopeCorrections":["legacy"]}), |f| {
            let mut narrow = legacy_gate();
            narrow["impactInputs"] = json!([]);
            f.manifest(&[narrow]);
            if !keep_file {
                fs::remove_file(f.directory.path().join("src/m/x.rs")).unwrap();
            }
        });
        fixture.judge()
    };
    refused(&narrowed(true), "gate legacy: new or changed");
    assert_eq!(narrowed(false), Vec::<String>::new());
}

#[test]
fn a_gate_is_retired_only_for_a_real_replacement_or_a_withdrawal() {
    let retire = |retirement: Value| {
        let fixture = Fixture::new();
        fixture.change(
            &[MANIFEST, LEDGER],
            json!({"retiredGates":[retirement]}),
            |f| f.manifest(&[]),
        );
        fixture.judge()
    };
    refused(
        &retire(json!({"id":"legacy","replacement":["README.md"]})),
        "removed without",
    );
    assert_eq!(
        retire(json!({"id":"legacy","requirementWithdrawn":"feature removed"})),
        Vec::<String>::new()
    );

    let kept = Fixture::new();
    kept.change(&[LEDGER], json!({}), |f| {
        let mut replaced = ledger_entry("legacy");
        replaced["replacementAccepted"] = json!(true);
        f.ledger(&[replaced]);
    });
    refused(&kept.judge(), "so retire it");
}

#[test]
fn a_baseline_cannot_be_rerooted_and_must_chain_to_the_one_before_it() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "unreviewed");
    let next = fixture.commit();
    fixture.accept_baseline(&next, None);
    assert!(fixture.judge_at(false).unwrap_err().contains("predecessor"));
    fixture.accept_baseline(&next, Some(&fixture.baseline));
    assert!(
        fixture
            .judge_at(false)
            .unwrap_err()
            .contains("did not pass")
    );

    let rerooted = Fixture::new();
    rerooted.write("src/a.rs", "unreviewed");
    fs::remove_file(rerooted.directory.path().join(BASELINE)).unwrap();
    let next = rerooted.commit();
    rerooted.accept_baseline(&next, None);
    assert!(
        rerooted
            .judge_at(false)
            .unwrap_err()
            .contains("predecessor")
    );

    let planned = Fixture::new();
    planned.change(&["src/a.rs"], json!({}), |f| {
        f.write("src/a.rs", "reviewed")
    });
    let next = planned.commit();
    planned.accept_baseline(&next, Some(&planned.baseline));
    assert_eq!(planned.judge_at(false), Ok(Vec::new()));

    let forged = Fixture::new();
    forged.write(
        BASELINE,
        &json!({"schemaVersion":1,"revision":forged.baseline,"tree":forged.tree(&forged.baseline),
            "previous":null,
            "acceptance":{"reviewer":"me","independentOfImplementer":false,
                "contentDigest":forged.tree(&forged.baseline),
                "report":"tests/ci/guardrail/reviews/baseline.md"}})
        .to_string(),
    );
    assert!(forged.judge_at(false).is_err());
}

#[test]
fn earlier_decisions_are_append_only_and_retired_ids_stay_retired() {
    let fixture = Fixture::new();
    fixture.change(
        &[MANIFEST, LEDGER],
        json!({"retiredGates":[{"id":"legacy","requirementWithdrawn":"feature removed"}]}),
        |f| f.manifest(&[]),
    );
    let next = fixture.commit();
    fixture.accept_baseline(&next, Some(&fixture.baseline));
    fixture.manifest(&[legacy_gate()]);
    refused(&fixture.judge(), "reuses the ID");
    fs::remove_file(fixture.directory.path().join(format!("{DECISIONS}d1.json"))).unwrap();
    refused(&fixture.judge(), "earlier decision was changed or removed");
}

#[test]
fn a_second_chain_root_is_refused_wherever_it_comes_from() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "unreviewed");
    fs::remove_file(fixture.directory.path().join(BASELINE)).unwrap();
    let head = fixture.commit();
    let orphan = run(
        fixture.directory.path(),
        &["commit-tree", &fixture.tree(&head), "-m", "orphan"],
    )
    .unwrap();
    let orphan = String::from_utf8(orphan).unwrap().trim().to_owned();
    run(
        fixture.directory.path(),
        &[
            "merge",
            "-q",
            "-s",
            "ours",
            "--allow-unrelated-histories",
            &orphan,
        ],
    )
    .unwrap();
    fixture.accept_baseline(&orphan, None);
    assert!(fixture.judge_at(false).unwrap_err().contains("predecessor"));
}

#[test]
fn a_plan_must_precede_every_commit_that_touches_its_paths() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "two");
    fixture.commit();
    fixture.write("src/a.rs", "one");
    fixture.change(&["src/a.rs"], json!({}), |f| f.write("src/a.rs", "two"));
    refused(&fixture.judge(), "planned first");

    let wrapped = Fixture::new();
    wrapped.write("src/a.rs", "include_str!(\n    \"../docs/table.md\"\n)");
    wrapped.write("docs/table.md", "rows");
    refused(&wrapped.judge(), "docs/table.md: changed without");
}

#[test]
fn a_conditional_or_commented_proof_does_not_count_and_an_unrelated_gate_replaces_nothing() {
    let formal = "crates/x/tests/formal/pay.rs";
    let registry = format!("{PROOF_REGISTRY}/intake.rs");
    for (proof, entry) in [
        (
            "#[cfg(any())]\n#[path = \"../../src/pay_rule.rs\"]\nmod rule;",
            format!("\"{formal}\""),
        ),
        (
            "#[path = \"../../src/pay_rule.rs\"]\nmod rule;",
            format!("// \"{formal}\""),
        ),
    ] {
        let fixture = Fixture::new();
        let rule_path = "crates/x/src/pay_rule.rs";
        fixture.change(
            &[rule_path, formal, &registry],
            json!({"obligations":[{"kind":"verus_proof","reason":"r","evidence":[formal]}]}),
            |f| {
                f.write(rule_path, "rule");
                f.write(formal, proof);
                f.write(&registry, &entry);
            },
        );
        refused(&fixture.judge(), "no registered proof");
    }

    let row = witness("native", "probe", "REPLACE_V1");
    let fixture = Fixture::new();
    fixture.change(
        &[MANIFEST, LEDGER],
        json!({"retiredGates":[{"id":"legacy","replacement":["native"]}],
            "gates":[{"id":"native","registrationDigest":registration_digest(&row)}]}),
        |f| f.manifest(std::slice::from_ref(&row)),
    );
    refused(&fixture.judge(), "removed without");
}

#[test]
fn a_gate_covers_only_what_it_really_runs() {
    let covers =
        |new: &[&str], old: &[&str]| Selection::of(&json!(new)).covers(&Selection::of(&json!(old)));
    let suite = ["cargo", "test", "-p", "x", "--test", "s"];
    let case = [
        "cargo", "test", "-p", "x", "--test", "s", "--", "one", "--exact",
    ];
    assert!(covers(&suite, &case));
    assert!(covers(
        &[
            "cargo", "test", "--quiet", "-p", "x", "--test", "s", "--", "one", "two", "--exact"
        ],
        &case
    ));
    assert!(!covers(&case, &suite));
    assert!(!covers(
        &[
            "cargo", "test", "-p", "x", "--test", "s", "--", "--skip", "one"
        ],
        &case
    ));
    assert!(!covers(
        &[
            "cargo",
            "test",
            "-p",
            "x",
            "--test",
            "s",
            "--",
            "--parity-regression"
        ],
        &[
            "cargo",
            "test",
            "-p",
            "x",
            "--test",
            "s",
            "--",
            "--lifecycle-regression"
        ]
    ));
    let mode = |name: &str| Selection::of(&json!(["cargo", "test", "-p", "x", "--", name]));
    assert!(mode("--first") != mode("--second"));
    assert!(mode("--color=never") == Selection::of(&json!(["cargo", "test", "-p", "x"])));
    assert!(!covers(
        &["cargo", "run", "--", "a"],
        &["cargo", "run", "--", "b"]
    ));
}

fn example_table() -> RequiredTable {
    let data = serde_json::json!({
    "source":{"revision":"source","tree":"tree","blobs":[]},
    "duties":[{"gate":"fixture","category":"ci","command":["cargo","test","-p","p","--lib"],"dependsOn":[],"candidatePreflight":null,"prePush":false,"hciBound":true,"releaseHosts":["linux"],"excludedSelectors":[]}],
    "rows":[{"gate":"fixture","target":"p/lib","name":"sample","platforms":[{"context":"formal","target":"linux"},{"context":"release","target":"linux"}],"impactInputs":["a","b"]}]
    });
    decode_rows(&serde_json::to_vec(&data).unwrap()).unwrap()
}

#[test]
fn required_test_rows_accept_complete_fixed_duties() {
    let mut t = example_table();
    compare_fixed(&example_table(), &t).unwrap();
    for args in [
        "cargo test -p p --lib",
        "cargo test --package p --lib sample",
        "cargo test -p p --lib -- --exact sample",
    ] {
        let cmd: Vec<_> = args.split_whitespace().map(String::from).collect();
        verify_command(&cmd, "p/lib", &["sample".into()]).unwrap();
        assert!(verify_command(&cmd, "p/test/other", &["sample".into()]).is_err());
    }
    let module = "cargo test --package p --lib documentation_reader::"
        .split_whitespace()
        .map(String::from)
        .collect::<Vec<_>>();
    let mut names = vec![
        "documentation_reader::first".into(),
        "documentation_reader::second".into(),
    ];
    verify_command(&module, "p/lib", &names).unwrap();
    names.push("other::third".into());
    assert!(verify_command(&module, "p/lib", &names).is_err());
    let partial = "cargo test --package p --lib sam"
        .split_whitespace()
        .map(String::from)
        .collect::<Vec<_>>();
    assert!(verify_command(&partial, "p/lib", &["sample".into()]).is_err());
    t.rows[0].impact_inputs.push("extra".into());
    carry_rows(&example_table(), &t, &BTreeSet::new()).unwrap();
}

#[test]
fn required_test_rows_reject_source_or_role_drift() {
    let mut t = example_table();
    t.source.tree = "other".into();
    assert!(compare_fixed(&example_table(), &t).is_err());
    let mut t = example_table();
    t.duties[0].hci_bound = false;
    assert!(compare_fixed(&example_table(), &t).is_err());
    let mut tree = Tree::new();
    tree.insert(NAME_PLAN.into(), "plan".into());
    let missing = |_: &[&str]| Err("missing object".into());
    assert!(check_required_rows(&missing, "head", &Tree::new(), &tree, &[]).is_err());
    assert!(expected_table(&missing, &t.rows).is_err());
    assert!(decode_rows(b"{}").is_err());
}

#[test]
fn required_test_rows_reject_missing_renamed_and_duplicate_names() {
    let mut t = example_table();
    let repeated = example_table().rows.remove(0);
    t.rows.push(repeated);
    assert!(carry_rows(&example_table(), &t, &BTreeSet::new()).is_err());
    t.rows.pop();
    t.rows[0].name.push('x');
    assert!(compare_fixed(&example_table(), &t).is_err());
    t.rows.clear();
    assert!(compare_fixed(&example_table(), &t).is_err());
    let mut wrong = Vec::new();
    for i in 0..24 {
        for j in 0..if i < 10 { 4 } else { 3 } {
            let mut row = example_table().rows.remove(0);
            row.gate = format!("gate{i}");
            row.target = format!("p/test/t{}", i % 20);
            row.name = format!("test{j}");
            wrong.push(row);
        }
    }
    assert_eq!(wrong.len(), 82);
    assert_eq!(
        expected_names(&wrong).unwrap_err(),
        "fixed test identities differ"
    );
}

#[test]
fn required_test_rows_preserve_each_host_and_impact() {
    for i in 0..2 {
        let mut t = example_table();
        t.rows[0].platforms.remove(i);
        assert!(carry_rows(&example_table(), &t, &BTreeSet::new()).is_err());
        let mut t = example_table();
        t.rows[0].impact_inputs.remove(i);
        assert!(carry_rows(&example_table(), &t, &BTreeSet::new()).is_err());
    }
}

#[test]
fn required_test_rows_check_every_accepted_table() {
    let mut first = example_table();
    first.rows[0].impact_inputs.push("earlier".into());
    let current = example_table();
    let outcomes = [first, example_table()]
        .iter()
        .map(|old| carry_rows(old, &current, &BTreeSet::new()).is_ok())
        .collect::<Vec<_>>();
    assert_eq!(outcomes, [false, true]);
}

#[test]
fn required_test_rows_require_exact_prior_review() {
    let mut new = example_table();
    new.rows.clear();
    for id in ["fixture", "sample", "fixture\tp/lib\tsample2"] {
        assert!(carry_rows(&example_table(), &new, &BTreeSet::from([id.to_owned()])).is_err());
    }
    carry_rows(
        &example_table(),
        &new,
        &BTreeSet::from(["fixture\tp/lib\tsample".into()]),
    )
    .unwrap();
    assert!(compare_fixed(&example_table(), &new).is_err());
}

fn retained_entry(row: &Value, fact: &str, evidence_digest: &str) -> Value {
    json!({
        "id": row["id"],
        "registrationDigest": registration_digest(row),
        "retention": {
            "obligationId": row["responsibility"]["obligationId"],
            "subject": row["responsibility"]["subject"],
            "fact": fact,
            "territory": row["responsibility"]["territory"],
            "evidencePath": "src/a.rs",
            "evidenceDigest": evidence_digest,
            "ordinaryCoverageReason": "The existing ordinary test cannot observe this boundary.",
            "nativeObservation": if row["responsibility"]["territory"] == "physical_witness" {
                row["nativeEvidence"][0].clone()
            } else {
                Value::Null
            }
        }
    })
}

fn retention_report(fixture: &Fixture) -> Report {
    let head = fixture.commit();
    evaluate(&|args| run(fixture.directory.path(), args), &head, false).unwrap()
}

#[test]
fn gate_retention_checks_exact_observations_and_reports_pending_legacy() {
    let fixture = Fixture::new();
    let physical = witness("physical", "probe", "PHYSICAL");
    let mut structure = witness("structure", "inspect", "STRUCTURE");
    structure["responsibility"]["territory"] = json!("tcb_structure");
    structure["responsibility"]["q4PhysicalFact"] = json!("no");
    structure["responsibility"]["q5TrustedStructure"] = json!("yes");
    structure["responsibility"]["inputEvidence"] = json!("observed_tcb_source_structure");
    structure["impactInputs"] = json!(["src/a.rs"]);
    let report = "tests/ci/guardrail/reviews/retention.md";
    let mut decision = fixture.change(
        &[MANIFEST],
        json!({"gates":[
            retained_entry(&physical, "physical fact", &digest(b"one")),
            retained_entry(&structure, "structural fact", &digest(b"one")),
        ]}),
        |f| {
            f.manifest(&[legacy_gate(), physical.clone(), structure.clone()]);
            let path = f.directory.path().join(MANIFEST);
            let mut manifest: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            manifest["prePushRegressions"] = json!([{"id":"ordinary_regression"}]);
            f.write(MANIFEST, &manifest.to_string());
            f.write(report, "Independent observation review");
        },
    );
    decision.acceptance.as_mut().unwrap().report = report.into();
    fixture.save(&decision);
    let before = retention_report(&fixture);
    assert_eq!(before.gate_retention["physical"], GateRetention::Reviewed);
    assert_eq!(before.gate_retention["structure"], GateRetention::Reviewed);
    assert_eq!(
        before.gate_retention["legacy"],
        GateRetention::LegacyDutyUnresolved
    );
    assert!(!before.formal_gate_set_minimal);
    let report = serde_json::to_value(&before).unwrap();
    assert_eq!(report["formalGateSetMinimal"], false);
    assert_eq!(report["prePushRegressionNecessityAssessed"], false);
    assert!(!before.gate_retention.contains_key("ordinary_regression"));
    assert!(before.violations.is_empty(), "{:?}", before.violations);
    fixture.write("src/a.rs", "new bytes");
    let after = retention_report(&fixture);
    assert_eq!(
        after.gate_retention["physical"],
        GateRetention::UnconfirmedEvidence
    );
    assert_eq!(
        after.gate_retention["structure"],
        GateRetention::UnconfirmedEvidence
    );
}

#[test]
fn gate_retention_rejects_duplicate_observations_and_checker_self_credit() {
    for checker_changes in [false, true] {
        let fixture = Fixture::new();
        let one = witness("one", "probe-one", "FIRST");
        let other = witness("other", "probe-other", "SECOND");
        let checker = "crates/cockpit-verification/src/guardrail.rs";
        let report = "tests/ci/guardrail/reviews/retention.md";
        let mut paths = vec![MANIFEST];
        if checker_changes {
            paths.push(checker);
        }
        let mut decision = fixture.change(
            &paths,
            json!({"gates":[
                retained_entry(&one, "same observed fact", &digest(b"one")),
                retained_entry(&other, " same observed fact ", &digest(b"one")),
            ]}),
            |f| {
                f.manifest(&[legacy_gate(), one.clone(), other.clone()]);
                f.write(report, "Independent observation review");
                if checker_changes {
                    f.write(checker, "fn sample() {}");
                }
            },
        );
        decision.acceptance.as_mut().unwrap().report = report.into();
        fixture.save(&decision);
        let result = retention_report(&fixture);
        let expected = if checker_changes {
            GateRetention::UnconfirmedEvidence
        } else {
            GateRetention::DuplicateObservation
        };
        assert_eq!(result.gate_retention["one"], expected);
        assert_eq!(result.gate_retention["other"], expected);
        assert!(!result.formal_gate_set_minimal);
    }
}

#[test]
fn gate_retention_binds_observation_platform_and_tcb_input() {
    let physical = witness("physical", "probe", "PHYSICAL");
    let mut entry: GateEntry =
        serde_json::from_value(retained_entry(&physical, "ordinary fact", &digest(b"one")))
            .unwrap();
    assert!(retention_input_matches(
        &physical,
        entry.retention.as_ref().unwrap()
    ));
    entry
        .retention
        .as_mut()
        .unwrap()
        .native_observation
        .as_mut()
        .unwrap()
        .reason = "different".into();
    assert!(!retention_input_matches(
        &physical,
        entry.retention.as_ref().unwrap()
    ));

    let mut structure = physical.clone();
    structure["impactInputs"] = json!(["src/other/**"]);
    let evidence = entry.retention.as_mut().unwrap();
    evidence.territory = Territory::TcbStructure;
    evidence.native_observation = None;
    assert!(!retention_input_matches(&structure, evidence));
    structure["impactInputs"] = json!(["src/**"]);
    assert!(retention_input_matches(&structure, evidence));

    let legacy = json!({"id":"legacy","registrationDigest":"old"});
    let entry: GateEntry = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(serde_json::to_value(entry).unwrap(), legacy);
}

fn approved_predecessor() -> (Fixture, Decision, String) {
    let fixture = Fixture::new();
    let predecessor = fixture.change(&["src/a.rs"], json!({}), |f| {
        f.write("src/a.rs", "two");
    });
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    (fixture, predecessor, parent)
}

fn forward_decision(fixture: &Fixture, parent: &str, prior: &Decision) -> Decision {
    fixture.decision(
        &["src/a.rs"],
        json!({
            "id": "d2",
            "amendment": {"parent": parent, "predecessor": prior.id},
            "obligations": prior.obligations,
        }),
    )
}

fn finish_forward(fixture: &Fixture, planned: Decision) -> Vec<String> {
    fixture.write("src/a.rs", "three");
    fixture.record(planned);
    fixture.judge()
}

#[test]
fn approved_forward_revision_uses_the_exact_accepted_parent() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    assert_eq!(finish_forward(&fixture, planned), Vec::<String>::new());
}

#[test]
fn forward_revision_requires_the_original_accepted_preimage() {
    let (fixture, prior, _) = approved_predecessor();
    fixture.write("src/a.rs", "unapproved");
    let wrong_parent = fixture.commit();
    let planned = fixture.plan(forward_decision(&fixture, &wrong_parent, &prior));
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_rejects_unknown_original_decision() {
    let (fixture, mut prior, parent) = approved_predecessor();
    prior.id = "missing".into();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_requires_independent_predecessor_acceptance() {
    let (fixture, mut prior, _) = approved_predecessor();
    prior.acceptance = None;
    fixture.save(&prior);
    let parent = fixture.commit();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_rejects_changes_reverted_before_the_accepted_plan() {
    let (fixture, prior, parent) = approved_predecessor();
    fixture.write("src/a.rs", "unapproved");
    fixture.commit();
    fixture.write("src/a.rs", "two");
    fixture.commit();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_rejects_changes_to_the_predecessor_record_even_if_reverted() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    let record = format!("{DECISIONS}{}.json", prior.id);
    fixture.write(&record, "{}");
    fixture.commit();
    fixture.save(&prior);
    fixture.commit();
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_cannot_replace_original_obligations() {
    let (fixture, prior, parent) = approved_predecessor();
    let mut amendment = forward_decision(&fixture, &parent, &prior);
    amendment.obligations[0].reason = "different".into();
    let planned = fixture.plan(amendment);
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_keeps_full_obligations_fixed_after_plan_acceptance() {
    let (fixture, prior, parent) = approved_predecessor();
    let mut amendment = forward_decision(&fixture, &parent, &prior);
    amendment.obligations.push(Obligation {
        kind: ObligationKind::NotRequired,
        reason: "reviewed additional obligation".into(),
        evidence: vec![],
    });
    let mut planned = fixture.plan(amendment);
    planned.obligations[1].reason = "unreviewed replacement reason".into();
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_cannot_expand_scope_or_claim_gate_changes() {
    let (fixture, prior, parent) = approved_predecessor();
    let mut amendment = forward_decision(&fixture, &parent, &prior);
    amendment.paths.push("src/new.rs".into());
    let planned = fixture.plan(amendment);
    fixture.write("src/new.rs", "new");
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );

    let (fixture, prior, parent) = approved_predecessor();
    let mut amendment = forward_decision(&fixture, &parent, &prior);
    amendment.scope_corrections.push("legacy".into());
    let planned = fixture.plan(amendment);
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_rejects_duplicate_predecessor_identity() {
    let (fixture, prior, _) = approved_predecessor();
    fixture.write(
        &format!("{DECISIONS}duplicate.json"),
        &serde_json::to_string(&prior).unwrap(),
    );
    let parent = fixture.commit();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    refused(
        &finish_forward(&fixture, planned),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_cannot_delete_an_original_source() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    fs::remove_file(fixture.directory.path().join("src/a.rs")).unwrap();
    fixture.record(planned);
    refused(
        &fixture.judge(),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn ordinary_decision_digest_is_unchanged_from_the_original_checker() {
    let decision: Decision = serde_json::from_value(json!({
        "id": "digest",
        "baseline": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "requirement": "r",
        "paths": ["src/a.rs"],
        "obligations": [{"kind": "not_required", "reason": "r"}]
    }))
    .unwrap();
    assert_eq!(
        decision.plan_digest().unwrap(),
        "dd8b77e2fe4841a7ef5acc087564b0dd99da201406820418095cfd32a3b98fb2"
    );
}

#[test]
fn forward_revision_rejects_non_source_document_even_if_a_prior_record_exists() {
    let fixture = Fixture::new();
    let prior = fixture.change(&["docs/note.md"], json!({}), |f| {
        f.write("docs/note.md", "one");
    });
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    let planned = fixture.plan(fixture.decision(
        &["docs/note.md"],
        json!({
            "id": "d2",
            "amendment": {"parent": parent, "predecessor": prior.id},
            "obligations": prior.obligations,
        }),
    ));
    fixture.write("docs/note.md", "two");
    fixture.record(planned);
    refused(&fixture.judge(), "invalid forward amendment");
}

#[test]
fn prospective_plan_without_implementation_remains_pending() {
    let (fixture, prior, parent) = approved_predecessor();
    fixture.accept(forward_decision(&fixture, &parent, &prior));
    refused(&fixture.judge(), "pending forward amendment");
}

#[test]
fn forward_receipt_without_prior_plan_revision_is_invalid() {
    let (fixture, prior, parent) = approved_predecessor();
    let mut amendment = forward_decision(&fixture, &parent, &prior);
    amendment.contents = prior.contents.clone();
    fixture.accept(amendment);
    refused(&fixture.judge(), "invalid forward amendment");
}

#[test]
fn forward_revision_rejects_predecessor_duplicate_added_after_the_plan() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    fixture.write(
        &format!("{DECISIONS}duplicate.json"),
        &serde_json::to_string(&prior).unwrap(),
    );
    fixture.commit();
    refused(
        &finish_forward(&fixture, planned),
        "invalid forward amendment",
    );
}

#[test]
fn forward_revision_rejects_source_changes_from_a_preplan_sibling_merge() {
    let (fixture, prior, parent) = approved_predecessor();
    run(
        fixture.directory.path(),
        &["checkout", "-qb", "before-plan"],
    )
    .unwrap();
    fixture.write("src/a.rs", "three");
    fixture.commit();
    run(fixture.directory.path(), &["checkout", "--detach", &parent]).unwrap();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    run(
        fixture.directory.path(),
        &["merge", "--no-ff", "-m", "merge", "before-plan"],
    )
    .unwrap();
    fixture.record(planned);
    refused(
        &fixture.judge(),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn forward_revision_accepts_merge_of_source_changes_after_the_accepted_plan() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    let plan_revision = planned.plan_revision.as_deref().unwrap();
    run(fixture.directory.path(), &["checkout", "-qb", "after-plan"]).unwrap();
    fixture.write("src/a.rs", "three");
    fixture.commit();
    run(
        fixture.directory.path(),
        &["checkout", "--detach", plan_revision],
    )
    .unwrap();
    run(
        fixture.directory.path(),
        &["merge", "--no-ff", "-m", "merge", "after-plan"],
    )
    .unwrap();
    fixture.record(planned);
    assert_eq!(fixture.judge(), Vec::<String>::new());
}

#[test]
fn forward_revision_does_not_accept_unrelated_paths_of_an_original_group() {
    let fixture = Fixture::new();
    let original = fixture.change(&["src/a.rs", "src/b.rs"], json!({}), |f| {
        f.write("src/a.rs", "two");
        f.write("src/b.rs", "two");
    });
    assert!(fixture.judge().is_empty());
    fixture.write("src/b.rs", "unaccepted successor");
    let parent = fixture.commit();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &original));
    let violations = finish_forward(&fixture, planned);
    assert_eq!(violations.len(), 1, "{violations:?}");
    refused(&violations, "src/b.rs: no accepted decision planned first");
}

#[test]
fn forward_revision_rejects_wrong_canonical_decision_file() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    fixture.write("src/a.rs", "three");
    fixture.record(planned);
    fs::rename(
        fixture.directory.path().join(format!("{DECISIONS}d2.json")),
        fixture
            .directory
            .path()
            .join(format!("{DECISIONS}alias.json")),
    )
    .unwrap();
    refused(&fixture.judge(), "invalid forward amendment");
}

#[test]
fn forward_revision_rejects_duplicate_current_decision_id() {
    let (fixture, prior, parent) = approved_predecessor();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    fixture.write("src/a.rs", "three");
    let final_decision = fixture.record(planned);
    fixture.write(
        &format!("{DECISIONS}alias.json"),
        &serde_json::to_string(&final_decision).unwrap(),
    );
    refused(&fixture.judge(), "invalid forward amendment");
}

#[test]
fn forward_revision_cannot_reuse_a_parent_decision_id() {
    let (fixture, prior, _) = approved_predecessor();
    fixture.change(&["docs/note.md"], json!({"id": "d2"}), |f| {
        f.write("docs/note.md", "old");
    });
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    let planned = fixture.plan(forward_decision(&fixture, &parent, &prior));
    refused(
        &finish_forward(&fixture, planned),
        "invalid forward amendment",
    );
}

#[test]
fn new_forward_amendment_cannot_claim_a_different_baseline() {
    let (fixture, prior, parent) = approved_predecessor();
    let mut amendment = forward_decision(&fixture, &parent, &prior);
    amendment.baseline = parent;
    fixture.accept(amendment);
    refused(&fixture.judge(), "forward amendment uses wrong baseline");
}

fn finish_transition(fixture: &Fixture, decision: Decision, content: &str) -> Decision {
    let planned = fixture.plan(decision);
    fixture.write("src/a.rs", content);
    let accepted = fixture.record(planned);
    fixture.commit();
    accepted
}

#[test]
fn forward_revision_accepts_strictly_earlier_accepted_amendment_chain() {
    let (fixture, prior, parent) = approved_predecessor();
    let middle = finish_transition(
        &fixture,
        forward_decision(&fixture, &parent, &prior),
        "three",
    );
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    let mut successor = forward_decision(&fixture, &parent, &middle);
    successor.id = "d3".into();
    finish_transition(&fixture, successor, "four");
    assert!(fixture.judge().is_empty());
}

fn pending_origin(
    fixture: &Fixture,
    prior: &Decision,
    original_plan: &str,
    parent: &str,
) -> Decision {
    let tree = tree_of(&|args| run(fixture.directory.path(), args), parent).unwrap();
    fixture.decision(
        &["src/a.rs"],
        json!({
            "id": "d2",
            "obligations": prior.obligations,
            "amendment": {
                "parent": parent,
                "predecessor": prior.id,
                "origin": {
                    "kind": "planned_pending",
                    "planRevision": original_plan,
                    "preimages": {"src/a.rs": tree["src/a.rs"]},
                },
            },
        }),
    )
}

fn pending_predecessor() -> (Fixture, Decision, String, String) {
    let fixture = Fixture::new();
    let prior = fixture.accept(fixture.decision(&["src/a.rs"], json!({})));
    let original_plan = fixture.commit();
    fixture.write("src/a.rs", "two");
    let parent = fixture.commit();
    refused(
        &fixture.judge(),
        "src/a.rs: no accepted decision planned first",
    );
    (fixture, prior, original_plan, parent)
}

#[test]
fn planned_preimage_correction_admits_only_exact_current_content() {
    let (fixture, prior, original_plan, parent) = pending_predecessor();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    assert!(fixture.judge().is_empty());
    let record = tree_of(&|args| run(fixture.directory.path(), args), &parent).unwrap();
    let head = fixture.commit();
    let current = tree_of(&|args| run(fixture.directory.path(), args), &head).unwrap();
    assert_eq!(
        record[&format!("{DECISIONS}d1.json")],
        current[&format!("{DECISIONS}d1.json")]
    );
    assert!(prior.contents.is_empty());
    assert!(prior.plan_revision.is_none());
}

fn rewritten_pending_predecessor() -> (Fixture, Decision, String, String, String) {
    let fixture = Fixture::new();
    let draft = fixture.decision(&["src/a.rs", "src/b.rs"], json!({}));
    fixture.save(&draft);
    fixture.commit();
    let original = fixture.accept(draft);
    let first = fixture.commit();
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "unresolved other source");
    fixture.commit();
    let mut revised = original;
    revised
        .requirement
        .push_str("\nForward review of the same unresolved scope.");
    let revised = fixture.accept(revised);
    let second = fixture.commit();
    let parent = fixture.commit();
    refused(
        &fixture.judge(),
        "src/a.rs: no accepted decision planned first",
    );
    (fixture, revised, first, second, parent)
}

fn historical_recovery(
    fixture: &Fixture,
    prior: &Decision,
    first: &str,
    second: &str,
    parent: &str,
) -> Decision {
    let git = |args: &[&str]| run(fixture.directory.path(), args);
    let record = format!("{DECISIONS}{}.json", prior.id);
    let first_object = exact_tree_object(&git, first, &record).unwrap().unwrap();
    let second_object = exact_tree_object(&git, second, &record).unwrap().unwrap();
    let tree = tree_of(&git, parent).unwrap();
    fixture.decision(&["src/a.rs"], json!({"id":"d2","obligations":prior.obligations,
        "amendment":{"parent":parent,"predecessor":prior.id,"origin":{
            "kind":"unaccepted_plan_history","originalPlanRevision":first,"originalPlanObject":first_object,
            "supersedingPlanRevision":second,"supersedingPlanObject":second_object,
            "preimages":{"src/a.rs":tree["src/a.rs"]}
        }}}))
}

#[test]
fn recovery_admits_only_the_new_corrected_source_and_preserves_unaccepted_history() {
    let (fixture, prior, first, second, parent) = rewritten_pending_predecessor();
    let original = tree_of(&|args| run(fixture.directory.path(), args), &parent).unwrap();
    let correction = historical_recovery(&fixture, &prior, &first, &second, &parent);
    let planned = fixture.plan(correction);
    refused(&fixture.judge(), "pending forward amendment");
    finish_forward(&fixture, planned);
    let current = fixture.commit();
    let final_tree = tree_of(&|args| run(fixture.directory.path(), args), &current).unwrap();
    assert_eq!(
        original[&format!("{DECISIONS}d1.json")],
        final_tree[&format!("{DECISIONS}d1.json")]
    );
    assert!(prior.contents.is_empty() && prior.plan_revision.is_none());
    assert_ne!(original["src/a.rs"], final_tree["src/a.rs"]);
    let violations = fixture.judge();
    assert_eq!(violations.len(), 1, "{violations:?}");
    refused(&violations, "src/b.rs: no accepted decision planned first");
}

#[test]
fn recovery_rejects_wrong_plan_versions_scope_or_obligation_changes() {
    for defect in [
        "wrong_original",
        "scope",
        "obligation",
        "stale_object",
        "late_rewrite",
    ] {
        let (fixture, mut prior, first, second, mut parent) = rewritten_pending_predecessor();
        if defect == "scope" {
            prior.paths.push("README.md".into());
            fixture.accept(prior.clone());
            parent = fixture.commit();
        }
        if defect == "obligation" {
            prior.obligations[0].reason = "different".into();
            fixture.accept(prior.clone());
            parent = fixture.commit();
        }
        if defect == "late_rewrite" {
            prior.requirement.push_str("\nOther plan.");
            fixture.accept(prior.clone());
            parent = fixture.commit();
        }
        let mut decision = historical_recovery(
            &fixture,
            &prior,
            if defect == "wrong_original" {
                &second
            } else {
                &first
            },
            &second,
            &parent,
        );
        if defect == "stale_object" {
            let Some(amendment) = decision.amendment.as_mut() else {
                panic!()
            };
            let SourceOrigin::UnacceptedPlanHistory {
                original_plan_object,
                ..
            } = &mut amendment.origin
            else {
                panic!()
            };
            *original_plan_object = format!("100644 {}", "0".repeat(40));
        }
        let planned = fixture.plan(decision);
        refused(
            &finish_forward(&fixture, planned),
            "invalid forward amendment",
        );
    }
}

#[test]
fn recovery_rejects_preplan_touch_and_duplicate_historical_record() {
    for duplicate in [false, true] {
        let fixture = Fixture::new();
        if !duplicate {
            fixture.write("src/a.rs", "before plan");
            fixture.commit();
            fixture.write("src/a.rs", "one");
            fixture.commit();
        }
        let original = fixture.accept(fixture.decision(&["src/a.rs"], json!({})));
        let first = fixture.commit();
        if duplicate {
            let alias = format!("{DECISIONS}alias.json");
            fixture.write(&alias, &serde_json::to_string(&original).unwrap());
            fixture.commit();
            std::fs::remove_file(fixture.directory.path().join(alias)).unwrap();
            fixture.commit();
        }
        fixture.write("src/a.rs", "two");
        fixture.commit();
        let mut revised = original;
        revised.requirement.push_str("\nForward review.");
        let revised = fixture.accept(revised);
        let second = fixture.commit();
        let parent = fixture.commit();
        let decision = historical_recovery(&fixture, &revised, &first, &second, &parent);
        let planned = fixture.plan(decision);
        refused(
            &finish_forward(&fixture, planned),
            "invalid forward amendment",
        );
    }
}

#[test]
fn recovery_rejects_baseline_records_even_when_removed_before_the_original_plan() {
    for kind in ["canonical", "alias", "selected-content"] {
        let mut fixture = Fixture::initial_tree();
        let root_commit = fixture.commit();
        let mut earlier = fixture.decision(&["src/a.rs"], json!({}));
        earlier.baseline = root_commit.clone();
        if kind == "selected-content" {
            earlier.id = "prior-content".into();
            earlier.plan_revision = Some(root_commit.clone());
            let tree = tree_of(&|args| run(fixture.directory.path(), args), &root_commit).unwrap();
            earlier
                .contents
                .insert("src/a.rs".into(), Some(tree["src/a.rs"].clone()));
        }
        let earlier = fixture.accept(earlier);
        let canonical = format!("{DECISIONS}{}.json", earlier.id);
        let historical = if kind == "alias" {
            let alias = format!("{DECISIONS}alias.json");
            std::fs::rename(
                fixture.directory.path().join(&canonical),
                fixture.directory.path().join(&alias),
            )
            .unwrap();
            alias
        } else {
            canonical
        };
        fixture.baseline = fixture.commit();
        fixture.accept_baseline(&fixture.baseline, None);
        fixture.commit();
        std::fs::remove_file(fixture.directory.path().join(historical)).unwrap();
        fixture.commit();
        let original = fixture.accept(fixture.decision(&["src/a.rs"], json!({})));
        let first = fixture.commit();
        fixture.write("src/a.rs", "two");
        fixture.commit();
        let mut revised = original;
        revised.requirement.push_str("\nForward review.");
        let revised = fixture.accept(revised);
        let second = fixture.commit();
        let parent = fixture.commit();
        let decision = historical_recovery(&fixture, &revised, &first, &second, &parent);
        let planned = fixture.plan(decision);
        refused(
            &finish_forward(&fixture, planned),
            "invalid forward amendment",
        );
    }
}

#[test]
fn recovery_rejects_a_hidden_preplan_source_in_a_later_merge() {
    let fixture = Fixture::new();
    let root = fixture.directory.path();
    let common = fixture.commit();
    fixture.write("src/a.rs", "sibling source before plan");
    let sibling = fixture.commit();
    run(root, &["checkout", "--detach", &common]).unwrap();
    let original = fixture.accept(fixture.decision(&["src/a.rs"], json!({})));
    let first = fixture.commit();
    run(root, &["merge", "--no-ff", "-m", "later merge", &sibling]).unwrap();
    fixture.write("src/a.rs", "two");
    fixture.commit();
    let mut revised = original;
    revised.requirement.push_str("\nForward review.");
    let revised = fixture.accept(revised);
    let second = fixture.commit();
    let parent = fixture.commit();
    let decision = historical_recovery(&fixture, &revised, &first, &second, &parent);
    let planned = fixture.plan(decision);
    refused(
        &finish_forward(&fixture, planned),
        "invalid forward amendment",
    );
}

#[test]
fn recovery_rejects_noop_and_any_earlier_accepted_source_content() {
    let (fixture, prior, first, second, parent) = rewritten_pending_predecessor();
    let planned = fixture.plan(historical_recovery(
        &fixture, &prior, &first, &second, &parent,
    ));
    fixture.record(planned);
    refused(&fixture.judge(), "invalid forward amendment");

    let fixture = Fixture::new();
    let original = fixture.accept(fixture.decision(&["src/a.rs"], json!({})));
    let first = fixture.commit();
    let other = fixture.plan(fixture.decision(&["src/a.rs"], json!({"id":"accepted-other"})));
    fixture.write("src/a.rs", "two");
    fixture.record(other);
    fixture.commit();
    let mut revised = original;
    revised.requirement.push_str("\nForward review.");
    let revised = fixture.accept(revised);
    let second = fixture.commit();
    let parent = fixture.commit();
    let planned = fixture.plan(historical_recovery(
        &fixture, &revised, &first, &second, &parent,
    ));
    refused(
        &finish_forward(&fixture, planned),
        "invalid forward amendment",
    );
}

#[test]
fn chained_forward_revision_rejects_changed_earlier_receipt() {
    let (fixture, mut prior, parent) = approved_predecessor();
    let middle = finish_transition(
        &fixture,
        forward_decision(&fixture, &parent, &prior),
        "three",
    );
    assert!(fixture.judge().is_empty());
    prior.requirement = "different".into();
    fixture.accept(prior);
    let parent = fixture.commit();
    let mut successor = forward_decision(&fixture, &parent, &middle);
    successor.id = "d3".into();
    finish_transition(&fixture, successor, "four");
    refused(&fixture.judge(), "decision d3: invalid forward amendment");
}

#[test]
fn forward_revision_chain_depth_is_bounded() {
    let (fixture, prior, parent) = approved_predecessor();
    let git = |args: &[&str]| run(fixture.directory.path(), args);
    let base = tree_of(&git, &fixture.baseline).unwrap();
    assert!(planned_first_at_depth(
        &git,
        (&fixture.baseline, &base),
        &parent,
        &prior,
        MAX_CHAIN - 1
    ));
    assert!(!planned_first_at_depth(
        &git,
        (&fixture.baseline, &base),
        &parent,
        &prior,
        MAX_CHAIN
    ));
}

#[test]
fn planned_preimage_correction_preserves_partial_unrelated_acceptance() {
    let fixture = Fixture::new();
    let planned = fixture.plan(fixture.decision(&["src/a.rs", "src/b.rs"], json!({})));
    let original_plan = planned.plan_revision.clone().unwrap();
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "other");
    let mut prior = fixture.record(planned);
    prior.contents.remove("src/a.rs");
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    assert_eq!(prior.contents.len(), 1);
    let violations = fixture.judge();
    assert_eq!(violations.len(), 1, "{violations:?}");
    refused(&violations, "src/a.rs: no accepted decision planned first");
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    assert!(fixture.judge().is_empty());
}

#[test]
fn planned_preimage_correction_rejects_original_unaccepted_plan() {
    let fixture = Fixture::new();
    let mut prior = fixture.decision(&["src/a.rs"], json!({}));
    fixture.save(&prior);
    let original_plan = fixture.commit();
    fixture.write("src/a.rs", "two");
    prior.plan_revision = Some(original_plan.clone());
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_original_preplan_change_revert_on_other_path() {
    let fixture = Fixture::new();
    fixture.write("src/b.rs", "early");
    fixture.commit();
    fs::remove_file(fixture.directory.path().join("src/b.rs")).unwrap();
    fixture.commit();
    let prior = fixture.accept(fixture.decision(&["src/a.rs", "src/b.rs"], json!({})));
    let original_plan = fixture.commit();
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "later");
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_original_preplan_sibling_merge_on_other_path() {
    let fixture = Fixture::new();
    let branch =
        String::from_utf8(run(fixture.directory.path(), &["branch", "--show-current"]).unwrap())
            .unwrap();
    let branch = branch.trim();
    run(
        fixture.directory.path(),
        &["checkout", "-qb", "before-original-plan"],
    )
    .unwrap();
    fixture.write("src/b.rs", "early");
    fixture.commit();
    run(fixture.directory.path(), &["checkout", "-q", branch]).unwrap();
    let prior = fixture.accept(fixture.decision(&["src/a.rs", "src/b.rs"], json!({})));
    let original_plan = fixture.commit();
    fixture.write("src/a.rs", "two");
    fixture.commit();
    run(
        fixture.directory.path(),
        &["merge", "--no-ff", "-m", "merge", "before-original-plan"],
    )
    .unwrap();
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_stale_preimage() {
    let (fixture, prior, original_plan, parent) = pending_predecessor();
    let mut correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    let SourceOrigin::PlannedPending { preimages, .. } =
        &mut correction.amendment.as_mut().unwrap().origin
    else {
        unreachable!()
    };
    let tree = tree_of(
        &|args| run(fixture.directory.path(), args),
        &fixture.baseline,
    )
    .unwrap();
    preimages.insert("src/a.rs".into(), tree["src/a.rs"].clone());
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_any_selected_content_key() {
    let (fixture, prior, parent) = approved_predecessor();
    let original_plan = prior.plan_revision.clone().unwrap();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");

    let (fixture, mut prior, original_plan, _) = pending_predecessor();
    prior.plan_revision = Some(original_plan.clone());
    prior.contents.insert("src/a.rs".into(), None);
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_changed_original_obligations() {
    let (fixture, mut prior, original_plan, _) = pending_predecessor();
    prior.plan_revision = Some(original_plan.clone());
    prior.obligations[0].reason = "changed reason".into();
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_wrong_recorded_plan_revision() {
    let (fixture, mut prior, original_plan, parent) = pending_predecessor();
    prior.plan_revision = Some(parent);
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_rejects_new_preplan_touch_and_revert() {
    let (fixture, prior, original_plan, parent) = pending_predecessor();
    fixture.write("src/a.rs", "unapproved");
    fixture.commit();
    fixture.write("src/a.rs", "two");
    fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_requires_independent_final_content_acceptance() {
    let (fixture, prior, original_plan, parent) = pending_predecessor();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    let mut final_decision = finish_transition(&fixture, correction, "three");
    final_decision.acceptance = None;
    fixture.save(&final_decision);
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_correction_cannot_claim_gate_changes() {
    let (fixture, prior, original_plan, parent) = pending_predecessor();
    let mut correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    correction.retired_gates.push(Retirement {
        id: "legacy".into(),
        replacement: vec![],
        requirement_withdrawn: Some("changed".into()),
    });
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn accepted_origin_keeps_v1_decision_digest() {
    let decision: Decision = serde_json::from_value(json!({
        "id": "digest",
        "baseline": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "requirement": "r",
        "paths": ["src/a.rs"],
        "obligations": [{"kind": "not_required", "reason": "r"}],
        "amendment": {"parent":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","predecessor":"prior"}
    }))
    .unwrap();
    assert_eq!(
        decision.plan_digest().unwrap(),
        "ed358e381c373f59c469975a7e56f206ba71e2535af1292ec8df7238a2dce25e"
    );
    let mut explicit = serde_json::to_value(&decision).unwrap();
    explicit["amendment"]["origin"] = json!({"kind":"accepted"});
    let explicit: Decision = serde_json::from_value(explicit).unwrap();
    assert_eq!(
        explicit.plan_digest().unwrap(),
        decision.plan_digest().unwrap()
    );
}

#[test]
fn historical_transition_does_not_admit_later_unaccepted_source() {
    let (fixture, prior, parent) = approved_predecessor();
    finish_transition(
        &fixture,
        forward_decision(&fixture, &parent, &prior),
        "three",
    );
    assert!(fixture.judge().is_empty());
    fixture.write("src/a.rs", "four");
    let violations = fixture.judge();
    assert_eq!(violations.len(), 1, "{violations:?}");
    refused(&violations, "src/a.rs: no accepted decision planned first");
}

#[test]
fn historical_transition_rejects_replaced_or_reverted_final_receipt() {
    let (fixture, prior, parent) = approved_predecessor();
    let original = finish_transition(
        &fixture,
        forward_decision(&fixture, &parent, &prior),
        "three",
    );
    assert!(fixture.judge().is_empty());
    let mut changed = original.clone();
    changed.acceptance.as_mut().unwrap().report = "other".into();
    fixture.save(&changed);
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
    fixture.save(&original);
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn historical_transition_chain_keeps_unrelated_unaccepted_path_red() {
    let fixture = Fixture::new();
    let original = fixture.change(&["src/a.rs", "src/b.rs"], json!({}), |f| {
        f.write("src/a.rs", "two");
        f.write("src/b.rs", "two");
    });
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    let mut middle = forward_decision(&fixture, &parent, &original);
    middle.paths.push("src/b.rs".into());
    let middle = fixture.plan(middle);
    fixture.write("src/a.rs", "three");
    fixture.write("src/b.rs", "three");
    let middle = fixture.record(middle);
    assert!(fixture.judge().is_empty());
    fixture.write("src/b.rs", "unaccepted");
    let parent = fixture.commit();
    let mut successor = forward_decision(&fixture, &parent, &middle);
    successor.id = "d3".into();
    finish_transition(&fixture, successor, "four");
    let violations = fixture.judge();
    assert_eq!(violations.len(), 1, "{violations:?}");
    refused(&violations, "src/b.rs: no accepted decision planned first");
}

fn accepted_middle() -> (Fixture, Decision, Decision) {
    let (fixture, original, parent) = approved_predecessor();
    let middle = finish_transition(
        &fixture,
        forward_decision(&fixture, &parent, &original),
        "three",
    );
    assert!(fixture.judge().is_empty());
    (fixture, original, middle)
}

fn unauthorized_touch_and_revert(fixture: &Fixture) {
    fixture.write("src/a.rs", "unaccepted");
    fixture.commit();
    fixture.write("src/a.rs", "three");
    fixture.commit();
}

#[test]
fn latest_transition_rejects_unauthorized_source_touch_and_revert() {
    let (fixture, _, _) = accepted_middle();
    unauthorized_touch_and_revert(&fixture);
    refused(
        &fixture.judge(),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn later_transition_rejects_unapproved_gap_before_exact_preimage() {
    let (fixture, _, middle) = accepted_middle();
    unauthorized_touch_and_revert(&fixture);
    let parent = fixture.commit();
    let mut successor = forward_decision(&fixture, &parent, &middle);
    successor.id = "d3".into();
    finish_transition(&fixture, successor, "four");
    refused(&fixture.judge(), "decision d3: invalid forward amendment");
}

#[test]
fn latest_transition_cannot_fall_back_to_original_receipt() {
    let (fixture, _, _) = accepted_middle();
    fixture.write("src/a.rs", "two");
    refused(
        &fixture.judge(),
        "src/a.rs: no accepted decision planned first",
    );
}

#[test]
fn later_transition_cannot_reuse_original_accepted_origin() {
    let (fixture, original, _) = accepted_middle();
    fixture.write("src/a.rs", "two");
    let parent = fixture.commit();
    let mut successor = forward_decision(&fixture, &parent, &original);
    successor.id = "d3".into();
    finish_transition(&fixture, successor, "four");
    refused(&fixture.judge(), "decision d3: invalid forward amendment");
}

#[test]
fn later_pending_origin_cannot_reuse_original_pending_record() {
    let (fixture, original, original_plan, parent) = pending_predecessor();
    let first = pending_origin(&fixture, &original, &original_plan, &parent);
    finish_transition(&fixture, first, "three");
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    let mut later = pending_origin(&fixture, &original, &original_plan, &parent);
    later.id = "d3".into();
    finish_transition(&fixture, later, "four");
    refused(&fixture.judge(), "decision d3: invalid forward amendment");
}

fn proposed_object(fixture: &Fixture, path: &str, contents: &str) -> String {
    fixture.write(path, contents);
    let object =
        String::from_utf8(run(fixture.directory.path(), &["hash-object", path]).unwrap()).unwrap();
    fs::remove_file(fixture.directory.path().join(path)).unwrap();
    format!("100644 {}", object.trim())
}

fn declared_partial_plan(fixture: &Fixture) -> (Decision, String) {
    let object = proposed_object(fixture, "src/b.rs", "two");
    let mut prior = fixture.decision(&["src/a.rs", "src/b.rs"], json!({}));
    prior.contents.insert("src/b.rs".into(), Some(object));
    let prior = fixture.accept(prior);
    let original_plan = fixture.commit();
    (prior, original_plan)
}

#[test]
fn planned_preimage_uses_actual_partial_receipt_not_current_unrelated_objects() {
    let fixture = Fixture::new();
    let (mut prior, original_plan) = declared_partial_plan(&fixture);
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "two");
    fixture.commit();
    prior.plan_revision = Some(original_plan.clone());
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let unrelated = fixture.decision(
        &["src/b.rs"],
        json!({
            "id":"d3",
            "obligations":prior.obligations,
            "amendment":{"parent":parent,"predecessor":prior.id},
        }),
    );
    let unrelated = fixture.plan(unrelated);
    fixture.write("src/b.rs", "three");
    fixture.record(unrelated);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    assert!(fixture.judge().is_empty());
}

#[test]
fn plan_only_proposals_do_not_claim_other_content() {
    let fixture = Fixture::new();
    let (prior, original_plan) = declared_partial_plan(&fixture);
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "two");
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    let violations = fixture.judge();
    assert_eq!(violations.len(), 1, "{violations:?}");
    refused(&violations, "src/b.rs: no accepted decision planned first");
}

#[test]
fn planned_preimage_rejects_empty_partial_receipt() {
    let (fixture, mut prior, original_plan, _) = pending_predecessor();
    prior.plan_revision = Some(original_plan.clone());
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_rejects_out_of_scope_planned_and_partial_objects() {
    let fixture = Fixture::new();
    let mut prior = fixture.decision(&["src/a.rs"], json!({}));
    prior.contents.insert(
        "src/b.rs".into(),
        Some(proposed_object(&fixture, "src/b.rs", "two")),
    );
    let mut prior = fixture.accept(prior);
    let original_plan = fixture.commit();
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "two");
    fixture.commit();
    prior.plan_revision = Some(original_plan.clone());
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");

    let fixture = Fixture::new();
    let (mut prior, original_plan) = declared_partial_plan(&fixture);
    prior.contents.insert(
        "src/c.rs".into(),
        Some(proposed_object(&fixture, "src/c.rs", "other")),
    );
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "two");
    fixture.write("src/c.rs", "other");
    fixture.commit();
    prior.plan_revision = Some(original_plan.clone());
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_rejects_unbound_historical_partial_object() {
    let fixture = Fixture::new();
    let (mut prior, original_plan) = declared_partial_plan(&fixture);
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "different");
    fixture.commit();
    prior.plan_revision = Some(original_plan.clone());
    let prior = fixture.accept(prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn planned_preimage_rejects_replaced_historical_partial_receipt() {
    let fixture = Fixture::new();
    let (mut prior, original_plan) = declared_partial_plan(&fixture);
    fixture.write("src/a.rs", "two");
    fixture.write("src/b.rs", "two");
    fixture.commit();
    prior.plan_revision = Some(original_plan.clone());
    let mut prior = fixture.accept(prior);
    fixture.commit();
    prior.acceptance.as_mut().unwrap().report = "changed".into();
    fixture.save(&prior);
    let parent = fixture.commit();
    let correction = pending_origin(&fixture, &prior, &original_plan, &parent);
    finish_transition(&fixture, correction, "three");
    refused(&fixture.judge(), "decision d2: invalid forward amendment");
}

#[test]
fn verified_baseline_seals_earlier_source_transition_ownership() {
    let (mut fixture, _, _) = accepted_middle();
    let previous = fixture.baseline.clone();
    let revision = fixture.commit();
    fixture.accept_baseline(&revision, Some(&previous));
    fixture.commit();
    fixture.baseline = revision;
    assert!(fixture.judge().is_empty());
    let prior = fixture.change(&["src/a.rs"], json!({"id":"d4"}), |f| {
        f.write("src/a.rs", "four");
    });
    assert!(fixture.judge().is_empty());
    let parent = fixture.commit();
    let mut successor = forward_decision(&fixture, &parent, &prior);
    successor.id = "d5".into();
    finish_transition(&fixture, successor, "five");
    assert!(fixture.judge().is_empty());
}
