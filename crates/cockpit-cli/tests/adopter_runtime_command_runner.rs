#![cfg(unix)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

#[path = "support/native_fixture.rs"]
mod native_fixture;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn child(root: &Path) -> PathBuf {
    native_fixture::compile(
        root,
        "ordinary-child",
        r#"use std::{env, fs::OpenOptions, io::Write, process};
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    assert_eq!(args.len(), 5);
    writeln!(OpenOptions::new().append(true).create(true).open(&args[1]).unwrap(), "{}", args[0]).unwrap();
    println!("argument={}", args[0]);
    println!("flag={}", args[2]);
    println!("spaced={}", args[3]);
    for (label, key) in [
        ("home", "HOME"), ("xdg", "XDG_CONFIG_HOME"), ("tmp", "TMPDIR"),
        ("cargo", "CARGO_HOME"), ("target", "CARGO_TARGET_DIR")
    ] {
        println!("{label}={}", env::var(key).unwrap());
    }
    println!("rustup={}/{}", env::var("RUSTUP_HOME").unwrap(), env::var("RUSTUP_TOOLCHAIN").unwrap());
    println!("path={}", env::var("PATH").unwrap());
    println!("git-config={}/{}", env::var("GIT_CONFIG_NOSYSTEM").unwrap(), env::var("GIT_CONFIG_GLOBAL").unwrap());
    println!("locale={}/{}", env::var("LANG").unwrap(), env::var("LC_ALL").unwrap());
    let leak = env::var("AI_COCKPIT_RUNNER_LEAK").unwrap_or_default();
    println!("leaked={}", if leak.is_empty() { "absent" } else { &leak });
    eprintln!("diagnostic={}", args[0]);
    process::exit(args[4].parse().unwrap());
}"#,
    )
}

struct Paths {
    root: PathBuf,
    child: PathBuf,
    steps: PathBuf,
    order: PathBuf,
}

fn fixture(root: &Path) -> Paths {
    fs::create_dir_all(root).unwrap();
    for directory in ["home", "xdg", "tmp", "cargo", "rustup", "out", "run"] {
        fs::create_dir_all(root.join(directory)).unwrap();
    }
    let child = child(root);
    Paths {
        root: root.to_owned(),
        child,
        steps: root.join("steps.jsonl"),
        order: root.join("calls.txt"),
    }
}

fn invoke(paths: &Paths, name: &str, result: u8) -> Output {
    let stem = name.strip_suffix(".json").unwrap_or(name);
    Command::new(binary())
        .arg("run-adopter-command")
        .arg("--binary")
        .arg(&paths.child)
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
