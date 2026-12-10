pub struct VerificationExitFixture {
    passed: bool,
    #[cfg(windows)]
    executable: std::path::PathBuf,
    #[cfg(windows)]
    _directory: tempfile::TempDir,
}

impl VerificationExitFixture {
    pub fn new(passed: bool) -> Self {
        #[cfg(not(windows))]
        {
            Self { passed }
        }
        #[cfg(windows)]
        {
            let directory = tempfile::tempdir().expect("verification exit fixture directory");
            let source = directory.path().join("exit_fixture.rs");
            let executable = directory.path().join("exit_fixture.exe");
            std::fs::write(&source, EXIT_FIXTURE_SOURCE).expect("write verification exit fixture");
            let output = std::process::Command::new(
                std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
            )
            .args([
                "--edition=2024",
                "--crate-name",
                "cockpit_verification_exit_fixture",
            ])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("compile native verification exit fixture");
            assert!(output.status.success(), "{output:?}");
            Self {
                passed,
                executable,
                _directory: directory,
            }
        }
    }

    pub fn command(&self) -> (String, Vec<String>) {
        #[cfg(not(windows))]
        {
            (
                if self.passed { "true" } else { "false" }.into(),
                Vec::new(),
            )
        }
        #[cfg(windows)]
        {
            (
                self.executable
                    .to_str()
                    .expect("UTF-8 exit fixture path")
                    .into(),
                vec![if self.passed { "0" } else { "1" }.into()],
            )
        }
    }
}

#[cfg(windows)]
const EXIT_FIXTURE_SOURCE: &str = r#"fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let code = match args.as_slice() {
        [code] if code == "0" => 0,
        [code] if code == "1" => 1,
        _ => 2,
    };
    std::process::exit(code);
}
"#;
