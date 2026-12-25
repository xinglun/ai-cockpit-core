use super::*;

pub(super) fn validate_bound_root(
    source: &Path,
    files: &BTreeMap<String, String>,
    proof: &ProofRegistration,
    registered_inputs: &[&str],
) -> Result<()> {
    let bytes = exact_source_file(source, proof.path)?;
    let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
    ensure!(
        files.get(proof.path) == Some(&digest),
        "formal root differs from bound source"
    );
    let contents = std::str::from_utf8(&bytes)?;
    for input in direct_inputs(proof.path, contents)? {
        ensure!(
            registered_inputs.contains(&input.as_str()),
            "formal dependency does not select its own proof family: {input}"
        );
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

#[path = "../../../../../../crates/cockpit-verification/src/formal_dependency_paths.rs"]
mod formal_dependency_paths;

fn direct_inputs(path: &str, source: &str) -> Result<BTreeSet<String>> {
    formal_dependency_paths::direct_inputs(path, source).map_err(anyhow::Error::msg)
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
    let found =
        super::formal_proof_inventory::negative_cases(source).map_err(anyhow::Error::msg)?;
    let expected: BTreeSet<_> = expected
        .into_iter()
        .map(|(phase, name)| (phase.to_owned(), name.to_owned()))
        .collect();
    ensure!(
        found == expected,
        "unscheduled negative cases: {:?}; stale schedules: {:?}",
        found.difference(&expected).collect::<Vec<_>>(),
        expected.difference(&found).collect::<Vec<_>>()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_module_spelling_cannot_hide_a_dependency() {
        let root = "crates/example/tests/formal/proof.rs";
        let expected = BTreeSet::from(["crates/example/src/rule.rs".to_owned()]);
        for text in [
            r#"#[path = "../../src/rule.rs"] mod rule;"#,
            r#"# [ path = "../../src/rule.rs" ] mod rule;"#,
            "#[path = \"../../src/rule.rs\"\n]\nmod rule;",
        ] {
            assert_eq!(direct_inputs(root, text).unwrap(), expected, "{text}");
        }
        for text in [
            "mod unbound;",
            r#"#[cfg_attr(any(), path="../../src/rule.rs")] mod unbound;"#,
            r#"include!("../../src/rule.rs");"#,
            r#"#[path = "../../../../../outside.rs"] mod escape;"#,
        ] {
            assert!(direct_inputs(root, text).is_err(), "{text}");
        }
    }

    #[test]
    fn every_direct_proof_dependency_selects_its_own_family() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let mut missing = Vec::new();
        for (key, proof, inputs) in PROOF_IMPACT {
            let bytes = exact_source_file(&source, proof.path).unwrap();
            for direct in direct_inputs(proof.path, std::str::from_utf8(&bytes).unwrap()).unwrap() {
                if !inputs.contains(&direct.as_str()) {
                    missing.push(format!("{key}: {direct}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "unselected proof dependencies:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn checked_in_roots_match_the_exact_scheduled_cases() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        for (_, proof, inputs) in PROOF_IMPACT {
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
            validate_bound_root(&source, &files, proof, inputs)
                .unwrap_or_else(|error| panic!("{}: {error:#}", proof.path));
        }
    }

    #[test]
    fn checked_in_negative_cases_contain_exact_registered_assertion_literals() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let mut failures = Vec::new();
        let mut cases = 0;
        for (root, registration) in proof_schedule::all_registered_proofs() {
            let bytes = exact_source_file(&source, registration.path).unwrap();
            let contents = std::str::from_utf8(&bytes).unwrap();
            for phase in proof_schedule::required_phases(registration) {
                let Some(cfg) = phase.cfg else {
                    continue;
                };
                cases += 1;
                let matched = proof_result::has_registered_assertion(contents, cfg, phase.proof);
                if !matched {
                    failures.push(format!("{root}/{}: {}", phase.name, phase.proof.assertion));
                }
            }
        }
        assert_ne!(cases, 0);
        assert!(
            failures.is_empty(),
            "stale negative assertion literals:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn unbound_import_and_escaping_module_path_cannot_pass() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let (_, proof, inputs) = PROOF_IMPACT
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
            validate_bound_root(&source, &files, proof, inputs)
                .unwrap_err()
                .to_string()
                .contains("formal dependency is not commit-bound")
        );
        assert!(
            validate_bound_root(&source, &files, proof, &[])
                .unwrap_err()
                .to_string()
                .contains("does not select its own proof family")
        );
        assert!(direct_inputs("proof.rs", r#"#[path = "../outside.rs"]"#).is_err());
    }

    #[test]
    fn legacy_or_alternate_spelling_of_cfg_cannot_hide_a_negative_case() {
        let source = "verus! {\n#[cfg(cockpit_verus_negative)]\nfn standard() {}\n# [ cfg(cockpit_closeout_projection_negative) ]\nproof fn omitted() {}\n}";
        let standard = ("cockpit_verus_negative", "standard");
        let omitted = ("cockpit_closeout_projection_negative", "omitted");
        assert!(compare(source, [standard].into_iter()).is_err());
        assert!(compare(source, [standard, omitted].into_iter()).is_ok());
    }

    #[test]
    fn removal_or_drift_of_negative_schedule_cannot_pass() {
        let source = "verus! {#[cfg(cockpit_verus_negative)]\nfn standard() {}\n\
                      #[cfg(cockpit_verus_negative_extra)]\nproof fn extra() {}}";
        let standard = ("cockpit_verus_negative", "standard");
        let extra = ("cockpit_verus_negative_extra", "extra");
        assert!(compare(source, [standard, extra].into_iter()).is_ok());
        let missing = compare(source, [standard].into_iter())
            .unwrap_err()
            .to_string();
        assert!(missing.contains("unscheduled negative cases") && missing.contains("extra"));
        assert!(compare(source, [standard, (extra.0, "stale")].into_iter()).is_err());
        assert!(compare(source, [standard, extra, extra].into_iter()).is_err());
        assert!(
            compare(
                &source.replace(extra.0, "all(cockpit_verus_negative_extra, other)"),
                [standard, extra].into_iter()
            )
            .is_err()
        );
    }
}
