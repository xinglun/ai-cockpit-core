use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn missing_platform_impact_fails_without_publishing_a_selection() {
    let root = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-revision-binding"))
        .current_dir(root.path())
        .env("GITHUB_WORKSPACE", root.path())
        .env("GITHUB_OUTPUT", root.path().join("workflow-output"))
        .arg("--reject-missing-platform-impact")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Platform selection was not verified"),
        "{output:?}"
    );
    assert!(
        !root
            .path()
            .join("target/ci-platform-selection.json")
            .exists()
    );
    assert!(!root.path().join("workflow-output").exists());
}

#[test]
fn revision_binding_keeps_the_pr_and_push_lineage_checks() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Revision fixture"]);
    git(
        &repo,
        &["config", "user.email", "revision-fixture@example.invalid"],
    );
    fs::write(
        repo.join(".gitignore"),
        include_str!("../../../../.gitignore"),
    )
    .unwrap();
    git(&repo, &["add", ".gitignore"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let commit = |parents: &[&str], message: &str| {
        let mut args = vec!["commit-tree", tree.as_str()];
        for parent in parents {
            args.extend(["-p", parent]);
        }
        args.extend(["-m", message]);
        git(&repo, &args)
    };
    let tested_base = commit(&[&base], "tested base");
    let source = commit(&[&base], "source");
    let unrelated = commit(&[], "unrelated base");
    let alternative = commit(&[&base], "alternative");
    let merge = commit(&[&tested_base, &source], "normal merge");
    let third_parent = commit(&[&tested_base, &source, &alternative], "wide merge");
    let wrong_merge = commit(&[&tested_base, &alternative], "merge another branch");

    let event_file = root.path().join("event.json");
    let run = |mode: &[&str],
               event: &str,
               checkout: &str,
               sha: &str,
               actual_base: &str,
               actual_head: &str,
               context_base: &str,
               context_head: &str| {
        git(&repo, &["checkout", "-q", "--detach", checkout]);
        fs::write(
            &event_file,
            serde_json::to_vec(
                &json!({"pull_request":{"base":{"sha":actual_base},"head":{"sha":actual_head}}}),
            )
            .unwrap(),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-revision-binding"))
            .args(mode)
            .env("EVENT_NAME", event)
            .env("GITHUB_WORKSPACE", &repo)
            .env("GITHUB_EVENT_PATH", &event_file)
            .env("GITHUB_SHA", sha)
            .env("PR_HEAD_SHA", context_head)
            .env("PR_BASE_SHA", context_base)
            .output()
            .unwrap();
        let receipt = repo.join(if mode.is_empty() {
            "target/ci-revision-binding.json"
        } else {
            "ci-revision-binding-macos.json"
        });
        let receipt = receipt.is_file().then(|| {
            if mode == ["--mac-workspace"] {
                assert_eq!(git(&repo, &["status", "--porcelain=v1"]), "");
                fs::write(repo.join("unrelated.json"), "{}").unwrap();
                assert_eq!(
                    git(&repo, &["status", "--porcelain=v1"]),
                    "?? unrelated.json"
                );
                fs::remove_file(repo.join("unrelated.json")).unwrap();
            }
            let bytes = fs::read(&receipt).unwrap();
            fs::remove_file(&receipt).unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        });
        (output, receipt)
    };
    let (accepted, receipt) = run(
        &[],
        "pull_request",
        &merge,
        &merge,
        &base,
        &source,
        &base,
        &source,
    );
    assert!(
        accepted.status.success(),
        "stale event base is an ancestor: {accepted:?}"
    );
    let receipt = receipt.unwrap();
    assert_eq!(receipt["eventBaseRevision"], base);
    assert_eq!(receipt["testedBaseRevision"], tested_base);
    assert_eq!(receipt["testedParents"], json!([tested_base, source]));
    let (pushed, receipt) = run(&[], "push", &tested_base, &tested_base, "", "", "", "");
    assert!(pushed.status.success(), "{pushed:?}");
    assert_eq!(receipt.unwrap()["sourceHeadRevision"], tested_base);

    let (accepted, receipt) = run(
        &["--mac-workspace"],
        "pull_request",
        &merge,
        &merge,
        &base,
        &source,
        &base,
        &source,
    );
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(
        receipt.unwrap(),
        json!({
            "schemaVersion": 1, "kind": "ci_revision_binding", "eventName": "pull_request",
            "sourceHeadRevision": source, "testedRevision": merge,
            "eventBaseRevision": base, "testedBaseRevision": tested_base,
        })
    );

    for (
        case,
        checkout,
        sha,
        event_base,
        event_head,
        context_base,
        context_head,
        diagnostic,
        wrote_receipt,
    ) in [
        (
            "caller-supplied base",
            &merge,
            &merge,
            &base,
            &source,
            &tested_base,
            &source,
            "PR base context does not match",
            false,
        ),
        (
            "caller-supplied head",
            &merge,
            &merge,
            &base,
            &source,
            &base,
            &alternative,
            "PR head context does not match",
            false,
        ),
        (
            "non-ancestor event base",
            &merge,
            &merge,
            &unrelated,
            &source,
            &unrelated,
            &source,
            "declared event base is not an ancestor",
            true,
        ),
        (
            "wrong PR head",
            &merge,
            &merge,
            &base,
            &alternative,
            &base,
            &alternative,
            "tested PR merge commit does not bind the declared source head",
            true,
        ),
        (
            "checkout/GITHUB_SHA mismatch",
            &merge,
            &source,
            &base,
            &source,
            &base,
            &source,
            "checked-out commit does not match GITHUB_SHA",
            true,
        ),
        (
            "one-parent commit",
            &source,
            &source,
            &base,
            &source,
            &base,
            &source,
            "tested PR merge commit must have exactly two parents",
            true,
        ),
        (
            "three-parent commit",
            &third_parent,
            &third_parent,
            &base,
            &source,
            &base,
            &source,
            "tested PR merge commit must have exactly two parents",
            true,
        ),
        (
            "wrong merge second parent",
            &wrong_merge,
            &wrong_merge,
            &base,
            &source,
            &base,
            &source,
            "tested PR merge commit does not bind the declared source head",
            true,
        ),
    ] {
        let (output, receipt) = run(
            &[],
            "pull_request",
            checkout,
            sha,
            event_base,
            event_head,
            context_base,
            context_head,
        );
        assert_eq!(output.status.code(), Some(1), "{case}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{case}: {output:?}"
        );
        assert_eq!(receipt.is_some(), wrote_receipt, "{case}");
        let (output, receipt) = run(
            &["--mac-workspace"],
            "pull_request",
            checkout,
            sha,
            event_base,
            event_head,
            context_base,
            context_head,
        );
        assert_eq!(output.status.code(), Some(1), "{case}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{case}: {output:?}"
        );
        assert!(receipt.is_none(), "{case}");
    }
}

#[test]
fn shared_tested_impact_receipt_binds_the_exact_run_and_distinguishes_unknown() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let runner = temp.path().join("runner");
    fs::create_dir(&repo).unwrap();
    fs::create_dir(&runner).unwrap();
    let runner = runner.canonicalize().unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Impact fixture"]);
    git(
        &repo,
        &["config", "user.email", "impact-fixture@example.invalid"],
    );
    fs::write(repo.join(".gitignore"), "/target/\n").unwrap();
    use sha2::{Digest, Sha256};
    fs::create_dir_all(repo.join("tests/ci")).unwrap();
    let source_manifest = b"{\"gates\":[]}\n";
    fs::write(
        repo.join("tests/ci/repository_gate_manifest.json"),
        source_manifest,
    )
    .unwrap();
    let manifest_digest = format!("sha256:{:x}", Sha256::digest(source_manifest));
    git(&repo, &["add", "."]);

    git(&repo, &["commit", "-qm", "baseline"]);
    let before = git(&repo, &["rev-parse", "HEAD"]);
    git(
        &repo,
        &["commit", "--allow-empty", "-qm", "identical tested tree"],
    );
    let after = git(&repo, &["rev-parse", "HEAD"]);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    fs::create_dir(repo.join("target")).unwrap();
    let route = json!({
        "headRevision": after, "baseRevision": before, "stage": "merge",
        "contractPath": null, "manifestDigest": manifest_digest,
    });
    let route_path = repo.join("target/quality-route.json");
    fs::write(&route_path, serde_json::to_vec(&route).unwrap()).unwrap();
    fs::write(
        repo.join("target/quality-selection.json"),
        serde_json::to_vec(&json!({
            "selectionMethod": "ordinary_repository_route", "contractPath": null,
        }))
        .unwrap(),
    )
    .unwrap();
    let event = runner.join("event.json");
    fs::write(
        &event,
        serde_json::to_vec(&json!({"before":before,"after":after})).unwrap(),
    )
    .unwrap();
    let output = runner.join("github-output");
    fs::write(&output, "").unwrap();
    let run = |mode: &str, attempt: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-revision-binding"))
            .arg(mode)
            .env("EVENT_NAME", "push")
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_EVENT_NAME", "push")
            .env("GITHUB_WORKSPACE", &repo)
            .env("GITHUB_EVENT_PATH", &event)
            .env("CI_QUALITY_EVENT_PATH", &event)
            .env("RUNNER_TEMP", &runner)
            .env("GITHUB_OUTPUT", &output)
            .env("GITHUB_REPOSITORY", "owner/synthetic-impact")
            .env("GITHUB_RUN_ID", "42")
            .env("GITHUB_RUN_ATTEMPT", attempt)
            .env("GITHUB_WORKFLOW_SHA", &before)
            .env("GITHUB_SHA", &after)
            .output()
            .unwrap()
    };
    let bound = run("--quality", "1");
    assert!(bound.status.success(), "{bound:?}");
    assert_eq!(
        fs::read_to_string(&output).unwrap(),
        format!(
            "base_revision={before}\nhead_revision={after}\ntested_revision={after}\nstage=merge\ncontract_path=\nlane=ordinary\n"
        )
    );
    fs::write(&output, "").unwrap();
    let emitted = run("--record-tested-impact", "1");
    assert!(emitted.status.success(), "{emitted:?}");
    let file = repo.join("target/ci-tested-impact.json");
    let receipt: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(receipt["testedRevision"], after);
    assert_eq!(receipt["testedTree"], tree);
    assert_eq!(receipt["observation"]["state"], "confirmed", "{receipt}");
    assert_eq!(receipt["observation"]["changes"], json!([]));
    let verified = run("--verify-tested-impact", "1");
    assert!(verified.status.success(), "{verified:?}");
    assert_eq!(verified.stdout, fs::read(&file).unwrap());
    assert!(!run("--verify-tested-impact", "2").status.success());
    fs::write(repo.join("untracked-test-source.rs"), "fn unrelated() {}").unwrap();
    assert!(!run("--verify-tested-impact", "1").status.success());
    fs::remove_file(repo.join("untracked-test-source.rs")).unwrap();
    fs::write(
        &route_path,
        serde_json::to_vec(&json!({
            "headRevision": after, "baseRevision": before, "stage": "merge",
            "selectedProfile": "standard", "contractPath": null,
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(!run("--verify-tested-impact", "1").status.success());
    fs::write(&route_path, serde_json::to_vec(&route).unwrap()).unwrap();
    fs::remove_file(&event).unwrap();
    assert!(!run("--verify-tested-impact", "1").status.success());
    assert!(
        fs::read(&output).unwrap().is_empty(),
        "receipt verification is read-only"
    );
    fs::remove_file(&file).unwrap();
    let unavailable = run("--record-tested-impact", "1");
    assert!(unavailable.status.success(), "{unavailable:?}");
    let receipt: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(receipt["observation"]["state"], "unknown");
    assert_eq!(receipt["observation"]["reason"], "unconfirmed_push_range");
}

#[test]
fn shared_pr_impact_uses_only_the_runner_owned_bounded_event() {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let runner = temp.path().join("runner");
    fs::create_dir(&repo).unwrap();
    fs::create_dir(&runner).unwrap();
    let runner = runner.canonicalize().unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Impact fixture"]);
    git(
        &repo,
        &["config", "user.email", "impact-fixture@example.invalid"],
    );
    fs::write(repo.join(".gitignore"), "/target/\n").unwrap();
    fs::create_dir_all(repo.join("tests/ci")).unwrap();
    let source_manifest = b"{\"gates\":[]}\n";
    fs::write(
        repo.join("tests/ci/repository_gate_manifest.json"),
        source_manifest,
    )
    .unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "initial"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let head = git(
        &repo,
        &["commit-tree", &tree, "-p", &base, "-m", "authored"],
    );
    let tested = git(
        &repo,
        &[
            "commit-tree",
            &tree,
            "-p",
            &base,
            "-p",
            &head,
            "-m",
            "tested",
        ],
    );
    git(&repo, &["checkout", "-q", "--detach", &tested]);
    fs::create_dir(repo.join("target")).unwrap();
    let route = json!({"headRevision":head,"baseRevision":base,"stage":"pull_request",
        "selectedProfile":"standard","contractPath":null,
        "manifestDigest":format!("sha256:{:x}",Sha256::digest(source_manifest))});
    fs::write(
        repo.join("target/quality-route.json"),
        serde_json::to_vec(&route).unwrap(),
    )
    .unwrap();
    fs::write(
        repo.join("target/quality-selection.json"),
        serde_json::to_vec(&json!({
            "selectionMethod":"ordinary_repository_route","contractPath":null,
        }))
        .unwrap(),
    )
    .unwrap();
    let payload =
        serde_json::to_vec(&json!({"pull_request":{"base":{"sha":base},"head":{"sha":head}}}))
            .unwrap();
    let event = runner.join("event.json");
    let alternate = runner.join("alternative.json");
    fs::write(&event, &payload).unwrap();
    fs::write(&alternate, &payload).unwrap();
    let receipt = repo.join("target/ci-tested-impact.json");
    let output = runner.join("output");
    fs::write(&output, "").unwrap();
    let invoke_current = |mode: &str,
                          canonical: &Path,
                          legacy_alias: &Path,
                          current_base: &str,
                          current_tested: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-revision-binding"))
            .arg(mode)
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_EVENT_NAME", "pull_request")
            .env("EVENT_NAME", "pull_request")
            .env("GITHUB_WORKSPACE", &repo)
            .env("RUNNER_TEMP", &runner)
            .env("GITHUB_EVENT_PATH", canonical)
            .env("CI_QUALITY_EVENT_PATH", legacy_alias)
            .env("GITHUB_OUTPUT", &output)
            .env("GITHUB_REPOSITORY", "owner/pr-fixture")
            .env("GITHUB_RUN_ID", "42")
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("GITHUB_WORKFLOW_SHA", &base)
            .env("GITHUB_SHA", current_tested)
            .env("PR_HEAD_SHA", &head)
            .env("PR_BASE_SHA", current_base)
            .output()
            .unwrap()
    };
    let invoke = |mode: &str, canonical: &Path, legacy_alias: &Path| {
        invoke_current(mode, canonical, legacy_alias, &base, &tested)
    };
    assert!(
        !invoke("--record-tested-impact", &event, &alternate)
            .status
            .success()
    );
    assert!(!receipt.exists());
    let directory = runner.join("directory-event");
    fs::create_dir(&directory).unwrap();
    assert!(
        !invoke("--record-tested-impact", &directory, &directory)
            .status
            .success()
    );
    #[cfg(unix)]
    {
        let link = runner.join("link-event");
        std::os::unix::fs::symlink(&event, &link).unwrap();
        assert!(
            !invoke("--record-tested-impact", &link, &link)
                .status
                .success()
        );
        let event_directory = runner.join("actual-event-parent");
        fs::create_dir(&event_directory).unwrap();
        fs::write(event_directory.join("event.json"), &payload).unwrap();
        let parent_link = runner.join("link-parent");
        std::os::unix::fs::symlink(&event_directory, &parent_link).unwrap();
        let indirect = parent_link.join("event.json");
        assert!(
            !invoke("--record-tested-impact", &indirect, &indirect)
                .status
                .success()
        );
    }
    let oversized = runner.join("large-event");
    let mut large = payload.clone();
    large.resize(8 * 1024 * 1024 + 1, b' ');
    fs::write(&oversized, large).unwrap();
    assert!(
        !invoke("--record-tested-impact", &oversized, &oversized)
            .status
            .success()
    );
    assert!(!receipt.exists());
    let accepted = invoke("--record-tested-impact", &event, &event);
    assert!(accepted.status.success(), "{accepted:?}");
    let original = fs::read(&receipt).unwrap();
    let value: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(value["testedRevision"], tested);
    assert_eq!(value["sourceHeadRevision"], head);
    assert_eq!(value["observation"]["baseRevision"], base);
    assert!(
        !invoke("--verify-tested-impact", &event, &alternate)
            .status
            .success()
    );
    assert!(
        invoke("--verify-tested-impact", &event, &event)
            .status
            .success()
    );
    assert_eq!(fs::read(&receipt).unwrap(), original);

    git(&repo, &["checkout", "-q", "--detach", &base]);
    fs::write(
        repo.join("advanced-base.md"),
        "advanced known base
",
    )
    .unwrap();
    git(&repo, &["add", "advanced-base.md"]);
    git(
        &repo,
        &["commit", "-qm", "base advanced without changing PR HEAD"],
    );
    let advanced = git(&repo, &["rev-parse", "HEAD"]);
    let advanced_tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let new_merge = git(
        &repo,
        &[
            "commit-tree",
            &advanced_tree,
            "-p",
            &advanced,
            "-p",
            &head,
            "-m",
            "new tested merge",
        ],
    );
    assert_ne!(advanced_tree, tree);
    assert_ne!(new_merge, tested);
    git(&repo, &["checkout", "-q", "--detach", &new_merge]);
    let mut new_route = route;
    new_route["baseRevision"] = advanced.clone().into();
    fs::write(
        repo.join("target/quality-route.json"),
        serde_json::to_vec(&new_route).unwrap(),
    )
    .unwrap();
    fs::write(
        &event,
        serde_json::to_vec(&json!({"pull_request":{"base":{"sha":advanced},"head":{"sha":head}}}))
            .unwrap(),
    )
    .unwrap();
    let stale = invoke_current(
        "--verify-tested-impact",
        &event,
        &event,
        &advanced,
        &new_merge,
    );
    assert!(!stale.status.success(), "{stale:?}");
    assert!(stale.stdout.is_empty());
    assert_eq!(fs::read(&receipt).unwrap(), original);
    fs::remove_file(&receipt).unwrap();
    let recorded = invoke_current(
        "--record-tested-impact",
        &event,
        &event,
        &advanced,
        &new_merge,
    );
    assert!(recorded.status.success(), "{recorded:?}");
    let fresh: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    assert_eq!(fresh["sourceHeadRevision"], head);
    assert_eq!(fresh["testedRevision"], new_merge);
    assert_eq!(fresh["testedTree"], advanced_tree);
    assert_eq!(fresh["observation"]["state"], "confirmed");
    assert!(
        invoke_current(
            "--verify-tested-impact",
            &event,
            &event,
            &advanced,
            &new_merge
        )
        .status
        .success()
    );
}

#[test]
fn verified_platform_selection_requires_current_run_and_unchanged_protected_policy() {
    use sha2::{Digest, Sha256};

    let fixture = tempfile::tempdir().unwrap();
    let runner = fixture.path().join("runner");
    let repo = fixture.path().join("repo");
    fs::create_dir(&runner).unwrap();
    fs::create_dir(&repo).unwrap();
    let runner = runner.canonicalize().unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Fixture"]);
    git(&repo, &["config", "user.email", "fixture@example.invalid"]);
    fs::write(repo.join(".gitignore"), "/target/\n").unwrap();
    fs::write(repo.join("README.md"), "before\n").unwrap();
    let policy = [
        ".github/workflows/ci.yml",
        "tests/ci/gate-plan-artifact/src/platform_impact.rs",
        "tests/ci/gate-plan-artifact/src/platform_impact_output.rs",
        "tests/ci/gate-plan-artifact/src/revision_binding.rs",
        "tests/ci/gate-plan-artifact/src/tested_impact.rs",
        "tests/ci/gate-plan-artifact/src/tested_impact_revision_git.rs",
        "tests/ci/gate-plan-artifact/Cargo.toml",
        "tests/ci/gate-plan-artifact/Cargo.lock",
    ];
    for relative in policy {
        let path = repo.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "immutable selector policy fixture").unwrap();
    }
    let manifest = b"{\"gates\":[]}\n";
    fs::write(
        repo.join("tests/ci/repository_gate_manifest.json"),
        manifest,
    )
    .unwrap();
    let digest = format!("sha256:{:x}", Sha256::digest(manifest));
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "trusted base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("README.md"), "after\n").unwrap();
    git(&repo, &["commit", "-qam", "only reviewed file"]);
    fs::create_dir(repo.join("target")).unwrap();
    fs::write(
        repo.join("target/quality-selection.json"),
        json!({
            "selectionMethod": "ordinary_repository_route", "contractPath":null
        })
        .to_string(),
    )
    .unwrap();
    let event = runner.join("event.json");
    let outputs = runner.join("output");
    let impact = repo.join("target/ci-tested-impact.json");
    let selection = repo.join("target/ci-platform-selection.json");
    let invoke = |mode, after: &str, attempt| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-revision-binding"))
            .arg(mode)
            .env("EVENT_NAME", "push")
            .env("GITHUB_EVENT_NAME", "push")
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_WORKSPACE", &repo)
            .env("GITHUB_EVENT_PATH", &event)
            .env("CI_QUALITY_EVENT_PATH", &event)
            .env("RUNNER_TEMP", &runner)
            .env("GITHUB_OUTPUT", &outputs)
            .env("GITHUB_REPOSITORY", "fixture/repo")
            .env("GITHUB_RUN_ID", "42")
            .env("GITHUB_RUN_ATTEMPT", attempt)
            .env("GITHUB_WORKFLOW_SHA", &base)
            .env("GITHUB_SHA", after)
            .output()
            .unwrap()
    };
    let observe = |expect_full, changed_paths| {
        let after = git(&repo, &["rev-parse", "HEAD"]);
        fs::write(&event, json!({"before":base,"after":after}).to_string()).unwrap();
        fs::write(&outputs, "").unwrap();
        fs::write(
            repo.join("target/quality-route.json"),
            json!({
                "headRevision":after,"baseRevision":base,"stage":"merge",
                "risk":"low","contractPath":null,"manifestDigest":digest
            })
            .to_string(),
        )
        .unwrap();
        let output = invoke("--record-tested-impact", &after, "1");
        assert!(output.status.success(), "{output:?}");
        let stale = invoke("--select-platform-impact", &after, "2");
        assert!(!stale.status.success(), "{stale:?}");
        assert!(!selection.exists());
        assert!(fs::read(&outputs).unwrap().is_empty());
        let actual = invoke("--select-platform-impact", &after, "1");
        assert!(actual.status.success(), "{actual:?}");
        let value: Value = serde_json::from_slice(&fs::read(&selection).unwrap()).unwrap();
        let measured: Value = serde_json::from_slice(&fs::read(&impact).unwrap()).unwrap();
        assert_eq!(measured["observation"]["state"], "confirmed");
        assert_eq!(measured["observation"]["baseRevision"], base);
        assert_eq!(
            measured["observation"]["changes"].as_array().unwrap().len(),
            changed_paths
        );
        assert_eq!(value["testedImpactDigest"], measured["receiptDigest"]);
        assert_eq!(value["testedRevision"], after);
        assert_eq!(value["testedTree"], measured["testedTree"]);
        assert_eq!(value["runAttempt"], "1");
        assert_eq!(value["selection"]["full"], expect_full);
        if expect_full {
            assert!(
                value["fallbackReason"]
                    .as_str()
                    .is_some_and(|reason| !reason.is_empty())
            );
        } else {
            assert!(value["fallbackReason"].is_null());
        }
        assert_eq!(value["selection"]["windowsBoundaries"], expect_full);
        assert_eq!(
            value["selection"]["macWorkspace"], false,
            "push remains PR-only for Mac"
        );
        let written = fs::read_to_string(&outputs).unwrap();
        let suites = if expect_full {
            r#"windows=["boundaries","repository-library-lifecycle","repository-library-remaining"]"#
        } else {
            "windows=[]"
        };
        assert!(written.lines().any(|line| line == suites), "{written}");
        fs::remove_file(&impact).unwrap();
        fs::remove_file(&selection).unwrap();
    };
    observe(false, 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let readme = repo.join("README.md");
        git(&repo, &["config", "core.filemode", "true"]);
        fs::set_permissions(&readme, fs::Permissions::from_mode(0o755)).unwrap();
        git(
            &repo,
            &["commit", "-qam", "reviewed name became executable"],
        );
        observe(true, 1);
        fs::set_permissions(&readme, fs::Permissions::from_mode(0o644)).unwrap();
        git(&repo, &["commit", "-qam", "restore regular file mode"]);
    }
    fs::write(repo.join("README.md"), "before\n").unwrap();
    git(&repo, &["commit", "-qam", "restore exact base content"]);
    observe(false, 0);
    fs::write(
        repo.join(policy[1]),
        "candidate tried to modify omission policy",
    )
    .unwrap();
    git(&repo, &["commit", "-qam", "invalidated selector policy"]);
    observe(true, 1);
}
