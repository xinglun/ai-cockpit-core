use super::*;

pub(super) fn validate_bound_root(
    source: &Path,
    files: &BTreeMap<String, String>,
    proof: &ProofRegistration,
) -> Result<()> {
    let bytes = exact_source_file(source, proof.path)?;
    let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
    ensure!(
        files.get(proof.path) == Some(&digest),
        "formal root differs from bound source"
    );
    let contents = std::str::from_utf8(&bytes)?;
    for input in direct_inputs(proof.path, contents)? {
        let bytes = exact_source_file(source, &input)?;
        let digest = format!("sha256:{:x}", Sha256::digest(bytes));
        ensure!(
            files.get(&input) == Some(&digest),
            "formal dependency is not commit-bound: {input}"
        );
    }
    let negative_name = |qualified: &'static str| qualified.rsplit("::").next().unwrap();
    compare(
        contents,
        std::iter::once((
            STANDARD_PROOF_PHASES[1].unwrap(),
            negative_name(proof.negative),
        ))
        .chain(
            ADDITIONAL_NEGATIVES
                .iter()
                .filter(move |(_, _, check)| check.path == proof.path)
                .map(|(cfg, _, check)| (*cfg, negative_name(check.negative))),
        ),
    )
}

fn direct_inputs(path: &str, source: &str) -> Result<BTreeSet<String>> {
    use std::path::Component;
    let root = Path::new(path)
        .parent()
        .context("formal root has no directory")?;
    let mut inputs = BTreeSet::new();
    for line in source.lines().map(str::trim) {
        if !line.starts_with("#[path") {
            continue;
        }
        let relative = line
            .strip_prefix("#[path")
            .and_then(|part| part.trim_start().strip_prefix('='))
            .and_then(|part| part.trim_start().strip_prefix('"'))
            .and_then(|part| part.strip_suffix("\"]"))
            .filter(|part| !part.is_empty() && !part.contains(['"', '\\']))
            .context("unsupported formal module path")?;
        let mut input = PathBuf::new();
        for part in root.join(relative).components() {
            match part {
                Component::Normal(part) => input.push(part),
                Component::CurDir => {}
                Component::ParentDir => ensure!(input.pop(), "formal module escapes source"),
                _ => bail!("formal module escapes source"),
            }
        }
        let input = input
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()
            .context("formal module path is not UTF-8")?
            .join("/");
        inputs.insert(input);
    }
    Ok(inputs)
}

fn compare<'a>(
    source: &'a str,
    registered: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
    let mut expected = BTreeSet::new();
    let mut phases = BTreeSet::new();
    for (cfg, name) in registered {
        ensure!(
            phases.insert(cfg),
            "duplicate scheduled negative phase {cfg}"
        );
        expected.insert((cfg, name));
    }
    let mut found = BTreeSet::new();
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if !line.contains("cockpit_verus") {
            continue;
        }
        let cfg = line
            .strip_prefix("#[cfg(")
            .and_then(|item| item.strip_suffix(")]"))
            .map(str::trim)
            .filter(|item| item.starts_with("cockpit_verus_") && identifier(item))
            .context("unsupported formal cfg; expected one canonical negative phase")?;
        let declaration = lines
            .next()
            .context("formal cfg has no function")?
            .trim_start();
        let declaration = declaration.strip_prefix("proof ").unwrap_or(declaration);
        let name = declaration
            .strip_prefix("fn ")
            .and_then(|function| function.split_once('('))
            .map(|(name, _)| name.trim_end())
            .filter(|name| identifier(name))
            .context("formal cfg must immediately guard a named function")?;
        ensure!(
            found.insert((cfg, name)),
            "duplicate negative case {cfg}:{name}"
        );
    }
    ensure!(
        found == expected,
        "unscheduled negative cases: {:?}; stale schedules: {:?}",
        found.difference(&expected).collect::<Vec<_>>(),
        expected.difference(&found).collect::<Vec<_>>()
    );
    Ok(())
}

fn identifier(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_exact_scheduled_assertion(source: &str, qualified: &str, marker: &str) -> bool {
        let name = qualified.rsplit("::").next().unwrap();
        let declaration = format!("fn {name}(");
        let mut lines = source.lines();
        let Some(header) = lines.find(|line| {
            let line = line.trim_start();
            line.strip_prefix("proof ")
                .unwrap_or(line)
                .starts_with(&declaration)
        }) else {
            return false;
        };
        let indent = header.len() - header.trim_start().len();
        let mut matches = 0;
        for line in lines {
            let trimmed = line.trim_start();
            if line.len() - trimmed.len() == indent && trimmed.trim_end() == "}" {
                return matches == 1;
            }
            matches += line.matches(marker).count();
        }
        false
    }

    #[test]
    fn checked_in_roots_match_the_exact_scheduled_cases() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        for (_, proof, _) in PROOF_IMPACT {
            let bytes = exact_source_file(&source, proof.path).unwrap();
            let files = BTreeMap::from([(
                proof.path.to_owned(),
                format!("sha256:{:x}", Sha256::digest(bytes)),
            )]);
            let mut files = files;
            for input in direct_inputs(
                proof.path,
                std::str::from_utf8(&exact_source_file(&source, proof.path).unwrap()).unwrap(),
            )
            .unwrap()
            {
                assert!(BOUND_FILES.contains(&input.as_str()), "{input}");
                let bytes = exact_source_file(&source, &input).unwrap();
                files.insert(input, format!("sha256:{:x}", Sha256::digest(bytes)));
            }
            validate_bound_root(&source, &files, proof)
                .unwrap_or_else(|error| panic!("{}: {error:#}", proof.path));
            let bytes = exact_source_file(&source, proof.path).unwrap();
            let text = std::str::from_utf8(&bytes).unwrap();
            for phase in proof_schedule::required_phases(proof).filter(|phase| phase.is_negative()) {
                assert!(
                    has_exact_scheduled_assertion(text, phase.proof.negative, phase.proof.assertion),
                    "{}: missing or duplicated registered assertion in {}",
                    proof.path,
                    phase.proof.negative
                );
            }
        }
    }

    #[test]
    fn unbound_import_and_escaping_module_path_cannot_pass() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let (_, proof, _) = PROOF_IMPACT
            .iter()
            .find(|(_, p, _)| {
                let bytes = exact_source_file(&source, p.path).unwrap();
                !direct_inputs(p.path, std::str::from_utf8(&bytes).unwrap())
                    .unwrap()
                    .is_empty()
            })
            .unwrap();
        let bytes = exact_source_file(&source, proof.path).unwrap();
        let files = BTreeMap::from([(
            proof.path.to_owned(),
            format!("sha256:{:x}", Sha256::digest(bytes)),
        )]);
        assert!(
            validate_bound_root(&source, &files, proof)
                .unwrap_err()
                .to_string()
                .contains("formal dependency is not commit-bound")
        );
        assert!(direct_inputs("proof.rs", r#"#[path = "../outside.rs"]"#).is_err());
    }

    #[test]
    fn removal_or_drift_of_negative_schedule_cannot_pass() {
        let source = "#[cfg(cockpit_verus_negative)]\nfn standard() {}\n\
                      #[cfg(cockpit_verus_negative_extra)]\nproof fn extra() {}";
        let standard = ("cockpit_verus_negative", "standard");
        let extra = ("cockpit_verus_negative_extra", "extra");
        assert!(compare(source, [standard, extra].into_iter()).is_ok());
        let missing = compare(source, [standard].into_iter())
            .unwrap_err()
            .to_string();
        assert!(missing.contains("unscheduled negative cases") && missing.contains("extra"));
        assert!(compare(source, [standard, (extra.0, "stale")].into_iter()).is_err());
        assert!(compare(source, [standard, extra, extra].into_iter()).is_err());
        let source_with_marker =
            "proof fn standard() {\n    assert(bound || withdrawn);\n}\n\
             proof fn extra() {\n    assert(bound);\n}";
        assert!(has_exact_scheduled_assertion(
            source_with_marker,
            "sample::standard",
            "assert(bound || withdrawn)"
        ));
        assert!(!has_exact_scheduled_assertion(
            source_with_marker,
            "sample::standard",
            "assert(bound)"
        ));
        assert!(!has_exact_scheduled_assertion(
            &source_with_marker.replace(
                "assert(bound || withdrawn);",
                "assert(bound || withdrawn);\n    assert(bound || withdrawn);"
            ),
            "sample::standard",
            "assert(bound || withdrawn)"
        ));
        assert!(
            compare(
                &source.replace(extra.0, "all(cockpit_verus_negative_extra, other)"),
                [standard, extra].into_iter()
            )
            .is_err()
        );
    }
}
