#[cfg(target_os = "macos")]
mod macos {
    use anyhow::{Context, Result, ensure};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::{BTreeMap, BTreeSet},
        env,
        fs::{self, File},
        io::{self, BufRead, BufReader, Read},
        path::{Path, PathBuf},
        process::Command,
    };

    const MAX_INPUT: u64 = 16 * 1024 * 1024;
    type Target = (String, String, String, PathBuf);

    struct Native {
        executable: PathBuf,
        features: Value,
    }

    fn bytes(path: &Path) -> Result<Vec<u8>> {
        let stat = fs::symlink_metadata(path)?;
        ensure!(
            stat.is_file() && stat.len() <= MAX_INPUT,
            "invalid Mac plan input"
        );
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_INPUT + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_INPUT, "oversized Mac plan input");
        Ok(bytes)
    }

    fn text<'a>(record: &'a Value, field: &str) -> Result<&'a str> {
        record[field]
            .as_str()
            .with_context(|| format!("missing Mac plan field {field}"))
    }

    fn sha(path: &Path) -> Result<String> {
        let mut digest = Sha256::new();
        io::copy(&mut File::open(path)?, &mut digest)?;
        Ok(format!("{:x}", digest.finalize()))
    }

    fn validate_revision(value: &str) -> bool {
        value.len() == 40
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    }

    fn git(root: &Path, args: &[&str]) -> Result<String> {
        let output = Command::new("git").args(args).current_dir(root).output()?;
        ensure!(output.status.success(), "cannot bind Mac source to Git");
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    fn clean(root: &Path, revision: &str) -> Result<()> {
        ensure!(
            git(root, &["rev-parse", "HEAD"])? == revision
                && git(root, &["status", "--porcelain=v1"])?.is_empty(),
            "Mac candidate is not sealed"
        );
        Ok(())
    }

    fn identity(id: &Target) -> Value {
        json!({"package":id.0,"target":id.2,"source":id.3})
    }

    fn target(package: &str, value: &Value, root: &Path) -> Result<Target> {
        let kind = value["kind"]
            .as_array()
            .context("missing Mac target kind")?;
        ensure!(kind.len() == 1, "ambiguous Mac target kind");
        let kind = kind[0].as_str().context("invalid Mac target kind")?;
        let name = text(value, "name")?;
        ensure!(
            !name.is_empty()
                && !name.starts_with('-')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "invalid Mac target selector"
        );
        let source = fs::canonicalize(text(value, "src_path")?)?;
        ensure!(source.starts_with(root), "Mac target outside sealed source");
        Ok((package.to_owned(), kind.to_owned(), name.to_owned(), source))
    }

    fn lane_groups(ids: impl Iterator<Item = Target>) -> BTreeMap<(String, String), usize> {
        let groups = ids
            .filter(|id| id.1 != "lib")
            .map(|id| (id.2, id.1))
            .collect::<BTreeSet<_>>();
        let mut balance = 0;
        groups
            .into_iter()
            .map(|group| {
                let lane = if group.1 == "test"
                    && [
                        "contract_amendment_processes",
                        "native_local_gate_dispatch",
                        "cli_mcp_outcome_parity",
                        "interface_reference_generator",
                        "repository_prechecks_regression",
                    ]
                    .contains(&group.0.as_str())
                {
                    0
                } else if group.1 == "test"
                    && ["collaboration_scenario_matrix", "lifecycle"].contains(&group.0.as_str())
                {
                    1
                } else {
                    let lane = balance;
                    balance ^= 1;
                    lane
                };
                (group, lane)
            })
            .collect()
    }

    #[test]
    fn measured_heavy_targets_move_without_losing_groups_or_splitting_shared_selectors() {
        let targets = [
            ("cli", "test", "interface_reference_generator"),
            ("cli", "test", "repository_prechecks_regression"),
            ("other", "test", "repository_prechecks_regression"),
            ("cli", "test", "collaboration_scenario_matrix"),
            ("cli", "test", "lifecycle"),
            ("cli", "test", "a_new_target"),
            ("cli", "lib", "cockpit_cli"),
        ];
        let groups = lane_groups(targets.into_iter().map(|(package, kind, target)| {
            (
                package.into(),
                kind.into(),
                target.into(),
                PathBuf::from("fixture.rs"),
            )
        }));
        assert_eq!(groups.len(), 5);
        for (name, expected) in [
            ("interface_reference_generator", 0),
            ("repository_prechecks_regression", 0),
            ("collaboration_scenario_matrix", 1),
            ("lifecycle", 1),
        ] {
            assert_eq!(groups.get(&(name.into(), "test".into())), Some(&expected));
        }
    }

    fn write(out: &Path, name: &str, value: &Value) -> Result<()> {
        serde_json::to_writer_pretty(File::create_new(out.join(name))?, value)?;
        Ok(())
    }

    pub(super) fn run() -> Result<()> {
        let args = env::args().skip(1).collect::<Vec<_>>();
        ensure!(
            args.len() == 10,
            "usage: mac-plan ROOT METADATA BUILD_JSON DOC_COUNTS CARGO SOURCE_SHA WORKFLOW_SHA RUN ATTEMPT OUTPUT"
        );
        let root = fs::canonicalize(&args[0])?;
        let cargo = fs::canonicalize(&args[4])?;
        let rustdoc = fs::canonicalize(cargo.with_file_name("rustdoc"))?;
        let source_sha = &args[5];
        let workflow_sha = &args[6];
        let run = args[7].parse::<u64>()?;
        let attempt = args[8].parse::<u32>()?;
        ensure!(
            validate_revision(source_sha)
                && validate_revision(workflow_sha)
                && run > 0
                && attempt > 0,
            "invalid Mac plan run binding"
        );
        let out = Path::new(&args[9]);
        ensure!(
            out.is_dir() && fs::read_dir(out)?.next().is_none(),
            "Mac plan output must be empty"
        );
        clean(&root, source_sha)?;
        let host = match env::consts::ARCH {
            "x86_64" => "x86_64-apple-darwin",
            "aarch64" => "aarch64-apple-darwin",
            _ => anyhow::bail!("unsupported Mac plan architecture"),
        };
        let version = Command::new(&cargo)
            .args(["--version", "--verbose"])
            .current_dir(&root)
            .output()?;
        let info = String::from_utf8(version.stdout)?;
        ensure!(
            version.status.success()
                && info
                    .lines()
                    .next()
                    .is_some_and(|line| line.starts_with("cargo 1.100.1 "))
                && info.lines().any(|line| line == format!("host: {host}")),
            "unexpected pinned Cargo toolchain or native host"
        );
        let metadata_bytes = bytes(Path::new(&args[1]))?;
        let doc_bytes = bytes(Path::new(&args[3]))?;
        let metadata: Value = serde_json::from_slice(&metadata_bytes)?;
        let doc_counts: Value = serde_json::from_slice(&doc_bytes)?;
        ensure!(
            fs::canonicalize(text(&metadata, "workspace_root")?)? == root
                && doc_counts["commit"] == source_sha.as_str(),
            "Mac metadata/doc population source mismatch"
        );
        let members = metadata["workspace_members"]
            .as_array()
            .context("missing workspace membership")?
            .iter()
            .map(|v| v.as_str().context("invalid workspace member"))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut packages = BTreeMap::new();
        let mut expected = BTreeSet::new();
        let mut docs = BTreeMap::new();
        for package in metadata["packages"]
            .as_array()
            .context("missing workspace packages")?
        {
            let id = text(package, "id")?;
            if !members.contains(id) {
                continue;
            }
            let name = text(package, "name")?;
            let directory = fs::canonicalize(text(package, "manifest_path")?)?
                .parent()
                .context("missing package root")?
                .to_path_buf();
            ensure!(
                directory.starts_with(&root),
                "Mac package outside sealed source"
            );
            ensure!(packages.insert(id, name).is_none(), "duplicate Mac package");
            for entry in package["targets"]
                .as_array()
                .context("missing Mac package targets")?
            {
                if entry["test"] != true && entry["doctest"] != true {
                    continue;
                }
                let id = target(name, entry, &root)?;
                if entry["test"] == true {
                    ensure!(
                        matches!(id.1.as_str(), "lib" | "bin" | "test")
                            && expected.insert(id.clone()),
                        "unsupported/duplicate default Mac test target"
                    );
                }
                if entry["doctest"] == true {
                    ensure!(
                        id.1 == "lib"
                            && docs.insert(id.2.clone(), (id, directory.clone())).is_none(),
                        "unsupported/ambiguous Rustdoc target"
                    );
                }
            }
        }
        ensure!(
            packages.len() == members.len() && !expected.is_empty() && !docs.is_empty(),
            "incomplete Mac metadata inventory"
        );
        let lock = sha(&root.join("Cargo.lock"))?;
        ensure!(
            doc_counts["workflow"] == workflow_sha.as_str()
                && doc_counts["run"] == run
                && doc_counts["attempt"] == attempt
                && doc_counts["host"] == host
                && doc_counts["cargoLock"] == lock,
            "Mac Rustdoc population scope differs"
        );
        let mut listed = BTreeMap::new();
        for row in doc_counts["counts"]
            .as_array()
            .context("missing independently listed Rustdoc counts")?
        {
            let name = text(row, "target")?;
            let count = row["listed"]
                .as_u64()
                .context("invalid Rustdoc population")?;
            ensure!(
                listed.insert(name, count).is_none(),
                "duplicate Rustdoc population"
            );
        }
        ensure!(
            listed.len() == docs.len()
                && docs.keys().all(|name| listed.contains_key(name.as_str())),
            "Rustdoc counts do not cover exact workspace"
        );

        let build_bytes = bytes(Path::new(&args[2]))?;
        let target_dir = fs::canonicalize(text(&metadata, "target_directory")?)?;
        let mut artifact = BTreeMap::new();
        let mut finished = false;
        for line in BufReader::new(build_bytes.as_slice()).lines() {
            let row: Value = serde_json::from_str(&line?)?;
            ensure!(!finished, "unexpected Mac artifact after build finish");
            if row["reason"] == "build-finished" {
                ensure!(row["success"] == true, "Mac precompile did not pass");
                finished = true;
            }
            if row["reason"] != "compiler-artifact"
                || row["profile"]["test"] != true
                || row["executable"].is_null()
            {
                continue;
            }
            let Some(name) = packages.get(text(&row, "package_id")?) else {
                continue;
            };
            let id = target(name, &row["target"], &root)?;
            let executable = fs::canonicalize(text(&row, "executable")?)?;
            ensure!(
                executable.is_file() && executable.starts_with(&target_dir),
                "Mac artifact outside Cargo target"
            );
            ensure!(
                row["features"].is_array()
                    && artifact
                        .insert(
                            id,
                            Native {
                                executable,
                                features: row["features"].clone()
                            }
                        )
                        .is_none(),
                "duplicate or unbound Mac artifact"
            );
        }
        ensure!(
            finished && artifact.keys().eq(expected.iter()),
            "actual Mac artifacts differ from complete metadata targets"
        );
        let scanner = expected
            .iter()
            .filter(|id| id.1 == "test" && id.2 == "scanner")
            .collect::<Vec<_>>();
        ensure!(
            scanner.len() == 1 && scanner[0].0 == "cockpit-isolation",
            "Mac scanner reservation is ambiguous"
        );
        let scanner = scanner[0];
        let groups = lane_groups(artifact.keys().cloned());
        let scope = json!({
            "source":source_sha,"workflow":workflow_sha,"run":run,"attempt":attempt,"host":host,
            "cargoLock":sha(&root.join("Cargo.lock"))?
        });
        let scopes = artifact.iter().map(|(id, artifact)| -> Result<Value> {
            let mut features = artifact.features.as_array().context("missing scoped features")?.iter()
                .map(|v| v.as_str().context("invalid scoped feature")).collect::<Result<Vec<_>>>()?;
            features.sort_unstable();
            Ok(json!({"package":id.0,"kind":id.1,"target":id.2,"source":id.3.strip_prefix(&root)?,"features":features}))
        }).collect::<Result<Vec<_>>>()?;
        let candidate = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&json!({
                "scope":scope,"targetFeatures":scopes,"rustdocPopulation":listed
            }))?)
        );
        let provenance = json!({
            "scope":scope,
            "metadata":format!("{:x}", Sha256::digest(&metadata_bytes)),
            "build":format!("{:x}", Sha256::digest(&build_bytes)),
            "rustdocList":format!("{:x}", Sha256::digest(&doc_bytes))
        });
        let command = |suffix: Vec<String>| {
            let mut argv = vec![
                cargo.display().to_string(),
                "test".into(),
                "--locked".into(),
                "--offline".into(),
                "--workspace".into(),
            ];
            argv.extend(suffix);
            argv
        };
        let plan = |argv: Vec<String>, entries: Vec<Value>| json!({"parent":0,"candidate":candidate,"run":run,"attempt":attempt,"command":argv,"entries":entries});
        let mut entries = [Vec::new(), Vec::new(), Vec::new()];
        let mut logical = Vec::new();
        let mut scan = None;
        for (id, artifact) in &artifact {
            let fingerprint = sha(&artifact.executable)?;
            let bound = json!({"identity":identity(id),"program":artifact.executable,"sha256":fingerprint,"mode":{"kind":"native","arguments":[]}});
            logical.push(json!({"identity":identity(id),"kind":id.1,"features":artifact.features,"sha256":fingerprint,"logicalIdentity":{"package":id.0,"target":id.2,"source":id.3.strip_prefix(&root)?}}));
            if id == scanner {
                scan = Some(bound);
                continue;
            }
            let lane = if id.1 == "lib" {
                0
            } else {
                groups[&(id.2.clone(), id.1.clone())] + 1
            };
            entries[lane].push(bound);
        }
        let rustdoc_sha = sha(&rustdoc)?;
        let document=docs.iter().map(|(name,(id,directory))|
            json!({"identity":identity(id),"program":rustdoc,"sha256":rustdoc_sha,"mode":{"kind":"rustdoc","crate_name":name,"directory":directory}})
        ).collect::<Vec<_>>();
        clean(&root, source_sha)?;
        let mut lanes = BTreeMap::new();
        let mut stage = |name: &str, value: Value| -> Result<()> {
            let logical = value["entries"]
                .as_array()
                .context("missing emitted Mac lane")?
                .iter()
                .map(|entry| -> Result<Value> {
                    let mut id = entry["identity"].clone();
                    let source = Path::new(
                        id["source"]
                            .as_str()
                            .context("missing emitted Mac source")?,
                    )
                    .strip_prefix(&root)?;
                    id["source"] = json!(source);
                    Ok(id)
                })
                .collect::<Result<Vec<_>>>()?;
            let plan_sha256 = format!("{:x}", Sha256::digest(serde_json::to_vec_pretty(&value)?));
            ensure!(
                lanes
                    .insert(
                        name.to_owned(),
                        json!({"planSha256":plan_sha256,"logical":logical})
                    )
                    .is_none(),
                "duplicate emitted Mac lane"
            );
            write(out, &format!("{name}.json"), &value)
        };
        stage(
            "libraries",
            plan(
                command(vec!["--lib".into()]),
                std::mem::take(&mut entries[0]),
            ),
        )?;
        for lane in 0..2 {
            let selectors = groups
                .iter()
                .filter(|((name, kind), owner)| {
                    **owner == lane && !(name == "scanner" && kind == "test")
                })
                .flat_map(|((name, kind), _)| [format!("--{kind}"), name.clone()])
                .collect::<Vec<_>>();
            stage(
                ["harness-a", "harness-b"][lane],
                plan(command(selectors), std::mem::take(&mut entries[lane + 1])),
            )?;
        }
        stage("rustdoc", plan(command(vec!["--doc".into()]), document))?;
        stage(
            "scanner",
            plan(
                Vec::new(),
                vec![scan.context("missing reserved Mac scanner")?],
            ),
        )?;
        write(
            out,
            "inventory.json",
            &json!({"binding":provenance,"candidate":candidate,"native":logical,"rustdocPopulation":listed,"lanes":lanes}),
        )?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn main() {
    if let Err(error) = macos::run() {
        eprintln!("Mac observation plan rejected: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Mac observation planning requires native macOS");
    std::process::exit(2);
}
