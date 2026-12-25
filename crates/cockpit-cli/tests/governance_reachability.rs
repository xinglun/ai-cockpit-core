use serde_json::Value;
use std::{fs, path::Path, process::Command};

#[path = "governance_reachability/idle_checkpoint.rs"]
mod idle_checkpoint;

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .expect("git fixture command");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn cockpit(repo: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(args)
        .arg("--repo")
        .arg(repo)
        .output()
        .expect("public CLI");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("public CLI JSON")
}

#[test]
fn governance_reachability_prepared_start_makes_the_real_checkpoint_available() {
    let temporary = tempfile::tempdir().expect("repository");
    let repo = temporary.path();
    fs::write(repo.join("README.md"), "baseline\n").expect("baseline");
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "README.md"]);
    git(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    cockpit(repo, &["attach"]);
    let state = cockpit(
        repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            "WI-GOVERNANCE-PREPARE",
            "--intent",
            "prepare a normal source change",
            "--goal",
            "reach the authorized implementation checkpoint",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--prepare",
        ],
    );
    assert_eq!(state["preflight"]["state"], "green", "{state:#}");
    assert_eq!(state["state"], "checkpointed", "{state:#}");
    assert_eq!(state["checkpoint"]["state"], "checkpointed");
    assert_eq!(
        state["preflight"]["executionChecklist"]["preparedStartRoute"],
        "checkpoint"
    );
    assert_eq!(
        state["nextActions"],
        serde_json::json!(["implement_within_contract_scope", "verify"])
    );
    assert!(
        state["continuation"].is_null(),
        "committed start cannot resume"
    );
    assert!(
        state["statusRefresh"].is_null(),
        "healthy status needs no retry"
    );
    let summary: Value = serde_json::from_slice(
        &fs::read(repo.join(".ai/work-items/active/WI-GOVERNANCE-PREPARE.summary.json"))
            .expect("real persisted checkpoint"),
    )
    .expect("summary");
    assert_eq!(summary["checkpointCount"], 1);
    assert_eq!(
        summary["preflightContractDigest"],
        summary["checkpointContractDigest"]
    );
}

#[test]
fn native_start_reopens_from_both_sides_of_the_durable_checkpoint_without_redispatch() {
    exercise_native_start(false);
}

#[test]
fn native_start_recovers_a_known_missing_source_through_the_same_item_amendment() {
    exercise_native_start(true);
}

fn exercise_native_start(interrupted_before_source_publication: bool) {
    let directory = tempfile::tempdir().expect("disposable startup fixture");
    let repo = directory.path().join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("README.md"), "original subject\n").unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"start-recovery-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        repo.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"start-recovery-fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(repo.join("src/lib.rs"), "pub const TEST_VALUE: u8 = 1;\n").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    let project_target = directory.path().join("project-verification-target");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(&repo)
            .args(args)
            .arg("--repo")
            .arg(&repo)
            .env("CARGO_TARGET_DIR", &project_target)
            .output()
            .expect("new native CLI process")
    };
    let expect_json = |output: std::process::Output| -> Value {
        assert!(
            output.status.success(),
            "stdout: {}; stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("native CLI JSON")
    };
    assert!(run(&["attach"]).status.success());

    let id = "WI-START-INTERRUPTION";
    let active = repo.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    let active_bytes = || -> std::collections::BTreeMap<_, _> {
        fs::read_dir(&active)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect()
    };
    let source = "README.md:original subject";
    let start = [
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        id,
        "--intent",
        "preserve the original declared intent",
        "--goal",
        "resume the startup of this same work item",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
        "--acceptance",
        "one durable checkpoint and no project verification during start",
        "--verification",
        "cargo check --locked --offline",
        "--required-evidence",
        "verification",
    ];
    let mut complete = start.to_vec();
    complete.extend(["--source", source]);
    let staged_args = if interrupted_before_source_publication {
        start.as_slice()
    } else {
        complete.as_slice()
    };
    assert!(run(staged_args).status.success());
    let original_summary: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    assert_eq!(original_summary["checkpointCount"], 0);
    let mut prepare = complete;
    prepare.push("--prepare");

    if interrupted_before_source_publication {
        let undecorated = active_bytes();
        let initial: Value = serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
        assert_eq!(initial["sources"], serde_json::json!([]));
        let refused = run(&prepare);
        assert!(!refused.status.success(), "{refused:?}");
        assert!(
            {
                let message = String::from_utf8_lossy(&refused.stderr);
                message.contains("cannot change an existing Work Item declaration")
                    || message.contains("scaffold_intent_conflict")
            },
            "{refused:?}"
        );
        assert_eq!(active_bytes(), undecorated);

        let input = directory.path().join("previously-declared-source.json");
        fs::write(
            &input,
            serde_json::to_vec(&serde_json::json!({"sourcesAppend": [source]})).unwrap(),
        )
        .unwrap();
        let amendment = expect_json(run(&[
            "work-item",
            "amend",
            "--id",
            id,
            "--input",
            input.to_str().unwrap(),
            "--reason",
            "record the original known source through ordinary pre-checkpoint amendment",
        ]));
        assert_eq!(amendment["workItemId"], id, "{amendment:#}");
        assert_eq!(amendment["stage"], "pre_checkpoint_contract_declaration");
        assert_eq!(amendment["checkpointed"], false);
        let amended: Value = serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
        for key in [
            "workItemId",
            "repositoryId",
            "baseRevision",
            "repositorySnapshotDigest",
            "createdAt",
            "intent",
            "goal",
            "scope",
            "outOfScope",
            "risk",
            "authority",
            "authorityEvidence",
            "verification",
            "governanceProfile",
            "governancePolicy",
        ] {
            assert_eq!(initial[key], amended[key], "{key}");
        }
    }

    let staged = active_bytes();
    let original_contract = fs::read(&contract).unwrap();
    let declared: Value = serde_json::from_slice(&original_contract).unwrap();
    assert_eq!(declared["authority"], "authorized");
    assert_eq!(declared["sources"], serde_json::json!([source]));
    assert_eq!(declared["workItemId"], id);
    let mut wrong_scope = prepare.clone();
    let scope = prepare
        .iter()
        .position(|argument| *argument == "--scope")
        .unwrap();
    wrong_scope[scope + 1] = "src/lib.rs";
    let refused = run(&wrong_scope);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        {
            let message = String::from_utf8_lossy(&refused.stderr);
            message.contains("cannot change an existing Work Item declaration")
                || message.contains("scaffold_intent_conflict")
        },
        "{refused:?}"
    );
    assert_eq!(active_bytes(), staged);
    let prepared = run(&prepare);
    assert!(prepared.status.success(), "{prepared:?}");

    let published = active_bytes();
    let checkpoint: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    assert_eq!(checkpoint["workItemId"], id);
    assert_eq!(checkpoint["checkpointCount"], 1);
    assert_eq!(checkpoint["state"], "checkpointed");
    assert_eq!(checkpoint["createdAt"], original_summary["createdAt"]);
    assert_eq!(
        checkpoint["lifecycleFacts"]["start"],
        original_summary["lifecycleFacts"]["start"]
    );
    assert_eq!(
        checkpoint["preflightContractDigest"],
        checkpoint["checkpointContractDigest"]
    );
    assert!(!checkpoint["checkpointContractDigest"].is_null());
    assert_eq!(
        checkpoint["preflightRepositorySnapshotDigest"],
        checkpoint["checkpointRepositorySnapshotDigest"]
    );
    assert!(!checkpoint["checkpointRepositorySnapshotDigest"].is_null());
    assert_eq!(fs::read(&contract).unwrap(), original_contract);
    assert_eq!(
        staged.keys().collect::<Vec<_>>(),
        published.keys().collect::<Vec<_>>()
    );

    let recovered = expect_json(run(&["work-item", "status", "--id", id, "--json"]));
    assert_eq!(recovered["workItemId"], id, "{recovered:#}");
    assert_eq!(recovered["lifecyclePhase"], "checkpointed", "{recovered:#}");
    assert!(recovered["lastVerificationAt"].is_null(), "{recovered:#}");
    assert_eq!(active_bytes(), published);
    let duplicate = run(&prepare);
    assert!(!duplicate.status.success(), "{duplicate:?}");
    assert!(
        String::from_utf8_lossy(&duplicate.stderr)
            .contains(&format!("active_work_item_exists:{id}")),
        "{duplicate:?}"
    );
    assert_eq!(active_bytes(), published);
    let attempt_prefix = format!("{id}.verification-attempt.");
    assert!(
        fs::read_dir(repo.join(".ai/evidence"))
            .unwrap()
            .all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&attempt_prefix)
            })
    );
    assert!(!project_target.exists());
    assert!(!repo.join("target").exists());
}

#[test]
fn native_sourced_start_resumes_from_its_original_scaffold_intent() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path().canonicalize().unwrap();
    fs::write(repo.join("README.md"), "baseline\n").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "README.md"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    cockpit(&repo, &["attach"]);
    let id = "WI-NATIVE-SCAFFOLD-SOURCE";
    let source = "README.md:original provenance";
    let start = || {
        [
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "preserve original source provenance",
            "--goal",
            "resume the exact initial declaration",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--source",
            source,
            "--source",
            source,
        ]
    };
    let started = cockpit(&repo, &start());
    let journal = repo.join(format!(".git/cockpit-scaffold-finish-{id}.json"));
    let bytes = fs::read(&journal).expect("real native origin");
    let durable: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(durable["contract"]["sources"], serde_json::json!([source]));
    assert!(started["sourceAmendment"].is_null(), "{started:#}");
    let active = repo.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    let original_contract = fs::read(&contract).unwrap();
    let original_summary = fs::read(&summary).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&original_contract).unwrap(),
        durable["contract"]
    );

    for journal_only in [true, false] {
        fs::remove_file(&summary).unwrap();
        if journal_only {
            fs::remove_file(&contract).unwrap();
        }
        let mut wrong_args = start().to_vec();
        let first_source = wrong_args
            .iter()
            .position(|arg| *arg == "--source")
            .unwrap();
        wrong_args.truncate(first_source);
        let wrong_source = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(wrong_args)
            .args(["--source", "README.md:changed", "--repo"])
            .arg(&repo)
            .output()
            .unwrap();
        assert!(!wrong_source.status.success(), "{wrong_source:?}");
        assert!(
            String::from_utf8_lossy(&wrong_source.stderr).contains("scaffold_intent_conflict"),
            "{wrong_source:?}"
        );
        assert!(!summary.exists());
        assert_eq!(contract.exists(), !journal_only);
        if !journal_only {
            assert_eq!(fs::read(&contract).unwrap(), original_contract);
        }
        assert_eq!(fs::read(&journal).unwrap(), bytes);
        let recovered = cockpit(&repo, &start());
        assert!(recovered["sourceAmendment"].is_null(), "{recovered:#}");
        assert_eq!(fs::read(&contract).unwrap(), original_contract);
        assert_eq!(fs::read(&summary).unwrap(), original_summary);
        assert_eq!(fs::read(&journal).unwrap(), bytes);
    }

    let mut prepared = start().to_vec();
    prepared.push("--prepare");
    let checkpointed = cockpit(&repo, &prepared);
    assert_eq!(checkpointed["state"], "checkpointed", "{checkpointed:#}");
    assert_eq!(checkpointed["workItemId"], id);
    assert_eq!(checkpointed["checkpoint"]["workItemId"], id);
    let value: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    assert_eq!(value["checkpointCount"], 1);
    assert_eq!(fs::read(&contract).unwrap(), original_contract);
    assert_eq!(fs::read(&journal).unwrap(), bytes);
}

#[test]
fn native_start_activates_an_empty_scaffold_with_initial_sources_not_an_amendment() {
    exercise_sourced_activation(false);
}

#[test]
fn native_start_preserves_exact_existing_activation_sources_and_refuses_an_append() {
    exercise_sourced_activation(true);
}

fn exercise_sourced_activation(existing_sources: bool) {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path().canonicalize().unwrap();
    fs::write(repo.join("README.md"), "baseline\n").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "README.md"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    cockpit(&repo, &["attach"]);

    let id = "WI-ACTIVATE-INITIAL-SOURCE";
    let native = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(args)
            .arg("--repo")
            .arg(&repo)
            .output()
            .unwrap()
    };
    let scaffold = native(&["work-item", "new", "--id", id, "--mode", "implementation"]);
    assert!(scaffold.status.success(), "{scaffold:?}");
    let active = repo.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    let origin = repo.join(format!(".git/cockpit-scaffold-finish-{id}.json"));
    let source = "README.md:activated source";
    if existing_sources {
        let mut durable: Value = serde_json::from_slice(&fs::read(&origin).unwrap()).unwrap();
        assert_eq!(durable["contract"]["authority"], "unknown");
        durable["contract"]["sources"] = serde_json::json!([source]);
        let mut declaration = durable["contract"].clone();
        declaration.as_object_mut().unwrap().remove("createdAt");
        durable["declarationDigest"] =
            serde_json::json!(cockpit_protocol::digest_json(&declaration).unwrap());
        fs::write(
            &contract,
            serde_json::to_vec_pretty(&durable["contract"]).unwrap(),
        )
        .unwrap();
        fs::write(&origin, serde_json::to_vec_pretty(&durable).unwrap()).unwrap();
    }
    let before_contract = fs::read(&contract).unwrap();
    let before_summary = fs::read(&summary).unwrap();
    let before_origin = fs::read(&origin).unwrap();
    let initial: Value = serde_json::from_slice(&before_summary).unwrap();
    assert_eq!(initial["state"], "not_ready");
    let start = [
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        id,
        "--intent",
        "activate the original scaffold",
        "--goal",
        "persist source in the activated declaration",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
    ];
    let mut blank = start.to_vec();
    blank.extend(["--source", "  "]);
    let refused = native(&blank);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("start source references must not be empty"),
        "{refused:?}"
    );
    assert_eq!(fs::read(&contract).unwrap(), before_contract);
    assert_eq!(fs::read(&summary).unwrap(), before_summary);
    assert_eq!(fs::read(&origin).unwrap(), before_origin);

    let mut sourced = start.to_vec();
    sourced.extend(["--source", source]);
    if existing_sources {
        let mut append = sourced.clone();
        append.extend(["--source", "README.md:unrecorded addition"]);
        let refused = native(&append);
        assert!(!refused.status.success(), "{refused:?}");
        assert!(
            String::from_utf8_lossy(&refused.stderr)
                .contains("activation source references differ"),
            "{refused:?}"
        );
        assert_eq!(fs::read(&contract).unwrap(), before_contract);
        assert_eq!(fs::read(&summary).unwrap(), before_summary);
        assert_eq!(fs::read(&origin).unwrap(), before_origin);
    }
    let result = cockpit(&repo, &sourced);
    assert_eq!(result["state"], "implementation_active", "{result:#}");
    assert!(result["sourceAmendment"].is_null(), "{result:#}");
    let activated_contract = fs::read(&contract).unwrap();
    let activated_summary = fs::read(&summary).unwrap();
    let value: Value = serde_json::from_slice(&activated_contract).unwrap();
    assert_eq!(value["workItemId"], id);
    assert_eq!(value["authority"], "authorized");
    assert_eq!(value["sources"], serde_json::json!([source]));
    assert_eq!(fs::read(&origin).unwrap(), before_origin);

    fs::write(&summary, &before_summary).unwrap();
    sourced.push("--prepare");
    let half_activated = native(&sourced);
    assert!(!half_activated.status.success(), "{half_activated:?}");
    assert!(
        String::from_utf8_lossy(&half_activated.stderr).contains("active_work_item_exists"),
        "{half_activated:?}"
    );
    assert_eq!(fs::read(&contract).unwrap(), activated_contract);
    assert_eq!(fs::read(&summary).unwrap(), before_summary);
    assert_eq!(fs::read(&origin).unwrap(), before_origin);

    fs::write(&summary, &activated_summary).unwrap();
    let result = cockpit(&repo, &sourced);
    assert_eq!(result["state"], "checkpointed", "{result:#}");
    assert!(result["sourceAmendment"].is_null(), "{result:#}");
    assert!(
        !repo
            .join(format!(".ai/evidence/{id}.contract-amendments"))
            .exists()
    );
    assert_eq!(fs::read(&contract).unwrap(), activated_contract);
}
