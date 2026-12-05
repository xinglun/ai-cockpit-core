use cockpit_release::version_consistency::validate_generated_region_versions;
use std::{fs, path::Path};

const DOCUMENTS: [&str; 3] = ["commands.md", "commands.zh-CN.md", "commands.ja.md"];
const REGIONS: &str = "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN one -->\n- Runtime: `1.1.4`\n<!-- AI_COCKPIT_INTERFACE_FACTS:END one -->\n<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN two -->\n- Runtime: `1.1.4`\n<!-- AI_COCKPIT_INTERFACE_FACTS:END two -->\n";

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
fn all_three_references_must_stamp_every_region_with_the_workspace_version() {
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
    for (file, content, expected) in [
        (
            "commands.ja.md",
            REGIONS.replacen(
                "two -->\n- Runtime: `1.1.4",
                "two -->\n- Runtime: `1.1.3",
                1,
            ),
            "has a generated region whose Runtime version is not 1.1.4: - Runtime: `1.1.3`",
        ),
        (
            "commands.md",
            REGIONS.replace("- Runtime: `1.1.4`\n", ""),
            "has 2 generated regions but 0 Runtime version lines",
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
}

#[test]
fn checked_in_references_match_the_workspace_version() {
    check(project_root(), None);
}
