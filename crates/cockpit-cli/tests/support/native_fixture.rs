use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[allow(dead_code)]
pub fn compile(root: &Path, name: &str, body: &str) -> PathBuf {
    let source = root.join(format!("{name}.rs"));
    let binary = root.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    fs::write(&source, body).expect("write native process fixture");
    let output = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--edition=2024")
        .arg("--crate-name")
        .arg("cockpit_native_fixture")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("compile native process fixture");
    assert!(output.status.success(), "{output:?}");
    binary
}

#[allow(dead_code)]
pub fn compile_with_json(root: &Path, name: &str, body: &'static str) -> PathBuf {
    static FIXTURE: std::sync::OnceLock<(&str, Vec<u8>)> = std::sync::OnceLock::new();
    let (compiled_source, bytes) = FIXTURE.get_or_init(|| (body, build_json_fixture(root, body)));
    assert_eq!(
        *compiled_source, body,
        "a regression suite must use one JSON-backed fixture"
    );
    let binary = root.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    fs::write(&binary, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    }
    binary
}

fn build_json_fixture(root: &Path, body: &str) -> Vec<u8> {
    let fixture = tempfile::tempdir_in(root).expect("isolated native fixture package");
    let package = fixture.path();
    fs::create_dir(package.join("src")).unwrap();
    fs::write(package.join("src/main.rs"), body).unwrap();
    fs::write(
        package.join("Cargo.toml"),
        r#"[package]
name = "cockpit-native-fixture"
version = "0.0.0"
edition = "2024"

[dependencies]
serde_json = "1"
sha2 = "0.10"

[workspace]
"#,
    )
    .unwrap();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::copy(workspace.join("Cargo.lock"), package.join("Cargo.lock")).unwrap();
    let target = package.join("target");
    let output = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--offline", "--jobs", "1", "--manifest-path"])
        .arg(package.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .env_remove("CARGO_BUILD_BUILD_DIR")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .current_dir(workspace)
        .output()
        .expect("compile JSON-backed native process fixture");
    assert!(output.status.success(), "{output:?}");
    fs::read(target.join(format!(
        "debug/cockpit-native-fixture{}",
        env::consts::EXE_SUFFIX
    )))
    .unwrap()
}

#[allow(dead_code)]
pub fn write_cargo_fixture(root: &Path, body: &str) -> (PathBuf, PathBuf) {
    let manifest = root.join("Cargo.toml");
    fs::write(
        &manifest,
        "[package]\nname = \"cockpit-command-fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n",
    )
    .unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), body).unwrap();
    (manifest, root.join("target"))
}

#[allow(dead_code)]
pub mod candidate_case_trace {
    use std::{io::Write, time::Instant};

    #[derive(Clone, Copy, Debug)]
    pub enum Case {
        RulePublication,
        ExactCargoEvidence,
    }
    #[derive(Clone, Copy, Debug)]
    pub enum Role {
        Setup,
        Positive,
        Negative,
    }

    pub struct Trace {
        case: Case,
        role: Role,
        clock: Instant,
    }

    impl Trace {
        pub fn setup(case: Case) -> Self {
            Self {
                case,
                role: Role::Setup,
                clock: Instant::now(),
            }
        }
        pub fn variant(&self, accepted: bool) -> Self {
            Self {
                case: self.case,
                role: if accepted {
                    Role::Positive
                } else {
                    Role::Negative
                },
                clock: self.clock,
            }
        }
        pub fn step(&self, operation: u8) -> Guard<'_> {
            self.emit(operation, "in");
            Guard {
                trace: self,
                operation,
            }
        }
        fn emit(&self, operation: u8, edge: &str) {
            let _ = writeln!(
                std::io::stderr().lock(),
                "candidate_fixture_trace case={:?} role={:?} step={operation:02} edge={edge} at_ms={}",
                self.case,
                self.role,
                self.clock.elapsed().as_millis()
            );
        }
        pub fn result(
            &self,
            code: Option<i32>,
            policy_seen: bool,
            selected_or_child_seen: bool,
            handoff_seen: bool,
        ) {
            let actual = match code {
                Some(0) => "zero",
                Some(1) => "rejected",
                Some(2) => "diagnostic_incomplete",
                Some(_) => "other_exit",
                None => "no_exit_code",
            };
            let expected = match self.role {
                Role::Positive => "diagnostic_incomplete",
                Role::Negative => "rejected",
                Role::Setup => "unknown",
            };
            let _ = writeln!(
                std::io::stderr().lock(),
                "candidate_fixture_result case={:?} role={:?} expected={expected} actual={actual} policy_seen={policy_seen} selected_or_child_seen={selected_or_child_seen} handoff_seen={handoff_seen}",
                self.case,
                self.role
            );
        }
    }
    pub fn prepolicy(trace: &Trace, stderr: &[u8]) {
        let Ok(text) = std::str::from_utf8(stderr) else {
            return;
        };
        let mut emitted = 0;
        for line in text.lines() {
            let mut f = line.split(' ');
            if f.next() != Some("candidate_inner_prepolicy") {
                continue;
            }
            let pass = f.next().and_then(|v| v.strip_prefix("pass="));
            let seq = f
                .next()
                .and_then(|v| v.strip_prefix("seq="))
                .and_then(|v| v.parse::<u32>().ok());
            let step = f
                .next()
                .and_then(|v| v.strip_prefix("step="))
                .and_then(|v| v.parse::<u8>().ok());
            let edge = f.next().and_then(|v| v.strip_prefix("edge="));
            let result = f.next().and_then(|v| v.strip_prefix("result="));
            let ms = f
                .next()
                .and_then(|v| v.strip_prefix("elapsed_ms="))
                .and_then(|v| v.parse::<u64>().ok());
            if f.next().is_some()
                || !matches!(pass, Some("initial" | "strict"))
                || !seq.is_some_and(|v| v < 35000)
                || !step.is_some_and(|v| v <= 35)
                || !matches!(edge, Some("in" | "out" | "overflow"))
                || !matches!(
                    result,
                    Some(
                        "ok" | "unknown"
                            | "error"
                            | "other_git_error"
                            | "git_error"
                            | "nonzero"
                            | "no_exit_code"
                            | "io_error"
                            | "not_needed"
                            | "deadline_before_spawn"
                            | "command_deadline"
                            | "pipe_close_deadline"
                            | "output_limit"
                    )
                )
                || !ms.is_some_and(|v| v <= 900000)
                || emitted >= 100
            {
                continue;
            }
            let _ = writeln!(
                std::io::stderr().lock(),
                "candidate_inner_prepolicy case={:?} role={:?} pass={} seq={} step={:02} edge={} result={} elapsed_ms={}",
                trace.case,
                trace.role,
                pass.unwrap(),
                seq.unwrap(),
                step.unwrap(),
                edge.unwrap(),
                result.unwrap(),
                ms.unwrap()
            );
            emitted += 1;
        }
        let saved = match text
            .lines()
            .find_map(|line| line.strip_prefix("candidate pre-CI blocked: "))
        {
            Some(line) if line.contains("git command exceeded its bounded deadline") => {
                "git_deadline"
            }
            Some(line) if line.contains("git output pipes did not close within") => {
                "pipe_close_deadline"
            }
            Some(line)
                if line.contains("committed first-party source policy rejected or unavailable") =>
            {
                "committed_source_policy"
            }
            Some(line) if line.contains("prechecks require the source Git worktree root") => {
                "source_root"
            }
            Some(line) if line.contains("missing or unsafe canonical precheck") => "workflow_input",
            Some(line) if line.contains("candidate pre-CI requires a clean committed checkout") => {
                "checkout_not_clean"
            }
            Some(line) if line.contains("candidate HEAD changed") => "head_changed",
            Some(line) if line.contains("candidate Git identity or impact is unavailable") => {
                "git_identity_or_impact"
            }
            Some(line)
                if line.contains("candidate source checks apply only to AI Cockpit Core") =>
            {
                "core_identity"
            }
            Some(_) => "unclassified_blocked",
            None => "none",
        };
        let _ = writeln!(
            std::io::stderr().lock(),
            "candidate_inner_prepolicy_terminal case={:?} role={:?} result={saved}",
            trace.case,
            trace.role
        );
    }

    pub struct Guard<'a> {
        trace: &'a Trace,
        operation: u8,
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.trace.emit(
                self.operation,
                if std::thread::panicking() {
                    "panic"
                } else {
                    "out"
                },
            );
        }
    }
}
