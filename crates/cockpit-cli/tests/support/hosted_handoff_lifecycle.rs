use std::{fs, process::Command};

pub(super) fn check_hosted_handoff(registration_only: bool) {
    use serde_json::json;
    use std::{ffi::OsString, path::Path};

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let runtime = super::pin_fixture_cli(root);
    let primary = root.join("primary");
    let original = root.join("original");
    let offline = root.join("offline");
    let later = root.join("later");
    let stub_bin = root.join("bin");
    fs::create_dir(&primary).unwrap();
    fs::create_dir(&stub_bin).unwrap();
    let git = |repo: &Path, args: &[&str]| {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&primary, &["init", "-qb", "develop"]);
    fs::write(primary.join("README.md"), "before\n").unwrap();
    git(&primary, &["add", "README.md"]);
    git(&primary, &["commit", "-qm", "base"]);
    let base = git(&primary, &["rev-parse", "HEAD"]);
    git(
        &primary,
        &[
            "remote",
            "add",
            "upstream",
            "https://github.com/fixture/core.git",
        ],
    );
    git(
        &primary,
        &["update-ref", "refs/remotes/upstream/develop", &base],
    );
    git(
        &primary,
        &[
            "symbolic-ref",
            "refs/remotes/upstream/HEAD",
            "refs/remotes/upstream/develop",
        ],
    );
    let response = root.join("review.json");
    let stub_source = root.join("observer.rs");
    fs::write(&stub_source, r#"
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args != ["api", "--hostname", "github.com", "--method", "GET", "repos/fixture/core/pulls/3"] {
        std::process::exit(3);
    }
    use std::io::Write;
    let executable = std::env::current_exe().unwrap();
    let file = executable.parent().unwrap().parent().unwrap().join("review.json");
    let calls = std::path::Path::new(&file).with_extension("calls");
    std::fs::OpenOptions::new().create(true).append(true).open(calls).unwrap()
        .write_all(b"get\n").unwrap();
    match std::fs::read_to_string(file) {
        Ok(body) => print!("{body}"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => std::process::exit(4),
        Err(_) => std::process::exit(5),
    }
}
"#).unwrap();
    let stub = stub_bin.join(format!("gh{}", std::env::consts::EXE_SUFFIX));
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let compiled = Command::new(rustc)
        .arg(&stub_source)
        .args(["--crate-name", "fixture_observer", "-o"])
        .arg(&stub)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    // The first execution of a freshly built binary can outlast the provider
    // observation budget on macOS; run it once with arguments it rejects.
    let warmed = Command::new(&stub).output().unwrap();
    assert_eq!(warmed.status.code(), Some(3));
    let fixture_path = std::env::join_paths(
        std::iter::once(stub_bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let cli = |repo: &Path, args: &[&str]| {
        let output = Command::new(&runtime)
            .args(args)
            .arg("--repo")
            .arg(repo)
            .env("PATH", &fixture_path)
            .env("COCKPIT_TEST_HOSTED_RESPONSE", &response)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("CLI JSON")
    };
    let primary_profile = cli(
        &primary,
        &["attach", "--development-base", "upstream:develop"],
    );
    let primary_config = fs::read(primary.join(".ai/cockpit.toml")).unwrap();
    let link = |checkout: &Path, branch: &str, from: &str| {
        git(
            &primary,
            &[
                "worktree",
                "add",
                "-qb",
                branch,
                checkout.to_str().unwrap(),
                from,
            ],
        );
        let config = checkout.join(".ai/cockpit.toml");
        assert!(!config.exists());
        let linked_profile = cli(checkout, &["attach"]);
        assert_eq!(
            linked_profile["repositoryId"],
            primary_profile["repositoryId"]
        );
        assert_eq!(fs::read(config).unwrap(), primary_config);
    };
    link(&original, "reviewed-work", &base);
    let id = "WI-HOSTED-HANDOFF-ORIGINAL";
    cli(
        &original,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "synthetic hosted handoff",
            "--goal",
            "retain verified source through process restart",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--verification",
            "git diff --check",
        ],
    );
    let finalize_input = root.join("finalize-plan.json");
    fs::write(
        &finalize_input,
        serde_json::to_vec(&json!({
            "branch":"reviewed-work","worktree":original.canonicalize().unwrap(),
            "baseBranch":"develop","baseRemote":"upstream","provider":"github",
            "pullRequest":"https://github.com/fixture/core/pull/3"
        }))
        .unwrap(),
    )
    .unwrap();
    cli(
        &original,
        &[
            "work-item",
            "finalize-plan",
            "--id",
            id,
            "--input",
            finalize_input.to_str().unwrap(),
        ],
    );
    let contract = format!(".ai/work-items/active/{id}.contract.json");
    assert_eq!(
        cli(&original, &["preflight", "--contract", &contract])["state"],
        "green"
    );
    cli(&original, &["checkpoint", "--id", id]);
    fs::write(original.join("README.md"), "reviewed\n").unwrap();
    git(&original, &["add", "README.md"]);
    git(&original, &["commit", "-qm", "reviewed"]);
    let reviewed = git(&original, &["rev-parse", "HEAD"]);
    let reviewed_tree = git(&original, &["rev-parse", "HEAD^{tree}"]);
    let landing = git(
        &original,
        &["commit-tree", &reviewed_tree, "-p", &base, "-m", "squash"],
    );
    let provider_record = |merged: bool| {
        fs::write(&response, serde_json::to_vec(&json!({
            "number": 3, "html_url":"https://github.com/fixture/core/pull/3",
            "state": if merged { "closed" } else { "open" }, "merged": merged,
            "merge_commit_sha": landing,
            "head":{"sha":reviewed}, "base":{"ref":"develop","repo":{"full_name":"fixture/core"}}
        })).unwrap()).unwrap();
    };
    provider_record(false);
    cli(&original, &["preflight", "--contract", &contract]);
    assert_eq!(
        cli(&original, &["verify", "--work-item", id])["passed"],
        true
    );
    cli(&original, &["finish", "--id", id, "--json"]);
    let receipt = super::case_step_trace::step("hosted_handoff_fixture", "register", || {
        let calls = response.with_extension("calls");
        let count = || {
            fs::read(&calls)
                .map(|bytes| {
                    bytes
                        .split(|byte| *byte == b'\n')
                        .filter(|line| !line.is_empty())
                        .count()
                })
                .unwrap_or(0)
        };
        let before = count();
        let started = std::time::Instant::now();
        let output = Command::new(&runtime)
            .args(["work-item", "hosted-handoff-register", "--id", id])
            .arg("--repo")
            .arg(&original)
            .env("PATH", &fixture_path)
            .env("COCKPIT_TEST_HOSTED_RESPONSE", &response)
            .output()
            .unwrap();
        let provider_calls = count().saturating_sub(before);
        assert!(
            output.status.success(),
            "hosted handoff register: elapsed_ms={} fixture_provider_calls={} exit={:?} stderr={:?}",
            started.elapsed().as_millis(),
            provider_calls,
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(1600)
                .collect::<String>()
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("CLI JSON")
    });
    assert_eq!(receipt["reviewedHead"], reviewed);
    let hosted_index = primary.join(".git/cockpit-cleanup-hosted-v1");
    let binding_file = fs::read_dir(&hosted_index)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .find_map(|name| name.to_str()?.strip_prefix("binding-").map(str::to_owned))
        .expect("the registration has an exact binding");
    let observation_file = hosted_index.join(format!("observation-{binding_file}"));
    let read_observation = || match fs::read(&observation_file) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("cannot read hosted observation fixture: {error}"),
    };
    if registration_only {
        let calls_file = response.with_extension("calls");
        let calls_at_registration = fs::read(&calls_file).unwrap();
        let read_index = || {
            fs::read_dir(&hosted_index)
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    (entry.file_name(), fs::read(entry.path()).unwrap())
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let index_at_registration = read_index();
        assert!(
            !index_at_registration
                .keys()
                .any(|name| name.to_string_lossy().starts_with("observation-"))
        );
        let status = cli(&original, &["work-item", "status", "--id", id, "--json"]);
        let registered = &status["hostedHandoff"];
        assert_eq!(
            registered["observation"], "registered_awaiting_observation",
            "{status:#}"
        );
        assert_eq!(registered["workItemId"], id);
        assert_eq!(registered["recorded"], false);
        assert_eq!(registered["safeActions"], json!(["read_status"]));
        assert!(registered.get("observedAt").is_none());
        assert!(registered.get("latestProbe").is_none());
        assert!(registered.get("landingEvidence").is_none());
        assert_eq!(fs::read(&calls_file).unwrap(), calls_at_registration);
        assert_eq!(read_index(), index_at_registration);
        fs::write(&observation_file, b"not valid JSON").unwrap();
        let status = cli(&original, &["work-item", "status", "--id", id, "--json"]);
        assert!(status.get("hostedHandoff").is_none(), "{status:#}");
        assert_eq!(fs::read(&observation_file).unwrap(), b"not valid JSON");
        assert_eq!(fs::read(&calls_file).unwrap(), calls_at_registration);
        return;
    }
    assert!(
        !original
            .join(format!(".ai/work-items/archive/{id}.archive.json"))
            .exists()
    );
    git(
        &primary,
        &["update-ref", "refs/remotes/upstream/develop", &landing],
    );
    git(&primary, &["merge", "--ff-only", &landing]);
    link(&offline, "offline-work", &landing);
    fs::remove_file(&response).unwrap();
    let calls_file = response.with_extension("calls");
    let call_count = || {
        fs::read(&calls_file)
            .unwrap_or_default()
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
    };
    let before_offline = call_count();
    let receipt_before_offline = read_observation();
    let deferred = cli(
        &offline,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            "WI-HOSTED-HANDOFF-OFFLINE",
            "--intent",
            "synthetic unavailable host",
            "--goal",
            "persist unconfirmed merge",
            "--scope",
            "offline.txt",
            "--authority",
            "authorized",
            "--prepare",
        ],
    );
    assert_eq!(deferred["state"], "checkpointed", "{deferred:#}");
    assert!(
        deferred.get("hostedHandoffRecheck").is_none(),
        "{deferred:#}"
    );
    let observe_status = |phase,
                          calls_at_start,
                          receipt_before: &Option<Vec<u8>>,
                          predicate: &dyn Fn(&serde_json::Value) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let calls_seen = call_count();
            let receipt = read_observation();
            if calls_seen > calls_at_start && receipt.is_some() && &receipt != receipt_before {
                let status = cli(&original, &["work-item", "status", "--id", id, "--json"]);
                let observation = &status["hostedHandoff"];
                assert!(
                    predicate(observation),
                    "published hosted observation did not match: phase={phase} status={status:#}"
                );
                return observation.clone();
            }
            if std::time::Instant::now() >= deadline {
                let status = cli(&original, &["work-item", "status", "--id", id, "--json"]);
                panic!(
                    "background hosted observation did not publish: phase={phase} calls_before={calls_at_start} calls_after={calls_seen} receipt_present={} receipt_unchanged={} status={status:#}",
                    receipt.is_some(),
                    &receipt == receipt_before
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    };
    let deferred_observation = observe_status(
        "offline",
        before_offline,
        &receipt_before_offline,
        &|status| {
            status["observation"] == "observation_unconfirmed"
                && status["latestProbe"] == "unconfirmed"
        },
    );
    assert_eq!(deferred_observation["workItemId"], id);
    let calls_before = fs::read(&calls_file).unwrap();
    let saved = cli(&original, &["work-item", "status", "--id", id, "--json"]);
    assert_eq!(
        saved["hostedHandoff"]["observation"], "observation_unconfirmed",
        "{saved:#}"
    );
    assert_eq!(fs::read(&calls_file).unwrap(), calls_before);
    link(&later, "next-work", &landing);
    provider_record(true);
    let before_merge = call_count();
    let receipt_before_merge = read_observation();
    let resumed = cli(
        &later,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            "WI-HOSTED-HANDOFF-NEXT",
            "--intent",
            "synthetic new process",
            "--goal",
            "discover prior hosted handoff",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--prepare",
        ],
    );
    assert_eq!(resumed["state"], "checkpointed", "{resumed:#}");
    assert!(resumed.get("hostedHandoffRecheck").is_none(), "{resumed:#}");
    let found = observe_status("merge", before_merge, &receipt_before_merge, &|status| {
        status["observation"]["verified_landing"]["landingRevision"] == landing
    });
    assert_eq!(found["workItemId"], id, "{resumed:#}");
    assert_eq!(
        found["observation"]["verified_landing"]["landingRevision"],
        landing
    );
    assert!(
        found["safeActions"]
            .as_array()
            .unwrap()
            .contains(&json!("archive_when_reviewed"))
    );
    assert!(
        !original
            .join(format!(".ai/work-items/archive/{id}.archive.json"))
            .exists()
    );
    let offline_retry = fixture.path().join("offline-retry");
    link(&offline_retry, "offline-retry", &landing);
    fs::remove_file(&response).unwrap();
    let before_retry = call_count();
    let receipt_before_retry = read_observation();
    let offline_again = cli(
        &offline_retry,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            "WI-HOSTED-HANDOFF-OFFLINE-RETRY",
            "--intent",
            "synthetic interruption after a confirmed merge",
            "--goal",
            "preserve the previously verified landing without networking",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--prepare",
        ],
    );
    assert_eq!(offline_again["state"], "checkpointed", "{offline_again:#}");
    assert!(
        offline_again.get("hostedHandoffRecheck").is_none(),
        "{offline_again:#}"
    );
    let deferred_probe = observe_status(
        "offline_retry",
        before_retry,
        &receipt_before_retry,
        &|status| status["latestProbe"] == "unconfirmed",
    );
    assert_eq!(
        deferred_probe["observation"]["verified_landing"]["landingRevision"], landing,
        "{deferred_probe:#}"
    );
    assert_eq!(deferred_probe["latestProbe"], "unconfirmed");
    assert_eq!(deferred_probe["landingEvidence"], found["landingEvidence"]);
    let offline_status = cli(&original, &["work-item", "status", "--id", id, "--json"]);
    assert_eq!(
        offline_status["hostedHandoff"]["observation"], deferred_probe["observation"],
        "{offline_status:#}"
    );
    let calls_before_rewrite_status = fs::read(&calls_file).unwrap();
    git(
        &primary,
        &["update-ref", "refs/remotes/upstream/develop", &base],
    );
    let status_after_rewrite = cli(&original, &["work-item", "status", "--id", id, "--json"]);
    let previous = &status_after_rewrite["hostedHandoff"];
    assert_eq!(
        previous["observation"], "target_unconfirmed",
        "{previous:#}"
    );
    assert!(
        !previous["safeActions"]
            .as_array()
            .unwrap()
            .contains(&json!("archive_when_reviewed"))
    );
    assert_eq!(fs::read(&calls_file).unwrap(), calls_before_rewrite_status);

    git(
        &primary,
        &["update-ref", "refs/remotes/upstream/develop", &landing],
    );
    provider_record(true);
    let mut wrong: serde_json::Value =
        serde_json::from_slice(&fs::read(&response).unwrap()).unwrap();
    wrong["base"]["repo"]["full_name"] = json!("fixture/wrong-target");
    fs::write(&response, serde_json::to_vec(&wrong).unwrap()).unwrap();
    let wrong_target = fixture.path().join("wrong-target");
    link(&wrong_target, "wrong-target", &landing);
    let before_wrong_target = call_count();
    let receipt_before_wrong_target = read_observation();
    let rejected = cli(
        &wrong_target,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            "WI-HOSTED-HANDOFF-WRONG-TARGET",
            "--intent",
            "synthetic mismatching provider target",
            "--goal",
            "reject previous landing when the current target does not match",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--prepare",
        ],
    );
    assert_eq!(rejected["state"], "checkpointed", "{rejected:#}");
    assert!(
        rejected.get("hostedHandoffRecheck").is_none(),
        "{rejected:#}"
    );
    let rejected_probe = observe_status(
        "wrong_target",
        before_wrong_target,
        &receipt_before_wrong_target,
        &|status| status["latestProbe"] == "rejected",
    );
    assert_eq!(rejected_probe["observation"], "observation_unconfirmed");
    assert_eq!(rejected_probe["latestProbe"], "rejected");
    assert!(rejected_probe["landingEvidence"].is_null());
    assert_eq!(
        cli(&original, &["work-item", "status", "--id", id, "--json"])["hostedHandoff"]["observation"],
        "observation_unconfirmed"
    );
}
