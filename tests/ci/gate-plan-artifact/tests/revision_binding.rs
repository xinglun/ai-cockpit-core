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
