use super::*;
use serde_json::Value;

const NO_RULES: &str = "schema_version = 2\nrules = []\ncases = []\n";
const WORK: &str = "refs/heads/agent";

struct Publication {
    _base: tempfile::TempDir,
    remote: std::path::PathBuf,
    linked: std::path::PathBuf,
}

impl Publication {
    /// A checkpointed Work Item on branch `agent`, scoped to `notes.txt`, in a
    /// repository whose development base publishes `rules`.
    fn new(rules: &str) -> Self {
        Self::with_rules(Some(rules))
    }

    fn with_rules(rules: Option<&str>) -> Self {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().canonicalize().unwrap();
        let primary = root.join("repo");
        let remote = root.join("remote.git");
        let linked = root.join("worktree");
        fs::create_dir(&primary).unwrap();
        git(&primary, ["init", "-q", "-b", "main"]);
        git(&primary, ["config", "user.name", "Publication fixture"]);
        git(
            &primary,
            ["config", "user.email", "fixture@example.invalid"],
        );
        git(&primary, ["config", "commit.gpgsign", "false"]);
        if let Some(rules) = rules {
            fs::create_dir_all(primary.join(".ai/governance")).unwrap();
            fs::write(primary.join(RULE), rules).unwrap();
            git(&primary, ["add", "--", RULE]);
        } else {
            fs::write(primary.join("README.md"), "fixture\n").unwrap();
            git(&primary, ["add", "--", "README.md"]);
        }
        git(&primary, ["commit", "-qm", "baseline"]);
        git(
            &primary,
            ["clone", "-q", "--bare", "--no-local", ".", "../remote.git"],
        );
        git(
            &primary,
            ["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&primary, ["fetch", "-q", "origin", "main"]);
        // A repository without rules needs no setup choice at all.
        if rules.is_some() {
            success(&primary, &["attach", "--development-base", "origin:main"]);
        } else {
            success(&primary, &["attach"]);
        }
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
                "Add notes",
                "--goal",
                "Add notes",
                "--scope",
                "notes.txt",
                "--authority",
                "authorized",
                "--acceptance",
                "A1: notes exist",
                "--required-evidence",
                "verification",
            ],
        );
        Self {
            _base: base,
            remote,
            linked,
        }
    }

    /// Intake only admits an operation the project says it supports.
    fn declare_publication_capability(&self) {
        let snapshot = cockpit_git::GitRepository::discover(&self.linked)
            .unwrap()
            .snapshot()
            .unwrap();
        let declaration = serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": cockpit_repository::repository_id(&self.linked),
            "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&snapshot).unwrap(),
            "capabilities": ["delivery"],
            "nonCapabilities": [],
            "criticalDomains": [],
            "operationMappings": {"publish_branch": ["delivery"]}
        });
        fs::create_dir_all(self.linked.join(".ai/project")).unwrap();
        fs::write(
            self.linked.join(".ai/project/capabilities.json"),
            serde_json::to_vec(&declaration).unwrap(),
        )
        .unwrap();
    }

    fn checkpoint(&self) {
        success(
            &self.linked,
            &[
                "preflight",
                "--contract",
                ".ai/work-items/active/WI-RULE-REVIEW.contract.json",
            ],
        );
        success(&self.linked, &["checkpoint", "--id", WI]);
    }

    fn commit(&self, path: &str, content: &str) -> String {
        fs::write(self.linked.join(path), content).unwrap();
        git(&self.linked, ["add", "--", path]);
        git(&self.linked, ["commit", "-qm", content]);
        String::from_utf8(git(&self.linked, ["rev-parse", "HEAD"]).stdout)
            .unwrap()
            .trim()
            .to_owned()
    }

    fn publish(&self) -> (bool, Value) {
        let output = run(&self.linked, &["work-item", "publish-branch", "--id", WI]);
        let report =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
        (output.status.success(), report)
    }

    fn decide(&self, request: &str, decision: &str) -> Output {
        run(
            &self.linked,
            &[
                "work-item",
                "branch-publication-decision",
                "--id",
                WI,
                "--request",
                request,
                "--human-decision",
                decision,
                "--actor",
                "human:fixture-owner",
                "--authority-source",
                "conversation:fixture",
                "--reason",
                "Reviewed the exact commit",
            ],
        )
    }

    fn remote_tip(&self) -> Option<String> {
        let tip = String::from_utf8(
            git(
                &self.remote,
                ["for-each-ref", "--format=%(objectname)", WORK],
            )
            .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        (!tip.is_empty()).then_some(tip)
    }

    fn publish_mcp(&self, apply: bool) -> Value {
        let arguments = serde_json::json!({"workItemId": WI, "apply": apply});
        call_mcp_tool(&self.linked, "work_item_publish_branch", arguments)
    }

    fn refused_for(&self, reason: &str) -> Value {
        let (ok, report) = self.publish();
        assert!(!ok, "{report}");
        assert_eq!(report["reason"], reason, "{report}");
        report
    }
}

#[test]
fn a_checkpointed_work_item_publishes_its_exact_commit_within_scope() {
    if run_without_fixture_git_config() {
        return;
    }
    let case = Publication::new(NO_RULES);
    case.refused_for("work_item_does_not_authorize_publication");
    assert_eq!(case.remote_tip(), None);
    case.checkpoint();
    let first = case.commit("notes.txt", "first");

    let (ok, report) = case.publish();
    assert!(ok, "{report}");
    assert_eq!(report["subject"]["commit"], first.as_str(), "{report}");
    assert_eq!(report["assurance"]["otherRemoteAccess"], "not_controlled");
    assert_eq!(case.remote_tip().as_deref(), Some(first.as_str()));
    let (ok, report) = case.publish();
    assert!(ok && report["alreadyPresent"] == true, "{report}");
    let audit = success(&case.linked, &["audit", "query"]);
    let audit = String::from_utf8_lossy(&audit.stdout);
    assert!(audit.contains("branch_publication_confirmed"), "{audit}");
    assert!(
        audit.contains("branch_publication_already_present"),
        "{audit}"
    );

    case.commit("elsewhere.txt", "outside");
    let report = case.refused_for("committed_changes_outside_contract_scope");
    assert_eq!(report["outsideScopePaths"][0], "elsewhere.txt", "{report}");
    assert_eq!(case.remote_tip().as_deref(), Some(first.as_str()));
}

#[test]
fn a_denying_project_rule_sends_nothing() {
    if run_without_fixture_git_config() {
        return;
    }
    let case = Publication::new(SCHEMA_TWO);
    case.checkpoint();
    case.commit("notes.txt", "first");
    case.refused_for("project_rule_denies_publication");
    assert_eq!(case.remote_tip(), None);
}

#[test]
fn a_review_rule_waits_for_a_decision_on_the_exact_commit() {
    if run_without_fixture_git_config() {
        return;
    }
    let rules = SCHEMA_TWO
        .replace("restriction = \"deny\"", "restriction = \"require_review\"")
        .replace("expect = \"denied\"", "expect = \"review_required\"");
    let case = Publication::new(&rules);
    case.checkpoint();
    let first = case.commit("notes.txt", "first");

    let (ok, waiting) = case.publish();
    assert!(!ok && waiting["state"] == "awaiting_approval", "{waiting}");
    let request = waiting["request"].as_str().unwrap().to_owned();
    let refused = case.publish_mcp(false);
    assert_eq!(refused["isError"], true, "{refused}");
    let held = case.publish_mcp(true);
    assert_eq!(held["isError"], true, "{held}");
    assert_eq!(held["structuredContent"]["request"], request.as_str());
    assert_eq!(case.remote_tip(), None);
    let status = success(&case.linked, &["work-item", "status", "--id", WI, "--json"]);
    assert!(
        String::from_utf8_lossy(&status.stdout).contains("branch_publication_awaits_approval"),
        "{status:?}"
    );
    assert!(
        !case
            .decide(&request, "approve_rule_change")
            .status
            .success()
    );
    assert!(
        case.decide(&request, "approve_branch_publication")
            .status
            .success()
    );
    let sent = case.publish_mcp(true);
    assert_eq!(sent["isError"], false, "{sent}");
    assert_eq!(sent["structuredContent"]["state"], "published", "{sent}");
    assert_eq!(case.remote_tip().as_deref(), Some(first.as_str()));

    // The approval covered one commit only.
    case.commit("notes.txt", "second");
    let (ok, waiting) = case.publish();
    assert!(!ok && waiting["state"] == "awaiting_approval", "{waiting}");
    let second = waiting["request"].as_str().unwrap().to_owned();
    assert_ne!(second, request);
    assert!(
        case.decide(&second, "reject_branch_publication")
            .status
            .success()
    );
    case.refused_for("publication_rejected_by_the_responsible_person");
    assert!(
        !case
            .decide(&second, "approve_branch_publication")
            .status
            .success()
    );
    assert_eq!(case.remote_tip().as_deref(), Some(first.as_str()));
}

#[test]
fn rules_removed_from_the_development_base_do_not_become_unrestricted() {
    if run_without_fixture_git_config() {
        return;
    }
    let case = Publication::new(SCHEMA_TWO);
    let primary = case.remote.with_file_name("repo");
    git(&primary, ["rm", "-q", "--", RULE]);
    git(&primary, ["commit", "-qm", "remove rules"]);
    git(&primary, ["push", "-q", "origin", "main"]);
    git(&primary, ["fetch", "-q", "origin", "main"]);
    case.checkpoint();
    case.commit("notes.txt", "first");
    case.refused_for("project_rules_removed_outside_approval");
    assert_eq!(case.remote_tip(), None);
}

#[test]
fn a_repository_that_never_had_rules_publishes_without_any_configuration() {
    if run_without_fixture_git_config() {
        return;
    }
    let case = Publication::with_rules(None);
    case.checkpoint();
    let first = case.commit("notes.txt", "first");
    let (ok, report) = case.publish();
    assert!(ok, "{report}");
    assert_eq!(case.remote_tip().as_deref(), Some(first.as_str()));
}

#[test]
fn contract_review_applies_the_current_rules_to_a_declared_publication() {
    if run_without_fixture_git_config() {
        return;
    }
    let review = SCHEMA_TWO.replace("restriction = \"deny\"", "restriction = \"require_review\"");
    for (rules, refusal) in [
        (NO_RULES, None),
        (review.as_str(), None),
        (SCHEMA_TWO, Some("protected_scope_project_rule_denied")),
    ] {
        let case = Publication::new(rules);
        case.declare_publication_capability();
        let output = run(
            &case.linked,
            &[
                "start",
                "--deliverable",
                "project_operation:publish_branch",
                "--id",
                "WI-DECLARED",
                "--intent",
                "Publish the notes",
                "--goal",
                "Publish the notes",
                "--scope",
                "notes.txt",
                "--authority",
                "authorized",
                "--acceptance",
                "A1: notes are published",
                "--required-evidence",
                "verification",
            ],
        );
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        match refusal {
            None => {
                assert!(output.status.success(), "{text}");
                success(
                    &case.linked,
                    &[
                        "preflight",
                        "--contract",
                        ".ai/work-items/active/WI-DECLARED.contract.json",
                    ],
                );
            }
            Some(reason) => {
                assert!(!output.status.success() && text.contains(reason), "{text}");
                assert!(
                    !case
                        .linked
                        .join(".ai/work-items/active/WI-DECLARED.contract.json")
                        .exists()
                );
            }
        }
    }
}
