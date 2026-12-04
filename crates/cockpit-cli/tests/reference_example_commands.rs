use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const CLI: &str = env!("CARGO_BIN_EXE_ai-cockpit");
const ROUTE_DOCUMENTS: [&str; 6] = [
    "AGENTS.md",
    ".ai/README.md",
    "agents/skills/README.md",
    "docs/getting-started/README.md",
    "docs/getting-started/README.zh-CN.md",
    "docs/getting-started/README.ja.md",
];

fn example_repository() -> tempfile::TempDir {
    let repository = tempfile::tempdir().unwrap();
    for relative in ROUTE_DOCUMENTS {
        let path = repository.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    repository
}

fn run_reference_examples(repository: &Path, help_binary: Option<&str>) -> Output {
    let mut command = Command::new(CLI);
    command
        .args(["__reference-example-commands", "--repo"])
        .arg(repository)
        .env_remove("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN");
    if let Some(help_binary) = help_binary {
        command.env("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN", help_binary);
    }
    command.output().unwrap()
}

#[test]
fn verifies_command_examples_using_configured_or_current_runtime() {
    let repository = example_repository();
    fs::write(
        repository.path().join("AGENTS.md"),
        r#"Try `ai-cockpit status --repo "path with spaces"` or `ai-cockpit doctor --repo=path`."#,
    )
    .unwrap();

    for help_binary in [Some(CLI), None] {
        let output = run_reference_examples(repository.path(), help_binary);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, b"validated 2 current command examples\n");
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn rejects_unknown_command_and_option_in_reader_routes() {
    let repository = example_repository();
    fs::write(
        repository.path().join(".ai/README.md"),
        "Use `ai-cockpit no-such-example-command` or `ai-cockpit status --not-in-help value`.",
    )
    .unwrap();

    let output = run_reference_examples(repository.path(), Some(CLI));
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let diagnostics = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostics.contains(".ai/README.md: ai-cockpit no-such-example-command: help failed:")
    );
    assert!(diagnostics.contains(
        ".ai/README.md: ai-cockpit status --not-in-help value: option --not-in-help is absent"
    ));
}

#[test]
fn rejects_missing_route_document_and_malformed_example() {
    let repository = example_repository();
    let route = repository.path().join(".ai/README.md");
    fs::remove_file(&route).unwrap();

    let missing = run_reference_examples(repository.path(), Some(CLI));
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8(missing.stderr).unwrap().contains(".ai"));

    fs::write(route, "Use `ai-cockpit status --repo \"unclosed`.").unwrap();
    let malformed = run_reference_examples(repository.path(), Some(CLI));
    assert_eq!(malformed.status.code(), Some(1));
    assert!(
        String::from_utf8(malformed.stderr)
            .unwrap()
            .contains("No closing quotation")
    );
}

#[test]
fn verifies_exact_read_only_json_help_queries_in_reader_routes() {
    let repository = example_repository();
    let route = repository.path().join(".ai/README.md");
    fs::write(
        &route,
        "Discover commands with `ai-cockpit help --format json` or          `ai-cockpit help --format=json work-item status`.",
    )
    .unwrap();
    let output = run_reference_examples(repository.path(), Some(CLI));
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, b"validated 2 current command examples\n");

    for example in [
        "ai-cockpit help --format yaml",
        "ai-cockpit help --format json work-item unsupported",
        "ai-cockpit help --format json --repo .",
    ] {
        fs::write(&route, format!("Use `{example}`.")).unwrap();
        let output = run_reference_examples(repository.path(), Some(CLI));
        assert_eq!(output.status.code(), Some(1), "{example}");
        assert!(output.stdout.is_empty());
        let diagnostics = String::from_utf8(output.stderr).unwrap();
        assert!(diagnostics.contains("JSON help failed:"), "{diagnostics}");
    }
}

#[cfg(unix)]
#[test]
fn rejects_non_json_from_the_selected_help_binary() {
    let repository = example_repository();
    fs::write(
        repository.path().join(".ai/README.md"),
        "Discover commands with `ai-cockpit help --format json`.",
    )
    .unwrap();
    let output = run_reference_examples(repository.path(), Some("/bin/echo"));
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("expected versioned public JSON help")
    );
}

#[cfg(unix)]
#[test]
fn cold_runtime_fallback_checks_help_without_replacing_a_selected_provider() {
    let repository = example_repository();
    fs::write(
        repository.path().join(".ai/README.md"),
        "Discover commands with `ai-cockpit help --format json`.",
    )
    .unwrap();
    let failing_provider = if cfg!(target_os = "macos") {
        "/usr/bin/false"
    } else {
        "/bin/false"
    };
    for (provider, expected) in [(None, 0), (Some(failing_provider), 1)] {
        let mut command = Command::new(CLI);
        command
            .args([
                "__reference-example-commands",
                "--cold-runtime-fallback",
                "--repo",
            ])
            .arg(repository.path())
            .env_remove("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN");
        if let Some(provider) = provider {
            command.env("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN", provider);
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(expected), "{:?}", output.stderr);
        if expected == 0 {
            assert_eq!(output.stdout, b"validated 1 current command examples\n");
            assert!(output.stderr.is_empty());
        } else {
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("JSON help failed:"));
        }
    }
}
