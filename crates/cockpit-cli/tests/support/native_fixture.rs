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
