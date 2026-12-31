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
        // Every frozen gate is in the ledger.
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

    /// Commit the accepted plan while its paths are still unchanged.
    fn plan(&self, decision: Decision) -> Decision {
        let mut decision = self.accept(decision);
        decision.plan_revision = Some(self.commit());
        decision
    }

    /// Accept the content the working tree now holds for every planned path.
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

    /// Plan, apply the change, then accept it.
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
    // A later rewrite of an accepted file needs a new acceptance.
    fixture.write("src/a.rs", "three");
    refused(&fixture.judge(), "accepted this content");
    fixture.write("src/other.rs", "unplanned");
    refused(&fixture.judge(), "src/other.rs: changed without");

    // A decision written after the implementation is not a plan.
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
    let mut fixture = Fixture::new();
    fixture.write("crates/x/src/pay.rs", "rule");
    fixture.write(
        "crates/x/tests/formal/pay.rs",
        "#[path = \"../../src/pay.rs\"]\nmod rule;",
    );
    fixture.baseline = fixture.commit();
    // Start a fresh chain that already holds the proven file.
    fs::remove_dir_all(fixture.directory.path().join(".git")).unwrap();
    fs::remove_file(fixture.directory.path().join(BASELINE)).unwrap();
    run(fixture.directory.path(), &["init", "-q"]).unwrap();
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
    // The ledger is unchanged, so only the manifest is in the plan.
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
        let mut fixture = Fixture::new();
        let mut wide = legacy_gate();
        wide["impactInputs"] = json!(["src/m/**"]);
        fixture.write("src/m/x.rs", "x");
        fixture.manifest(&[wide]);
        fs::remove_dir_all(fixture.directory.path().join(".git")).unwrap();
        fs::remove_file(fixture.directory.path().join(BASELINE)).unwrap();
        run(fixture.directory.path(), &["init", "-q"]).unwrap();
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

    // Deleting the record does not start a new chain.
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
    // A commit without parents that carries changed code.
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
    // Implement, revert, plan, then restore.
    fixture.write("src/a.rs", "two");
    fixture.commit();
    fixture.write("src/a.rs", "one");
    fixture.change(&["src/a.rs"], json!({}), |f| f.write("src/a.rs", "two"));
    refused(&fixture.judge(), "planned first");

    // A wrapped include still compiles the document in.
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
    // The legacy entry is outside the legal domain: its rule needs a proof.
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
    // One case, a skipping run or another harness mode is not the suite.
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
    // Harness modes keep gates apart; reporting flags do not.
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
