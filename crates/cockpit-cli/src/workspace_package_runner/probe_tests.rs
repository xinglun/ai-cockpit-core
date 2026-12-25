use super::*;

fn private_probe_fixture(temp: &tempfile::TempDir) -> PathBuf {
    let source = temp.path().join("metadata_probe.rs");
    let binary = temp
        .path()
        .join(format!("metadata_probe{}", std::env::consts::EXE_SUFFIX));
    fs::write(
        &source,
        br#"use std::io::{self, Write};
fn main() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("delay") => {
            std::thread::sleep(std::time::Duration::from_secs(2));
            return Ok(());
        }
        Some("diagnostic") => {
            io::stderr().write_all(b"synthetic diagnostics")?;
            return Ok(());
        }
        _ => {}
    }
    let mut output = io::stdout().lock();
    output.write_all(b"{}")?;
    let padding = [b' '; 4096];
    for _ in 0..2048 { output.write_all(&padding)?; }
    Ok(())
}
"#,
    )
    .unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compiled = Command::new(rustc)
        .arg(source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(compiled.status.success(), "{compiled:?}");
    binary
}

#[test]
fn workspace_metadata_rejects_output_beyond_the_read_only_probe_budget() {
    let temp = tempfile::tempdir().unwrap();
    let binary = private_probe_fixture(&temp);
    let error = match current_workspace_metadata(&binary, temp.path()) {
        Err(error) => error,
        Ok(_) => panic!("oversize JSON was accepted"),
    };
    assert!(
        error
            .to_string()
            .contains("workspace_metadata: output_limit"),
        "{error:#}"
    );
}

#[test]
fn preparatory_capture_reports_deadline_and_bound_diagnostics_without_replay() {
    use cockpit_agent::{BoundedProbeFailureKind as Failure, DirectProbeChild};
    let temp = tempfile::tempdir().unwrap();
    let binary = private_probe_fixture(&temp);
    let mut delayed = Command::new(&binary);
    delayed.arg("delay");
    let timeout = cockpit_agent::run_bounded_probe(delayed, Duration::from_millis(20), 4096, 4096)
        .unwrap_err();
    assert_eq!(timeout.kind, Failure::Deadline);
    assert_eq!(timeout.direct_child, DirectProbeChild::Reaped);

    let mut noisy = Command::new(&binary);
    noisy.arg("diagnostic");
    let noisy =
        cockpit_agent::run_bounded_probe(noisy, Duration::from_secs(10), 4096, 4).unwrap_err();
    assert_eq!(noisy.kind, Failure::OutputLimit);
    assert_eq!(noisy.direct_child, DirectProbeChild::Reaped);

    let not_spawned =
        cockpit_agent::run_bounded_probe(Command::new(&binary), Duration::ZERO, 4, 4).unwrap_err();
    assert_eq!(not_spawned.kind, Failure::Deadline);
    assert_eq!(not_spawned.direct_child, DirectProbeChild::NotSpawned);
}
