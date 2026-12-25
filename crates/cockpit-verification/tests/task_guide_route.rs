use std::{fs, path::Path, process::Command};

const ORDINARY: &str = "agents/skills/ordinary-work-item.md";
const PROVIDER: &str = "agents/skills/provider-resource-finalization.md";
const RECOVERY: &str = "agents/skills/verification-failure-recovery.md";
const RELEASE: &str = "agents/skills/release-upgrade-acceptance.md";
const HEADINGS: &str = "## Applicability\n## Authoritative inputs\n## Operations\n\
    ## Success conditions\n## Failure evidence\n## Continue or stop\n";
const UNKNOWN_RULE: &str =
    "unknowns alone do not stop an operation admitted by the current Runtime";
const STOP_RULE: &str = "Stop for missing authority, contradictory evidence";
const ROUTING: &str = "## Task guide routing";

fn repository_fixture() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    fs::create_dir_all(root.join("agents/skills")).unwrap();
    fs::create_dir_all(root.join(".ai")).unwrap();
    for guide in [ORDINARY, PROVIDER, RECOVERY, RELEASE] {
        fs::write(root.join(guide), HEADINGS).unwrap();
    }
    fs::write(
        root.join(ORDINARY),
        format!("{HEADINGS}{UNKNOWN_RULE}\n{STOP_RULE}\n"),
    )
    .unwrap();
    fs::write(
        root.join("AGENTS.md"),
        format!(
            "Runtime output is authoritative for action admission\n\
            unknowns alone do not override a current\n\
            {ORDINARY}\n{PROVIDER}\n{RECOVERY}\n{RELEASE}\n\
            `release-upgrade-acceptance` only\n`provider-resource-finalization` only\n\
            {ROUTING}\nordinary-work-item\nprovider-resource-finalization\nrelease-upgrade-acceptance\n"
        ),
    )
    .unwrap();
    fs::write(
        root.join(".ai/README.md"),
        format!("inspect --repo\nstatus --repo\ndoctor --repo\n../{ORDINARY}\n"),
    )
    .unwrap();
    repo
}

fn replace_text(root: &Path, relative: &str, before: &str, after: &str) {
    let path = root.join(relative);
    let original = fs::read_to_string(&path).unwrap();
    assert!(original.contains(before));
    fs::write(&path, original.replace(before, after)).unwrap();
}

fn run(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-task-guide-route"))
        .arg(root)
        .env_remove("PATH")
        .output()
        .unwrap()
}

#[test]
fn accepts_valid_task_routing_without_cargo_or_python_at_runtime() {
    let fixture = repository_fixture();
    for file in [ORDINARY, "AGENTS.md", ".ai/README.md"] {
        replace_text(fixture.path(), file, "\n", "\r\n");
    }
    replace_text(
        fixture.path(),
        ORDINARY,
        "by the current Runtime",
        "by\u{001c}the\u{00a0}current\tRuntime",
    );
    let output = run(fixture.path());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn rejects_missing_guide_and_invalid_routes() {
    let fixture = repository_fixture();
    fs::remove_file(fixture.path().join(RECOVERY)).unwrap();
    let output = run(fixture.path());
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("missing guide verification-failure-recovery")
    );

    for (file, before, after, diagnostic) in [
        (
            PROVIDER,
            "## Failure evidence",
            "",
            "provider-resource-finalization lacks ## Failure evidence",
        ),
        ("AGENTS.md", RELEASE, "", "AGENTS.md does not link"),
        (
            "AGENTS.md",
            ROUTING,
            "## Another section",
            "AGENTS.md lacks ## Task guide routing",
        ),
        (
            "AGENTS.md",
            ROUTING,
            "## Task guide routing\n## Other section",
            "Task guide routing lacks ordinary-work-item",
        ),
        (
            "AGENTS.md",
            "`release-upgrade-acceptance` only",
            "`release-upgrade-acceptance`",
            "AGENTS.md lacks `release-upgrade-acceptance` only",
        ),
        (
            ".ai/README.md",
            "status --repo",
            "",
            ".ai/README.md lacks status --repo",
        ),
        (ORDINARY, UNKNOWN_RULE, "", UNKNOWN_RULE),
        (
            ORDINARY,
            STOP_RULE,
            "Stop for missing authority, unknown or contradictory evidence",
            STOP_RULE,
        ),
    ] {
        let fixture = repository_fixture();
        replace_text(fixture.path(), file, before, after);
        let output = run(fixture.path());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }
}
