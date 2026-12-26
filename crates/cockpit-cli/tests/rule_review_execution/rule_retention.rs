use super::*;

/// A self-declared Work Item must not clear or weaken an effective rule on its
/// own judgement: it waits for a recorded decision on the exact change.
#[test]
fn removing_or_weakening_an_effective_rule_waits_for_an_exact_human_decision() {
    if run_without_fixture_git_config() {
        return;
    }
    exercise_rule_change(SCHEMA_TWO);
}

/// Rules that carry a publication budget stay maintainable through the shipped
/// entry: the responsible person's approval covers the exact change.
#[test]
fn budgeted_rules_can_be_maintained_after_an_exact_human_decision() {
    if run_without_fixture_git_config() {
        return;
    }
    exercise_rule_change(&format!(
        "{SCHEMA_TWO}\n[publication_budget]\nfamily = \"configured_rule_publication\"\ncapacity = 1\nparent_origin = \"sha256:{}\"\n",
        "a".repeat(64)
    ));
}

/// Tightening adds protection, so it is published without a decision.
#[test]
fn tightening_an_effective_rule_is_published_without_a_decision() {
    if run_without_fixture_git_config() {
        return;
    }
    exercise_rule_change(
        &SCHEMA_TWO
            .replace("restriction = \"deny\"", "restriction = \"require_review\"")
            .replace("expect = \"denied\"", "expect = \"review_required\""),
    );
}

fn exercise_rule_change(baseline: &str) {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().canonicalize().unwrap();
    let primary = root.join("repo");
    let remote = root.join("remote.git");
    let linked = root.join("worktree");
    let controls = root.join("controls.json");
    fs::create_dir(&primary).unwrap();
    git(&primary, ["init", "-q", "-b", "main"]);
    git(&primary, ["config", "user.name", "Rule fixture"]);
    git(
        &primary,
        ["config", "user.email", "fixture@example.invalid"],
    );
    git(&primary, ["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(primary.join(".ai/governance")).unwrap();
    fs::write(primary.join(RULE), baseline).unwrap();
    git(&primary, ["add", "--", RULE]);
    git(&primary, ["commit", "-qm", "owner publishes a deny rule"]);
    let prior = git(&primary, ["rev-parse", "HEAD"]).stdout;
    git(
        &primary,
        ["clone", "-q", "--bare", "--no-local", ".", "../remote.git"],
    );
    git(
        &primary,
        ["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&primary, ["fetch", "-q", "origin", "main"]);
    success(&primary, &["attach", "--development-base", "origin:main"]);
    git(
        &primary,
        ["worktree", "add", "-qb", "agent", "../worktree", "HEAD"],
    );
    success(&linked, &["attach"]);
    success(
        &linked,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            WI,
            "--intent",
            "Tidy project rules",
            "--goal",
            "Tidy project rules",
            "--scope",
            RULE,
            "--authority",
            "authorized",
            "--acceptance",
            "A1: rule is verified",
            "--required-evidence",
            "verification",
        ],
    );
    fs::write(
        linked.join(RULE),
        "schema_version = 2\nrules = []\ncases = []\n",
    )
    .unwrap();
    git(&linked, ["add", "--", RULE]);
    success(
        &linked,
        &[
            "preflight",
            "--contract",
            ".ai/work-items/active/WI-RULE-REVIEW.contract.json",
        ],
    );
    success(&linked, &["checkpoint", "--id", WI]);
    fs::write(&controls, br#"{"acceptanceEvidence":[{"acceptanceId":"A1","evidence":[{"type":"test","path":".ai/governance/rules.toml","locator":"fixture","verification":"passed"}]}],"intentAlignment":{"state":"resolved","evidence":[".ai/governance/rules.toml"]}}"#).unwrap();
    success(
        &linked,
        &[
            "work-item",
            "controls",
            "--id",
            WI,
            "--input",
            controls.to_str().unwrap(),
        ],
    );

    let budget = baseline
        .find("\n[publication_budget]")
        .map_or("", |start| &baseline[start..]);
    let removal = &format!("schema_version = 2\nrules = []\ncases = []\n{budget}");
    let weakened = baseline
        .replace("restriction = \"deny\"", "restriction = \"require_review\"")
        .replace("expect = \"denied\"", "expect = \"review_required\"");
    let remote_tip = || git(&remote, ["rev-parse", "refs/heads/main"]).stdout;
    let submit = |candidate: &str| {
        fs::write(linked.join(RULE), candidate).unwrap();
        git(&linked, ["add", "--", RULE]);
        let output = run(&linked, &["submit-project-rule", "--work-item", WI]);
        let report: serde_json::Value =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
        (output.status.success(), report)
    };
    let decide = |request: &str, decision: &str| {
        run(
            &linked,
            &[
                "work-item",
                "rule-change-decision",
                "--id",
                WI,
                "--request",
                request,
                "--human-decision",
                decision,
                "--actor",
                "project-owner",
                "--authority-source",
                "fixture-instruction",
                "--reason",
                "fixture",
            ],
        )
    };
    let status = || -> serde_json::Value {
        let output = success(&linked, &["work-item", "status", "--id", WI, "--json"]);
        serde_json::from_slice(&output.stdout).unwrap()
    };

    if baseline.contains("require_review") {
        let (published, tightened) = submit(SCHEMA_TWO);
        assert!(published, "{tightened}");
        assert_eq!(tightened["state"], "published", "{tightened}");
        assert_eq!(status()["humanDecisionRequired"], false);
        assert_ne!(remote_tip(), prior);
        return;
    }

    let (published, first) = submit(removal);
    assert!(!published, "{first}");
    assert_eq!(first["state"], "awaiting_approval", "{first}");
    assert_eq!(first["change"]["removesOrWeakens"], true);
    assert_eq!(first["change"]["currentRules"][0]["restriction"], "deny");
    assert_eq!(first["change"]["proposedRules"], serde_json::json!([]));
    assert_eq!(first["independentApprovalVerified"], false);
    assert_eq!(remote_tip(), prior);
    let waiting = status();
    assert_eq!(waiting["humanDecisionRequired"], true, "{waiting}");
    // Asking again is not approval.
    assert_eq!(submit(removal).1["state"], "awaiting_approval");
    assert!(!run(&linked, &["finish", "--id", WI]).status.success());

    let removal_request = first["request"].as_str().unwrap().to_owned();
    assert!(
        decide(&removal_request, "reject_rule_change")
            .status
            .success()
    );
    assert!(
        !decide(&removal_request, "approve_rule_change")
            .status
            .success()
    );
    assert_eq!(submit(removal).1["reason"], "rule_change_rejected");
    assert_eq!(remote_tip(), prior);

    let (_, second) = submit(&weakened);
    assert_eq!(second["state"], "awaiting_approval", "{second}");
    let weaken_request = second["request"].as_str().unwrap().to_owned();
    // A decision on another request does not carry over.
    assert!(
        !decide(&removal_request, "approve_rule_change")
            .status
            .success()
    );
    assert_eq!(submit(&weakened).1["state"], "awaiting_approval");
    assert_eq!(remote_tip(), prior);

    assert!(
        decide(&weaken_request, "approve_rule_change")
            .status
            .success()
    );
    assert_eq!(status()["humanDecisionRequired"], false);
    let (published, report) = submit(&weakened);
    assert!(published, "{report}");
    assert_eq!(report["state"], "published");
    assert_eq!(report["approvalAssurance"], "self_declared");
    assert_eq!(
        git(&remote, ["show", &format!("refs/heads/main:{RULE}")]).stdout,
        weakened.as_bytes()
    );
    assert_ne!(remote_tip(), prior);
}
