use cockpit_release::version_consistency::validate_generated_region_versions;
use std::{fs, path::Path};

const DOCUMENTS: [&str; 3] = ["commands.md", "commands.zh-CN.md", "commands.ja.md"];
const REGIONS: &str = "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN one -->\n- Runtime: `ai-cockpit --version`\n<!-- AI_COCKPIT_INTERFACE_FACTS:END one -->\n<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN two -->\n- Runtime: `ai-cockpit --version`\n<!-- AI_COCKPIT_INTERFACE_FACTS:END two -->\n";

fn project_root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn check(root: &Path, expected_error: Option<&str>) {
    match expected_error {
        None => {
            let version = validate_generated_region_versions(root).unwrap();
            assert!(!version.is_empty());
        }
        Some(diagnostic) => {
            let error = validate_generated_region_versions(root)
                .unwrap_err()
                .to_string();
            assert!(error.contains(diagnostic), "{error}");
        }
    }
}

#[test]
fn all_three_references_must_use_the_version_command() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.1.4\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let reference = root.join("docs/reference");
    fs::create_dir_all(&reference).unwrap();
    for file in DOCUMENTS {
        fs::write(reference.join(file), REGIONS).unwrap();
    }
    check(root, None);
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.1.5\"\nedition = \"2024\"\n",
    )
    .unwrap();
    assert_eq!(validate_generated_region_versions(root).unwrap(), "1.1.5");
    for (file, content, expected) in [
        (
            "commands.ja.md",
            REGIONS.replacen(
                "two -->\n- Runtime: `ai-cockpit --version",
                "two -->\n- Runtime: `1.1.3",
                1,
            ),
            "has a generated region whose Runtime version reference is not - Runtime: `ai-cockpit --version`: - Runtime: `1.1.3`",
        ),
        (
            "commands.md",
            REGIONS.replace("- Runtime: `ai-cockpit --version`\n", ""),
            "has 2 generated regions but 0 Runtime version references",
        ),
        (
            "commands.zh-CN.md",
            "no regions\n".into(),
            "has no generated interface regions",
        ),
    ] {
        let path = reference.join(file);
        fs::write(&path, content).unwrap();
        check(root, Some(&format!("docs/reference/{file} {expected}")));
        fs::write(path, REGIONS).unwrap();
    }

    for file in DOCUMENTS {
        let path = reference.join(file);
        fs::remove_file(&path).unwrap();
        check(
            root,
            Some(&format!(
                "missing generated reference: docs/reference/{file}"
            )),
        );
        fs::write(path, REGIONS).unwrap();
    }
    check(root, None);
}

#[test]
fn checked_in_references_are_version_neutral() {
    check(project_root(), None);
}
