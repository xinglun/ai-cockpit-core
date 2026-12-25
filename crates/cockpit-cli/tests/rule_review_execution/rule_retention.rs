use super::*;

/// A self-declared Work Item must not clear or weaken an effective rule.
#[test]
fn submit_project_rule_refuses_to_remove_or_weaken_an_effective_rule() {
    if run_without_fixture_git_config() {
        return;
    }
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
    fs::write(primary.join(RULE), SCHEMA_TWO).unwrap();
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

    let weakened = SCHEMA_TWO
        .replace("restriction = \"deny\"", "restriction = \"require_review\"")
        .replace("expect = \"denied\"", "expect = \"review_required\"");
    for candidate in ["schema_version = 2\nrules = []\ncases = []\n", &weakened] {
        fs::write(linked.join(RULE), candidate).unwrap();
        git(&linked, ["add", "--", RULE]);
        let refused = run(&linked, &["submit-project-rule", "--work-item", WI]);
        assert!(!refused.status.success(), "{refused:?}");
        assert_eq!(git(&remote, ["rev-parse", "refs/heads/main"]).stdout, prior);
    }
}
