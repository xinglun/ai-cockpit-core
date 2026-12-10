use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, process::Command};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn fixture(valid_digest: bool, include_route: bool) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("download")).unwrap();
    fs::create_dir(root.path().join("checkout")).unwrap();
    let mut zip =
        ZipWriter::new_stream(fs::File::create(root.path().join("download/route.zip")).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.add_directory("release/", options).unwrap();
    for (name, bytes) in [
        ("release/ai-cockpit", b"candidate runtime bytes".as_slice()),
        ("quality-selection.json", b"{}"),
        ("quality-route.json", b"{}"),
        (
            "release/cockpit-runtime-shadow-policy",
            b"shadow policy bytes",
        ),
        (
            "release/cockpit-process-observer-test-runner",
            b"observer bytes",
        ),
    ] {
        if name == "quality-route.json" && !include_route {
            continue;
        }
        zip.start_file(name, options).unwrap();
        zip.write_all(bytes).unwrap();
        if name.ends_with("shadow-policy")
            || name.ends_with("test-runner")
            || name == "release/ai-cockpit"
        {
            zip.start_file(format!("{name}.sha256"), options).unwrap();
            let bytes = if valid_digest { bytes } else { b"other bytes" };
            writeln!(zip, "{}", hex::encode(Sha256::digest(bytes))).unwrap();
        }
    }
    zip.finish().unwrap();
    root
}

fn run(root: &Path) -> std::process::Output {
    let output = root.join("github-output");
    fs::write(&output, b"").unwrap();
    Command::new(env!("CARGO_BIN_EXE_cockpit-gate-plan-artifact"))
        .arg(root.join("download"))
        .arg(root.join("checkout"))
        .arg(output)
        .output()
        .unwrap()
}

#[test]
fn extracts_the_exact_route_build() {
    let fixture = fixture(true, true);
    let result = run(fixture.path());
    assert!(result.status.success(), "{result:?}");
    let target = fixture.path().join("checkout/target");
    assert_eq!(
        fs::read(target.join("release/ai-cockpit")).unwrap(),
        b"candidate runtime bytes"
    );
    assert_eq!(fs::read(target.join("quality-route.json")).unwrap(), b"{}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = |name| {
            fs::metadata(target.join(name))
                .unwrap()
                .permissions()
                .mode()
        };
        assert_ne!(permissions("release/ai-cockpit") & 0o111, 0);
        assert_eq!(
            permissions("release/cockpit-runtime-shadow-policy.sha256") & 0o111,
            0
        );
    }
    let observer_digest = hex::encode(Sha256::digest(b"observer bytes"));
    assert_eq!(
        fs::read_to_string(fixture.path().join("github-output")).unwrap(),
        format!("observer_runner_sha256={observer_digest}\n")
    );
    assert_eq!(fs::read_dir(target.join("release")).unwrap().count(), 6);
}

#[test]
fn rejects_incomplete_or_mismatched_evidence_before_writing_outputs() {
    for (valid_digest, include_route, diagnostic) in [
        (false, true, "SHA-256 does not match the route build"),
        (true, false, "archive file identities do not match"),
    ] {
        let fixture = fixture(valid_digest, include_route);
        let result = run(fixture.path());
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains(diagnostic));
        assert!(!fixture.path().join("checkout/target").exists());
    }
}

#[test]
fn rejects_an_existing_output_without_replacing_its_bytes() {
    let fixture = fixture(true, true);
    let output = fixture.path().join("checkout/target/quality-route.json");
    fs::create_dir(output.parent().unwrap()).unwrap();
    fs::write(&output, "existing").unwrap();
    let result = run(fixture.path());
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("gate-plan destination"));
    assert_eq!(fs::read(&output).unwrap(), b"existing");
}

#[cfg(unix)]
#[test]
fn identifies_only_the_local_compiled_binder_and_keeps_old_extraction_without_it() {
    for with_binder in [true, false] {
        let fixture = fixture(true, true);
        let root = fixture.path();
        let tools = root.join("tools");
        fs::create_dir(&tools).unwrap();
        let executable = tools.join("cockpit-gate-plan-artifact");
        fs::copy(
            env!("CARGO_BIN_EXE_cockpit-gate-plan-artifact"),
            &executable,
        )
        .unwrap();
        let digest = if with_binder {
            let binder = tools.join("cockpit-ci-revision-binding");
            fs::copy(env!("CARGO_BIN_EXE_cockpit-ci-revision-binding"), &binder).unwrap();
            Some(hex::encode(Sha256::digest(fs::read(binder).unwrap())))
        } else {
            None
        };
        let output = root.join("github-output");
        fs::write(&output, b"").unwrap();
        let result = Command::new(executable)
            .arg(root.join("download"))
            .arg(root.join("checkout"))
            .arg(&output)
            .arg("--identify-tested-impact-binder")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let outputs = fs::read_to_string(output).unwrap();
        assert!(outputs.contains("observer_runner_sha256="));
        assert_eq!(
            outputs
                .lines()
                .find_map(|line| line.strip_prefix("tested_impact_binder_sha256=")),
            digest.as_deref()
        );
    }
}
