#![cfg(unix)]

#[path = "support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

#[path = "support/native_fixture.rs"]
mod native_fixture;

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
    rustup_home: PathBuf,
    rustup_toolchain: String,
}

fn executable(path: &Path, bindings: &[(&str, &str)], body: &str) {
    use std::fmt::Write as _;

    let directory = tempfile::tempdir().unwrap();
    let mut source = String::new();
    for (name, value) in bindings {
        writeln!(source, "const {name}: &str = {value:?};").unwrap();
    }
    source.push_str(body);
    let compiled = native_fixture::compile(directory.path(), "stage-fixture", &source);
    isolated_executable_copy::copy(compiled, path, std::time::Duration::from_secs(120)).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn recording_tool(
    path: &Path,
    fixture: &Fixture,
    label: &str,
    real: &str,
    failure: &str,
    guard: bool,
) {
    executable(
        path,
        &[
            ("LOG", fixture.log.to_str().unwrap()),
            ("ROOT", fixture.root.to_str().unwrap()),
            ("RUSTUP", fixture.rustup_home.to_str().unwrap()),
            ("TOOLCHAIN", &fixture.rustup_toolchain),
            ("LABEL", label),
            ("REAL", real),
            ("FAILURE", failure),
            ("GUARD", if guard { "1" } else { "0" }),
        ],
        r#"
        use std::{
            env, fs::OpenOptions, io::Write, os::unix::{ffi::OsStrExt, process::CommandExt},
            path::Path, process::{self, Command},
        };

        fn main() {
            if GUARD == "1" {
                for (variable, subdirectory) in [
                    ("HOME", "home"), ("XDG_CONFIG_HOME", "xdg"), ("TMPDIR", "tmp"), ("CARGO_HOME", "cargo"),
                ] {
                    if env::var_os(variable).as_deref() != Some(Path::new(ROOT).join(subdirectory).as_os_str()) {
                        process::exit(1);
                    }
                }
                if env::var("RUSTUP_HOME").as_deref() != Ok(RUSTUP)
                    || env::var("RUSTUP_TOOLCHAIN").as_deref() != Ok(TOOLCHAIN)
                    || env::var_os("UNRELATED_STAGE_SECRET").is_some_and(|value| !value.is_empty())
                {
                    process::exit(1);
                }
            }
            let args: Vec<_> = env::args_os().skip(1).collect();
            let joined = args.iter().map(|arg| arg.as_bytes()).collect::<Vec<_>>().join(&b' ');
            let mut log = OpenOptions::new().create(true).append(true).open(LOG).unwrap();
            write!(log, "{LABEL} ").unwrap();
            log.write_all(&joined).unwrap();
            log.write_all(b"\n").unwrap();

            if !FAILURE.is_empty() {
                process::exit(FAILURE.parse().expect("fixture exit code"));
            }
            let mut command = Command::new(REAL);
            command.args(args);
            if LABEL == "cargo" {
                command.env("CARGO_NET_OFFLINE", "true");
            } else {
                command.env("GIT_ALLOW_PROTOCOL", "");
            }
            let error = command.exec();
            eprintln!("execute fixture {LABEL}: {error}");
            process::exit(if error.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 });
        }
        "#,
    );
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
    let rustup_home = root.parent().unwrap().join("fixture-rustup");
    fs::create_dir(&rustup_home).unwrap();
    let rustup_toolchain = include_str!("../../../rust-toolchain.toml")
        .parse::<toml::Table>()
        .expect("repository toolchain TOML")["toolchain"]["channel"]
        .as_str()
        .expect("repository toolchain channel")
        .to_owned();
    let scanner = temporary.path().join("isolation-scanner");
    let log = temporary.path().join("stage-calls.log");
    executable(
        &scanner,
        &[
            ("LOG", log.to_str().unwrap()),
            ("ADOPTER", root.join("adopter").to_str().unwrap()),
        ],
        r#"
        use std::{env, fs::{self, OpenOptions}, io::Write, os::unix::ffi::OsStrExt, path::Path, process};

        fn main() {
            let args: Vec<_> = env::args_os().skip(1).collect();
            let joined = args.iter().map(|arg| arg.as_bytes()).collect::<Vec<_>>().join(&b' ');
            let mut log = OpenOptions::new().create(true).append(true).open(LOG).unwrap();
            log.write_all(b"manifest ").unwrap();
            log.write_all(&joined).unwrap();
            log.write_all(b"\n").unwrap();
            let [command, root_flag, _, output_flag, output] = args.as_slice() else {
                process::exit(1);
            };
            let adopter = Path::new(ADOPTER);
            if command != "isolation-manifest" || root_flag != "--root" || output_flag != "--output"
                || !adopter.join("Cargo.lock").is_file() || !adopter.join(".git/HEAD").is_file()
            {
                process::exit(1);
            }
            fs::write(output, b"{\"baseline\":true}\n").unwrap();
        }
        "#,
    );
    Fixture {
        temporary,
        root,
        scanner,
        log,
        rustup_home,
        rustup_toolchain,
    }
}

fn run_stage(fixture: &Fixture, path: &std::ffi::OsStr) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .arg("prepare-n-minus-one-fixture")
        .arg("--run-root")
        .arg(&fixture.root)
        .arg("--rustup-home")
        .arg(&fixture.rustup_home)
        .arg("--rustup-toolchain")
        .arg(&fixture.rustup_toolchain)
        .arg("--path")
        .arg(path)
        .arg("--isolation-bin")
        .arg(&fixture.scanner)
        .env("STAGE_CALL_LOG", &fixture.log)
        .env("CARGO_NET_OFFLINE", "true")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("UNRELATED_STAGE_SECRET", "must-not-reach-cargo-or-git")
        .output()
        .unwrap()
}

fn with_wrappers(fixture: &Fixture, git_fails: bool) -> (tempfile::TempDir, std::ffi::OsString) {
    let wrappers = tempfile::tempdir().unwrap();
    recording_tool(
        &wrappers.path().join("cargo"),
        fixture,
        "cargo",
        env!("CARGO"),
        "",
        true,
    );
    let real_git = env::split_paths(&env::var_os("PATH").unwrap())
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("git in PATH");
    recording_tool(
        &wrappers.path().join("git"),
        fixture,
        "git",
        real_git.to_str().unwrap(),
        if git_fails { "37" } else { "" },
        true,
    );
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
    recording_tool(
        &wrappers.path().join("cargo"),
        &fixture,
        "cargo",
        "",
        "29",
        false,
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
    isolated_executable_copy::copy(&fixture.scanner, &to, std::time::Duration::from_secs(120))
        .unwrap();
    let repository = format!("sha256:{}", "1".repeat(64));
    executable(
        &from,
        &[("ITEM", ITEM), ("BASE", BASE), ("REPOSITORY", &repository)],
        r##"
        use std::{
            env, fs::{self, OpenOptions}, io::Write, os::unix::ffi::OsStrExt, process,
        };

        fn main() {
            let executable = env::current_exe().unwrap();
            let root = executable.parent().unwrap().parent().unwrap();
            let repo = root.join("adopter");
            let args: Vec<_> = env::args_os().skip(1).collect();
            let command = args.first().expect("predecessor fixture command");
            let second = args.get(1).map(|arg| arg.as_bytes()).unwrap_or_default();
            let mut log = OpenOptions::new().create(true).append(true).open(root.join("commands")).unwrap();
            log.write_all(command.as_bytes()).unwrap();
            log.write_all(b" ").unwrap();
            log.write_all(second).unwrap();
            log.write_all(b"\n").unwrap();
            if env::var_os("HOME").as_deref() != Some(root.join("home").as_os_str())
                || env::var_os("XDG_CONFIG_HOME").as_deref() != Some(root.join("xdg").as_os_str())
                || env::var_os("UNRELATED_STAGE_SECRET").is_some_and(|value| !value.is_empty())
            {
                process::exit(1);
            }
            let active = repo.join(format!(".ai/work-items/active/{ITEM}.contract.json"));
            match command.as_bytes() {
                b"attach" => {
                    fs::create_dir_all(repo.join(".ai/work-items/active")).unwrap();
                    fs::create_dir_all(repo.join(".ai/work-items/archive")).unwrap();
                    fs::write(repo.join(".ai/cockpit.toml"), b"# historical schema default\n").unwrap();
                }
                b"profile" => {
                    let joined = args.iter().map(|arg| arg.as_bytes()).collect::<Vec<_>>().join(&b' ');
                    let expected = format!(
                        "profile confirm --repo {} --program cargo --args test,--locked,--package,adopter",
                        repo.display()
                    );
                    if joined != expected.as_bytes() {
                        process::exit(1);
                    }
                }
                b"agent" if second == b"doctor" => {
                    println!(r#"{{"state":"VERIFIED","problems":[],"repositoryId":"{REPOSITORY}"}}"#);
                }
                b"agent" | b"preflight" | b"checkpoint" | b"finish" => {}
                b"start" => {
                    if !repo.join(".ai/evidence").is_dir() {
                        process::exit(1);
                    }
                    fs::write(active, format!("{{\"baseRevision\":\"{BASE}\"}}\n")).unwrap();
                }
                b"verify" => println!("{{}}"),
                b"work-item" => match second {
                    b"finalize-plan" => println!(r#"{{"state":"planned","workItemId":"{ITEM}"}}"#),
                    b"status" => println!(r#"{{"workItemId":"{ITEM}","repositoryId":"{REPOSITORY}","verification":"verified","evidenceFreshness":{{"state":"fresh"}},"blockers":[],"safeActions":["finish"],"humanDecisionRequired":false,"actionExplanation":{{"admissionState":"allowed","recommendedAction":"finish","humanDecisionRequired":false}}}}"#),
                    _ => process::exit(99),
                },
                b"archive" => {
                    fs::rename(active, repo.join(format!(".ai/work-items/archive/{ITEM}.contract.json"))).unwrap();
                }
                _ => process::exit(98),
            }
        }
        "##,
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
            .arg(&fixture.rustup_home)
            .arg("--rustup-toolchain")
            .arg(&fixture.rustup_toolchain)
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
            .env("CARGO_NET_OFFLINE", "true")
            .env("GIT_ALLOW_PROTOCOL", "")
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
