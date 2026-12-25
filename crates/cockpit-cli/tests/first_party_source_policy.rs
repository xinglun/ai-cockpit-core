use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn git(repository: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repository)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn commit(repository: &Path) -> String {
    git(repository, &["add", "."]);
    git(repository, &["commit", "-qm", "source policy fixture"]);
    git(repository, &["rev-parse", "HEAD"])
}

fn check(repository: &Path, base: &str, head: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__first-party-script-policy", "--repo"])
        .arg(repository)
        .args(["--base", base, "--head", head])
        .output()
        .unwrap()
}

#[test]
fn gate_rejects_inherited_comments_and_accepts_rust_literals() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Source fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    let existing = root.join("existing.rs");
    fs::write(&existing, "fn old() {} // old explanation\n").unwrap();
    let base = commit(root);

    let inherited = check(root, &base, &base);
    assert!(!inherited.status.success(), "{inherited:?}");
    assert!(
        String::from_utf8(inherited.stderr)
            .unwrap()
            .contains("existing.rs:1")
    );

    fs::write(&existing, "fn renamed() {}\n").unwrap();
    fs::write(
        root.join("new.rs"),
        r##"// SPDX-License-Identifier: MIT
#[rustfmt::skip]
fn new() {
    let _ = "https://example.invalid";
    let _ = r#"/* literal */"#;
}
"##,
    )
    .unwrap();
    let fixtures = root.join("tests/fixtures");
    fs::create_dir_all(&fixtures).unwrap();
    fs::write(fixtures.join("literal-input.txt"), "/* fixture input */\n").unwrap();
    let green = commit(root);
    let output = check(root, &base, &green);
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("Rust comment policy passed")
    );

    fs::write(
        &existing,
        "/// new explanation\nfn renamed() {} // old explanation\n// old explanation\n// SPDX-License-Identifier: MIT extra\n",
    )
    .unwrap();
    let red = commit(root);
    let output = check(root, &green, &red);
    assert!(!output.status.success());
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains(
            "Rust source comment detected: existing.rs:1, existing.rs:2, existing.rs:3, existing.rs:4"
        ),
        "{diagnostic}"
    );

    fs::write(&existing, "fn renamed() {}\n").unwrap();
    fs::write(fixtures.join("policy.rs"), "/* Rust source */\n").unwrap();
    let fixture_path = commit(root);
    let output = check(root, &fixture_path, &fixture_path);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("tests/fixtures/policy.rs:1")
    );

    fs::write(root.join("new.py"), "print('fixture')\n").unwrap();
    let new_script = commit(root);
    let output = check(root, &red, &new_script);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("new first-party Python or shell script detected")
    );
}

#[test]
fn gate_rejects_inherited_doc_text_but_preserves_tool_controls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Source fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    let source = root.join("lib.rs");
    fs::write(&source, "#![doc = \"inherited\"]\nfn f() {}\n").unwrap();
    let base = commit(root);

    let inherited = check(root, &base, &base);
    assert!(!inherited.status.success(), "{inherited:?}");
    assert!(
        String::from_utf8(inherited.stderr)
            .unwrap()
            .contains("lib.rs:1")
    );

    fs::write(
        &source,
        r##"#[doc(hidden)]
#[doc(cfg(feature = "default"))]
#[cfg_attr(unix, doc(hidden), allow(dead_code))]
fn f() {
    let _ = r#"#[doc = "example"]"#;
}
"##,
    )
    .unwrap();
    let green = commit(root);
    let output = check(root, &base, &green);
    assert!(output.status.success(), "{output:?}");

    fs::write(
        &source,
        "#![doc = \"inherited\"]\n#![doc = \"new crate explanation\"]\n#[doc = include_str!(\"README.md\")]\n#[cfg_attr(unix, allow(dead_code), cfg_attr(test, doc = \"conditional explanation\"))]\nfn f() {}\n",
    )
    .unwrap();
    let red = commit(root);
    let output = check(root, &green, &red);
    assert!(!output.status.success());
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("Rust source comment detected: lib.rs:1, lib.rs:2, lib.rs:3, lib.rs:4"),
        "{diagnostic}"
    );
}

#[test]
fn source_gate_checks_registered_manifest_execution_on_the_complete_candidate_tree() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Policy fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    let write_manifest = |command: &[&str]| {
        let mut original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        let gate = original["gates"]
            .as_array_mut()
            .expect("registered gates")
            .iter_mut()
            .find(|gate| gate["id"] == "ci_dependency_direction")
            .expect("registered dependency direction gate");
        gate["command"] = serde_json::json!(command);
        fs::write(&manifest, serde_json::to_vec(&original).unwrap()).unwrap();
    };
    write_manifest(&["python3", "-m", "pytest"]);
    let managed_target = commit(root);
    assert!(
        check(root, &managed_target, &managed_target)
            .status
            .success()
    );

    for name in ["cockpit-cli", "cockpit-verification"] {
        let package = root.join("crates").join(name);
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\n"),
        )
        .unwrap();
    }
    write_manifest(&["cargo", "test", "--", "python3", "notes/example.py"]);
    let clean = commit(root);
    assert!(check(root, &clean, &clean).status.success());

    for command in [
        ["python3", "-c", "print('benign fixture')"],
        ["/bin/bash", "-c", "printf fixture"],
        [
            r"C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.EXE",
            "-Command",
            "Write-Output fixture",
        ],
        ["env", "python3", "--version"],
    ] {
        write_manifest(&command);
        let head = commit(root);
        for base in [&clean, &head] {
            let output = check(root, base, &head);
            assert!(!output.status.success(), "{command:?}: {output:?}");
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            assert!(
                diagnostic.contains("ci_dependency_direction"),
                "{diagnostic}"
            );
        }
    }
}

#[test]
fn source_gate_checks_workflow_structure_from_the_committed_tree() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Policy fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    for name in ["cockpit-cli", "cockpit-verification"] {
        let package = root.join("crates").join(name);
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\n"),
        )
        .unwrap();
    }
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(
        &manifest,
        include_str!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .unwrap();
    let source = root.join(".github/workflows/ci.yml");
    let action = root.join(".github/actions/gate/action.yml");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::create_dir_all(action.parent().unwrap()).unwrap();
    let valid_workflow = r#"jobs: { ci: { steps: [{"r\u0075n": cargo test --locked}] } }"#;
    let valid_action = "runs:\n  using: composite\n  steps:\n    - run: >-\n        cargo test\n        --locked\n";
    fs::write(&source, valid_workflow).unwrap();
    fs::write(&action, valid_action).unwrap();
    let base = commit(root);
    let baseline = check(root, &base, &base);
    assert!(baseline.status.success(), "{baseline:?}");

    for run in [
        "bash --version",
        "python3 -V",
        "pwsh --version",
        "env python3 -V",
        "cargo test --locked; python3 -V",
        r#"exec "$UNREGISTERED_COMMAND""#,
        r#"target/release/ai-cockpit __no-warnings -- python3 -V"#,
    ] {
        fs::write(
            &source,
            format!("jobs:\n  ci:\n    steps:\n      - run: >-\n          {run}\n"),
        )
        .unwrap();
        let head = commit(root);
        for comparison in [&base, &head] {
            let result = check(root, comparison, &head);
            assert!(!result.status.success(), "{run}: {result:?}");
            assert!(String::from_utf8_lossy(&result.stderr).contains("Rust-only workflow"));
        }
    }
    fs::write(
        root.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"7.5.3\"\n",
    )
    .unwrap();
    let workflow = |pin: &str| {
        format!(
            "jobs: {{ci: {{steps: [{{uses: dtolnay/rust-toolchain@6c977a6ca4077a0ceb28ffbe03f59d46e9ac8772, with: {{toolchain: '{pin}'}}}}]}}}}"
        )
    };
    fs::write(&source, workflow("7.5.3")).unwrap();
    let head = commit(root);
    let result = check(root, &head, &head);
    assert!(result.status.success(), "{result:?}");
    fs::write(&source, workflow("7.5.4")).unwrap();
    let head = commit(root);
    let result = check(root, &head, &head);
    assert!(!result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("Rust toolchain"));

    fs::write(
        &source,
        "defaults: {run: {shell: 'python3 {0}'}}\njobs: {ci: {steps: [{run: cargo test}]}}",
    )
    .unwrap();
    let head = commit(root);
    let result = check(root, &head, &head);
    assert!(!result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("Rust-only workflow"));

    fs::write(
        &source,
        r#"jobs: { ci: { steps: [{run: cargo test, "r\u0075n": cargo check}] } }"#,
    )
    .unwrap();
    let bad = commit(root);
    let result = check(root, &bad, &bad);
    assert!(!result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("duplicate workflow key: run"));

    fs::write(&source, valid_workflow).unwrap();
    fs::write(
        &action,
        "runs: {using: composite, steps: [&command {run: cargo test}, *command]}",
    )
    .unwrap();
    let bad = commit(root);
    let result = check(root, &base, &bad);
    assert!(!result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains(".github/actions/gate/action.yml"));
}

#[test]
fn gate_rejects_inherited_first_party_yaml_comments_but_preserves_scalar_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Source fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    let workflow = ".github/workflows/source.yml";
    let config = "config/source.yaml";
    fs::create_dir_all(root.join(".github/workflows")).unwrap();
    fs::create_dir_all(root.join("config")).unwrap();
    fs::create_dir_all(root.join("tests/fixtures")).unwrap();
    fs::write(
        root.join("tests/fixtures/sample.yml"),
        "# synthetic fixture data\n",
    )
    .unwrap();
    let literal = r#"values:
  plain: https://example.invalid/path#fragment
  single: 'quote '' # stays'
  double: "escaped \"quote\" # stays"
  continued: "first
    # still quoted"
  block: |-
    # still literal
    echo 'literal # value'
  folded: >2-
    # still folded data
    next
"#;
    let with_comments = format!(
        "# inherited explanation\n{}",
        literal
            .replace("values:", "values: # mapping comment")
            .replace("  block: |-", "  block: |- # scalar header comment")
    );
    fs::write(root.join(workflow), with_comments).unwrap();
    fs::write(
        root.join(config),
        "# first-party configuration\nvalue: abc#def\n",
    )
    .unwrap();
    let inherited = commit(root);

    let red = check(root, &inherited, &inherited);
    assert!(!red.status.success(), "{red:?}");
    let error = String::from_utf8(red.stderr).unwrap();
    for position in [
        ".github/workflows/source.yml:1",
        ".github/workflows/source.yml:2",
        ".github/workflows/source.yml:8",
        "config/source.yaml:1",
    ] {
        assert!(error.contains(position), "{position}: {error}");
    }
    for position in [
        ".github/workflows/source.yml:7",
        ".github/workflows/source.yml:9",
        ".github/workflows/source.yml:12",
        "tests/fixtures/sample.yml",
    ] {
        assert!(!error.contains(position), "{position}: {error}");
    }

    fs::write(root.join(workflow), literal).unwrap();
    fs::write(root.join(config), "value: abc#def\n").unwrap();
    let candidate = commit(root);
    let green = check(root, &inherited, &candidate);
    assert!(green.status.success(), "{green:?}");
    assert_eq!(fs::read_to_string(root.join(workflow)).unwrap(), literal);

    fs::write(root.join(config), "value: \"unterminated\n").unwrap();
    let malformed = commit(root);
    let invalid = check(root, &candidate, &malformed);
    assert!(!invalid.status.success(), "{invalid:?}");
    assert!(
        String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("YAML comment policy could not analyze config/source.yaml")
    );
}

#[test]
fn committed_core_source_policy_enforces_git_process_budget() {
    use serde_json::Value;
    use std::collections::BTreeSet;

    const RUST_OBJECTS: usize = 257;
    const MAX_CAT_FILE_STARTS: usize = 6;
    const MAX_GIT_STARTS: usize = 12;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("core with spaces");
    fs::create_dir(&root).unwrap();
    let configure = |command: &mut Command| {
        command
            .env("GIT_CONFIG_GLOBAL", temp.path().join("empty-global-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .env_remove("GIT_INDEX_FILE");
    };
    let fixture_git = |root: &Path, args: &[&str]| {
        let mut command = Command::new("git");
        configure(&mut command);
        let output = command.current_dir(root).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let init = |root: &Path| {
        fixture_git(root, &["init", "-q", "--template="]);
        fixture_git(root, &["config", "user.name", "Performance fixture"]);
        fixture_git(root, &["config", "user.email", "fixture@example.invalid"]);
        fixture_git(root, &["config", "core.autocrlf", "false"]);
    };
    let fixture_commit = |root: &Path| {
        fixture_git(root, &["add", "."]);
        fixture_git(root, &["commit", "-qm", "source performance fixture"]);
        fixture_git(root, &["rev-parse", "HEAD"])
    };
    init(&root);
    for name in ["cockpit-cli", "cockpit-verification"] {
        let package = root.join("crates").join(name);
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\n"),
        )
        .unwrap();
    }
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(
        &manifest,
        include_str!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .unwrap();
    let populate = |root: &Path| {
        fs::create_dir(root.join("src")).unwrap();
        for index in 0..RUST_OBJECTS {
            let content = format!(
                "pub const FIXTURE_{index}: &str = r#\"{} /* literal */\"#;\n",
                "x".repeat(8 * 1024)
            );
            fs::write(root.join(format!("src/source-{index:03}.rs")), content).unwrap();
        }
    };
    populate(&root);
    let head = fixture_commit(&root);

    let measure = |root: &Path, head: &str, trace_name: &str| {
        let trace = temp.path().join(trace_name);
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        configure(&mut command);
        let output = command
            .args(["__first-party-script-policy", "--repo"])
            .arg(root)
            .args(["--base", head, "--head", head])
            .env("GIT_TRACE2_EVENT", &trace)
            .output()
            .unwrap();
        let mut started = BTreeSet::new();
        let mut completed = BTreeSet::new();
        let mut cat_file = BTreeSet::new();
        for line in fs::read_to_string(trace)
            .expect("Git Trace2 is required")
            .lines()
        {
            let event: Value = serde_json::from_str(line).expect("complete Git Trace2 record");
            let sid = event["sid"].as_str().expect("Git process session ID");
            match event["event"].as_str() {
                Some("start") => assert!(started.insert(sid.to_owned())),
                Some("exit") => assert!(completed.insert(sid.to_owned())),
                Some("cmd_name") if event["name"] == "cat-file" => {
                    assert!(cat_file.insert(sid.to_owned()));
                }
                _ => {}
            }
        }
        assert_eq!(started, completed, "incomplete process trace");
        assert!(!cat_file.is_empty(), "no observed Git blob reads");
        assert!(cat_file.is_subset(&started), "unmatched Git blob read");
        (output, (started.len(), cat_file.len()))
    };
    let enforce_budget = |(git_starts, cat_file_starts)| {
        if git_starts <= MAX_GIT_STARTS && cat_file_starts <= MAX_CAT_FILE_STARTS {
            Ok(())
        } else {
            Err(format!(
                "committed Core source policy: observed {git_starts} Git and {cat_file_starts} git cat-file starts; at most {MAX_GIT_STARTS} and {MAX_CAT_FILE_STARTS} respectively allowed for {RUST_OBJECTS} Rust objects"
            ))
        }
    };
    let (green, core_starts) = measure(&root, &head, "core.jsonl");
    assert!(green.status.success(), "{green:?}");
    assert!(
        String::from_utf8_lossy(&green.stdout).contains("Rust comment policy passed"),
        "{green:?}"
    );
    enforce_budget(core_starts).unwrap();

    let object = temp.path().join("unbatched control");
    fs::create_dir(&object).unwrap();
    init(&object);
    populate(&object);
    let object_head = fixture_commit(&object);
    let (unbatched, unbatched_starts) = measure(&object, &object_head, "unbatched.jsonl");
    assert!(unbatched.status.success(), "{unbatched:?}");
    assert!(
        String::from_utf8_lossy(&unbatched.stdout).contains("Rust comment policy passed"),
        "{unbatched:?}"
    );
    assert!(
        enforce_budget(unbatched_starts).is_err(),
        "the same payload through the unbatched path must exceed the Core budget"
    );

    for index in 0..RUST_OBJECTS {
        let path = root.join(format!("src/source-{index:03}.rs"));
        let source = fs::read_to_string(&path).unwrap();
        fs::write(path, format!("{} // regression probe\n", source.trim_end())).unwrap();
    }
    let red_head = fixture_commit(&root);
    let (red, red_starts) = measure(&root, &red_head, "red.jsonl");
    assert!(!red.status.success(), "{red:?}");
    let diagnostic = String::from_utf8_lossy(&red.stderr);
    assert!(
        diagnostic.contains("Rust source comment detected"),
        "{diagnostic}"
    );
    for index in 0..RUST_OBJECTS {
        assert!(
            diagnostic.contains(&format!("src/source-{index:03}.rs:1")),
            "{diagnostic}"
        );
    }
    enforce_budget(red_starts).unwrap();
    eprintln!(
        "Git starts (total, cat-file): Core {core_starts:?}, red policy {red_starts:?}, unbatched control {unbatched_starts:?}; Core limits ({MAX_GIT_STARTS}, {MAX_CAT_FILE_STARTS})"
    );
}

#[test]
fn committed_workflow_rejects_rustup_toolchain_drift_at_every_env_scope() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Policy fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    for name in ["cockpit-cli", "cockpit-verification"] {
        let package = root.join("crates").join(name);
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\n"),
        )
        .unwrap();
    }
    let manifest = root.join("tests/ci/repository_gate_manifest.json");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(
        &manifest,
        include_str!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .unwrap();
    let path = root.join(".github/workflows/verify.yml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        root.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"7.5.3\"\n",
    )
    .unwrap();
    let steps = "    steps:\n      - uses: dtolnay/rust-toolchain@6c977a6ca4077a0ceb28ffbe03f59d46e9ac8772\n        with: {toolchain: '7.5.3'}\n      - run: cargo test --locked\n";
    let workflow = |top: &str, job: &str, step: &str| {
        format!("{top}jobs:\n  renamed_verification:\n{job}{steps}{step}")
    };
    fs::write(&path, workflow("", "", "")).unwrap();
    let base = commit(root);
    let positive = check(root, &base, &base);
    assert!(positive.status.success(), "{positive:?}");
    let positives = [
        workflow("env: {RUSTUP_TOOLCHAIN: '7.5.3'}\n", "", ""),
        workflow("", "    env: {RUSTUP_TOOLCHAIN: '7.5.3'}\n", ""),
        workflow(
            "",
            "",
            "        env:\n          RUSTUP_TOOLCHAIN: >-\n            7.5.3\n",
        ),
    ];
    for source in positives {
        fs::write(&path, source).unwrap();
        let accepted = commit(root);
        assert!(check(root, &base, &accepted).status.success());
    }
    let negatives = [
        workflow("env: {RUSTUP_TOOLCHAIN: '7.5.4'}\n", "", ""),
        workflow("", "    env: {RUSTUP_TOOLCHAIN: 'stable'}\n", ""),
        workflow(
            "",
            "",
            "        env:\n          \"RUSTUP_\\u0054OOLCHAIN\": '${{ inputs.channel }}'\n",
        ),
    ];
    for source in negatives {
        fs::write(&path, &source).unwrap();
        let rejected = commit(root);
        for comparison in [&base, &rejected] {
            let output = check(root, comparison, &rejected);
            assert!(
                !output.status.success(),
                "wrong effective Rustup pin was not rejected: {source}\n{output:?}"
            );
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            assert!(
                diagnostic.contains("RUSTUP_TOOLCHAIN")
                    && diagnostic.contains("committed channel 7.5.3"),
                "{diagnostic}"
            );
        }
    }
}
