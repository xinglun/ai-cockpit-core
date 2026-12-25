use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

pub(super) enum Action {
    Success,
    #[cfg(target_os = "macos")]
    Failure,
    #[cfg(target_os = "macos")]
    TrustedCargo(PathBuf),
    #[cfg(target_os = "macos")]
    ForgedCargo(PathBuf),
}

pub(super) fn compiler() -> &'static Path {
    static COMPILER: OnceLock<PathBuf> = OnceLock::new();
    COMPILER.get_or_init(|| {
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let output = Command::new(rustc)
            .arg("--print=sysroot")
            .output()
            .expect("locate native fixture compiler");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Path::new(
            String::from_utf8(output.stdout)
                .expect("compiler sysroot")
                .trim(),
        )
        .join("bin/rustc")
        .canonicalize()
        .expect("exact compiler executable")
    })
}

pub(super) fn build(compiler: &Path, action: Action) -> Vec<u8> {
    let (action, marker) = match action {
        Action::Success => ("success", PathBuf::new()),
        #[cfg(target_os = "macos")]
        Action::Failure => ("failure", PathBuf::new()),
        #[cfg(target_os = "macos")]
        Action::TrustedCargo(marker) => ("trusted-cargo", marker),
        #[cfg(target_os = "macos")]
        Action::ForgedCargo(marker) => ("forged-cargo", marker),
    };
    let out = tempfile::tempdir().expect("private native fixture build");
    let mut child = Command::new(compiler)
        .args([
            "--edition=2024",
            "--crate-name",
            "cockpit_native_composition",
            "-",
        ])
        .arg("--out-dir")
        .arg(out.path())
        .env("PATH", "/usr/bin:/bin")
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("RUSTFLAGS")
        .env("COCKPIT_NATIVE_COMPOSITION_FIXTURE_ACTION", action)
        .env("COCKPIT_NATIVE_COMPOSITION_FIXTURE_MARKER", marker)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("compile native composition fixture");
    child
        .stdin
        .take()
        .expect("compiler source pipe")
        .write_all(include_bytes!("../../tests/fixtures/native_composition.rs"))
        .expect("write fixed Rust fixture source");
    let output = child.wait_with_output().expect("wait for fixture compiler");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read(out.path().join("cockpit_native_composition"))
        .expect("read native composition fixture")
}

pub(super) fn install(path: &Path, action: Action) {
    std::fs::write(path, build(compiler(), action)).expect("write fixture executable");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("executable fixture permissions");
}
