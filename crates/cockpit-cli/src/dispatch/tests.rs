#[test]
fn delegated_reopen_cli_routes_only_the_embedded_authorized_observer() {
    crate::run_cli_parser_test(|| {
        use crate::delegated_reopen_fixture::{ArchiveFixture, ID, git, runtime};
        use clap::Parser;
        use serde_json::json;
        use std::fs;

        let fixture = ArchiveFixture::new();
        let repo = fixture.directory.path();
        let request = tempfile::NamedTempFile::new().unwrap();
        let caller_path = tempfile::NamedTempFile::new().unwrap();
        fs::write(
            caller_path.path(),
            serde_json::to_vec(&fixture.caller).unwrap(),
        )
        .unwrap();
        let invoke = |flag: &str, body: serde_json::Value, observer| {
            fs::write(request.path(), serde_json::to_vec(&body).unwrap()).unwrap();
            let parsed = crate::Cli::try_parse_from([
                "ai-cockpit",
                "--task-caller",
                caller_path.path().to_str().unwrap(),
                "work-item",
                "reopen",
                "--repo",
                repo.to_str().unwrap(),
                "--id",
                ID,
                flag,
                request.path().to_str().unwrap(),
            ])
            .unwrap();
            let caller: cockpit_protocol::TaskAuthorizationCaller =
                crate::read_json_file(&parsed.task_caller.unwrap(), "test explicit caller")
                    .unwrap();
            let crate::CommandKind::WorkItem { command } = parsed.command else {
                panic!("actual CLI parser did not choose a work item");
            };
            crate::execute_reopen_cli(command, &runtime(), Some(&caller), observer)
        };
        let prepare = json!({"targetIntent": fixture.target});
        let archive = repo.join(format!(".ai/work-items/archive/{ID}.archive.json"));
        let archive_before = fs::read(&archive).unwrap();
        let refs_before = git(repo, &["show-ref", "--head"]);
        let err = invoke("--prepare-delegated", prepare.clone(), None).unwrap_err();
        assert!(err.to_string().contains("provider unavailable"), "{err:#}");
        let wrong = fixture.observer.same_slug_other_project();
        let misconfigured: &dyn cockpit_repository::DelegatedReopenObservationPort = &wrong;
        let err = invoke("--prepare-delegated", prepare.clone(), Some(misconfigured)).unwrap_err();
        assert!(
            err.to_string().contains("provider target mismatch"),
            "{err:#}"
        );
        assert_eq!(wrong.identity_calls.get(), 0);
        assert_eq!(wrong.observation_calls.get(), 0);

        let trusted: &dyn cockpit_repository::DelegatedReopenObservationPort = &fixture.observer;
        let (prepared, reopened) = invoke("--prepare-delegated", prepare, Some(trusted)).unwrap();
        assert!(!reopened);
        assert_eq!(prepared["state"], "prepared");
        assert_eq!(fixture.observer.identity_calls.get(), 1);
        assert_eq!(fixture.observer.observation_calls.get(), 1);
        assert_eq!(fs::read(&archive).unwrap(), archive_before);
        let decision = prepared["decisionBytes"].as_str().unwrap();
        fixture.approve(&prepared["approvalPlan"]);

        let err = invoke(
            "--resume-prepared",
            json!({"targetIntent": fixture.target, "decisionBytes": format!("{decision}\n")}),
            Some(trusted),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("decision bytes must be canonical"),
            "{err:#}"
        );
        assert_eq!(fixture.observer.observation_calls.get(), 1);
        assert_eq!(fs::read(&archive).unwrap(), archive_before);

        let (resumed, reopened) = invoke(
            "--resume-prepared",
            json!({"targetIntent": fixture.target, "decisionBytes": decision}),
            Some(trusted),
        )
        .unwrap();
        assert!(reopened);
        assert_eq!(resumed["lifecycle"], "checkpointed", "{resumed}");
        assert_eq!(fixture.observer.identity_calls.get(), 2);
        assert_eq!(fixture.observer.observation_calls.get(), 2);
        assert!(!archive.exists());
        let history = repo.join(resumed["historyPath"].as_str().unwrap());
        assert_eq!(
            fs::read(history.join(format!("{ID}.archive.json"))).unwrap(),
            archive_before
        );
        assert_eq!(git(repo, &["show-ref", "--head"]), refs_before);
    });
}

#[test]
fn verification_batch_scope_controls_whether_independent_worker_runs() {
    use super::{
        VerificationBatchDisposition, VerificationBatchStop, run_independent_verification_batches,
        verification_worker_fault_disposition,
    };
    use cockpit_repository::{ObserverError, VerificationCheckpointFailureScope};

    for (scope, snapshot_current, expected_nodes, expected_stop) in [
        (
            VerificationCheckpointFailureScope::NodeOnly,
            true,
            vec![0, 1],
            None,
        ),
        (
            VerificationCheckpointFailureScope::NodeOnly,
            false,
            vec![0],
            Some(VerificationBatchStop {
                next: 1,
                snapshot_unconfirmed: true,
            }),
        ),
        (
            VerificationCheckpointFailureScope::RunWide,
            true,
            vec![0],
            Some(VerificationBatchStop {
                next: 1,
                snapshot_unconfirmed: false,
            }),
        ),
    ] {
        let fault = ObserverError::VerificationCheckpointPublication {
            scope,
            source: Box::new(ObserverError::State {
                path: ".ai/evidence/fixture".into(),
                message: "fixture slot failed".into(),
            }),
            observation: Box::new(serde_json::json!({"state":"node_execution_completed"})),
        };
        let mut observed = Vec::new();
        let mut observation_reads = 0;
        let stop = run_independent_verification_batches(
            &[0, 1],
            1,
            |batch| {
                observed.extend(batch.iter().copied());
                if batch == [0] {
                    verification_worker_fault_disposition(&fault)
                } else {
                    VerificationBatchDisposition::Complete
                }
            },
            || {
                observation_reads += 1;
                snapshot_current
            },
        );
        assert_eq!(observed, expected_nodes);
        assert_eq!(stop, expected_stop);
        assert_eq!(
            observation_reads,
            usize::from(scope == VerificationCheckpointFailureScope::NodeOnly)
        );
    }
}

use super::{
    CapabilityCommand, Cli, CommandKind, WorkItemCommand, concurrent_phase_elapsed,
    merge_verification_runs, record_ordinary_cleanup_command,
};
use clap::{CommandFactory, Parser};
use cockpit_core::Digest;
use cockpit_interface::interface_description::{
    WORK_ITEM_OUTCOME_CANONICAL_DELIVERY, WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE,
    WORK_ITEM_OUTCOME_CANONICAL_JSON, WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE,
    WORK_ITEM_OUTCOME_CANONICAL_VIEW, WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
    WORK_ITEM_OUTCOME_CLI_DELIVERY, WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE,
    WORK_ITEM_OUTCOME_CLI_JSON, WORK_ITEM_OUTCOME_CLI_LANGUAGE, WORK_ITEM_OUTCOME_CLI_VIEW,
    WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID, work_item_outcome_interface_description,
    work_item_outcome_parameter_spec_by_canonical,
};
use cockpit_protocol::RuntimeContext;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn audit_public_help(root: clap::Command) -> (usize, Vec<String>) {
    fn declared_nodes(
        node: &clap::Command,
        path: Vec<String>,
        nodes: &mut Vec<Vec<String>>,
        issues: &mut Vec<String>,
    ) {
        if node.is_hide_set() {
            return;
        }
        let label = path.join(" ");
        nodes.push(path.clone());
        let about = node.get_long_about().or_else(|| node.get_about());
        if about.is_none_or(|about| about.to_string().trim().is_empty()) {
            issues.push(format!("{label}: missing command description"));
        }
        for argument in node.get_arguments().filter(|arg| !arg.is_hide_set()) {
            let help = argument.get_long_help().or_else(|| argument.get_help());
            if help.is_none_or(|help| help.to_string().trim().is_empty()) {
                issues.push(format!("{label}: missing help for {}", argument.get_id()));
            }
        }
        for child in node.get_subcommands() {
            let mut child_path = path.clone();
            child_path.push(child.get_name().into());
            declared_nodes(child, child_path, nodes, issues);
        }
    }
    let mut nodes = Vec::new();
    let mut issues = Vec::new();
    declared_nodes(&root, vec![root.get_name().into()], &mut nodes, &mut issues);
    let mut built = root.clone();
    built.build();
    fn listing<'a>(text: &'a str, spelling: &str) -> Option<&'a str> {
        text.lines().find(|line| {
            if !line.starts_with("  ") {
                return false;
            }
            if spelling.starts_with('-') && !line.trim_start().starts_with('-') {
                return false;
            }
            line.trim_start()
                .split("  ")
                .next()
                .unwrap_or_default()
                .split(|character: char| character.is_whitespace() || ",<>[]".contains(character))
                .any(|token| token.eq_ignore_ascii_case(spelling))
        })
    }
    fn listing_block(text: &str, spelling: &str) -> Option<String> {
        let row = listing(text, spelling)?;
        let indent = row.len() - row.trim_start().len();
        let mut lines = text.lines().skip_while(|line| *line != row);
        let mut block = lines.next()?.to_owned();
        for line in lines {
            if !line.trim().is_empty() && line.len() - line.trim_start().len() <= indent {
                break;
            }
            block.push('\n');
            block.push_str(line);
        }
        Some(block)
    }
    fn normalized(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
    fn has_description(text: &str, expected: Option<&clap::builder::StyledStr>) -> bool {
        expected.is_some_and(|expected| {
            let expected = normalized(&expected.to_string());
            !expected.is_empty() && normalized(text).contains(&expected)
        })
    }
    fn rendered_aliases(text: &str) -> Vec<String> {
        let text = normalized(text);
        text.split_once("[aliases: ")
            .or_else(|| text.split_once("[alias: "))
            .map(|(_, values)| {
                values
                    .split(']')
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(|value| value.trim().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
    fn node_at<'a>(root: &'a clap::Command, path: &[String]) -> &'a clap::Command {
        path.iter().skip(1).fold(root, |node, part| {
            node.find_subcommand(part).expect("declared canonical node")
        })
    }
    for path in &nodes {
        let effective = node_at(&built, path);
        for flag in ["-h", "--help"] {
            let mut argv = path.clone();
            argv.push(flag.into());
            match root.clone().try_get_matches_from(argv) {
                Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
                    let text = error.to_string();
                    let about = if flag == "-h" {
                        effective.get_about().or_else(|| effective.get_long_about())
                    } else {
                        effective.get_long_about().or_else(|| effective.get_about())
                    };
                    if !has_description(&text, about) {
                        issues.push(format!(
                            "{} {flag}: missing rendered command description",
                            path.join(" ")
                        ));
                    }
                    for argument in effective.get_arguments() {
                        let spelling = argument
                            .get_long()
                            .map(|value| format!("--{value}"))
                            .or_else(|| argument.get_short().map(|value| format!("-{value}")))
                            .unwrap_or_else(|| argument.get_id().to_string());
                        let hidden = argument.is_hide_set()
                            || (flag == "-h" && argument.is_hide_short_help_set())
                            || (flag == "--help" && argument.is_hide_long_help_set());
                        let shown = listing(&text, &spelling).is_some();
                        if shown == hidden {
                            issues.push(format!(
                                "{} {flag}: {} argument {spelling}",
                                path.join(" "),
                                if hidden {
                                    "leaked hidden"
                                } else {
                                    "missing rendered"
                                }
                            ));
                        }
                        if !hidden {
                            let block = listing_block(&text, &spelling).unwrap_or_default();
                            let help = if flag == "-h" {
                                argument.get_help().or_else(|| argument.get_long_help())
                            } else {
                                argument.get_long_help().or_else(|| argument.get_help())
                            };
                            if !has_description(&block, help) {
                                issues.push(format!(
                                    "{} {flag}: missing rendered help for {spelling}",
                                    path.join(" ")
                                ));
                            }
                            let aliases = rendered_aliases(&block);
                            let visible_long = argument.get_visible_aliases().unwrap_or_default();
                            let visible_short =
                                argument.get_visible_short_aliases().unwrap_or_default();
                            let declared = argument
                                .get_all_aliases()
                                .unwrap_or_default()
                                .into_iter()
                                .map(|alias| (format!("--{alias}"), visible_long.contains(&alias)))
                                .chain(
                                    argument
                                        .get_all_short_aliases()
                                        .unwrap_or_default()
                                        .into_iter()
                                        .map(|alias| {
                                            (format!("-{alias}"), visible_short.contains(&alias))
                                        }),
                                );
                            for (alias, visible) in declared {
                                if aliases.contains(&alias) != visible {
                                    issues.push(format!(
                                        "{} {flag}: {} argument alias {alias}",
                                        path.join(" "),
                                        if visible {
                                            "missing visible"
                                        } else {
                                            "leaked hidden"
                                        }
                                    ));
                                }
                            }
                        }
                    }
                    for child in effective.get_subcommands() {
                        let row = listing(&text, child.get_name());
                        if row.is_some() == child.is_hide_set() {
                            issues.push(format!(
                                "{} {flag}: {} subcommand {}",
                                path.join(" "),
                                if child.is_hide_set() {
                                    "leaked hidden"
                                } else {
                                    "missing rendered"
                                },
                                child.get_name()
                            ));
                        }
                        if !child.is_hide_set() {
                            let block = listing_block(&text, child.get_name()).unwrap_or_default();
                            if !has_description(
                                &block,
                                child.get_about().or_else(|| child.get_long_about()),
                            ) {
                                issues.push(format!(
                                    "{} {flag}: missing rendered subcommand description {}",
                                    path.join(" "),
                                    child.get_name()
                                ));
                            }
                            let aliases = rendered_aliases(&block);
                            for alias in child.get_visible_aliases() {
                                if !aliases.iter().any(|value| value == alias) {
                                    issues.push(format!(
                                        "{} {flag}: missing visible alias {alias}",
                                        path.join(" ")
                                    ));
                                }
                            }
                            for alias in child.get_aliases() {
                                if aliases.iter().any(|value| value == alias) {
                                    issues.push(format!(
                                        "{} {flag}: leaked hidden alias {alias}",
                                        path.join(" ")
                                    ));
                                }
                            }
                        }
                    }
                    for private in [
                        "__verification-supervisor",
                        "__composition-supervisor",
                        "__portable-source-observe",
                        "__portable-native-publish",
                    ] {
                        if text.contains(private) {
                            issues.push(format!(
                                "{}: leaked private helper {private}",
                                path.join(" ")
                            ));
                        }
                    }
                }
                other => issues.push(format!(
                    "{} {flag}: expected DisplayHelp, got {other:?}",
                    path.join(" ")
                )),
            }
        }
        for depth in 1..path.len() {
            let command = node_at(&built, &path[..=depth]);
            for alias in command.get_all_aliases() {
                let mut argv = path.clone();
                argv[depth] = alias.into();
                argv.push("--help".into());
                match root.clone().try_get_matches_from(argv) {
                    Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
                        let mut canonical = path.clone();
                        canonical.push("--help".into());
                        let expected = root
                            .clone()
                            .try_get_matches_from(canonical)
                            .expect_err("help");
                        if error.to_string() != expected.to_string() {
                            issues.push(format!(
                                "{}: alias {alias} renders a different command",
                                path.join(" ")
                            ));
                        }
                    }
                    other => issues.push(format!(
                        "{}: alias {alias} failed: {other:?}",
                        path.join(" ")
                    )),
                }
            }
        }
    }
    (nodes.len(), issues)
}

#[test]
fn public_help_covers_every_public_command_and_authored_argument() {
    super::run_cli_parser_test(check_every_public_command_and_authored_argument_has_help);
}

fn check_every_public_command_and_authored_argument_has_help() {
    let (count, issues) = audit_public_help(crate::public_help::root());
    assert!(count > 0, "the dynamic inventory must not be empty");
    assert!(
        issues.is_empty(),
        "{} public nodes; help defects:\n{}",
        count,
        issues.join("\n")
    );
}

#[test]
fn help_audit_detects_new_undocumented_members_without_fixed_counts() {
    let documented = clap::Command::new("fixture")
        .about("Documented public root")
        .arg(
            clap::Arg::new("global")
                .long("global")
                .global(true)
                .help("Documented global option"),
        )
        .subcommand(clap::Command::new("child").about("Documented child"))
        .subcommand(
            clap::Command::new("hidden")
                .hide(true)
                .subcommand(clap::Command::new("not-public")),
        );
    let (count, issues) = audit_public_help(documented.clone());
    assert_eq!(count, 2);
    assert!(issues.is_empty(), "{issues:?}");
    let (_, issues) = audit_public_help(
        documented
            .clone()
            .subcommand(clap::Command::new("new-command")),
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue == "fixture new-command: missing command description")
    );
    let (_, issues) =
        audit_public_help(documented.arg(clap::Arg::new("new-option").long("new-option")));
    assert!(
        issues
            .iter()
            .any(|issue| issue == "fixture: missing help for new-option")
    );
}

#[test]
fn help_audit_detects_rendering_omissions() {
    let documented = clap::Command::new("fixture")
        .about("Documented root")
        .arg(
            clap::Arg::new("visible")
                .long("visible")
                .help("Visible option"),
        )
        .subcommand(clap::Command::new("child").about("Visible child"));
    for (template, member) in [
        ("{name}\n{usage}\n{about}\n{subcommands}", "--visible"),
        ("{name}\n{usage}\n{about}\n{options}", "child"),
    ] {
        let (_, issues) = audit_public_help(documented.clone().help_template(template));
        assert!(
            issues.iter().any(|issue| issue.contains(member)),
            "missing rendered member {member} was not detected: {issues:?}"
        );
    }
}

#[test]
fn help_audit_does_not_mistake_description_references_for_option_rows() {
    let fixture = clap::Command::new("fixture")
        .about("Documented root")
        .arg(
            clap::Arg::new("receipt")
                .long("receipt")
                .help("Read this when --validate-receipt is set"),
        )
        .arg(
            clap::Arg::new("validate-receipt")
                .long("validate-receipt")
                .help("Validate the receipt"),
        );
    let (_, issues) = audit_public_help(fixture);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn help_audit_detects_missing_rendered_descriptions_with_names_preserved() {
    let fixture = clap::Command::new("fixture")
        .about("Distinct short root description")
        .long_about("Distinct long root description")
        .arg(clap::Arg::new("public").long("public")
            .help("Distinct short option description")
            .long_help("Distinct long option description"))
        .subcommand(clap::Command::new("child")
            .about("Distinct short child description")
            .long_about("Distinct long child description"))
        .help_template("{name}\nUsage: {usage}\nOptions:\n  --public\n  -h, --help\nCommands:\n  child\n  help\n");
    let (_, issues) = audit_public_help(fixture);
    for view in ["-h", "--help"] {
        for missing in [
            "command description",
            "help for --public",
            "subcommand description child",
        ] {
            assert!(
                issues
                    .iter()
                    .any(|issue| issue == &format!("fixture {view}: missing rendered {missing}")),
                "rendered description omission escaped: {view} / {missing}: {issues:?}"
            );
        }
    }
}

#[test]
fn help_audit_checks_view_specific_text_and_each_argument_alias() {
    let fixture = clap::Command::new("fixture")
        .about("Distinct short root text")
        .long_about("Distinct long root text")
        .arg(
            clap::Arg::new("alpha")
                .long("alpha")
                .short('a')
                .visible_short_alias('b')
                .short_alias('c')
                .visible_alias("alpha-alt")
                .alias("alpha-private")
                .help("Distinct short alpha text")
                .long_help("Distinct long alpha text"),
        )
        .arg(
            clap::Arg::new("beta")
                .long("beta")
                .visible_aliases(["beta-one", "beta-two"])
                .help("Distinct beta text"),
        );
    let (_, issues) = audit_public_help(fixture.clone());
    assert!(issues.is_empty(), "{issues:?}");
    for (alpha, beta) in [
        ("-b", "--beta-one"),
        ("--alpha-alt", "--beta-two"),
        ("--alpha-private", "--beta"),
    ] {
        let parsed = fixture
            .clone()
            .try_get_matches_from(["fixture", alpha, "A", beta, "B"])
            .expect("declared aliases preserve the canonical argument identity");
        assert_eq!(
            parsed.get_one::<String>("alpha").map(String::as_str),
            Some("A")
        );
        assert_eq!(
            parsed.get_one::<String>("beta").map(String::as_str),
            Some("B")
        );
    }
    let (_, issues) = audit_public_help(
        fixture
            .clone()
            .help_template("{name}\nDistinct long root text\n{usage}\n{options}\n"),
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue == "fixture -h: missing rendered command description"),
        "{issues:?}"
    );
    assert!(
        !issues
            .iter()
            .any(|issue| issue == "fixture --help: missing rendered command description"),
        "{issues:?}"
    );
    let (_, issues) = audit_public_help(
        fixture
            .clone()
            .mut_arg("alpha", |argument| argument.help("")),
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue == "fixture -h: missing rendered help for --alpha"),
        "{issues:?}"
    );
    assert!(
        !issues
            .iter()
            .any(|issue| issue == "fixture --help: missing rendered help for --alpha"),
        "{issues:?}"
    );
    for annotation in ["", "[aliases: -b, --alpha-alt, -c, --alpha-private]"] {
        let (_, issues) = audit_public_help(fixture.clone().help_template(format!(
            "{{name}}\n{{about}}\nOptions:\n  -a, --alpha <ALPHA>  Distinct short alpha text {annotation}\n  --beta <BETA>  Distinct beta text [aliases: --beta-one, --beta-two]\n  -h, --help  Print help\n"
        )));
        for alias in if annotation.is_empty() {
            [
                "missing visible argument alias -b",
                "missing visible argument alias --alpha-alt",
            ]
        } else {
            [
                "leaked hidden argument alias -c",
                "leaked hidden argument alias --alpha-private",
            ]
        } {
            assert!(
                issues.iter().any(|issue| issue.ends_with(alias)),
                "{alias}: {issues:?}"
            );
        }
    }
}

#[test]
fn help_audit_covers_effective_globals_aliases_and_hidden_members() {
    let documented = clap::Command::new("fixture")
        .version("1.2.3")
        .about("Documented root")
        .arg(
            clap::Arg::new("global")
                .long("global")
                .global(true)
                .visible_alias("global-alt")
                .alias("global-private")
                .help("Documented global option"),
        )
        .arg(
            clap::Arg::new("hidden-option")
                .long("hidden-option")
                .hide(true),
        )
        .subcommand(
            clap::Command::new("child")
                .about("Documented child")
                .visible_alias("c")
                .alias("private-child-alias"),
        )
        .subcommand(clap::Command::new("hidden-child").hide(true));
    let (_, issues) = audit_public_help(documented.clone());
    assert!(issues.is_empty(), "{issues:?}");
    for alias in ["c", "private-child-alias"] {
        let matches = documented
            .clone()
            .try_get_matches_from(["fixture", "--global-alt", "value", alias])
            .expect("aliases select the canonical command without dispatch");
        assert_eq!(matches.subcommand_name(), Some("child"));
        assert_eq!(
            matches.get_one::<String>("global").map(String::as_str),
            Some("value")
        );
    }
    let help = |path: &[&str]| {
        documented
            .clone()
            .try_get_matches_from(path.iter().copied().chain(["--help"]))
            .expect_err("help")
            .to_string()
    };
    let root = help(&["fixture"]);
    let child = help(&["fixture", "child"]);
    for text in [&root, &child] {
        assert!(text.contains("--global"));
        assert!(text.contains("global-alt"));
        assert!(!text.contains("global-private"));
        assert!(!text.contains("hidden-option"));
    }
    assert!(root.contains("[alias: c]"));
    assert!(!root.contains("private-child-alias"));
    assert!(!root.contains("hidden-child"));
    assert!(root.contains("--help") && root.contains("--version"));
    let version = documented
        .clone()
        .try_get_matches_from(["fixture", "--version"])
        .expect_err("version does not dispatch");
    assert_eq!(version.kind(), clap::error::ErrorKind::DisplayVersion);
    let mut missing_global = documented.clone();
    *missing_global.find_subcommand_mut("child").expect("child") = clap::Command::new("child")
        .about("Documented child")
        .help_template("{name}\n{usage}\n{about}");
    let (_, issues) = audit_public_help(missing_global);
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("fixture child") && issue.contains("--global")),
        "{issues:?}"
    );
    let (_, issues) = audit_public_help(documented.clone().after_help(
        "  --hidden-option  leaked private option\n  hidden-child  leaked private command",
    ));
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("leaked hidden argument --hidden-option")),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("leaked hidden subcommand hidden-child")),
        "{issues:?}"
    );
    let (_, issues) =
        audit_public_help(documented.help_template(
            "{name}\n{usage}\n{options}\nCommands:\n  child  Alias metadata omitted",
        ));
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("missing visible alias c")),
        "{issues:?}"
    );
}

#[test]
fn help_describes_report_output_and_repeated_revalidation_references() {
    super::run_cli_parser_test(
        check_help_describes_report_output_and_repeated_revalidation_references,
    );
}

fn check_help_describes_report_output_and_repeated_revalidation_references() {
    let help = |path: &[&str]| {
        let error = Cli::command()
            .try_get_matches_from(path.iter().copied().chain(["--help"]))
            .expect_err("help does not dispatch a command");
        assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
        error
            .to_string()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    for command in ["query", "export"] {
        let audit = help(&["ai-cockpit", "audit", command]);
        assert!(
            audit.contains("Exclusive upper timestamp bound for the audit query"),
            "{command}: {audit}"
        );
    }
    let gate = help(&["ai-cockpit", "gate"]);
    assert!(gate.contains("output path, relative to --repo"));
    assert!(gate.contains("Overwrites an existing file; paths inside .ai are rejected"));
    let revalidate = help(&["ai-cockpit", "work-item", "revalidate-archived"]);
    assert!(revalidate.contains("Evidence reference; repeat --evidence-ref"));
    assert!(revalidate.contains("Exact policy identifier; repeat --policy-ref"));
    let parsed = Cli::try_parse_from([
        "ai-cockpit",
        "work-item",
        "revalidate-archived",
        "--repo",
        ".",
        "--id",
        "WI-PREVIOUS",
        "--successor",
        "WI-CURRENT",
        "--reason",
        "fixture",
        "--actor",
        "agent:fixture",
        "--authority-source",
        "fixture-only",
        "--resume-condition",
        "explicit fixture",
        "--evidence-ref",
        "one,two",
        "--evidence-ref",
        "three",
        "--policy-ref",
        "alpha,beta",
        "--policy-ref",
        "gamma",
    ])
    .expect("existing repeated-argument semantics");
    let CommandKind::WorkItem {
        command:
            WorkItemCommand::RevalidateArchived {
                evidence_ref,
                policy_ref,
                ..
            },
    } = parsed.command
    else {
        panic!("exact command")
    };
    assert_eq!(evidence_ref, ["one,two", "three"]);
    assert_eq!(policy_ref, ["alpha,beta", "gamma"]);
}

#[test]
fn aggregate_receipt_reports_the_longest_node_deadline() {
    let directory = tempfile::tempdir().expect("fixture root");
    std::fs::create_dir_all(directory.path().join("src")).expect("source directory");
    std::fs::write(
        directory.path().join("Cargo.toml"),
        "[package]\nname = \"aggregate-timeout-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    std::fs::write(directory.path().join("src/lib.rs"), "pub fn fixture() {}\n").expect("source");
    assert!(
        Command::new("git")
            .arg("init")
            .arg("-q")
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    let request = |node_id: &str, program: &str, args: Vec<String>| {
        cockpit_repository::RepositoryVerificationRequest {
            node_id: node_id.into(),
            program: program.into(),
            args,
            scope: vec!["**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: Digest::sha256_bytes(b"aggregate-test-runtime").to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
        }
    };
    let package = crate::unbound_verification_fixture::run_unbound_verification(
        directory.path(),
        &request(
            "package",
            "cargo",
            vec![
                "test".into(),
                "--package".into(),
                "aggregate-timeout-fixture".into(),
            ],
        ),
    )
    .expect("package verification");
    let other = crate::unbound_verification_fixture::run_unbound_verification(
        directory.path(),
        &request("other", "rustc", vec!["--version".into()]),
    )
    .expect("non-package verification");
    assert_eq!(package.receipt.timeout_seconds, Some(600));
    assert_eq!(other.receipt.timeout_seconds, Some(300));
    let merged = merge_verification_runs(vec![package, other]).expect("aggregate receipt");
    assert_eq!(merged.receipt.timeout_seconds, Some(600));
    assert_eq!(merged.receipt.execution_records.len(), 2);
}

#[test]
fn concurrent_phase_telemetry_uses_wall_time_instead_of_summed_worker_time() {
    assert_eq!(concurrent_phase_elapsed([1_000, 1_200]), 1_200);
    assert_eq!(concurrent_phase_elapsed([]), 0);
}

#[test]
fn declared_verification_parser_preserves_environment_prefix_without_shell_evaluation() {
    assert_eq!(
        cockpit_protocol::parse_verification_argv(
            "CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/tmp/verify cargo test --locked",
        )
        .expect("parse declaration"),
        (
            "env".into(),
            vec![
                "CARGO_INCREMENTAL=0".into(),
                "CARGO_TARGET_DIR=/tmp/verify".into(),
                "cargo".into(),
                "test".into(),
                "--locked".into(),
            ],
        )
    );
}

#[test]
fn declared_verification_parser_rejects_shell_syntax() {
    let error = cockpit_protocol::parse_verification_argv("cargo test | tee result.log")
        .expect_err("shell pipeline must be rejected before spawn");
    assert!(error.to_string().contains("not a supported argv command"));
}

#[test]
fn archived_recovery_reads_declared_commands_from_the_archive_contract() {
    let repository = tempdir().expect("isolated repository fixture");
    let repository_root = repository.path();
    let work_item_id = "WI-TEST-ARCHIVED-VERIFICATION-DECLARATIONS";
    let archived_directory = repository_root.join(".ai/work-items/archive");
    fs::create_dir_all(&archived_directory).expect("archived fixture directory");
    let contract = serde_json::json!({
        "protocolVersion": 1,
        "repositoryId": "fixture-repository",
        "workItemId": work_item_id,
        "intent": "Verify archived declaration parsing",
        "goal": "Keep archived declarations readable without repository history",
        "scope": [],
        "outOfScope": [],
        "risk": "normal",
        "authority": "isolated test fixture",
        "acceptanceCriteria": [],
        "requiredEvidenceClasses": [],
        "baseRevision": "0000000000000000000000000000000000000000",
        "projectProfileDigest": Digest::sha256_bytes(b"fixture profile").to_string(),
        "repositorySnapshotDigest": Digest::sha256_bytes(b"fixture snapshot").to_string(),
        "verification": [
            "cargo test --locked --workspace",
            "python3 checks/verify.py --repo <repo>"
        ]
    });
    fs::write(
        archived_directory.join(format!("{work_item_id}.contract.json")),
        serde_json::to_vec_pretty(&contract).expect("serialize fixture Contract"),
    )
    .expect("write isolated archived Contract fixture");

    let canonical_root = repository_root
        .canonicalize()
        .expect("canonical fixture root");
    let archived = cockpit_repository::resolve_declared_verification_commands(
        repository_root,
        work_item_id,
        true,
    )
    .expect("archived Contract verification declarations")
    .commands;
    assert!(
        archived.iter().any(|command| {
            command.program == "cargo"
                && command
                    .args
                    .iter()
                    .any(|argument| argument == "--workspace")
        }),
        "archived recovery must retain the workspace verification declaration: {archived:?}"
    );
    assert!(
        archived.iter().any(|command| {
            command.program == "python3"
                && command
                    .args
                    .iter()
                    .any(|argument| argument == &canonical_root.to_string_lossy())
        }),
        "the repository placeholder must be resolved against the explicit repo root: {archived:?}"
    );

    let active_error = cockpit_repository::resolve_declared_verification_commands(
        repository_root,
        work_item_id,
        false,
    )
    .expect_err("the predecessor must not regain an active Contract");
    assert!(active_error.to_string().contains("active"));
}

#[test]
fn gitlab_cli_observation_binds_the_injected_host_to_the_parsed_request() {
    super::run_cli_parser_test(check_gitlab_cli_observation_host_binding);
}

fn check_gitlab_cli_observation_host_binding() {
    use cockpit_agent::gitlab_observation::{
        GitlabMergeBinding, GitlabObservationHost, GitlabProjectRefSubject,
        GitlabProjectRefWitness, GitlabProjectScope, GitlabQueryFailure, GitlabReadOnlyQuery,
        GitlabRefObservation, GitlabRefVisibility, GitlabSynchronizationBinding,
    };
    use std::cell::Cell;
    use std::process::Command;

    const ORIGIN: &str = "https://gitlab.example.invalid";
    #[derive(Clone, Copy)]
    enum RefCase {
        Present,
        DifferentHead,
        Absent,
        Incomplete,
        WrongRef,
        WrongProject,
        WrongIdentity,
        Failed,
    }
    struct Query<'a> {
        repo: &'a std::path::Path,
        source: &'a str,
        result: &'a str,
        sync_head: &'a str,
        sync_result: &'a str,
        reads: Cell<usize>,
        ref_case: Cell<RefCase>,
    }
    impl GitlabReadOnlyQuery for Query<'_> {
        fn authenticated_origin(&self) -> &str {
            ORIGIN
        }

        fn authenticated_principal(&self) -> Option<&str> {
            Some("fixture-reader")
        }

        fn observe_project_ref<'a>(
            &'a self,
            subject: GitlabProjectRefSubject<'a>,
        ) -> Result<GitlabProjectRefWitness<'a>, GitlabQueryFailure> {
            assert_eq!(self.reads.get() % 4, 0);
            assert_eq!(subject.project_id, 11);
            assert_eq!(subject.full_ref, "refs/heads/sync");
            assert_eq!(subject.source.merge_request_iid, 7);
            assert_eq!(subject.source.result_sha, self.result);
            assert_eq!(subject.synchronization.merge_request_iid, 9);
            assert_eq!(subject.synchronization.result_sha, self.sync_result);
            assert_eq!(subject.sync_landing_base, self.result);
            let mut witness = GitlabProjectRefWitness {
                subject,
                principal: "fixture-reader",
                visibility: GitlabRefVisibility::VerifiedCompleteExactRef,
                observation: GitlabRefObservation::Absent,
            };
            match self.ref_case.get() {
                RefCase::Present | RefCase::DifferentHead | RefCase::Absent => {
                    let output = Command::new("git")
                        .current_dir(self.repo)
                        .env("GIT_ALLOW_PROTOCOL", "file")
                        .args(["ls-remote", "--exit-code", "--refs", ".", subject.full_ref])
                        .output()
                        .unwrap();
                    witness.observation = match self.ref_case.get() {
                        RefCase::Present | RefCase::DifferentHead => {
                            let expected = if matches!(self.ref_case.get(), RefCase::Present) {
                                self.sync_head
                            } else {
                                self.source
                            };
                            assert!(output.status.success(), "{output:?}");
                            assert_eq!(
                                String::from_utf8(output.stdout).unwrap(),
                                format!("{expected}\t{}\n", subject.full_ref)
                            );
                            GitlabRefObservation::Present(expected)
                        }
                        _ => {
                            assert_eq!(output.status.code(), Some(2));
                            assert!(output.stdout.is_empty());
                            GitlabRefObservation::Absent
                        }
                    };
                }
                RefCase::Incomplete => witness.visibility = GitlabRefVisibility::Unverified,
                RefCase::WrongRef => witness.subject.full_ref = "refs/heads/feature",
                RefCase::WrongProject => witness.subject.project_id = 9,
                RefCase::WrongIdentity => witness.principal = "other-reader",
                RefCase::Failed => return Err(GitlabQueryFailure),
            }
            Ok(witness)
        }

        fn get_without_redirects(&self, path: &str) -> Result<Vec<u8>, GitlabQueryFailure> {
            self.reads.set(self.reads.get() + 1);
            let response = match path {
                "/api/v4/projects/9/merge_requests/7" => serde_json::json!({
                    "project_id": 9, "target_project_id": 9, "source_project_id": 11,
                    "iid": 7, "source_branch": "feature", "target_branch": "develop", "state": "merged",
                    "sha": self.source, "diff_refs": {"head_sha": self.source},
                    "merge_commit_sha": self.result, "squash_commit_sha": null,
                }),
                "/api/v4/projects/9/merge_requests/9" => serde_json::json!({
                    "project_id": 9, "target_project_id": 9, "source_project_id": 11,
                    "iid": 9, "source_branch": "sync", "target_branch": "develop",
                    "state": "merged", "sha": self.sync_head,
                    "diff_refs": {"head_sha": self.sync_head},
                    "merge_commit_sha": self.sync_result, "squash_commit_sha": null,
                }),
                "/api/v4/projects/9/repository/branches/develop" => serde_json::json!({
                    "name": "develop", "commit": {"id": self.sync_result},
                }),
                _ => return Err(GitlabQueryFailure),
            };
            Ok(serde_json::to_vec(&response).unwrap())
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-qb", "develop"]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let source_base = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-qb", "feature"]);
    git(&["commit", "--allow-empty", "-qm", "reviewed"]);
    let source = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "develop"]);
    git(&["merge", "--no-ff", "-qm", "merged", "feature"]);
    let result = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-qb", "sync", &source]);
    git(&["commit", "--allow-empty", "-qm", "reviewed synchronization"]);
    let sync_head = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "develop"]);
    git(&["merge", "--no-ff", "-qm", "synchronized", "sync"]);
    let sync_result = git(&["rev-parse", "HEAD"]);
    git(&["update-ref", "refs/remotes/origin/develop", &sync_result]);

    let query = Query {
        repo,
        source: &source,
        result: &result,
        sync_head: &sync_head,
        sync_result: &sync_result,
        reads: Cell::new(0),
        ref_case: Cell::new(RefCase::Present),
    };
    let scope = GitlabProjectScope::new(ORIGIN, 9, "origin", "develop").unwrap();
    let host = GitlabObservationHost {
        synchronization: Some(GitlabSynchronizationBinding {
            merge: GitlabMergeBinding {
                source_project_id: 11,
                merge_request_iid: 9,
                reviewed_source_sha: &sync_head,
            },
            source_branch: "feature",
            sync_branch: "sync",
            source_base_sha: &source_base,
            sync_base_sha: &result,
        }),
        checkout: repo,
        scope: &scope,
        binding: GitlabMergeBinding {
            source_project_id: 11,
            merge_request_iid: 7,
            reviewed_source_sha: &source,
        },
        query: &query,
    };
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"gitlab cli fixture"),
    };
    let observe = |iid: &str, host| {
        let cli = Cli::try_parse_from([
            std::ffi::OsStr::new("ai-cockpit"),
            std::ffi::OsStr::new("agent"),
            std::ffi::OsStr::new("gitlab-observe"),
            std::ffi::OsStr::new("--repo"),
            repo.as_os_str(),
            std::ffi::OsStr::new("--merge-request-iid"),
            std::ffi::OsStr::new(iid),
        ])
        .unwrap();
        let CommandKind::Agent {
            command:
                super::AgentCommand::GitlabObserve {
                    repo,
                    merge_request_iid,
                },
        } = cli.command
        else {
            panic!("expected GitLab observation command");
        };
        super::cli_gitlab_observation(&repo, merge_request_iid, &runtime, host).unwrap()
    };
    assert_eq!(observe("7", None)["reasonCode"], "host_unconfigured");
    assert_eq!(observe("8", Some(&host))["reasonCode"], "identity_mismatch");
    assert_eq!(query.reads.get(), 0);
    let observed = observe("7", Some(&host));
    assert_eq!(observed["state"], "observed");
    assert_eq!(observed["observation"]["resultSha"], result);
    assert!(observed.get("authority").is_none());
    assert_eq!(observed["synchronization"]["state"], "observed");
    assert_eq!(
        observed["synchronization"]["observation"]["resultSha"],
        sync_result
    );
    let remote = &observed["remoteCleanup"];
    assert_eq!(remote["state"], "present");
    assert_eq!(remote["sha"], sync_head);
    assert_eq!(remote["matchesReviewedHead"], true);
    assert_eq!(remote["deletionProven"], false);
    assert_eq!(query.reads.get(), 4);

    git(&["update-ref", "refs/heads/sync", &source]);
    query.ref_case.set(RefCase::DifferentHead);
    let different = observe("7", Some(&host));
    assert_eq!(different["remoteCleanup"]["state"], "present");
    assert_eq!(different["remoteCleanup"]["sha"], source);
    assert_eq!(different["remoteCleanup"]["matchesReviewedHead"], false);
    git(&["update-ref", "-d", "refs/heads/sync"]);
    query.ref_case.set(RefCase::Absent);
    let absent = observe("7", Some(&host));
    assert_eq!(absent["remoteCleanup"]["state"], "observed_absent");
    assert_eq!(absent["remoteCleanup"]["deletionProven"], false);
    for (case, reason) in [
        (RefCase::Incomplete, "trusted_ref_visibility_unverified"),
        (RefCase::WrongRef, "trusted_ref_binding_mismatch"),
        (RefCase::WrongProject, "trusted_ref_binding_mismatch"),
        (RefCase::WrongIdentity, "trusted_ref_binding_mismatch"),
        (RefCase::Failed, "trusted_ref_query_unavailable"),
    ] {
        query.ref_case.set(case);
        let unverified = observe("7", Some(&host));
        assert_eq!(unverified["remoteCleanup"]["state"], "unknown");
        assert_eq!(unverified["remoteCleanup"]["reasonCode"], reason);
        assert!(unverified["remoteCleanup"]["nextAction"].is_string());
    }
}

#[test]
fn gitlab_observation_cli_accepts_only_the_repository_and_positive_iid() {
    super::run_cli_parser_test(check_gitlab_observation_cli_arguments);
}

fn check_gitlab_observation_cli_arguments() {
    let arguments = [
        "ai-cockpit",
        "agent",
        "gitlab-observe",
        "--repo",
        ".",
        "--merge-request-iid",
        "17",
    ];
    let cli = Cli::try_parse_from(arguments).expect("parse GitLab observation");
    assert!(matches!(
        cli.command,
        CommandKind::Agent { command: super::AgentCommand::GitlabObserve { merge_request_iid, .. }}
            if merge_request_iid.get() == 17
    ));
    for invalid in ["0", "-1"] {
        let mut argv = arguments;
        argv[6] = invalid;
        assert!(Cli::try_parse_from(argv).is_err());
    }
    assert!(
        Cli::try_parse_from(arguments.into_iter().chain(["--origin", "example.invalid"])).is_err()
    );
}

#[test]
fn ordinary_cleanup_parser_requires_repository_and_work_item_identity() {
    super::run_cli_parser_test(
        check_ordinary_cleanup_parser_requires_repository_and_work_item_identity,
    );
}

fn check_ordinary_cleanup_parser_requires_repository_and_work_item_identity() {
    let cli = Cli::try_parse_from([
        "ai-cockpit",
        "work-item",
        "ordinary-cleanup",
        "--repo",
        "/tmp/ordinary-cleanup-repository",
        "--id",
        "WI-ORDINARY-CLEANUP",
    ])
    .expect("parse ordinary cleanup command");

    let CommandKind::WorkItem {
        command:
            WorkItemCommand::OrdinaryCleanup {
                repo,
                id,
                apply_binding: None,
            },
    } = cli.command
    else {
        panic!("ordinary-cleanup must parse to its dedicated Work Item command")
    };
    assert_eq!(
        repo,
        std::path::PathBuf::from("/tmp/ordinary-cleanup-repository")
    );
    assert_eq!(id, "WI-ORDINARY-CLEANUP");
    let digest = Digest::sha256_bytes(b"ordinary cleanup binding").to_string();
    let mut args = vec![
        "ai-cockpit",
        "work-item",
        "ordinary-cleanup",
        "--repo",
        "/tmp/ordinary-cleanup-repository",
        "--id",
        "WI-ORDINARY-CLEANUP",
        "--apply-binding",
        digest.as_str(),
    ];
    let approved = Cli::try_parse_from(&args).expect("parse exact approved digest");
    assert!(matches!(
        approved.command,
        CommandKind::WorkItem {
            command: WorkItemCommand::OrdinaryCleanup {
                apply_binding: Some(_),
                ..
            }
        }
    ));
    *args.last_mut().expect("binding argument") = "invalid-digest";
    assert!(Cli::try_parse_from(&args).is_err());
}

#[test]
fn start_parser_preserves_repeated_explicit_verification_commands() {
    super::run_cli_parser_test(
        check_start_parser_preserves_repeated_explicit_verification_commands,
    );
}

fn check_start_parser_preserves_repeated_explicit_verification_commands() {
    let cli = Cli::try_parse_from([
        "ai-cockpit",
        "start",
        "--repo",
        "/tmp/repository",
        "--id",
        "WI-START-VERIFY",
        "--intent",
        "declare checks",
        "--goal",
        "avoid an unrelated default",
        "--scope",
        "docs/**",
        "--verification",
        "python3 docs-check.py",
        "--verification",
        "cargo test -p cockpit-cli",
    ])
    .expect("parse start command");
    let CommandKind::Start { verification, .. } = cli.command else {
        panic!("start must parse to the start command");
    };
    assert_eq!(
        verification,
        vec!["python3 docs-check.py", "cargo test -p cockpit-cli"]
    );
}

#[test]
fn capability_description_parser_has_a_read_only_surface_and_format() {
    super::run_cli_parser_test(
        check_capability_description_parser_has_a_read_only_surface_and_format,
    );
}

fn check_capability_description_parser_has_a_read_only_surface_and_format() {
    let cli = Cli::try_parse_from([
        "ai-cockpit",
        "capability",
        "show",
        "--repo",
        "/tmp/interface-description-repository",
        "--surface",
        "work-item-outcome",
        "--format",
        "markdown",
        "--language",
        "zh-CN",
    ])
    .expect("parse interface description command");

    let CommandKind::Capability {
        command:
            CapabilityCommand::Show {
                repo,
                surface,
                format,
                language,
            },
    } = cli.command
    else {
        panic!("capability description must parse to the existing show entry point");
    };
    assert_eq!(
        repo,
        std::path::PathBuf::from("/tmp/interface-description-repository")
    );
    assert_eq!(surface.as_deref(), Some("work-item-outcome"));
    assert_eq!(
        format,
        cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_MARKDOWN
    );
    assert_eq!(language, "zh-CN");
}

#[test]
fn capability_description_defaults_and_values_come_from_protocol_facts() {
    super::run_cli_parser_test(
        check_capability_description_defaults_and_values_come_from_protocol_facts,
    );
}

fn check_capability_description_defaults_and_values_come_from_protocol_facts() {
    let root = Cli::command();
    let show = root
        .find_subcommand("capability")
        .and_then(|command| command.find_subcommand("show"))
        .expect("capability show command");

    let format = show
        .get_arguments()
        .find(|argument| argument.get_id().as_str() == "format")
        .expect("capability format argument");
    assert_eq!(
        format
            .get_default_values()
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        vec![cockpit_interface::interface_description::CAPABILITY_SHOW_DEFAULT_FORMAT]
    );
    assert_eq!(
        format
            .get_possible_values()
            .into_iter()
            .map(|value| value.get_name().to_owned())
            .collect::<Vec<_>>(),
        cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_VALUES
    );

    let language = show
        .get_arguments()
        .find(|argument| argument.get_id().as_str() == "language")
        .expect("capability language argument");
    assert_eq!(
        language
            .get_default_values()
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        vec![cockpit_interface::interface_description::CAPABILITY_SHOW_DEFAULT_LANGUAGE]
    );
    assert_eq!(
        language
            .get_possible_values()
            .into_iter()
            .map(|value| value.get_name().to_owned())
            .collect::<Vec<_>>(),
        cockpit_interface::interface_description::CAPABILITY_SHOW_LANGUAGE_VALUES
    );
}

use super::public_help::render_public_cli_inventory;

fn unique_document_region<'a>(document: &'a str, begin: &str, end: &str) -> Option<&'a str> {
    if document.matches(begin).count() != 1 || document.matches(end).count() != 1 {
        return None;
    }
    let start = document.find(begin)?;
    let finish = document.find(end)?;
    (finish >= start).then(|| &document[start..finish + end.len()])
}

#[test]
fn public_help_discoverable_interface_facts_have_current_three_language_regions() {
    super::run_cli_parser_test(
        check_all_discoverable_interface_facts_have_current_three_language_regions,
    );
}

fn check_all_discoverable_interface_facts_have_current_three_language_regions() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference");
    let mut missing = Vec::new();
    for (file, language) in [
        ("commands.md", "en"),
        ("commands.zh-CN.md", "zh-CN"),
        ("commands.ja.md", "ja"),
    ] {
        let document = std::fs::read_to_string(docs.join(file))
            .expect("complete source checkout")
            .replace("\r\n", "\n");
        let mut generated = Vec::new();
        generated.push(render_public_cli_inventory(
            super::public_help::root(),
            language,
        ));
        for surface in cockpit_interface::interface_description::CAPABILITY_SHOW_SURFACE_VALUES {
            let description =
                cockpit_interface::interface_description::interface_description_for_surface(
                    surface,
                )
                .expect("registered description");
            let region =
                cockpit_interface::interface_description::render_interface_description_markdown(
                    &description,
                    language,
                );
            generated.push(region);
        }
        for region in &generated {
            let begin = region.lines().next().expect("begin marker");
            let end = region.lines().last().expect("end marker");
            if unique_document_region(&document, begin, end) != Some(region.trim_end()) {
                missing.push(format!("{file}: missing, stale or ambiguous {begin}"));
            }
            for private in [
                "__verification-supervisor",
                "__composition-supervisor",
                "__portable-source-observe",
                "__portable-native-publish",
            ] {
                assert!(!region.contains(private));
            }
        }
        if !missing.is_empty() {
            eprintln!(
                "REFERENCE_REGIONS_JSON {}",
                serde_json::json!({"file":file,"regions":generated})
            );
        }
    }
    assert!(
        missing.is_empty(),
        "reference drift:\n{}",
        missing.join("\n")
    );
}

#[test]
fn reference_inventory_tracks_new_members_and_rejects_ambiguous_regions() {
    let fixture = clap::Command::new("fixture")
        .arg(clap::Arg::new("global").long("global").global(true))
        .subcommand(clap::Command::new("visible").visible_alias("v"))
        .subcommand(
            clap::Command::new("hidden")
                .hide(true)
                .subcommand(clap::Command::new("secret")),
        );
    let rendered = render_public_cli_inventory(fixture.clone(), "en");
    assert!(rendered.contains("| `fixture visible` | `--global`, `-h / --help` | `v` |"));
    assert!(!rendered.contains("hidden") && !rendered.contains("secret"));
    assert!(
        !rendered.contains("| `fixture help visible`"),
        "virtual help paths are not a second command argv"
    );
    let changed = render_public_cli_inventory(
        fixture.subcommand(
            clap::Command::new("new-member")
                .arg(clap::Arg::new("new-argument").long("new-argument")),
        ),
        "en",
    );
    assert_ne!(rendered, changed);
    assert!(changed.contains("fixture new-member") && changed.contains("--new-argument"));
    let begin = "<!-- begin -->";
    let end = "<!-- end -->";
    let valid = format!("{begin}\nkept\n{end}");
    assert_eq!(
        unique_document_region(&valid, begin, end),
        Some(valid.as_str())
    );
    for invalid in [
        format!("{valid}\n{valid}"),
        format!("{end}\n{begin}"),
        begin.to_owned(),
        end.to_owned(),
    ] {
        assert!(unique_document_region(&invalid, begin, end).is_none());
    }
}

fn description_cli_issues(
    mut root: clap::Command,
    description: &cockpit_interface::interface_description::InterfaceDescription,
) -> Vec<String> {
    use std::{any::TypeId, collections::BTreeSet};
    fn paths(node: &clap::Command, path: Vec<String>, result: &mut Vec<Vec<String>>) {
        if node.is_hide_set() {
            return;
        }
        if !path.is_empty() {
            result.push(path.clone());
        }
        for child in node.get_subcommands() {
            let mut next = path.clone();
            next.push(child.get_name().into());
            paths(child, next, result);
        }
    }
    let mut inventory = Vec::new();
    paths(&root, Vec::new(), &mut inventory);
    let matches = inventory
        .iter()
        .filter(|path| path.join("-") == description.name)
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return vec![format!(
            "{}: ambiguous or missing CLI command",
            description.name
        )];
    }
    root.build();
    let command = matches[0].iter().fold(&root, |node, name| {
        node.find_subcommand(name).expect("canonical node")
    });
    let surfaces = description
        .surfaces
        .iter()
        .filter(|surface| surface.name == "cli")
        .collect::<Vec<_>>();
    if surfaces.len() != 1 {
        return vec![format!(
            "{}: ambiguous or missing CLI description",
            description.name
        )];
    }
    let described = &surfaces[0].parameters;
    let mut issues = Vec::new();
    let expected = described
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect::<BTreeSet<_>>();
    if expected.len() != described.len() {
        issues.push("duplicate described parameter".into());
    }
    let mut actual = command
        .get_arguments()
        .filter(|argument| !argument.is_hide_set())
        .filter(|argument| {
            !matches!(
                argument.get_action(),
                clap::ArgAction::Help
                    | clap::ArgAction::HelpShort
                    | clap::ArgAction::HelpLong
                    | clap::ArgAction::Version
            )
        })
        .map(|argument| {
            (
                argument.get_long().unwrap_or(argument.get_id().as_str()),
                argument,
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    match actual.remove("task-caller") {
        Some(argument)
            if argument.is_global_set()
                && !argument.is_required_set()
                && argument.get_default_values().is_empty()
                && argument.get_value_parser().type_id() == TypeId::of::<std::path::PathBuf>() => {}
        _ => issues.push("invalid or missing CLI task-caller context".into()),
    }
    if description.name == cockpit_interface::interface_description::WORK_ITEM_OUTCOME_SURFACE {
        match actual.remove("repo") {
            Some(argument)
                if argument.is_required_set()
                    && argument.get_value_parser().type_id()
                        == TypeId::of::<std::path::PathBuf>() => {}
            _ => issues.push("invalid or missing Outcome repository context".into()),
        }
    }
    if actual.keys().copied().collect::<BTreeSet<_>>() != expected {
        issues.push("CLI parameter inventory differs in either direction".into());
    }
    for parameter in described {
        let Some(argument) = actual.get(parameter.name.as_str()) else {
            continue;
        };
        let defaults = argument
            .get_default_values()
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let values = argument
            .get_possible_values()
            .iter()
            .map(|value| value.get_name().to_owned())
            .collect::<Vec<_>>();
        let aliases = argument
            .get_all_aliases()
            .unwrap_or_default()
            .iter()
            .map(|value| value.to_string())
            .chain(
                argument
                    .get_all_short_aliases()
                    .unwrap_or_default()
                    .iter()
                    .map(char::to_string),
            )
            .collect::<BTreeSet<_>>();
        let parser_type = argument.get_value_parser().type_id();
        let wire_type = if matches!(
            argument.get_action(),
            clap::ArgAction::SetTrue | clap::ArgAction::SetFalse
        ) {
            "boolean"
        } else if !values.is_empty() {
            "enum"
        } else if [
            TypeId::of::<u16>(),
            TypeId::of::<u32>(),
            TypeId::of::<u64>(),
            TypeId::of::<usize>(),
            TypeId::of::<i32>(),
            TypeId::of::<i64>(),
        ]
        .iter()
        .any(|expected| parser_type == *expected)
        {
            "integer"
        } else if parser_type == TypeId::of::<String>()
            || parser_type == TypeId::of::<std::path::PathBuf>()
        {
            "string"
        } else {
            "unsupported"
        };
        if argument.is_required_set() != parameter.required {
            issues.push(format!("{}: required differs", parameter.name));
        }
        if defaults != parameter.default.iter().cloned().collect::<Vec<_>>() {
            issues.push(format!("{}: default differs", parameter.name));
        }
        if values != parameter.enum_values {
            issues.push(format!("{}: enum differs", parameter.name));
        }
        if aliases != parameter.aliases.iter().cloned().collect() {
            issues.push(format!("{}: aliases differ", parameter.name));
        }
        if wire_type != parameter.wire_type {
            issues.push(format!("{}: type differs", parameter.name));
        }
        if parameter.description.trim().is_empty() {
            issues.push(format!("{}: empty description", parameter.name));
        }
    }
    issues
}

fn check_all_discoverable_cli_descriptions_match_actual_arguments_and_reject_drift() {
    for surface in cockpit_interface::interface_description::CAPABILITY_SHOW_SURFACE_VALUES {
        let description =
            cockpit_interface::interface_description::interface_description_for_surface(surface)
                .expect("description");
        let issues = description_cli_issues(Cli::command(), &description);
        assert!(issues.is_empty(), "{surface}: {issues:?}");
        for field in ["name", "required", "default", "enum", "alias", "type"] {
            let mut changed = description.clone();
            let parameter = &mut changed
                .surfaces
                .iter_mut()
                .find(|surface| surface.name == "cli")
                .expect("CLI")
                .parameters[0];
            match field {
                "name" => parameter.name.push_str("-wrong"),
                "required" => parameter.required = !parameter.required,
                "default" => parameter.default = Some("wrong-default".into()),
                "enum" => parameter.enum_values.push("wrong-enum".into()),
                "alias" => parameter.aliases.push("wrong-alias".into()),
                "type" => parameter.wire_type = "wrong-type".into(),
                _ => unreachable!(),
            }
            assert!(
                !description_cli_issues(Cli::command(), &changed).is_empty(),
                "{surface}: {field} drift escaped"
            );
        }
        let mut extra = description.clone();
        let cli = extra
            .surfaces
            .iter_mut()
            .find(|surface| surface.name == "cli")
            .expect("CLI");
        let mut parameter = cli.parameters[0].clone();
        parameter.name = "undisclosed-new-field".into();
        cli.parameters.push(parameter);
        assert!(
            !description_cli_issues(Cli::command(), &extra).is_empty(),
            "extra described field escaped"
        );
        let mut missing = description.clone();
        missing
            .surfaces
            .iter_mut()
            .find(|surface| surface.name == "cli")
            .expect("CLI")
            .parameters
            .pop();
        assert!(
            !description_cli_issues(Cli::command(), &missing).is_empty(),
            "extra actual field escaped"
        );
    }
}

#[test]
fn all_discoverable_cli_descriptions_match_actual_arguments_and_reject_drift() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(check_all_discoverable_cli_descriptions_match_actual_arguments_and_reject_drift)
        .expect("spawn CLI description check")
        .join()
        .expect("CLI description check")
}

#[test]
fn outcome_description_facts_match_clap_arguments() {
    super::run_cli_parser_test(check_outcome_description_facts_match_clap_arguments);
}

fn check_outcome_description_facts_match_clap_arguments() {
    let root = Cli::command();
    let outcome = root
        .find_subcommand("work-item")
        .and_then(|command| command.find_subcommand("outcome"))
        .expect("work-item outcome command");
    let description = work_item_outcome_interface_description();
    let cli_surface = description
        .surfaces
        .iter()
        .find(|surface| surface.name == "cli")
        .expect("CLI description surface");

    for parameter in &cli_surface.parameters {
        let argument = outcome
            .get_arguments()
            .find(|argument| argument.get_long() == Some(parameter.name.as_str()))
            .unwrap_or_else(|| panic!("missing Clap argument {}", parameter.name));
        let expected_long = match parameter.name.as_str() {
            WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID => (
                WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
                WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID,
            ),
            WORK_ITEM_OUTCOME_CLI_DELIVERY => (
                WORK_ITEM_OUTCOME_CANONICAL_DELIVERY,
                WORK_ITEM_OUTCOME_CLI_DELIVERY,
            ),
            WORK_ITEM_OUTCOME_CLI_JSON => {
                (WORK_ITEM_OUTCOME_CANONICAL_JSON, WORK_ITEM_OUTCOME_CLI_JSON)
            }
            WORK_ITEM_OUTCOME_CLI_VIEW => {
                (WORK_ITEM_OUTCOME_CANONICAL_VIEW, WORK_ITEM_OUTCOME_CLI_VIEW)
            }
            WORK_ITEM_OUTCOME_CLI_LANGUAGE => (
                WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE,
                WORK_ITEM_OUTCOME_CLI_LANGUAGE,
            ),
            WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE => (
                WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE,
                WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE,
            ),
            other => panic!("unexpected CLI interface parameter {other}"),
        };
        assert_eq!(parameter.name, expected_long.1, "{}", expected_long.0);
        assert_eq!(
            work_item_outcome_parameter_spec_by_canonical("cli", expected_long.0)
                .expect("canonical CLI parameter")
                .name,
            expected_long.1,
            "{}",
            expected_long.0
        );
        assert_eq!(
            argument.get_long().map(str::to_owned),
            Some(expected_long.1.to_owned()),
            "{}",
            expected_long.0
        );
        assert_eq!(
            argument.is_required_set(),
            parameter.required,
            "{}",
            parameter.name
        );
        assert_eq!(
            argument.get_help().map(ToString::to_string),
            Some(parameter.description.to_owned()),
            "{}",
            parameter.name
        );
        if !parameter.enum_values.is_empty() {
            let values: Vec<_> = argument
                .get_possible_values()
                .into_iter()
                .map(|value| value.get_name().to_owned())
                .collect();
            assert_eq!(values, parameter.enum_values, "{}", parameter.name);
        }
        if let Some(default) = parameter.default.as_deref()
            && parameter.name == "view"
        {
            assert_eq!(
                argument
                    .get_default_values()
                    .iter()
                    .map(|value| value.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
                vec![default.to_owned()]
            );
        }
    }
}

#[test]
fn outcome_parser_accepts_the_active_conversation_language() {
    super::run_cli_parser_test(check_outcome_parser_accepts_the_active_conversation_language);
}

fn check_outcome_parser_accepts_the_active_conversation_language() {
    let cli = Cli::try_parse_from([
        "ai-cockpit",
        "work-item",
        "outcome",
        "--repo",
        "/tmp/outcome-language-repository",
        "--id",
        "WI-LANGUAGE",
        "--language",
        "zh-CN",
    ])
    .expect("parse outcome language");

    let CommandKind::WorkItem {
        command: WorkItemCommand::Outcome { query, .. },
    } = cli.command
    else {
        panic!("expected work-item outcome command");
    };
    assert_eq!(
        query.language,
        Some(cockpit_interface::interface_description::WorkItemOutcomeLanguage::ZhCn)
    );
    assert_eq!(
        query.view,
        cockpit_interface::interface_description::WorkItemOutcomeView::Summary
    );
}

#[test]
fn outcome_parser_returns_the_protocol_owned_query_arguments() {
    super::run_cli_parser_test(check_outcome_parser_returns_the_protocol_owned_query_arguments);
}

fn check_outcome_parser_returns_the_protocol_owned_query_arguments() {
    let cli = Cli::try_parse_from([
        "ai-cockpit",
        "work-item",
        "outcome",
        "--repo",
        "/tmp/outcome-query-repository",
        "--id",
        "WI-QUERY",
        "--view",
        "full",
        "--language",
        "ja",
    ])
    .expect("parse outcome query");

    let CommandKind::WorkItem {
        command: WorkItemCommand::Outcome { query, .. },
    } = cli.command
    else {
        panic!("expected work-item outcome command");
    };
    assert_eq!(query.id, "WI-QUERY");
    assert_eq!(
        query.view,
        cockpit_interface::interface_description::WorkItemOutcomeView::Full
    );
    assert_eq!(
        query.language,
        Some(cockpit_interface::interface_description::WorkItemOutcomeLanguage::Ja)
    );
}

#[test]
fn ordinary_cleanup_command_surfaces_repository_boundary_rejection_without_receipt() {
    let directory = tempfile::tempdir().expect("temporary repository");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    cockpit_repository::attach(directory.path()).expect("attach repository");
    let before = std::fs::read_dir(directory.path().join(".ai/decisions"))
        .expect("decisions before")
        .count();
    let error = record_ordinary_cleanup_command(
        directory.path(),
        "WI-ORDINARY-CLEANUP-MISSING",
        &RuntimeContext {
            runtime_version: "0.1.0".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"cli-ordinary-cleanup-test"),
        },
    )
    .expect_err("missing close binding must be rejected by the repository boundary");

    assert!(error.to_string().contains("record ordinary cleanup"));
    assert_eq!(
        std::fs::read_dir(directory.path().join(".ai/decisions"))
            .expect("decisions after")
            .count(),
        before,
        "a rejected CLI operation must not create a receipt"
    );
}
