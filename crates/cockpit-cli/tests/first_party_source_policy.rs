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
        original["gates"][0]["command"] = serde_json::json!(command);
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
            assert!(String::from_utf8_lossy(&output.stderr).contains("ci_dependency_direction"));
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
