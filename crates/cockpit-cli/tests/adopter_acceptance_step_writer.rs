#[test]
fn adopter_acceptance_step_renderer_appends_native_compact_jsonl_rows() {
    use std::{
        fs::{self, OpenOptions},
        process::{Command, Stdio},
    };

    let directory = tempfile::tempdir().unwrap();
    let steps = directory.path().join("steps.jsonl");
    let empty_path = directory.path().join("empty-bin");
    fs::create_dir(&empty_path).unwrap();

    for (name, state, reason) in [
        ("phase-prepare", "passed", ""),
        ("runtime_acceptance", "failed", "exit 12"),
    ] {
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&steps)
            .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args([
                "render-upgrade-acceptance-step",
                "--name",
                name,
                "--state",
                state,
                "--reason",
                reason,
            ])
            .stdout(Stdio::from(file))
            .env("PATH", &empty_path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    assert_eq!(
        fs::read(steps).unwrap(),
        b"{\"name\":\"phase-prepare\",\"state\":\"passed\"}\n{\"name\":\"runtime_acceptance\",\"state\":\"failed\",\"reason\":\"exit 12\"}\n"
    );
}
