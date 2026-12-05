use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    env, fs, io,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const SOURCE: &str = "crates/cockpit-verification/src/bin/cockpit-runtime-shadow-policy.rs";
const TRUSTED_SOURCE: &[u8] = include_bytes!("cockpit-runtime-shadow-policy.rs");
const RUNTIME: &str = "target/release/ai-cockpit";
const RUNTIME_DIGEST: &str = "target/release/ai-cockpit.sha256";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const BOUNDARY: &str = "execution_smoke";
const PROGRAM: &str = "git";
const ARGUMENT: &str = "version";
const NON_CLAIMS: [&str; 3] = [
    "runtime_global_route",
    "affected_graph",
    "physical_execution_receipt",
];

fn fail(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn check_policy(root: &Path) -> io::Result<()> {
    let root = root.canonicalize()?;
    let source = root.join(SOURCE);
    if !fs::symlink_metadata(&source).is_ok_and(|metadata| metadata.is_file())
        || source.canonicalize()? != source
        || fs::read(&source)? != TRUSTED_SOURCE
    {
        return Err(fail(
            "Runtime shadow source does not match the pinned policy checker",
        ));
    }
    Ok(())
}

fn read_route_digest(root: &Path) -> io::Result<String> {
    let path = root.join(RUNTIME_DIGEST);
    if !fs::symlink_metadata(&path)?.is_file() || path.canonicalize()? != path {
        return Err(fail("route build checksum must be a regular file"));
    }
    let line = fs::read_to_string(path)?;
    let digest = line
        .strip_suffix('\n')
        .filter(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        })
        .ok_or_else(|| fail("route build checksum must be one SHA-256 line"))?;
    Ok(format!("sha256:{digest}"))
}

fn executable(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) && can_execute(path)
}

#[cfg(unix)]
fn can_execute(path: &Path) -> bool {
    rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

#[cfg(not(unix))]
fn can_execute(_path: &Path) -> bool {
    false
}

fn verification_receipt(report: Value, binary_digest: &str) -> io::Result<Value> {
    if report["passed"] != true
        || report["runtimeVersion"] != VERSION
        || report["runtimeDigest"] != binary_digest
        || !matches!(report["results"].as_array().map(Vec::as_slice),
            Some([result]) if result["passed"] == true)
    {
        return Err(fail(
            "Runtime verify output is missing a passing result or identity",
        ));
    }
    Ok(json!({
        "schemaVersion": 1,
        "boundary": BOUNDARY,
        "source": "verified_route_build",
        "version": VERSION,
        "binaryDigest": binary_digest,
        "verify": report,
        "executionSmokeCommand": {"program": PROGRAM, "args": [ARGUMENT]},
        "canonicalProfileRequired": true,
        "canonicalProfileExecution": "delegated_to_quality_gate",
        "nonClaims": NON_CLAIMS,
    }))
}

fn execute(root: &Path, output: &Path) -> io::Result<()> {
    if env::var_os("AI_COCKPIT_RUNTIME_TAG").is_some_and(|tag| !tag.is_empty()) {
        return Err(fail("explicit historical Runtime tags are unsupported"));
    }
    let root = root.canonicalize()?;
    check_policy(&root)?;
    let binary = root.join(RUNTIME);
    let digest = read_route_digest(&root)?;
    if !executable(&binary) || binary.canonicalize()? != binary {
        return Err(fail("route build Runtime must be a regular executable"));
    }
    if Digest::sha256_bytes(&fs::read(&binary)?).as_str() != digest {
        return Err(fail("route build Runtime digest mismatch"));
    }
    let version = Command::new(&binary).arg("--version").output()?;
    let text = String::from_utf8_lossy(&version.stdout);
    if !version.status.success() || text.split_whitespace().nth(1) != Some(VERSION) {
        return Err(fail(format!(
            "route build Runtime version mismatch: {}",
            text.trim()
        )));
    }
    let verify = Command::new(&binary)
        .args(["verify", "--repo"])
        .arg(&root)
        .args(["--command", PROGRAM, "--args", ARGUMENT, "--workers", "1"])
        .stderr(Stdio::inherit())
        .output()?;
    if !verify.status.success() {
        return Err(fail("route build Runtime verification command failed"));
    }
    let value = serde_json::from_slice(&verify.stdout)
        .map_err(|_| fail("Runtime verify output is missing a passing result or identity"))?;
    let receipt = verification_receipt(value, &digest)?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut file, &receipt)?;
    writeln!(file)?;
    file.persist(output).map_err(|error| error.error)?;
    Ok(())
}

fn main() {
    let mut arguments = env::args_os().skip(1);
    let result = match (
        arguments.next(),
        arguments.next(),
        arguments.next(),
        arguments.next(),
    ) {
        (Some(root), None, None, None) if root != "--execute" => check_policy(Path::new(&root))
            .map(|()| println!("Runtime shadow harness policy passed")),
        (Some(mode), Some(root), Some(output), None) if mode == "--execute" => {
            execute(Path::new(&root), Path::new(&output))
        }
        _ => {
            eprintln!(
                "usage: cockpit-runtime-shadow-policy REPOSITORY | --execute REPOSITORY OUTPUT"
            );
            std::process::exit(2);
        }
    };
    if let Err(error) = result {
        eprintln!("runtime verify shadow: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_requires_the_verified_runtime_version_digest_and_passing_command() {
        let digest = Digest::sha256_bytes(b"synthetic route build");
        let good = json!({
            "passed": true,
            "runtimeVersion": VERSION,
            "runtimeDigest": digest.as_str(),
            "results": [{"passed": true}],
        });
        let receipt = verification_receipt(good.clone(), digest.as_str()).unwrap();
        assert_eq!(receipt["source"], "verified_route_build");
        assert_eq!(receipt["binaryDigest"], digest.as_str());
        for (field, incorrect) in [
            ("runtimeVersion", json!("0.0.0-synthetic")),
            ("runtimeDigest", json!("different")),
            ("passed", json!(false)),
            ("results", json!([])),
        ] {
            let mut report = good.clone();
            report[field] = incorrect;
            assert!(verification_receipt(report, digest.as_str()).is_err());
        }
    }
}
