#[cfg(target_os = "macos")]
#[path = "macos_observation_plan/portable.rs"]
mod portable;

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

    use super::portable;

    fn required_cache_target(root: &Path) -> Target {
        (
            "cockpit-cli".into(),
            "test".into(),
            "local_cache_closeout".into(),
            root.join("crates/cockpit-cli/tests/local_cache_closeout.rs"),
        )
    }

    fn require_cache_target(expected: &BTreeSet<Target>, root: &Path) -> Result<()> {
        ensure!(
            expected.contains(&required_cache_target(root)),
            "Mac authority is missing exact ci_local_cache_closeout_regression test target"
        );
        Ok(())
    }

    fn matching_mach_executable(header: &[u8; 16]) -> bool {
        let native_cpu: u32 = if cfg!(target_arch = "aarch64") {
            0x0100_000c
        } else {
            0x0100_0007
        };
        header[0..4] == 0xfeed_facf_u32.to_le_bytes()
            && header[4..8] == native_cpu.to_le_bytes()
            && header[12..16] == 2_u32.to_le_bytes()
    }

    #[test]
    fn cache_closeout_requires_exact_target_and_native_executable() {
        let root = Path::new("/sealed");
        let target = required_cache_target(root);
        let expected = BTreeSet::from([target.clone()]);
        require_cache_target(&expected, root).unwrap();
        assert!(
            lane_groups(expected.into_iter()).contains_key(&(target.2.clone(), target.1.clone()))
        );
        let wrong = [
            (
                "another-package".into(),
                target.1.clone(),
                target.2.clone(),
                target.3.clone(),
            ),
            (
                target.0.clone(),
                "bin".into(),
                target.2.clone(),
                target.3.clone(),
            ),
            (
                target.0.clone(),
                target.1.clone(),
                "not-the-cache-regression".into(),
                target.3.clone(),
            ),
            (
                target.0.clone(),
                target.1.clone(),
                target.2.clone(),
                root.join("foreign.rs"),
            ),
        ];
        assert!(require_cache_target(&BTreeSet::new(), root).is_err());
        for item in wrong {
            assert!(require_cache_target(&BTreeSet::from([item]), root).is_err());
        }

        let mut header = [0; 16];
        File::open(env::current_exe().unwrap())
            .unwrap()
            .read_exact(&mut header)
            .unwrap();
        assert!(matching_mach_executable(&header));
        header[4..8].fill(0);
        assert!(!matching_mach_executable(&header));
    }

    use super::portable::{FeatureProjection, ScopedCompatibility, scoped_compatibility};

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
                    && [
                        "collaboration_scenario_matrix",
                        "contract_amendment_retained_processes",
                        "lifecycle",
                    ]
                    .contains(&group.0.as_str())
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
            ("cli", "test", "contract_amendment_processes"),
            ("cli", "test", "contract_amendment_retained_processes"),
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
        assert_eq!(groups.len(), 7);
        for (name, expected) in [
            ("interface_reference_generator", 0),
            ("repository_prechecks_regression", 0),
            ("collaboration_scenario_matrix", 1),
            ("contract_amendment_processes", 0),
            ("contract_amendment_retained_processes", 1),
            ("a_new_target", 0),
            ("lifecycle", 1),
        ] {
            assert_eq!(groups.get(&(name.into(), "test".into())), Some(&expected));
        }
    }

    fn write(out: &Path, name: &str, value: &Value) -> Result<()> {
        serde_json::to_writer_pretty(File::create_new(out.join(name))?, value)?;
        Ok(())
    }

    fn read_native_build(
        build_bytes: &[u8],
        target_dir: &str,
        packages: &BTreeMap<&str, &str>,
        root: &Path,
        expected: &BTreeSet<Target>,
    ) -> Result<BTreeMap<Target, Native>> {
        let target_dir = fs::canonicalize(target_dir)?;
        let required_cache = required_cache_target(root);
        let mut artifact = BTreeMap::new();
        let mut finished = false;
        for line in BufReader::new(build_bytes).lines() {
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
            let id = target(name, &row["target"], root)?;
            let executable = fs::canonicalize(text(&row, "executable")?)?;
            ensure!(
                executable.is_file() && executable.starts_with(&target_dir),
                "Mac artifact outside Cargo target"
            );
            if id == required_cache {
                let mut header = [0; 16];
                File::open(&executable)?.read_exact(&mut header)?;
                ensure!(
                    matching_mach_executable(&header),
                    "Mac cache closeout artifact does not match the native test executor architecture"
                );
            }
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
        Ok(artifact)
    }

    pub(super) fn run() -> Result<()> {
        let args = env::args().skip(1).collect::<Vec<_>>();
        ensure!(
            matches!(args.len(), 10 | 12),
            "usage: mac-plan ROOT METADATA BUILD_JSON DOC_COUNTS CARGO SOURCE_SHA WORKFLOW_SHA RUN ATTEMPT OUTPUT [ROLE WARNING_RUNNER]"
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
        require_cache_target(&expected, &root)?;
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

        let host_scope = json!({
            "source":source_sha,"workflow":workflow_sha,"run":run,"attempt":attempt,"host":host,
            "cargoLock":lock
        });
        let scanner_targets = expected
            .iter()
            .filter(|id| id.1 == "test" && id.2 == "scanner")
            .collect::<Vec<_>>();
        ensure!(
            scanner_targets.len() == 1 && scanner_targets[0].0 == "cockpit-isolation",
            "Mac scanner reservation is ambiguous"
        );
        let scanner = scanner_targets[0];
        let groups = lane_groups(expected.iter().cloned());
        let selectors = |lane: usize| {
            if lane == 0 {
                return vec!["--lib".to_owned()];
            }
            groups
                .iter()
                .filter(|((name, kind), owner)| {
                    **owner == lane - 1 && !(name == "scanner" && kind == "test")
                })
                .flat_map(|((name, kind), _)| [format!("--{kind}"), name.clone()])
                .collect::<Vec<_>>()
        };
        let role = match args.get(10).map(String::as_str) {
            None => None,
            Some("libraries-docs") => Some(0),
            Some("harness-a") => Some(1),
            Some("harness-b") => Some(2),
            Some(_) => anyhow::bail!("unknown Mac worker role"),
        };
        let owns = |id: &Target, lane: usize| {
            id != scanner
                && (if id.1 == "lib" {
                    0
                } else {
                    groups[&(id.2.clone(), id.1.clone())] + 1
                }) == lane
        };
        let tool_identity = [
            cargo.as_path(),
            &cargo.with_file_name("rustc"),
            rustdoc.as_path(),
        ]
        .into_iter()
        .map(sha)
        .collect::<Result<Vec<_>>>()?;
        let build_path = Path::new(&args[2]);
        let target_dir_path = text(&metadata, "target_directory")?;
        let parse = |bytes: &[u8], expected: &BTreeSet<Target>| {
            read_native_build(bytes, target_dir_path, &packages, &root, expected)
        };
        let build = |arguments: &[String]| -> Result<Vec<u8>> {
            let output = File::create_new(build_path)?;
            let status = Command::new(&args[11])
                .current_dir(&root)
                .arg("check-command")
                .arg("--")
                .arg(&cargo)
                .args([
                    "test",
                    "--locked",
                    "--offline",
                    "--workspace",
                    "--no-run",
                    "--message-format=json-render-diagnostics",
                ])
                .args(arguments)
                .stdout(output)
                .status()?;
            ensure!(status.success(), "Mac native compilation failed: {status}");
            let bytes = bytes(build_path)?;
            fs::remove_file(build_path)?;
            Ok(bytes)
        };
        let project = |artifacts: &BTreeMap<Target, Native>| -> Result<FeatureProjection> {
            artifacts
                .iter()
                .map(|(target, artifact)| portable::entry(&root, target, &artifact.features))
                .collect()
        };
        let project_key = |target: &Target| portable::target(&root, target);
        let selected = role.map(|lane| {
            expected
                .iter()
                .filter(|id| owns(id, lane))
                .cloned()
                .collect::<BTreeSet<_>>()
        });
        let (build_bytes, artifact, scopes, candidate, authority_units) = if let (
            Some(role),
            Some(selected),
        ) =
            (role, selected.as_ref())
        {
            let authority_dir = Path::new(&args[3])
                .parent()
                .context("missing authority directory")?;
            let capsule_bytes = bytes(&authority_dir.join("portable-capsule.json"))?;
            let capsule: Value = serde_json::from_slice(&capsule_bytes)?;
            let inventory: Value =
                serde_json::from_slice(&bytes(&authority_dir.join("inventory.json"))?)?;
            ensure!(
                inventory["portableCapsuleSha256"]
                    == format!("{:x}", Sha256::digest(&capsule_bytes))
                    && capsule["scope"] == host_scope
                    && inventory["binding"]["scope"] == host_scope
                    && capsule["cargoVersion"] == info
                    && capsule["toolDigests"] == serde_json::to_value(&tool_identity)?
                    && capsule["rustdocPopulation"] == serde_json::to_value(&listed)?,
                "Mac authority capsule hash, scope, toolchain or documentation differs"
            );
            let units =
                serde_json::from_value::<BTreeSet<String>>(capsule["compilerUnits"].clone())?;
            ensure!(
                !units.is_empty()
                    && units.iter().all(|unit| unit.len() == 64
                        && unit
                            .bytes()
                            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))),
                "invalid Mac authority compiler-unit fingerprint"
            );
            let scopes = capsule["targetFeatures"].clone();
            let candidate = portable::candidate(&host_scope, &scopes, &listed)?;
            ensure!(
                capsule["candidate"] == candidate && inventory["candidate"] == candidate,
                "Mac authority capsule candidate differs"
            );
            let authorities = portable::decode_features(&scopes)?;
            let all_keys = expected
                .iter()
                .map(project_key)
                .collect::<Result<BTreeSet<_>>>()?;
            ensure!(
                authorities.keys().eq(all_keys.iter()),
                "Mac authority does not cover full local metadata namespace"
            );
            let selected_keys = selected
                .iter()
                .map(project_key)
                .collect::<Result<BTreeSet<_>>>()?;
            let expected_projection = authorities
                .iter()
                .filter(|(id, _)| selected_keys.contains(*id))
                .map(|(id, features)| (id.clone(), features.clone()))
                .collect::<FeatureProjection>();
            let args = selectors(role);
            let role_record = &capsule["roles"][["libraries-docs", "harness-a", "harness-b"][role]];
            ensure!(
                role_record["selectors"] == serde_json::to_value(&args)?
                    && portable::role_targets(&expected_projection) == role_record["targets"],
                "Mac authority role selectors or targets differ"
            );
            let build_bytes = build(&args)?;
            let artifact = parse(&build_bytes, selected)?;
            let scoped_units =
                portable::compiled_units(&build_bytes, &root, Path::new(target_dir_path))?;
            ensure!(
                scoped_compatibility(&expected_projection, &project(&artifact)?)?
                    == ScopedCompatibility::Equivalent
                    && scoped_units.is_subset(&units),
                "Mac role scoped Cargo features or linked compiler units differ from authority; refusing to run a different executable"
            );
            (build_bytes, artifact, scopes, candidate, units)
        } else {
            let build_bytes = bytes(build_path)?;
            let artifact = parse(&build_bytes, &expected)?;
            let scopes = portable::scope_targets(&project(&artifact)?);
            let candidate = portable::candidate(&host_scope, &scopes, &listed)?;
            let units = portable::compiled_units(&build_bytes, &root, Path::new(target_dir_path))?;
            (build_bytes, artifact, scopes, candidate, units)
        };
        let scope = host_scope;
        let provenance = json!({
            "scope":scope,"metadata":format!("{:x}", Sha256::digest(&metadata_bytes)),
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
        let mut portable = [
            FeatureProjection::new(),
            FeatureProjection::new(),
            FeatureProjection::new(),
        ];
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
            let (portable_target, features) = portable::entry(&root, id, &artifact.features)?;
            ensure!(
                portable[lane].insert(portable_target, features).is_none(),
                "duplicate portable Mac target"
            );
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
        let mut portable_roles = BTreeMap::new();
        let mut add_role =
            |index: usize, name: &str, args: Vec<String>, entries: Vec<Value>| -> Result<()> {
                if role.is_none() || role == Some(index) {
                    portable_roles.insert(["libraries-docs", "harness-a", "harness-b"][index],
                    json!({"selectors":args,"targets":portable::role_targets(&portable[index])}));
                    stage(name, plan(command(args), entries))?;
                }
                Ok(())
            };
        add_role(
            0,
            "libraries",
            selectors(0),
            std::mem::take(&mut entries[0]),
        )?;
        for lane in 1..3 {
            add_role(
                lane,
                ["harness-a", "harness-b"][lane - 1],
                selectors(lane),
                std::mem::take(&mut entries[lane]),
            )?;
        }
        if role.is_none() || role == Some(0) {
            stage("rustdoc", plan(command(vec!["--doc".into()]), document))?;
        }
        let mut capsule_sha = None;
        if role.is_none() {
            stage(
                "scanner",
                plan(
                    Vec::new(),
                    vec![scan.context("missing reserved Mac scanner")?],
                ),
            )?;
            write(
                out,
                "portable-capsule.json",
                &json!({"scope":scope,"candidate":candidate,"targetFeatures":scopes,
                    "rustdocPopulation":listed,"cargoVersion":info,"toolDigests":tool_identity,
                    "roles":portable_roles,"compilerUnits":authority_units}),
            )?;
            capsule_sha = Some(sha(&out.join("portable-capsule.json"))?);
        }
        write(
            out,
            "inventory.json",
            &json!({"binding":provenance,"candidate":candidate,"native":logical,"rustdocPopulation":listed,"lanes":lanes,"portableCapsuleSha256":capsule_sha}),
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
