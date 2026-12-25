use super::{Cli, CommandKind, ProfileCommand};
use clap::Parser;
use std::path::PathBuf;

#[test]
fn ordinary_verify_routes_preserve_default_execution_selectors() {
    super::run_cli_parser_test(check_ordinary_verify_routes_preserve_default_execution_selectors);
}

fn check_ordinary_verify_routes_preserve_default_execution_selectors() {
    for argv in [
        vec!["ai-cockpit", "verify", "--repo", "."],
        vec!["ai-cockpit", "verify", "--repo", ".", "--work-item", "WI-X"],
        vec![
            "ai-cockpit",
            "verify",
            "--repo",
            ".",
            "--command",
            "git",
            "--args=--version",
        ],
    ] {
        let parsed = Cli::try_parse_from(argv).unwrap();
        match parsed.command {
            CommandKind::Verify {
                node,
                plan_only,
                archived_recovery,
                ..
            } => {
                assert!(node.is_empty());
                assert!(!plan_only && !archived_recovery);
            }
            _ => panic!("expected ordinary verify command"),
        }
    }
}

#[test]
fn profile_confirm_keeps_the_existing_cli_form() {
    super::run_cli_parser_test(check_profile_confirm_keeps_the_existing_cli_form);
}

fn check_profile_confirm_keeps_the_existing_cli_form() {
    let parsed = Cli::try_parse_from([
        "ai-cockpit",
        "profile",
        "confirm",
        "--repo",
        "provided-repository",
        "--program",
        "/concrete/cargo",
        "--args=check,--locked",
    ])
    .unwrap();
    match parsed.command {
        CommandKind::Profile {
            command:
                ProfileCommand::Confirm {
                    repo,
                    program,
                    args,
                    ..
                },
        } => {
            assert_eq!(repo, PathBuf::from("provided-repository"));
            assert_eq!(program, "/concrete/cargo");
            assert_eq!(args, vec!["check", "--locked"]);
        }
        _ => panic!("expected profile confirm command"),
    }
}
