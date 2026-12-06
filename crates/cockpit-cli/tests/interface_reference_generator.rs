use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cockpit_protocol::{CAPABILITY_SHOW_SURFACE_VALUES, WORK_ITEM_OUTCOME_SURFACE};
use tempfile::tempdir;

const BEGIN: &str = "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-outcome -->";
const REFERENCES: [(&str, &str); 3] = [
    ("docs/reference/commands.md", "en"),
    ("docs/reference/commands.zh-CN.md", "zh-CN"),
    ("docs/reference/commands.ja.md", "ja"),
];

fn cli_render(repo: &Path, language: &str, surface: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args([
            "capability",
            "show",
            "--surface",
            surface,
            "--format",
            "markdown",
            "--language",
            language,
            "--repo",
        ])
        .arg(repo)
        .output()
        .expect("run canonical CLI renderer");
    assert!(
        output.status.success(),
        "CLI renderer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("CLI renderer emits UTF-8")
        .trim_end_matches('\n')
        .to_owned()
}

fn cli_reference(repo: &Path, language: &str) -> String {
    CAPABILITY_SHOW_SURFACE_VALUES
        .iter()
        .map(|surface| cli_render(repo, language, surface))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn reference_path(root: &Path, relative: &str) -> PathBuf {
    root.join(relative)
}

fn write_reference(root: &Path, relative: &str, region: &str) -> Vec<u8> {
    let path = reference_path(root, relative);
    fs::create_dir_all(path.parent().expect("reference parent"))
        .expect("create reference directory");
    let document = format!("before:{relative}\n{region}\nafter:{relative}\n");
    fs::write(&path, &document).expect("write reference fixture");
    document.into_bytes()
}

fn generator(repo: &Path, args: &[&str]) -> Output {
    generator_with_binary(repo, args, None)
}

fn generator_with_binary(repo: &Path, args: &[&str], binary: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-interface-references"));
    command.arg("--repo").arg(repo).args(args);
    if let Some(binary) = binary {
        command.env("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN", binary);
    } else {
        command.env_remove("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN");
    }
    command.output().expect("run Rust reference generator")
}

#[test]
fn check_is_read_only_and_write_replaces_only_the_generated_regions() {
    let root = tempdir().expect("temporary repository");
    let mut expected = Vec::new();
    let mut originals = Vec::new();
    for (relative, language) in REFERENCES {
        let projection = cli_reference(root.path(), language);
        originals.push(write_reference(root.path(), relative, &projection));
        expected.push(projection);
    }

    let passing = generator(root.path(), &["--check"]);
    assert!(passing.status.success());
    for ((relative, _), original) in REFERENCES.iter().zip(&originals) {
        assert_eq!(
            fs::read(reference_path(root.path(), relative)).unwrap(),
            *original
        );
    }

    let drifted = reference_path(root.path(), REFERENCES[0].0);
    let original = fs::read_to_string(&drifted).expect("read reference fixture");
    let altered = original.replacen(&format!("{BEGIN}\n"), &format!("{BEGIN}\nstale\n"), 1);
    fs::write(&drifted, &altered).expect("introduce generated drift");
    let before_check = fs::read(&drifted).expect("capture drifted bytes");
    let failed_check = generator(root.path(), &["--check"]);
    assert_eq!(failed_check.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failed_check.stderr).contains(REFERENCES[0].0));
    assert_eq!(fs::read(&drifted).unwrap(), before_check);

    let write = generator(root.path(), &["--write"]);
    assert!(write.status.success());
    let final_check = generator(root.path(), &["--check"]);
    assert!(final_check.status.success());
    for ((relative, _), projection) in REFERENCES.iter().zip(&expected) {
        let document = fs::read_to_string(reference_path(root.path(), relative)).unwrap();
        assert!(document.starts_with(&format!("before:{relative}\n")));
        assert!(document.ends_with(&format!("\nafter:{relative}\n")));
        assert_eq!(
            document,
            format!("before:{relative}\n{projection}\nafter:{relative}\n")
        );
    }
}

#[test]
fn a_missing_registered_interface_is_detected_and_generated_without_manual_edits() {
    let root = tempdir().expect("temporary repository");
    for (relative, language) in REFERENCES {
        let outcome = cli_render(root.path(), language, WORK_ITEM_OUTCOME_SURFACE);
        write_reference(root.path(), relative, &outcome);
    }
    let check = generator(root.path(), &["--check"]);
    assert_eq!(check.status.code(), Some(1));
    for surface in CAPABILITY_SHOW_SURFACE_VALUES
        .iter()
        .filter(|&&name| name != WORK_ITEM_OUTCOME_SURFACE)
    {
        assert!(String::from_utf8_lossy(&check.stderr).contains(*surface));
    }
    assert!(generator(root.path(), &["--write"]).status.success());
    assert!(generator(root.path(), &["--check"]).status.success());
    for (relative, language) in REFERENCES {
        let expected = cli_reference(root.path(), language);
        let document = fs::read_to_string(reference_path(root.path(), relative)).unwrap();
        assert_eq!(
            document,
            format!("before:{relative}\n{expected}\nafter:{relative}\n")
        );
    }
}

#[test]
fn non_outcome_drift_in_one_language_is_reported_and_repaired() {
    let root = tempdir().expect("temporary repository");
    for (relative, language) in REFERENCES {
        let projection = cli_reference(root.path(), language);
        write_reference(root.path(), relative, &projection);
    }

    let relative = REFERENCES[2].0;
    let path = reference_path(root.path(), relative);
    let original = fs::read_to_string(&path).unwrap();
    let marker = "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-export -->";
    let drifted = original.replacen(marker, &format!("{marker}\nstale"), 1);
    assert_ne!(drifted, original);
    fs::write(&path, &drifted).unwrap();
    let check = generator(root.path(), &["--check"]);
    assert_eq!(check.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&check.stderr).contains(&format!("{relative}: audit-export")));
    assert_eq!(fs::read_to_string(&path).unwrap(), drifted);
    assert!(generator(root.path(), &["--write"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert!(generator(root.path(), &["--check"]).status.success());
}

#[test]
fn malformed_generated_region_fails_without_writing() {
    let root = tempdir().expect("temporary repository");
    let original = format!("before\n{BEGIN}\nmissing end\nafter\n");
    let path = reference_path(root.path(), REFERENCES[0].0);
    fs::create_dir_all(path.parent().unwrap()).expect("create reference directory");
    fs::write(&path, &original).expect("write malformed fixture");

    let output = generator(root.path(), &["--write"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("missing generated-region end marker")
    );
    assert_eq!(fs::read(path).unwrap(), original.as_bytes());
}

#[test]
fn check_and_write_are_mutually_exclusive() {
    let root = tempdir().expect("temporary repository");
    let output = generator(root.path(), &["--check", "--write"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
#[cfg(unix)]
fn configured_interface_binary_is_used_and_failures_are_reported() {
    let root = tempdir().expect("temporary repository");
    for (relative, language) in REFERENCES {
        let projection = cli_reference(root.path(), language);
        write_reference(root.path(), relative, &projection);
    }

    let release_dir = root.path().join("target/release");
    let debug_dir = root.path().join("target/debug");
    fs::create_dir_all(&release_dir).expect("create release binary directory");
    fs::create_dir_all(&debug_dir).expect("create debug binary directory");
    let release_binary = release_dir.join("ai-cockpit");
    let debug_binary = debug_dir.join("ai-cockpit");
    let invalid_cli = std::env::current_exe().expect("resolve test executable");
    fs::copy(&invalid_cli, &release_binary).expect("copy invalid release candidate");
    fs::copy(env!("CARGO_BIN_EXE_ai-cockpit"), &debug_binary)
        .expect("copy working debug candidate");

    let configured_cli = Path::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    let passing = generator_with_binary(root.path(), &["--check"], Some(configured_cli));
    assert!(passing.status.success());

    let release_preferred = generator(root.path(), &["--check"]);
    assert_eq!(release_preferred.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&release_preferred.stderr)
            .contains("interface description command failed")
    );

    fs::remove_file(&release_binary).expect("remove invalid release candidate");
    let debug_fallback = generator(root.path(), &["--check"]);
    assert!(debug_fallback.status.success());

    let failed = generator_with_binary(root.path(), &["--check"], Some(&invalid_cli));
    assert_eq!(failed.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("interface description command failed")
    );
}
