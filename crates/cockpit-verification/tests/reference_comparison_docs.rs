#[path = "reference_comparison_docs/historical_parity.rs"]
mod historical_parity;

use serde_json::{Value, json};
use std::{fs, path::Path};

const INVENTORY_COUNTS_MARKER: &str = "reference-inventory-counts:";

const LOCALES: [Locale; 3] = [
    Locale {
        suffix: ".md",
        omission: "intentionally excludes",
        no_claim: "not current approval",
        comparison_no_claim: "not current approval",
    },
    Locale {
        suffix: ".zh-CN.md",
        omission: "有意不包含",
        no_claim: "不声称",
        comparison_no_claim: "不声称兼容或完成",
    },
    Locale {
        suffix: ".ja.md",
        omission: "含めていません",
        no_claim: "主張を示すものではありません",
        comparison_no_claim: "互換性または完了の主張を示すものではありません",
    },
];

struct Locale {
    suffix: &'static str,
    omission: &'static str,
    no_claim: &'static str,
    comparison_no_claim: &'static str,
}

#[derive(Clone, Copy)]
enum Page {
    Comparison,
    Parity,
}

impl Page {
    fn file_stem(self) -> &'static str {
        match self {
            Self::Comparison => "reference-file-comparison",
            Self::Parity => "reference-parity",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum InvalidPage {
    MissingOmission,
    MissingNoClaim,
    StaleInventoryCounts,
}

fn expected_metadata() -> Value {
    json!({
        "schemaVersion": 1,
        "state": "historical_reference_data_omitted",
        "currentCoverageClaim": false,
        "note": "Source-specific comparison metadata and supporting evidence are not included in this clean source copy.",
    })
}

fn validates_metadata(payload: &str) -> bool {
    serde_json::from_str::<Value>(payload).is_ok_and(|payload| payload == expected_metadata())
}

fn validate_page(page: Page, locale: &Locale, text: &str) -> Result<(), InvalidPage> {
    let text = text.to_lowercase();
    if !text.contains(locale.omission) {
        return Err(InvalidPage::MissingOmission);
    }
    let no_claim = match page {
        Page::Comparison => locale.comparison_no_claim,
        Page::Parity => locale.no_claim,
    };
    if !text.contains(no_claim) {
        return Err(InvalidPage::MissingNoClaim);
    }
    if matches!(page, Page::Comparison) && text.contains(INVENTORY_COUNTS_MARKER) {
        return Err(InvalidPage::StaleInventoryCounts);
    }
    Ok(())
}

#[test]
fn clean_source_explicitly_omits_reference_comparison_and_parity_claims() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reference = root.join("docs/reference");
    let metadata_path = reference.join("reference-comparison-metadata.json");
    assert!(
        validates_metadata(&read(&metadata_path)),
        "{} must explicitly state omission and no coverage claim",
        metadata_path.display()
    );
    for page in [Page::Comparison, Page::Parity] {
        for locale in &LOCALES {
            let path = reference.join(format!("{}{}", page.file_stem(), locale.suffix));
            assert_eq!(
                validate_page(page, locale, &read(&path)),
                Ok(()),
                "{}",
                path.display()
            );
        }
    }
    check_cold_reader_routes_if_requested();
}

fn check_cold_reader_routes_if_requested() {
    use cockpit_verification::{onboarding, reference_examples};
    use std::io::Write;

    let Some(directory) = std::env::var_os("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY")
        .filter(|directory| !directory.is_empty())
    else {
        return;
    };
    let root =
        std::env::var_os("AI_COCKPIT_COLD_ONBOARDING_REPO").expect("cold onboarding repository");
    let root = fs::canonicalize(root).expect("canonical cold onboarding repository");
    let package = std::env::current_dir().expect("current test package directory");
    assert_eq!(
        root,
        package
            .join("../..")
            .canonicalize()
            .expect("current Cargo workspace"),
        "cold onboarding must check the current Cargo workspace"
    );
    let path = Path::new(&directory).join("onboarding.result");
    let report = match onboarding::check(&root, onboarding::Mode::ColdCompatibility) {
        Ok(()) => match reference_examples::check(
            &root,
            reference_examples::RuntimeSelection::ColdPrebuilt,
        ) {
            Ok(count) => format!(
                "0\n{}\nvalidated {count} current command examples",
                onboarding::SUCCESS
            ),
            Err(reference_examples::ReferenceExampleError::PrebuiltUnavailable) => {
                format!("3\n{}", onboarding::SUCCESS)
            }
            Err(error) => format!("2\n{}\n{}", onboarding::SUCCESS, error.cold_diagnostic()),
        },
        Err(error) => format!("1\n{}", error.cold_diagnostic()),
    };
    let mut result = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .expect("open private onboarding result");
    writeln!(result, "{report}").expect("write cold onboarding result");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

#[test]
fn metadata_rejects_claims_unrecognized_fields_and_invalid_json() {
    let metadata = expected_metadata();
    assert!(validates_metadata(&metadata.to_string()));
    for (field, value) in [
        ("state", json!("verified")),
        ("currentCoverageClaim", json!(true)),
        ("referenceInventoryCounts", json!({})),
        ("schemaVersion", json!(2)),
        ("note", json!("")),
    ] {
        let mut modified = metadata.clone();
        modified[field] = value;
        assert!(!validates_metadata(&modified.to_string()), "{field}");
    }
    for invalid in ["{}", "{", "null"] {
        assert!(!validates_metadata(invalid));
    }
}

#[test]
fn all_locales_reject_missing_notices_and_stale_comparison_counts() {
    for locale in &LOCALES {
        for page in [Page::Comparison, Page::Parity] {
            let no_claim = match page {
                Page::Comparison => locale.comparison_no_claim,
                Page::Parity => locale.no_claim,
            };
            assert_eq!(
                validate_page(page, locale, no_claim),
                Err(InvalidPage::MissingOmission),
            );
            assert_eq!(
                validate_page(page, locale, locale.omission),
                Err(InvalidPage::MissingNoClaim),
            );
            let valid = format!("{}\n{}", locale.omission.to_uppercase(), no_claim);
            assert_eq!(validate_page(page, locale, &valid), Ok(()));
        }
        let stale = format!(
            "{}\n{}\n{}: 42",
            locale.omission,
            locale.comparison_no_claim,
            INVENTORY_COUNTS_MARKER.trim_end_matches(':').to_uppercase(),
        );
        assert_eq!(
            validate_page(Page::Comparison, locale, &stale),
            Err(InvalidPage::StaleInventoryCounts),
        );
    }
}

#[cfg(unix)]
#[test]
fn cold_onboarding_cli_relays_and_dispatches_the_runtime_fallback() {
    use std::process::Command;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("source with spaces");
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let report = directory.path().join("onboarding.result");
    let cargo_source = directory.path().join("cargo.rs");
    fs::write(
        &cargo_source,
        r#"fn main() {
    use std::{env, ffi::OsString, fs, path::Path, process};
    let root = env::var_os("EXPECTED_COLD_ROOT").unwrap();
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("test")) {
        let expected = [
            "test", "--locked", "--offline", "-p", "cockpit-verification", "--test",
            "reference_comparison_docs", "--", "--skip", "historical_parity::",
        ].map(OsString::from);
        assert!(env::args_os().skip(1).eq(expected));
        assert_eq!(env::var_os("AI_COCKPIT_COLD_ONBOARDING_REPO").unwrap(), root);
        assert_eq!(env::current_dir().unwrap().as_os_str(), root);
        let directory = env::var_os("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY").unwrap();
        let directory = Path::new(&directory);
        assert_eq!(directory.canonicalize().unwrap(), directory);
        fs::write(env::var_os("PROBE_COLD_DIRECTORY").unwrap(), directory.to_str().unwrap()).unwrap();
        if let Some(report) = env::var_os("TEST_COLD_REPORT") {
            fs::write(directory.join("onboarding.result"), report.to_str().unwrap()).unwrap();
        }
        if env::var_os("FAIL_COLD_TEST").is_some() {
            eprintln!("filtered test failed");
            process::exit(17);
        }
        return;
    }
    let expected = [
        "run", "--quiet", "--locked", "--offline", "-p", "cockpit-cli", "--bin",
        "ai-cockpit", "--", "__reference-example-commands", "--cold-runtime-fallback", "--repo",
    ].map(OsString::from);
    assert!(env::args_os().skip(1).eq(expected.into_iter().chain([root.clone()])));
    assert_eq!(env::current_dir().unwrap().as_os_str(), root);
    if env::var_os("FAIL_COLD_FALLBACK").is_some() {
        eprintln!("reference examples failed");
        process::exit(17);
    }
    println!("validated 2 current command examples");
}"#,
    )
    .unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let build = Command::new(rustc)
        .arg("--edition=2024")
        .arg(&cargo_source)
        .arg("-o")
        .arg(directory.path().join("cargo"))
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    for (body, fail_fallback, code, stdout, stderr) in [
        (
            "0\nonboarding ready\nvalidated 2 current command examples\n",
            true,
            0,
            "onboarding ready\nvalidated 2 current command examples\n",
            "",
        ),
        (
            "3\nonboarding ready\n",
            false,
            0,
            "onboarding ready\nvalidated 2 current command examples\n",
            "",
        ),
        (
            "3\nonboarding ready\n",
            true,
            1,
            "onboarding ready\n",
            "reference examples failed\n",
        ),
        (
            "3\nonboarding ready\nextra line\n",
            false,
            1,
            "",
            "invalid cold onboarding result\n",
        ),
    ] {
        fs::write(&report, body).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-documentation-reader"));
        command
            .arg(&root)
            .arg("--emit-onboarding-result")
            .arg(&report)
            .env("PATH", directory.path())
            .env("EXPECTED_COLD_ROOT", &root)
            .env_remove("FAIL_COLD_FALLBACK");
        if fail_fallback {
            command.env("FAIL_COLD_FALLBACK", "1");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{body:?}: {output:?}");
        assert_eq!(output.stdout, stdout.as_bytes(), "{body:?}");
        assert_eq!(output.stderr, stderr.as_bytes(), "{body:?}");
    }
    assert_cold_onboarding_runner(&root, directory.path());
}

#[cfg(unix)]
fn assert_cold_onboarding_runner(root: &Path, tools: &Path) {
    use std::process::Command;

    let marker = tools.join("cold-onboarding-directory");
    for (body, fail_test, fail_fallback, code, stdout, stderr) in [
        (
            Some("0\nonboarding ready\nvalidated 2 current command examples\n"),
            true,
            false,
            17,
            "",
            "filtered test failed\n",
        ),
        (
            Some("0\nonboarding ready\nvalidated 2 current command examples\n"),
            false,
            true,
            0,
            "onboarding ready\nvalidated 2 current command examples\n",
            "",
        ),
        (
            Some("3\nonboarding ready\n"),
            false,
            false,
            0,
            "onboarding ready\nvalidated 2 current command examples\n",
            "",
        ),
        (
            Some("3\nonboarding ready\n"),
            false,
            true,
            1,
            "onboarding ready\n",
            "reference examples failed\n",
        ),
        (
            None,
            false,
            false,
            1,
            "",
            "missing cold onboarding result\n",
        ),
        (
            Some("3\nonboarding ready\nextra line\n"),
            false,
            false,
            1,
            "",
            "invalid cold onboarding result\n",
        ),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-documentation-reader"));
        command
            .arg(root)
            .arg("--run-cold-onboarding")
            .env("PATH", tools)
            .env("TMPDIR", tools)
            .env("EXPECTED_COLD_ROOT", root)
            .env("PROBE_COLD_DIRECTORY", &marker)
            .env_remove("TEST_COLD_REPORT")
            .env_remove("FAIL_COLD_TEST")
            .env_remove("FAIL_COLD_FALLBACK");
        if let Some(body) = body {
            command.env("TEST_COLD_REPORT", body);
        }
        if fail_test {
            command.env("FAIL_COLD_TEST", "1");
        }
        if fail_fallback {
            command.env("FAIL_COLD_FALLBACK", "1");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{body:?}: {output:?}");
        assert_eq!(output.stdout, stdout.as_bytes(), "{body:?}");
        assert_eq!(output.stderr, stderr.as_bytes(), "{body:?}");
        let directory = fs::read_to_string(&marker).unwrap();
        assert!(!Path::new(&directory).exists(), "{directory}");
        fs::remove_file(&marker).unwrap();
    }
}
