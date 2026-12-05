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
