#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn child(path: &Path) {
    fs::write(
        path,
        r#"#!/bin/sh
set -eu
printf '%s\n' "$1" >> "$2"
printf 'argument=%s\n' "$1"
printf 'flag=%s\n' "$3"
printf 'spaced=%s\n' "$4"
printf 'home=%s\n' "$HOME"
printf 'xdg=%s\n' "$XDG_CONFIG_HOME"
printf 'tmp=%s\n' "$TMPDIR"
printf 'cargo=%s\n' "$CARGO_HOME"
printf 'target=%s\n' "$CARGO_TARGET_DIR"
printf 'rustup=%s/%s\n' "$RUSTUP_HOME" "$RUSTUP_TOOLCHAIN"
printf 'path=%s\n' "$PATH"
printf 'git-config=%s/%s\n' "$GIT_CONFIG_NOSYSTEM" "$GIT_CONFIG_GLOBAL"
printf 'locale=%s/%s\n' "$LANG" "$LC_ALL"
printf 'leaked=%s\n' "${AI_COCKPIT_RUNNER_LEAK:-absent}"
printf 'diagnostic=%s\n' "$1" >&2
exit "$5"
"#,
    )
    .unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

struct Paths {
    root: PathBuf,
    script: PathBuf,
    steps: PathBuf,
    order: PathBuf,
}

fn fixture(root: &Path) -> Paths {
    fs::create_dir_all(root).unwrap();
    for directory in ["home", "xdg", "tmp", "cargo", "rustup", "out", "run"] {
        fs::create_dir_all(root.join(directory)).unwrap();
    }
    let script = root.join("ordinary-child");
    child(&script);
    Paths {
        root: root.to_owned(),
        script,
        steps: root.join("steps.jsonl"),
        order: root.join("calls.txt"),
    }
}

fn invoke(paths: &Paths, name: &str, result: u8) -> Output {
    let stem = name.strip_suffix(".json").unwrap_or(name);
    Command::new(binary())
        .arg("run-adopter-command")
        .arg("--binary")
        .arg(&paths.script)
        .args(["--name", name])
        .arg("--stdout")
        .arg(paths.root.join(format!("out/{name}")))
        .arg("--stderr")
        .arg(paths.root.join(format!("run/{stem}.stderr")))
        .arg("--failure-stderr")
        .arg(paths.root.join(format!("out/{stem}.stderr")))
        .arg("--steps-jsonl")
        .arg(&paths.steps)
        .arg("--home")
        .arg(paths.root.join("home"))
        .arg("--xdg-config-home")
        .arg(paths.root.join("xdg"))
        .arg("--tmpdir")
        .arg(paths.root.join("tmp"))
        .arg("--cargo-home")
        .arg(paths.root.join("cargo"))
        .arg("--cargo-target-dir")
        .arg(paths.root.join("cargo/target"))
        .arg("--rustup-home")
        .arg(paths.root.join("rustup"))
        .args(["--rustup-toolchain", "1.98.1"])
        .args(["--path", "/usr/bin:/bin"])
        .arg("--")
        .arg(name)
        .arg(&paths.order)
        .arg("--flag")
        .arg("two words")
        .arg(result.to_string())
        .env("AI_COCKPIT_RUNNER_LEAK", "must-not-reach-child")
        .output()
        .unwrap()
}

#[test]
fn ordinary_adopter_runner_preserves_args_streams_exit_and_step_order() {
    let temp = tempfile::tempdir().unwrap();
    let paths = fixture(temp.path());

    let success = invoke(&paths, "first.json", 0);
    assert!(success.status.success(), "{success:?}");
    assert!(success.stdout.is_empty(), "{success:?}");
    assert!(success.stderr.is_empty(), "{success:?}");
    let first_output = fs::read_to_string(paths.root.join("out/first.json")).unwrap();
    assert!(first_output.contains("argument=first.json\n"));
    assert!(first_output.contains("flag=--flag\n"));
    assert!(first_output.contains("spaced=two words\n"));
    assert!(first_output.contains(&format!("home={}\n", paths.root.join("home").display())));
    assert!(first_output.contains(&format!("xdg={}\n", paths.root.join("xdg").display())));
    assert!(first_output.contains(&format!("tmp={}\n", paths.root.join("tmp").display())));
    assert!(first_output.contains(&format!("cargo={}\n", paths.root.join("cargo").display())));
    assert!(first_output.contains(&format!(
        "target={}\n",
        paths.root.join("cargo/target").display()
    )));
    assert!(first_output.contains(&format!(
        "rustup={}/1.98.1\n",
        paths.root.join("rustup").display()
    )));
    assert!(first_output.contains("path=/usr/bin:/bin\n"));
    assert!(first_output.contains(&format!(
        "git-config=1/{}\n",
        Path::new("/dev/null").display()
    )));
    assert!(first_output.contains("locale=C/C\n"));
    assert!(first_output.contains("leaked=absent\n"));
    assert_eq!(
        fs::read_to_string(paths.root.join("run/first.stderr")).unwrap(),
        "diagnostic=first.json\n"
    );
    assert!(!paths.root.join("out/first.stderr").exists());

    let failed = invoke(&paths, "second.json", 23);
    assert_eq!(failed.status.code(), Some(23), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(failed.stderr.is_empty(), "{failed:?}");
    assert_eq!(
        fs::read_to_string(paths.root.join("out/second.json")).unwrap(),
        first_output.replace("first.json", "second.json")
    );
    let diagnostic = "diagnostic=second.json\n";
    assert_eq!(
        fs::read_to_string(paths.root.join("run/second.stderr")).unwrap(),
        diagnostic
    );
    assert_eq!(
        fs::read_to_string(paths.root.join("out/second.stderr")).unwrap(),
        diagnostic
    );
    assert_eq!(
        fs::read_to_string(&paths.order).unwrap(),
        "first.json\nsecond.json\n"
    );
    let entries = fs::read_to_string(&paths.steps)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0],
        serde_json::json!({"name":"first.json","state":"passed"})
    );
    assert_eq!(
        entries[1],
        serde_json::json!({"name":"second.json","state":"failed","reason":"exit 23"})
    );
}
