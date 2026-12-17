use super::*;
#[path = "mac_cleanup_admission.rs"]
mod admission;

fn digest(path: &Path) -> Result<[u8; 32]> {
    let before = fs::symlink_metadata(path)?;
    ensure!(before.is_file(), "Mac cleanup CLI must be a regular file");
    let mut executable = File::open(path)?;
    let after = executable.metadata()?;
    ensure!(
        after.is_file() && before.len() == after.len(),
        "Mac cleanup CLI changed while opening"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            before.dev() == after.dev() && before.ino() == after.ino(),
            "Mac cleanup CLI changed while opening"
        );
    }
    let mut state = Sha256::new();
    io::copy(&mut executable, &mut state)?;
    Ok(state.finalize().into())
}

fn scope(diagnostic_candidate: Option<&str>) -> Result<Vec<String>> {
    let mut values = vec![match diagnostic_candidate {
        Some(candidate) => candidate.to_owned(),
        None => env::var("GITHUB_SHA")?,
    }];
    for name in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
        values.push(env::var(name)?);
    }
    ensure!(
        values[..2].iter().all(|s| s.len() == 40
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))),
        "invalid Mac cleanup revision"
    );
    ensure!(
        values[2..]
            .iter()
            .all(|s| s.parse::<u64>().is_ok_and(|n| n > 0)),
        "invalid Mac cleanup run scope"
    );
    let root = PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?)
        .canonicalize()?;
    let revision = Command::new("git")
        .current_dir(&root)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()?;
    ensure!(
        revision.status.success() && String::from_utf8(revision.stdout)?.trim() == values[0],
        "Mac cleanup source revision differs"
    );
    let mut bound = values;
    bound.push(
        root.to_str()
            .context("Mac cleanup workspace is not UTF-8")?
            .to_owned(),
    );
    Ok(bound)
}

pub(super) fn run(seal: bool, args: impl Iterator<Item = OsString>) -> Result<i32> {
    ensure!(args.count() == 0, "unexpected Mac cleanup CLI arguments");
    run_bound(seal, None)
}

#[cfg(target_os = "macos")]
pub(super) fn run_test_only(seal: bool, mut args: impl Iterator<Item = OsString>) -> Result<i32> {
    let head = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .context("missing exact Mac tests-only cleanup source")?;
    ensure!(
        args.next().is_none(),
        "unexpected Mac tests-only cleanup arguments"
    );
    run_bound(seal, Some(&head))
}

fn run_bound(seal: bool, diagnostic_candidate: Option<&str>) -> Result<i32> {
    let bound = scope(diagnostic_candidate)?;
    let workspace = Path::new(&bound[4]);
    let target = workspace.join("target/debug").canonicalize()?;
    ensure!(
        target == workspace.join("target/debug"),
        "Mac cleanup target directory must not be redirected"
    );
    let binary = target.join("ai-cockpit");
    let receipt = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?)
        .canonicalize()?
        .join(if diagnostic_candidate.is_some() {
            "mac-cleanup-cli-test-only.json"
        } else {
            "mac-cleanup-cli.json"
        });
    finish(seal, &receipt, &binary, &bound)?;
    Ok(0)
}

fn finish(seal: bool, receipt: &Path, binary: &Path, scope: &[String]) -> Result<()> {
    let sha = digest(binary)?;
    if seal {
        serde_json::to_writer(File::create_new(receipt)?, &(scope, sha))?;
    } else {
        let meta = fs::symlink_metadata(receipt)?;
        ensure!(
            meta.is_file() && meta.len() <= 8192,
            "invalid Mac cleanup CLI seal"
        );
        let (original_scope, original_sha): (Vec<String>, [u8; 32]) =
            serde_json::from_reader(File::open(receipt)?)?;
        ensure!(
            admission::mac_cleanup_cli_may_reuse!(
                meta.is_file(),
                original_scope == scope,
                original_sha == sha
            ),
            "Mac cleanup CLI scope or digest differs"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_cleanup_seal_rejects_missing_replaced_and_foreign_evidence() {
        let fixture = tempfile::tempdir().unwrap();
        let binary = fixture.path().join("binary");
        let receipt = fixture.path().join("seal");
        let scope = ["same-candidate".to_owned()];
        fs::write(&binary, b"built").unwrap();
        assert!(finish(false, &receipt, &binary, &scope).is_err());
        finish(true, &receipt, &binary, &scope).unwrap();
        finish(false, &receipt, &binary, &scope).unwrap();
        assert!(finish(false, &receipt, &binary, &["foreign".to_owned()]).is_err());
        fs::write(&binary, b"replacement").unwrap();
        assert!(finish(false, &receipt, &binary, &scope).is_err());
        fs::remove_file(&binary).unwrap();
        assert!(finish(false, &receipt, &binary, &scope).is_err());
        #[cfg(unix)]
        {
            let target = fixture.path().join("copy");
            fs::write(&target, b"built").unwrap();
            std::os::unix::fs::symlink(target, &binary).unwrap();
            assert!(finish(false, &receipt, &binary, &scope).is_err());
        }
    }
}
