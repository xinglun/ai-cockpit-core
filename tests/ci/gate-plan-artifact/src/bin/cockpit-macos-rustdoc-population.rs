#[cfg(target_os = "macos")]
#[path = "../../../../../crates/cockpit-verification/src/workflow_structure/test_git_environment.rs"]
mod test_git_environment;

#[cfg(target_os = "macos")]
mod macos {
    use anyhow::{Context, Result, ensure};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::{BTreeMap, BTreeSet},
        env,
        fs::{self, File},
        io::Read,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        thread,
        time::Instant,
    };

    const MAX_OUTPUT: u64 = 1024 * 1024;
    const MAX_METADATA: u64 = 16 * 1024 * 1024;

    fn bounded(mut reader: impl Read, maximum: u64) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        reader.by_ref().take(maximum + 1).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 <= maximum,
            "oversized Mac Rustdoc evidence"
        );
        Ok(data)
    }

    fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
        value[key]
            .as_str()
            .with_context(|| format!("missing Mac Rustdoc field {key}"))
    }

    fn valid_revision(rev: &str) -> bool {
        cockpit_release_platform_verifier::shared_lower_hex::has_width(rev, &[40])
    }

    fn workspace_docs(metadata: &Value, root: &Path) -> Result<BTreeSet<String>> {
        ensure!(
            fs::canonicalize(text(metadata, "workspace_root")?)? == root,
            "Rustdoc metadata targets another workspace"
        );
        let members = metadata["workspace_members"]
            .as_array()
            .context("missing Mac workspace members")?
            .iter()
            .map(|value| value.as_str().context("invalid Mac workspace member"))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut found = BTreeSet::new();
        let mut docs = BTreeSet::new();
        for package in metadata["packages"]
            .as_array()
            .context("missing Mac workspace packages")?
        {
            let id = text(package, "id")?;
            if !members.contains(id) {
                continue;
            }
            ensure!(found.insert(id), "duplicate Mac workspace package");
            for target in package["targets"]
                .as_array()
                .context("missing Mac workspace targets")?
            {
                if target["doctest"] != true {
                    continue;
                }
                ensure!(
                    target["kind"] == json!(["lib"])
                        && fs::canonicalize(text(target, "src_path")?)?.starts_with(root),
                    "Mac Rustdoc target is not a workspace library"
                );
                ensure!(
                    docs.insert(text(target, "name")?.to_owned()),
                    "ambiguous Mac Rustdoc target name"
                );
            }
        }
        ensure!(
            found == members && !docs.is_empty() && docs.len() <= 512,
            "incomplete Mac Rustdoc inventory"
        );
        Ok(docs)
    }

    fn listed(
        stdout: &str,
        stderr: &str,
        expected: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, u64>> {
        let names = stderr
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Doc-tests "))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        ensure!(
            names.len() == expected.len()
                && names.iter().cloned().collect::<BTreeSet<_>>() == *expected,
            "Mac Rustdoc target listing differs"
        );
        let mut counts = Vec::new();
        for line in stdout.lines().map(str::trim) {
            let Some((left, right)) = line.split_once(", ") else {
                continue;
            };
            let Some(number) = left
                .strip_suffix(" tests")
                .or_else(|| left.strip_suffix(" test"))
            else {
                continue;
            };
            if !number.bytes().all(|b| b.is_ascii_digit()) || number.is_empty() {
                continue;
            }
            let benchmarks = right
                .strip_suffix(" benchmarks")
                .or_else(|| right.strip_suffix(" benchmark"))
                .context("invalid Mac Rustdoc benchmark summary")?;
            ensure!(
                benchmarks == "0",
                "Mac Rustdoc benchmarks are outside this population contract"
            );
            counts.push(number.parse::<u64>()?);
        }
        ensure!(
            counts.len() == names.len(),
            "missing or duplicate Mac Rustdoc population summaries"
        );
        Ok(names.into_iter().zip(counts).collect())
    }

    fn git(root: &Path, args: &[&str]) -> Result<String> {
        let output = Command::new("git").args(args).current_dir(root).output()?;
        ensure!(
            output.status.success(),
            "cannot bind Mac Rustdoc population to Git"
        );
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    fn verify_source(root: &Path, revision: &str) -> Result<()> {
        ensure!(
            git(root, &["rev-parse", "HEAD"])? == revision
                && git(root, &["status", "--porcelain=v1"])?.is_empty(),
            "Mac Rustdoc population source is not sealed"
        );
        Ok(())
    }

    pub(super) fn run() -> Result<()> {
        let argv = env::args_os().skip(1).collect::<Vec<_>>();
        ensure!(
            argv.len() == 9,
            "usage: mac-rustdoc-population ROOT METADATA CARGO WARNING_RUNNER SOURCE_SHA WORKFLOW_SHA RUN ATTEMPT OUT"
        );
        let arg = |i: usize| argv[i].to_str().context("non-UTF8 Mac Rustdoc context");
        let root = fs::canonicalize(&argv[0])?;
        let cargo = fs::canonicalize(&argv[2])?;
        let warning = fs::canonicalize(&argv[3])?;
        let source = arg(4)?;
        let workflow = arg(5)?;
        let run = arg(6)?.parse::<u64>()?;
        let attempt = arg(7)?.parse::<u32>()?;
        let destination = PathBuf::from(&argv[8]);
        ensure!(
            valid_revision(source) && valid_revision(workflow) && run > 0 && attempt > 0,
            "invalid Mac Rustdoc context"
        );
        ensure!(
            !destination.exists(),
            "Mac Rustdoc population output already exists"
        );
        verify_source(&root, source)?;
        let host = match env::consts::ARCH {
            "x86_64" => "x86_64-apple-darwin",
            "aarch64" => "aarch64-apple-darwin",
            _ => anyhow::bail!("unsupported Mac Rustdoc host"),
        };
        let version = Command::new(&cargo)
            .args(["--version", "--verbose"])
            .output()?;
        let version_text = String::from_utf8(version.stdout)?;
        ensure!(
            version.status.success()
                && version_text
                    .lines()
                    .next()
                    .is_some_and(|line| line.starts_with("cargo 1.100.1 "))
                && version_text
                    .lines()
                    .any(|line| line == format!("host: {host}")),
            "unexpected Mac Rustdoc cargo host or version"
        );
        let metadata: Value =
            serde_json::from_slice(&bounded(File::open(&argv[1])?, MAX_METADATA)?)?;
        let expected = workspace_docs(&metadata, &root)?;
        let lock = format!(
            "{:x}",
            Sha256::digest(bounded(File::open(root.join("Cargo.lock"))?, MAX_OUTPUT)?)
        );
        let before = Instant::now();
        let mut child = Command::new(&warning)
            .args(["check-command", "--"])
            .arg(&cargo)
            .args([
                "test",
                "--locked",
                "--offline",
                "--workspace",
                "--doc",
                "--color",
                "never",
                "--",
                "--list",
            ])
            .current_dir(&root)
            .envs(super::test_git_environment::isolated_git_config())
            .env_remove("RUSTDOC")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().context("missing Mac Rustdoc stdout")?;
        let stderr = child.stderr.take().context("missing Mac Rustdoc stderr")?;
        let out = thread::spawn(move || bounded(stdout, MAX_OUTPUT));
        let err = thread::spawn(move || bounded(stderr, MAX_OUTPUT));
        let status = child.wait()?;
        let stdout = out
            .join()
            .map_err(|_| anyhow::anyhow!("Mac Rustdoc stdout relay failed"))??;
        let stderr = err
            .join()
            .map_err(|_| anyhow::anyhow!("Mac Rustdoc stderr relay failed"))??;
        let stdout = String::from_utf8(stdout)?;
        let stderr = String::from_utf8(stderr)?;
        if !status.success() {
            eprint!("{stderr}");
            anyhow::bail!("Mac Rustdoc listing did not complete successfully");
        }
        let counts = listed(&stdout, &stderr, &expected)?;
        verify_source(&root, source)?;
        let elapsed: u64 = before.elapsed().as_millis().try_into()?;
        let rows = counts
            .into_iter()
            .map(|(name, count)| json!({"target":name,"listed":count}))
            .collect::<Vec<_>>();
        serde_json::to_writer_pretty(
            File::create_new(destination)?,
            &json!({
                "commit":source,"workflow":workflow,"run":run,"attempt":attempt,"host":host,"cargoLock":lock,
                "listedPackages":rows.len(),"elapsedMillis":elapsed,"counts":rows
            }),
        )?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn true_zero_and_missing_or_duplicate_population_are_distinct() {
            let expected = BTreeSet::from(["a".into(), "b".into()]);
            let names = "   Doc-tests a\n   Doc-tests b\n";
            let stdout = "0 tests, 0 benchmarks\nexample - (line 1): test\n1 test, 0 benchmarks\n";
            assert_eq!(
                listed(stdout, names, &expected).unwrap(),
                BTreeMap::from([("a".into(), 0), ("b".into(), 1)])
            );
            assert!(listed("0 tests, 0 benchmarks", names, &expected).is_err());
            assert!(listed(stdout, "Doc-tests a\nDoc-tests a\n", &expected).is_err());
            assert!(
                listed(
                    &stdout.replace("0 benchmarks", "1 benchmark"),
                    names,
                    &expected
                )
                .is_err()
            );
        }

        #[test]
        #[ignore = "requires actual frozen Intel listing and metadata paths"]
        fn verifies_actual_saved_intel_rustdoc_list() {
            let root =
                PathBuf::from(env::var_os("MAC_ACTUAL_COMPONENT").expect("pass frozen component"));
            let meta: Value =
                serde_json::from_slice(&fs::read(root.join("actual-mac-metadata.json")).unwrap())
                    .unwrap();
            let expected = workspace_docs(&meta, &root.join("source")).unwrap();
            let counts = listed(
                &fs::read_to_string(root.join("rustdoc-list.stdout")).unwrap(),
                &fs::read_to_string(root.join("rustdoc-list.stderr")).unwrap(),
                &expected,
            )
            .unwrap();
            assert_eq!(counts.len(), 14);
            assert!(counts.values().all(|n| *n == 0));
        }
    }
}

#[cfg(target_os = "macos")]
fn main() {
    if let Err(error) = macos::run() {
        eprintln!("Mac Rustdoc population rejected: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Mac Rustdoc population requires native macOS");
    std::process::exit(2);
}
