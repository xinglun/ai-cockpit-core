#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Fixture {
    temporary: tempfile::TempDir,
    root: PathBuf,
    scanner: PathBuf,
    log: PathBuf,
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn fixture() -> Fixture {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary
        .path()
        .canonicalize()
        .unwrap()
        .join("ai-cockpit-n-minus-one.fixture");
    fs::create_dir(&root).unwrap();
    for name in ["home", "xdg", "tmp", "cargo"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let scanner = temporary.path().join("isolation-scanner");
    let log = temporary.path().join("stage-calls.log");
    let log_path = shell_quote(log.to_str().unwrap());
    let adopter_path = shell_quote(root.join("adopter").to_str().unwrap());
    executable(
        &scanner,
        &format!(
            "printf 'manifest %s\\n' \"$*\" >> {log_path}\n[ \"$1\" = isolation-manifest ]\nshift\n[ \"$1\" = --root ]\nroot=$2\nshift 2\n[ \"$1\" = --output ]\noutput=$2\nshift 2\n[ $# -eq 0 ]\n[ -f {adopter_path}/Cargo.lock ]\n[ -f {adopter_path}/.git/HEAD ]\nprintf '%s\\n' '{{\"baseline\":true}}' > \"$output\""
        ),
    );
    Fixture {
        temporary,
        root,
        scanner,
        log,
    }
}

fn rustup_home() -> PathBuf {
    PathBuf::from(env::var_os("RUSTUP_HOME").expect("RUSTUP_HOME for locked test toolchain"))
}

fn rustup_toolchain() -> String {
    env::var("RUSTUP_TOOLCHAIN").expect("RUSTUP_TOOLCHAIN for locked test toolchain")
}

fn run_stage(fixture: &Fixture, path: &std::ffi::OsStr) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .arg("prepare-n-minus-one-fixture")
        .arg("--run-root")
        .arg(&fixture.root)
        .arg("--rustup-home")
        .arg(rustup_home())
        .arg("--rustup-toolchain")
        .arg(rustup_toolchain())
        .arg("--path")
        .arg(path)
        .arg("--isolation-bin")
        .arg(&fixture.scanner)
        .env("STAGE_CALL_LOG", &fixture.log)
        .env("UNRELATED_STAGE_SECRET", "must-not-reach-cargo-or-git")
        .output()
        .unwrap()
}

fn with_wrappers(fixture: &Fixture, git_fails: bool) -> (tempfile::TempDir, std::ffi::OsString) {
    let wrappers = tempfile::tempdir().unwrap();
    let log_path = shell_quote(fixture.log.to_str().unwrap());
    let cargo_home = shell_quote(fixture.root.join("cargo").to_str().unwrap());
    let xdg = shell_quote(fixture.root.join("xdg").to_str().unwrap());
    let home = shell_quote(fixture.root.join("home").to_str().unwrap());
    let tmp = shell_quote(fixture.root.join("tmp").to_str().unwrap());
    let guard = format!(
        "[ \"$HOME\" = {home} ]\n[ \"$XDG_CONFIG_HOME\" = {xdg} ]\n[ \"$TMPDIR\" = {tmp} ]\n[ \"$CARGO_HOME\" = {cargo_home} ]\n[ \"$RUSTUP_HOME\" = {} ]\n[ \"$RUSTUP_TOOLCHAIN\" = {} ]\n[ -z \"${{UNRELATED_STAGE_SECRET:-}}\" ]",
        shell_quote(rustup_home().to_str().unwrap()),
        shell_quote(&rustup_toolchain()),
    );
    let real_cargo = shell_quote(env!("CARGO"));
    executable(
        &wrappers.path().join("cargo"),
        &format!("{guard}\nprintf 'cargo %s\\n' \"$*\" >> {log_path}\nexec {real_cargo} \"$@\""),
    );
    let real_git = env::split_paths(&env::var_os("PATH").unwrap())
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("git in PATH");
    let git_body = if git_fails {
        format!("{guard}\nprintf 'git %s\\n' \"$*\" >> {log_path}\nexit 37")
    } else {
        format!(
            "{guard}\nprintf 'git %s\\n' \"$*\" >> {log_path}\nexec {} \"$@\"",
            shell_quote(real_git.to_str().unwrap())
        )
    };
    executable(&wrappers.path().join("git"), &git_body);
    let path = env::join_paths(
        std::iter::once(wrappers.path().as_os_str().to_owned()).chain(
            env::split_paths(&env::var_os("PATH").unwrap())
                .map(|directory| directory.into_os_string()),
        ),
    )
    .unwrap();
    (wrappers, path)
}

#[test]
fn n_minus_one_fixture_stage_builds_offline_git_baseline_and_manifests() {
    let fixture = fixture();
    let (_wrappers, path) = with_wrappers(&fixture, false);
    let output = run_stage(&fixture, &path);
    assert!(
        output.status.success(),
        "{output:?}; log={}",
        fs::read_to_string(&fixture.log).unwrap_or_default()
    );

    let adopter = fixture.root.join("adopter");
    assert!(adopter.join("Cargo.toml").is_file());
    assert!(adopter.join("Cargo.lock").is_file());
    assert!(adopter.join("src/lib.rs").is_file());
    assert_eq!(fs::read(adopter.join(".gitignore")).unwrap(), b"target/\n");
    assert_eq!(fs::read(adopter.join("AGENTS.md")).unwrap(), b"");

    let git = env::split_paths(&env::var_os("PATH").unwrap())
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    let git_output = |args: &[&str]| {
        Command::new(&git)
            .args(["-C", adopter.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap()
    };
    let status = git_output(&["status", "--porcelain"]);
    assert!(status.status.success(), "{status:?}");
    assert!(status.stdout.is_empty(), "{status:?}");
    let commits = git_output(&["rev-list", "--count", "HEAD"]);
    assert!(commits.status.success(), "{commits:?}");
    assert_eq!(String::from_utf8_lossy(&commits.stdout).trim(), "1");
    let subject = git_output(&["log", "-1", "--format=%s"]);
    assert_eq!(
        String::from_utf8_lossy(&subject.stdout).trim(),
        "initial adopter"
    );
    assert!(git_output(&["remote", "-v"]).stdout.is_empty());
    for (key, value) in [
        ("user.name", "AI Cockpit N-1 Acceptance"),
        ("user.email", "ai-cockpit-n-minus-one@example.invalid"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
    ] {
        let configured = git_output(&["config", "--local", key]);
        assert!(configured.status.success(), "{configured:?}");
        assert_eq!(String::from_utf8_lossy(&configured.stdout).trim(), value);
    }

    let log = fs::read_to_string(&fixture.log).unwrap();
    let lines = log.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 13, "{log}");
    assert!(lines[0].starts_with("cargo new --lib --vcs none "), "{log}");
    assert!(
        lines[1].starts_with("cargo generate-lockfile --offline --manifest-path "),
        "{log}"
    );
    for (line, manifest) in lines[9..].iter().zip([
        "home-before.manifest",
        "xdg-before.manifest",
        "tmp-before.manifest",
        "cargo-before.manifest",
    ]) {
        assert!(line.ends_with(manifest), "{line}");
    }
    for manifest in [
        "home-before.manifest",
        "xdg-before.manifest",
        "tmp-before.manifest",
        "cargo-before.manifest",
    ] {
        assert_eq!(
            fs::read_to_string(fixture.root.join(manifest)).unwrap(),
            "{\"baseline\":true}\n"
        );
    }
}

#[test]
fn n_minus_one_fixture_stage_propagates_ordinary_cargo_failure() {
    let fixture = fixture();
    let wrappers = tempfile::tempdir().unwrap();
    let log_path = shell_quote(fixture.log.to_str().unwrap());
    executable(
        &wrappers.path().join("cargo"),
        &format!("printf 'cargo %s\\n' \"$*\" >> {log_path}\nexit 29"),
    );
    let path = wrappers.path().as_os_str();
    let output = run_stage(&fixture, path);
    assert_eq!(output.status.code(), Some(29), "{output:?}");
    assert_eq!(
        fs::read_to_string(&fixture.log).unwrap(),
        format!(
            "cargo new --lib --vcs none {}\n",
            fixture.root.join("adopter").display()
        )
    );
    assert!(!fixture.root.join("adopter").exists());
    assert!(!fixture.root.join("home-before.manifest").exists());
}

#[test]
fn n_minus_one_fixture_stage_propagates_ordinary_git_failure_before_snapshots() {
    let fixture = fixture();
    let (_wrappers, path) = with_wrappers(&fixture, true);
    let output = run_stage(&fixture, &path);
    assert_eq!(output.status.code(), Some(37), "{output:?}");
    assert!(fixture.root.join("adopter/Cargo.lock").is_file());
    assert_eq!(
        fs::read_to_string(&fixture.log).unwrap().lines().count(),
        3,
        "{}",
        fs::read_to_string(&fixture.log).unwrap()
    );
    assert!(!fixture.root.join("home-before.manifest").exists());
}

#[test]
fn predecessor_entry_binds_runtimes_and_hands_off_only_a_validated_archive() {
    const ITEM: &str = "n-minus-one-lifecycle";
    const BASE: &str = "0123456789abcdef0123456789abcdef01234567";
    let fixture = fixture();
    let (_wrappers, path) = with_wrappers(&fixture, false);
    for name in ["from", "to"] {
        fs::create_dir(fixture.root.join(name)).unwrap();
    }
    let output = fixture.temporary.path().join("output");
    fs::create_dir_all(output.join("work-items")).unwrap();
    fs::write(fixture.root.join("steps.jsonl"), b"").unwrap();
    let from = fixture.root.join("from/ai-cockpit");
    let to = fixture.root.join("to/ai-cockpit");
    fs::copy(&fixture.scanner, &to).unwrap();
    let repository = format!("sha256:{}", "1".repeat(64));
    executable(
        &from,
        &format!(
            r#"
root=$(cd "$(dirname "$0")/.." && pwd)
repo="$root/adopter"
id={ITEM}
printf '%s\n' "$1 ${{2:-}}" >> "$root/commands"
[ "$HOME" = "$root/home" ]
[ "$XDG_CONFIG_HOME" = "$root/xdg" ]
[ -z "${{UNRELATED_STAGE_SECRET:-}}" ]
case "$1" in
  attach)
    mkdir -p "$repo/.ai/work-items/active" "$repo/.ai/work-items/archive"
    printf '%s\n' '# historical schema default' > "$repo/.ai/cockpit.toml" ;;
  profile) [ "$*" = "profile confirm --repo $repo --program cargo --args test,--locked,--package,adopter" ] ;;
  agent)
    if [ "$2" = doctor ]; then
      printf '%s\n' '{{"state":"VERIFIED","problems":[],"repositoryId":"{repository}"}}'
    fi ;;
  start)
    [ -d "$repo/.ai/evidence" ]
    printf '%s\n' '{{"baseRevision":"{BASE}"}}' > "$repo/.ai/work-items/active/$id.contract.json" ;;
  preflight|checkpoint) : ;;
  verify) printf '%s\n' '{{}}' ;;
  work-item)
    case "$2" in
      finalize-plan) printf '%s\n' '{{"state":"planned","workItemId":"{ITEM}"}}' ;;
      status) printf '%s\n' '{{"workItemId":"{ITEM}","repositoryId":"{repository}","verification":"verified","evidenceFreshness":{{"state":"fresh"}},"blockers":[],"safeActions":["finish"],"humanDecisionRequired":false,"actionExplanation":{{"admissionState":"allowed","recommendedAction":"finish","humanDecisionRequired":false}}}}' ;;
      *) exit 99 ;;
    esac ;;
  finish) : ;;
  archive) mv "$repo/.ai/work-items/active/$id.contract.json" "$repo/.ai/work-items/archive/$id.contract.json" ;;
  *) exit 98 ;;
esac"#
        ),
    );
    let digest = |file: &Path| {
        format!(
            "sha256:{}",
            cockpit_release::manifest::sha256_file(file).unwrap()
        )
    };
    let run = |from_digest: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["run-n-minus-one-predecessor", "--run-root"])
            .arg(&fixture.root)
            .arg("--output")
            .arg(&output)
            .arg("--rustup-home")
            .arg(rustup_home())
            .arg("--rustup-toolchain")
            .arg(rustup_toolchain())
            .arg("--path")
            .arg(&path)
            .args([
                "--from-tag",
                "v0.1.9",
                "--from-version",
                "0.1.9",
                "--from-digest",
                from_digest,
            ])
            .arg("--to-digest")
            .arg(digest(&to))
            .env("UNRELATED_STAGE_SECRET", "must-not-reach-runtime")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap()
    };
    let rejected = run(&digest(&to));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(!fixture.root.join("adopter").exists());
    assert!(!fixture.root.join("commands").exists());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("pinned N-1 Runtime bytes"));

    let accepted = run(&digest(&from));
    assert!(accepted.status.success(), "{accepted:?}");
    let read_json = |file: &Path| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(file).unwrap()).unwrap()
    };
    let handoff = read_json(&fixture.root.join("predecessor-stage.json"));
    let adopter = fixture.root.join("adopter");
    assert_eq!(handoff["repositoryId"], repository);
    assert_eq!(handoff["schema"], "1");
    assert_eq!(handoff["baseRevision"], BASE);
    assert_eq!(handoff["branch"], "release-adopter-n-minus-one");
    assert_eq!(handoff["failureReason"], "");
    assert_eq!(
        handoff["archivedContractDigest"],
        digest(&adopter.join(format!(".ai/work-items/archive/{ITEM}.contract.json")))
    );
    assert!(
        output
            .join(format!("work-items/{ITEM}.finalize-context.json"))
            .is_file()
    );
    assert!(!fixture.root.join("old-control").exists());
    let commands = fs::read_to_string(fixture.root.join("commands")).unwrap();
    let commands = commands
        .lines()
        .map(|line| line.split(' ').next().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        commands,
        [
            "attach",
            "profile",
            "agent",
            "agent",
            "start",
            "work-item",
            "preflight",
            "checkpoint",
            "verify",
            "work-item",
            "finish",
            "archive"
        ]
    );
}
