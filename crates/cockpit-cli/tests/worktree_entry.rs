use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_output(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output")
        .trim()
        .to_owned()
}

fn configure_commit(root: &Path, message: &str) {
    git(
        root,
        &[
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=test",
            "add",
            "-A",
        ],
    );
    git(
        root,
        &[
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=test",
            "commit",
            "-qm",
            message,
        ],
    );
}

fn initialize_repository(root: &Path, with_remote: bool) -> Option<PathBuf> {
    git(root, &["init", "-q"]);
    git(root, &["branch", "-M", "main"]);
    fs::write(root.join("README.md"), "adopter\n").expect("README");
    configure_commit(root, "base");
    if !with_remote {
        return None;
    }
    let origin = root.with_file_name("origin.git");
    fs::create_dir_all(&origin).expect("origin directory");
    git(&origin, &["init", "--bare", "-q"]);
    let origin_path = origin.to_string_lossy().into_owned();
    git(root, &["remote", "add", "origin", origin_path.as_str()]);
    git(root, &["push", "-q", "-u", "origin", "main"]);
    let head = git_output(root, &["rev-parse", "HEAD"]);
    git(root, &["update-ref", "refs/remotes/origin/main", &head]);
    git(
        root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    Some(origin)
}

fn attach_and_commit(root: &Path, binary: &str) {
    let output = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(root)
        .output()
        .expect("attach");
    assert!(
        output.status.success(),
        "attach failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    configure_commit(root, "attach protocol");
    if root.join(".git/config").is_file() {
        let head = git_output(root, &["rev-parse", "HEAD"]);
        if git_output(root, &["remote"])
            .lines()
            .any(|line| line == "origin")
        {
            git(root, &["push", "-q", "origin", "main"]);
            git(root, &["update-ref", "refs/remotes/origin/main", &head]);
        }
    }
}

fn run_cockpit(binary: &str, repo: &Path, args: &[&str]) -> std::process::Output {
    Command::new(binary)
        .args(args)
        .args(["--repo"])
        .arg(repo)
        .output()
        .expect("ai-cockpit command")
}

#[test]
fn primary_worktree_and_default_branch_are_rejected_but_linked_worktree_is_accepted() {
    let directory = tempfile::tempdir().expect("fixture root");
    let root = directory.path().join("repo");
    fs::create_dir_all(&root).expect("repo");
    let _origin = initialize_repository(&root, true).expect("origin");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    attach_and_commit(&root, binary);

    let linked = directory.path().join("linked");
    let linked_path = linked.to_string_lossy().into_owned();
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/release",
            linked_path.as_str(),
            "main",
        ],
    );

    let primary_new = run_cockpit(
        binary,
        &root,
        &[
            "work-item",
            "new",
            "--id",
            "WI-PRIMARY-NEW",
            "--mode",
            "code",
        ],
    );
    assert!(!primary_new.status.success());
    let primary_new_stderr = String::from_utf8_lossy(&primary_new.stderr);
    assert!(primary_new_stderr.contains("dedicated linked worktree"));

    let primary_start = run_cockpit(
        binary,
        &root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            "WI-PRIMARY-START",
            "--intent",
            "must stop",
            "--goal",
            "must stop",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
        ],
    );
    assert!(!primary_start.status.success());
    assert!(String::from_utf8_lossy(&primary_start.stderr).contains("dedicated linked worktree"));

    let linked_new = run_cockpit(
        binary,
        &linked,
        &[
            "work-item",
            "new",
            "--id",
            "WI-LINKED-NEW",
            "--mode",
            "code",
        ],
    );
    assert!(
        linked_new.status.success(),
        "linked worktree should be accepted: {}",
        String::from_utf8_lossy(&linked_new.stderr)
    );
    assert!(
        linked
            .join(".ai/work-items/active/WI-LINKED-NEW.contract.json")
            .is_file()
    );

    git(
        &root,
        &["worktree", "remove", "--force", linked_path.as_str()],
    );
    fs::remove_dir_all(directory.path().join("origin.git")).expect("origin cleanup");
}

#[test]
fn linked_worktree_without_unambiguous_default_base_is_rejected() {
    let directory = tempfile::tempdir().expect("fixture root");
    let root = directory.path().join("repo");
    fs::create_dir_all(&root).expect("repo");
    initialize_repository(&root, false);
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    attach_and_commit(&root, binary);
    let linked = directory.path().join("linked");
    let linked_path = linked.to_string_lossy().into_owned();
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/no-base",
            linked_path.as_str(),
            "main",
        ],
    );

    git(&root, &["checkout", "--quiet", "--detach", "HEAD"]);
    assert!(git_output(&root, &["remote"]).is_empty());

    let arguments = [
        "work-item",
        "new",
        "--id",
        "WI-LINKED-NO-BASE",
        "--mode",
        "code",
    ];
    let output = run_cockpit(binary, &linked, &arguments);
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("without an unambiguous discovered Git default base"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("ai-cockpit status --repo <REPO>"),
        "{diagnostic}"
    );
    let contract = linked.join(".ai/work-items/active/WI-LINKED-NO-BASE.contract.json");
    assert!(!contract.exists());

    let status = run_cockpit(binary, &linked, &["status"]);
    assert!(status.status.success(), "{status:?}");
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert!(status["readiness"]["defaultBranch"].is_null(), "{status}");
    git(&root, &["checkout", "--quiet", "main"]);
    let recovered = run_cockpit(binary, &linked, &arguments);
    assert!(recovered.status.success(), "{recovered:?}");
    assert!(git_output(&root, &["remote"]).is_empty());

    git(
        &root,
        &["worktree", "remove", "--force", linked_path.as_str()],
    );
}

#[test]
fn configured_main_and_develop_are_admitted_and_bound_without_provider_io() {
    for target in ["main", "develop"] {
        let (_fixture, root) = repository_with_distinct_tracked_development_branches(true);
        let linked = checkout_selected_development_branch(&root, target, target);
        let binary = env!("CARGO_BIN_EXE_ai-cockpit");
        let status = run_cockpit(binary, &linked, &["status"]);
        assert!(status.status.success());
        let status: serde_json::Value =
            serde_json::from_slice(&status.stdout).expect("status JSON");
        let tracking_ref = format!("refs/remotes/origin/{target}");
        let revision = git_output(&root, &["rev-parse", &tracking_ref]);
        assert_eq!(status["readiness"]["defaultBranch"], target);
        assert_eq!(status["readiness"]["defaultRevision"], revision);

        let started = run_cockpit(binary, &linked, &tracked_start_args());
        assert!(
            started.status.success(),
            "{}",
            String::from_utf8_lossy(&started.stderr)
        );
        let active = linked.join(".ai/work-items/active");
        let contract: serde_json::Value = serde_json::from_slice(
            &fs::read(active.join("WI-TRACKED-BASE.contract.json")).expect("Contract"),
        )
        .expect("Contract JSON");
        let summary: serde_json::Value = serde_json::from_slice(
            &fs::read(active.join("WI-TRACKED-BASE.summary.json")).expect("Summary"),
        )
        .expect("Summary JSON");
        assert_eq!(contract["baseRevision"], revision);
        assert!(contract.get("resourceContext").is_none());
        assert_eq!(
            summary["lifecycleFacts"]["start"]["trackedDevelopmentBase"],
            serde_json::json!({
                "remote": "origin",
                "remoteBranchRef": format!("refs/heads/{target}"),
                "trackingRef": tracking_ref,
                "revision": revision,
            })
        );
    }
}

#[test]
fn configured_develop_never_falls_back_to_main() {
    let (_fixture, root) = repository_with_distinct_tracked_development_branches(true);
    let linked = checkout_selected_development_branch(&root, "develop", "main");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let mismatched = run_cockpit(binary, &linked, &tracked_start_args());
    assert!(!mismatched.status.success());
    assert!(
        String::from_utf8_lossy(&mismatched.stderr).contains("origin/develop"),
        "{}",
        String::from_utf8_lossy(&mismatched.stderr)
    );
    let tracking_ref = "refs/remotes/origin/develop";
    git(&root, &["update-ref", "-d", tracking_ref]);
    let missing = run_cockpit(binary, &linked, &tracked_start_args());
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("configured development branch"),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
    assert!(
        !linked
            .join(".ai/work-items/active/WI-TRACKED-BASE.contract.json")
            .exists()
    );
}

#[test]
fn setup_lists_choices_without_writing_and_does_not_guess_noninteractively() {
    let (_fixture, root) = repository_with_distinct_tracked_development_branches(false);
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let ai = root.join(".ai");

    let choices = run_cockpit(binary, &root, &["attach", "--list-development-bases"]);
    assert!(
        choices.status.success(),
        "{}",
        String::from_utf8_lossy(&choices.stderr)
    );
    let choices: serde_json::Value = serde_json::from_slice(&choices.stdout).expect("choices JSON");
    assert_eq!(
        choices,
        serde_json::json!([
            {"remote": "origin", "branch": "develop"},
            {"remote": "origin", "branch": "main"},
        ])
    );
    assert!(!ai.exists());

    let invalid = run_cockpit(
        binary,
        &root,
        &["attach", "--development-base", "origin:missing"],
    );
    assert!(!invalid.status.success());
    assert!(!ai.exists());

    for flags in [&["attach"][..], &["attach", "--non-interactive"][..]] {
        let unresolved = run_cockpit(binary, &root, flags);
        let stderr = String::from_utf8_lossy(&unresolved.stderr);
        assert!(!unresolved.status.success(), "{stderr}");
        assert!(unresolved.stdout.is_empty());
        assert!(stderr.contains("origin:develop"), "{stderr}");
        assert!(stderr.contains("origin:main"), "{stderr}");
        assert!(
            stderr.contains("--development-base REMOTE:BRANCH"),
            "{stderr}"
        );
        assert!(!ai.exists());
    }

    for (language, heading) in [
        ("ja", "ローカルで確認できる開発ブランチ:"),
        ("zh", "本地观察到的开发分支："),
    ] {
        let unresolved = Command::new(binary)
            .env("AI_COCKPIT_LANGUAGE", language)
            .args(["attach", "--non-interactive", "--repo"])
            .arg(&root)
            .output()
            .expect("localized noninteractive setup");
        assert!(!unresolved.status.success());
        assert!(String::from_utf8_lossy(&unresolved.stderr).contains(heading));
        assert!(!ai.exists());
    }

    choose_development_base(&root, "develop");
    let explicit = read_repository_config(&root);
    assert_eq!(
        explicit.development_base.expect("initial choice").branch,
        "develop"
    );

    let (_fixture, existing_root) = repository_with_distinct_tracked_development_branches(true);
    let existing = read_repository_config(&existing_root);
    assert!(existing.development_base.is_none());
    let reattached = run_cockpit(binary, &existing_root, &["attach", "--non-interactive"]);
    assert!(
        reattached.status.success(),
        "{}",
        String::from_utf8_lossy(&reattached.stderr)
    );
    assert_eq!(read_repository_config(&existing_root), existing);
}

#[test]
fn reattach_preserves_choice_and_later_update_leaves_running_work_item_pin_unmodified() {
    let (_fixture, root) = repository_with_distinct_tracked_development_branches(true);
    let linked = checkout_selected_development_branch(&root, "develop", "develop");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let started = run_cockpit(binary, &linked, &tracked_start_args());
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let active = linked.join(".ai/work-items/active");
    let summary = active.join("WI-TRACKED-BASE.summary.json");
    let contract = active.join("WI-TRACKED-BASE.contract.json");
    let old_summary = fs::read(&summary).expect("starting Summary");
    let old_contract = fs::read(&contract).expect("starting Contract");
    let before = read_repository_config(&root);

    let plain = run_cockpit(binary, &root, &["attach", "--non-interactive"]);
    assert!(
        plain.status.success(),
        "{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert_eq!(read_repository_config(&root), before);
    let profile_path = root.join(".ai/project.json");
    let profile = fs::read(&profile_path).expect("attached profile");

    choose_development_base(&root, "main");
    let after = read_repository_config(&root);
    assert_eq!(after.repository_id, before.repository_id);
    assert_eq!(after.protocol_version, before.protocol_version);
    assert_eq!(
        after.repository_schema_version,
        before.repository_schema_version
    );
    assert_eq!(after.development_base.expect("new choice").branch, "main");
    assert_eq!(fs::read(profile_path).expect("preserved profile"), profile);
    assert_eq!(
        fs::read(&summary).expect("preserved start fact"),
        old_summary
    );
    assert_eq!(
        fs::read(&contract).expect("preserved Contract"),
        old_contract
    );

    let next = root.with_file_name("new-linked");
    git(
        &root,
        &[
            "worktree",
            "add",
            "-qb",
            "task/new",
            next.to_str().expect("new worktree"),
            "refs/heads/main",
        ],
    );
    let duplicate = run_cockpit(binary, &next, &tracked_start_args());
    assert!(!duplicate.status.success());
    assert!(
        String::from_utf8_lossy(&duplicate.stderr).contains("scaffold_intent_conflict"),
        "{}",
        String::from_utf8_lossy(&duplicate.stderr)
    );
    assert!(
        !next
            .join(".ai/work-items/active/WI-TRACKED-BASE.summary.json")
            .exists()
    );
    assert!(
        !next
            .join(".ai/work-items/active/WI-TRACKED-BASE.contract.json")
            .exists()
    );
    assert_eq!(fs::read(&summary).expect("original Summary"), old_summary);
    assert_eq!(
        fs::read(&contract).expect("original Contract"),
        old_contract
    );

    let next_id = "WI-TRACKED-BASE-NEXT";
    let next_started = run_cockpit(binary, &next, &tracked_start_args_for(next_id));
    assert!(
        next_started.status.success(),
        "{}",
        String::from_utf8_lossy(&next_started.stderr)
    );
    let next_summary: serde_json::Value = serde_json::from_slice(
        &fs::read(next.join(format!(".ai/work-items/active/{next_id}.summary.json")))
            .expect("new Summary"),
    )
    .expect("new Summary JSON");
    assert_eq!(
        next_summary["lifecycleFacts"]["start"]["trackedDevelopmentBase"]["remoteBranchRef"],
        "refs/heads/main"
    );
}

fn choose_development_base(root: &Path, selected: &str) {
    let output = run_cockpit(
        env!("CARGO_BIN_EXE_ai-cockpit"),
        root,
        &[
            "attach",
            "--development-base",
            &format!("origin:{selected}"),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn read_repository_config(root: &Path) -> cockpit_protocol::RepositoryConfig {
    toml::from_str(&fs::read_to_string(root.join(".ai/cockpit.toml")).expect("repository config"))
        .expect("repository config TOML")
}

fn repository_with_distinct_tracked_development_branches(
    attached: bool,
) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("fixture root");
    let root = directory.path().join("repo");
    fs::create_dir_all(&root).expect("repo");
    initialize_repository(&root, false);
    if attached {
        attach_and_commit(&root, env!("CARGO_BIN_EXE_ai-cockpit"));
    }
    let main = git_output(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "-qb", "develop"]);
    fs::write(root.join("README.md"), "development baseline\n").expect("develop source");
    configure_commit(&root, "tracked develop differs from main");
    let develop = git_output(&root, &["rev-parse", "HEAD"]);
    assert_ne!(main, develop);
    git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            "https://gitlab.example.invalid/group/adopter.git",
        ],
    );
    git(&root, &["update-ref", "refs/remotes/origin/main", &main]);
    git(
        &root,
        &["update-ref", "refs/remotes/origin/develop", &develop],
    );
    git(
        &root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(&root, &["branch", "--set-upstream-to=origin/main", "main"]);
    git(
        &root,
        &["branch", "--set-upstream-to=origin/develop", "develop"],
    );
    (directory, root)
}

fn checkout_selected_development_branch(root: &Path, selected: &str, source: &str) -> PathBuf {
    git(root, &["checkout", "-q", selected]);
    choose_development_base(root, selected);
    let linked = root.with_file_name("linked");
    git(
        root,
        &[
            "worktree",
            "add",
            "-qb",
            "task/ordinary",
            linked.to_str().expect("worktree path"),
            &format!("refs/heads/{source}"),
        ],
    );
    linked
}

fn tracked_start_args() -> [&'static str; 13] {
    tracked_start_args_for("WI-TRACKED-BASE")
}

fn tracked_start_args_for(id: &str) -> [&str; 13] {
    [
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        id,
        "--intent",
        "Use the selected development branch",
        "--goal",
        "Keep exact Git target identity without hosted review",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
    ]
}
