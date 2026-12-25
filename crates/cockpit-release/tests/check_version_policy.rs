use serde_json::Value;
use std::{fs, path::Path};

const VERSION_GATE: &[&str] = &[
    "cargo",
    "run",
    "--locked",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--",
    "__repository-precheck-version-consistency",
    "--repo",
    ".",
];
const POLICY_GATE: &[&str] = &[
    "cargo",
    "test",
    "--locked",
    "-p",
    "cockpit-cli",
    "-p",
    "cockpit-release",
    "--test",
    "check_version_policy",
    "--test",
    "version_consistency",
    "--test",
    "generated_region_versions",
    "--",
    "--test-threads=1",
];

fn project_root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn manifest_gate<'a>(manifest: &'a Value, id: &str) -> &'a Value {
    manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == id)
        .unwrap_or_else(|| panic!("missing gate {id}"))
}

#[test]
fn local_version_gate_and_policy_use_rust_consumers() {
    let root = project_root();
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    let source_gate = manifest_gate(&manifest, "release_version_consistency");
    let policy_gate = manifest_gate(&manifest, "release_version_consistency_policy");
    let adopter_gate = manifest_gate(&manifest, "release_adopter");
    assert_eq!(source_gate["command"], serde_json::json!(VERSION_GATE));
    assert_eq!(policy_gate["command"], serde_json::json!(POLICY_GATE));
    assert_eq!(
        source_gate["dependsOn"],
        serde_json::json!(["ci_repository_prechecks"])
    );
    assert_eq!(
        policy_gate["dependsOn"],
        serde_json::json!(["ci_repository_prechecks"])
    );
    assert!(
        adopter_gate["dependsOn"]
            .as_array()
            .is_some_and(|dependencies| dependencies
                .iter()
                .any(|dependency| dependency == "release_version_consistency")),
        "release adopter must remain blocked until source version consistency passes"
    );

    let module =
        fs::read_to_string(root.join("crates/cockpit-release/src/version_consistency.rs")).unwrap();
    for literal in [
        "docs/release/distribution.ja.md",
        "docs/release/distribution.zh-CN.md",
        "docs/release/maintainer-publication.md",
        "docs/release/maintainer-publication.ja.md",
        "docs/release/maintainer-publication.zh-CN.md",
        "docs/architecture/release-distribution.ja.md",
        "docs/architecture/release-distribution.zh-CN.md",
        "validate_generated_region_versions",
    ] {
        assert!(
            module.contains(literal),
            "version consistency module is missing {literal}"
        );
    }

    let workflow = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let (_, version_and_following_jobs) = workflow
        .split_once("\n  post_release_version_consistency:\n")
        .expect("post-publication version consistency job");
    let (version_job, _) = version_and_following_jobs
        .split_once("\n  adopter_acceptance:\n")
        .expect("following adopter acceptance job");
    for literal in [
        "needs: [publish, release_input_preflight]",
        "--bin cockpit-ci-release-close",
        "cockpit-ci-release-close\" verify-version",
        "post-release-version-consistency/",
    ] {
        assert!(
            version_job.contains(literal),
            "post-publication version job is missing {literal}"
        );
    }
    for (file, literals) in [
        (
            "docs/release/maintainer-publication.md",
            &["git tag -a", "gh release create"][..],
        ),
        (
            "docs/release/maintainer-publication.ja.md",
            &["git tag -a", "gh release create"][..],
        ),
        (
            "docs/release/maintainer-publication.zh-CN.md",
            &["git tag -a", "gh release create"][..],
        ),
    ] {
        let text = fs::read_to_string(root.join(file)).unwrap();
        for literal in literals {
            assert!(text.contains(literal), "{file} is missing {literal}");
        }
    }
}

#[test]
fn candidate_policy_accepts_only_its_typed_fact_reads() {
    use cockpit_release::version_consistency::{
        CandidateVersionFile::{WorkspaceLock, WorkspaceManifest},
        CandidateVersionTag, assess_candidate_version,
    };
    use serde_json::json;

    assert!(CandidateVersionTag::parse("not-a-tag").is_err());
    let mut observed = Vec::new();
    let missing = assess_candidate_version(CandidateVersionTag::parse("v1.2.3").unwrap(), |file| {
        observed.push(file);
        Ok(None)
    })
    .unwrap();
    assert_eq!(observed, [WorkspaceManifest]);
    assert_eq!(
        serde_json::to_value(missing).unwrap(),
        json!({"version":null,"problems":["candidate has no workspace Cargo.toml to carry the software version"]})
    );
    observed.clear();
    let result = assess_candidate_version(CandidateVersionTag::parse("v1.2.3").unwrap(), |file| {
        observed.push(file);
        Ok(Some(match file {
            WorkspaceManifest => b"[workspace.package]\nversion = '1.2.3'\n".to_vec(),
            WorkspaceLock => b"[[package]]\nname = 'cockpit-stale'\nversion = '1.2.2'\n".to_vec(),
        }))
    })
    .unwrap();
    assert_eq!(observed, [WorkspaceManifest, WorkspaceLock]);
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        json!({"version":"1.2.3","problems":["Cargo.lock workspace packages not at 1.2.3: cockpit-stale"]})
    );
}

#[test]
fn candidate_version_policy_distinguishes_manifest_and_lock_identity() {
    use cockpit_release::version_consistency::{
        CandidateVersionFile::{WorkspaceLock, WorkspaceManifest},
        CandidateVersionTag, assess_candidate_version,
    };
    use serde_json::json;
    let mut reads = Vec::new();
    let report = assess_candidate_version(CandidateVersionTag::parse("v1.2.3").unwrap(), |file| {
        reads.push(file);
        Ok(Some(match file {
            WorkspaceManifest => b"[workspace.package]\nversion = ''\n".to_vec(),
            WorkspaceLock => panic!("empty manifest must not read lock"),
        }))
    })
    .unwrap();
    assert_eq!(reads, [WorkspaceManifest]);
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        json!({"version":null,"problems":["candidate Cargo.toml declares no [workspace.package] version"]})
    );
    let report = assess_candidate_version(CandidateVersionTag::parse("v1.2.3").unwrap(), |file| {
        Ok(Some(match file {
            WorkspaceManifest => b"[workspace.package]\nversion = '1.2.2'\n".to_vec(),
            WorkspaceLock => br#"[[package]]
name = "cockpit-git"
version = "1.2.2"
[[package]]
name = "cockpit-git"
version = "1.2.1"
[[package]]
name = "cockpit-core"
version = "1.2.3"
[[package]]
name = "cockpit"
version = "1.2.2"
[[package]]
name = "other-cockpit-git"
version = "1.2.2"
[[package]]
name = "cockpit-alpha"
version = "1.2.2"
"#
            .to_vec(),
        }))
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        json!({"version":"1.2.2","problems":["candidate software version is 1.2.2 but the target tag v1.2.3 requires 1.2.3; update the candidate version (and re-verify the affected checks) before tagging","Cargo.lock workspace packages not at 1.2.3: cockpit-alpha, cockpit-git"]})
    );
}

#[test]
fn candidate_version_policy_rejects_first_malformed_later_package() {
    use cockpit_release::version_consistency::{
        CandidateVersionFile::{WorkspaceLock, WorkspaceManifest},
        CandidateVersionTag, assess_candidate_version,
    };
    for (malformed, expected_field) in [
        ("version = '1.2.3'", "name"),
        ("name = 'cockpit-git'", "version"),
        ("name = ''\nversion = '1.2.3'", "name"),
        ("name = 'cockpit-git'\nversion = 123", "version"),
        ("name = 123\nversion = ''", "name"),
    ] {
        let lock = format!(
            "[[package]]\nname = 'cockpit-core'\nversion = '1.2.3'\n[[package]]\n{malformed}\n[[package]]\nname = ''\n"
        );
        let error =
            assess_candidate_version(CandidateVersionTag::parse("v1.2.3").unwrap(), |file| {
                Ok(Some(match file {
                    WorkspaceManifest => b"[workspace.package]\nversion = '1.2.3'\n".to_vec(),
                    WorkspaceLock => lock.as_bytes().to_vec(),
                }))
            })
            .unwrap_err();
        assert!(
            error.to_string().contains(&format!(
                "Cargo.lock: package #2 requires a nonempty string {expected_field}"
            )),
            "{error}"
        );
    }
}

#[test]
fn candidate_version_policy_reports_sorted_unique_stale_names_for_all_input_orders() {
    use cockpit_release::version_consistency::{
        CandidateVersionFile::{WorkspaceLock, WorkspaceManifest},
        CandidateVersionTag, assess_candidate_version,
    };
    use serde_json::json;

    fn permutations(
        rows: &mut [(&str, &str)],
        start: usize,
        visit: &mut impl FnMut(&[(&str, &str)]),
    ) {
        if start == rows.len() {
            visit(rows);
            return;
        }
        for index in start..rows.len() {
            rows.swap(start, index);
            permutations(rows, start + 1, visit);
            rows.swap(start, index);
        }
    }

    let mut rows = [
        ("cockpit-zeta", "1.2.2"),
        ("cockpit-git", "1.2.2"),
        ("cockpit-git", "1.2.1"),
        ("cockpit-git", "1.2.3"),
        ("cockpit-alpha", "1.2.2"),
        ("other-cockpit-git", "1.2.2"),
    ];
    let expected = json!({"version":"1.2.3","problems":["Cargo.lock workspace packages not at 1.2.3: cockpit-alpha, cockpit-git, cockpit-zeta"]});
    let mut visited = 0;
    permutations(&mut rows, 0, &mut |order| {
        let mut lock = String::new();
        for (name, version) in order {
            lock.push_str(&format!(
                "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
            ));
        }
        let report =
            assess_candidate_version(CandidateVersionTag::parse("v1.2.3").unwrap(), |file| {
                Ok(Some(match file {
                    WorkspaceManifest => b"[workspace.package]\nversion = \"1.2.3\"\n".to_vec(),
                    WorkspaceLock => lock.as_bytes().to_vec(),
                }))
            })
            .unwrap();
        assert_eq!(serde_json::to_value(report).unwrap(), expected, "{order:?}");
        visited += 1;
    });
    assert_eq!(visited, 720);
}
