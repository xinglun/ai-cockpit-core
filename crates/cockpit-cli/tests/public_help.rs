use std::process::Command;

fn help(path: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("help")
        .args(path)
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap();
    assert!(output.status.success(), "{path:?}: {:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap()
}

fn validate_page(text: &str) -> bool {
    let Some((description, usage)) = text.split_once("Usage: ") else {
        return false;
    };
    !description.trim().is_empty()
        && usage
            .lines()
            .next()
            .is_some_and(|line| line.trim() == "ai-cockpit" || line.starts_with("ai-cockpit "))
}

#[test]
fn public_help_pages_are_reachable_in_the_packaged_cli() {
    let root = help(&[]);
    assert!(validate_page(&root));
    let (_, index) = root
        .split_once("Public command index (run ai-cockpit help <command path> for usage):\n")
        .unwrap();
    let mut paths = std::collections::BTreeSet::new();
    let mut aliases = 0;
    for row in index.lines().filter(|line| !line.trim().is_empty()) {
        let (path, description) = row.trim_start().split_once("  ").unwrap();
        assert!(!description.trim().is_empty(), "{path}");
        assert!(
            !path.split_whitespace().any(|part| part.starts_with("__")),
            "{path}"
        );
        assert!(paths.insert(path), "{path}");
        let mut arguments = path.split_whitespace().collect::<Vec<_>>();
        let text = help(&arguments);
        assert!(validate_page(&text), "{path}: {text}");
        if let Some((_, names)) = description.rsplit_once(" [aliases: ") {
            for name in names.strip_suffix(']').unwrap().split(", ") {
                *arguments.last_mut().unwrap() = name;
                assert_eq!(help(&arguments), text, "{path} via {name}");
                aliases += 1;
            }
        }
    }
    assert!(!paths.is_empty());
    assert!(validate_page(&help(&["help"])));
    println!(
        "{} authored paths, {aliases} visible aliases, and the built-in help page",
        paths.len()
    );
}

#[test]
fn root_and_direct_managed_help_match_the_invocable_command() {
    let empty = tempfile::tempdir().expect("isolated help directory");
    let run = |args: &[&str]| json_invocation(args, empty.path());
    let long = run(&["--help"]);
    assert!(long.status.success(), "{long:?}");
    assert_eq!(long.stdout, run(&["help"]).stdout);
    let short = run(&["-h"]);
    assert!(short.status.success(), "{short:?}");
    let short = String::from_utf8(short.stdout).unwrap();
    assert!(
        short
            .lines()
            .any(|line| line.trim_start().starts_with("verify-managed "))
    );
    assert!(!short.contains("__managed-work-item-verification"));
    assert!(!String::from_utf8_lossy(&long.stdout).contains("__managed-work-item-verification"));

    let direct = run(&["verify-managed", "--help"]);
    assert!(direct.status.success(), "{direct:?}");
    assert_eq!(direct.stdout, run(&["help", "verify-managed"]).stdout);
    let direct = String::from_utf8(direct.stdout).unwrap();
    let (_, options) = direct.split_once("Options:").unwrap();
    let managed = json_catalog(
        &["help", "--format", "json", "verify-managed"],
        empty.path(),
    );
    for argument in managed["commands"][0]["arguments"].as_array().unwrap() {
        let flag = argument["flags"][0].as_str().unwrap();
        let description = argument["description"].as_str().unwrap();
        assert!(options.contains(flag), "{flag} is missing from direct help");
        assert!(
            options.contains(description),
            "{description} is missing from direct help"
        );
    }

    let missing = run(&[
        "verify-managed",
        "--repo",
        ".",
        "--work-item",
        "WI-HELP-FIXTURE",
    ]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--runtime <approved-binary>"));
    let accepted = run(&[
        "verify-managed",
        "--runtime",
        "./not-installed",
        "--repo",
        ".",
        "--work-item",
        "WI-HELP-FIXTURE",
        "--plan-only",
    ]);
    assert_eq!(accepted.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&accepted.stderr).contains("selected Runtime is not executable")
    );
    assert_eq!(empty.path().read_dir().unwrap().count(), 0);
}

#[test]
fn outcome_view_values_in_help_match_the_actual_parser() {
    let empty = tempfile::tempdir().expect("isolated help directory");
    let catalog = json_catalog(
        &["help", "--format", "json", "work-item", "outcome"],
        empty.path(),
    );
    let view = catalog["commands"][0]["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|argument| argument["flags"] == serde_json::json!(["--view"]))
        .unwrap();
    let advertised = view["allowedValues"].as_array().unwrap();
    assert!(!advertised.is_empty());
    let run = |view| {
        json_invocation(
            &[
                "work-item",
                "outcome",
                "--repo",
                ".",
                "--id",
                "WI-HELP-FIXTURE",
                "--view",
                view,
                "--json",
            ],
            empty.path(),
        )
    };
    for value in advertised {
        let accepted = run(value.as_str().unwrap());
        assert_eq!(accepted.status.code(), Some(1), "{accepted:?}");
        assert!(String::from_utf8_lossy(&accepted.stderr).contains("read Work Item outcome:"));
    }
    let rejected = run("not-an-outcome-view");
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("invalid value 'not-an-outcome-view'")
    );
    assert_eq!(empty.path().read_dir().unwrap().count(), 0);
}

#[test]
fn public_help_gate_plan_describes_the_native_manifest_route() {
    let text = help(&["gate-plan"]);
    assert!(text.contains("shared Rust CI gate plan from the repository manifest"));
    assert!(!text.contains("Python"));
}

#[test]
fn public_help_rejects_missing_description_or_usage() {
    assert!(!validate_page("Usage: ai-cockpit example\n"));
    assert!(!validate_page("Example description\n"));
    assert!(!validate_page("Example description\n\nUsage: \n"));
    assert!(validate_page(
        "Example description\n\nUsage: ai-cockpit example\n"
    ));
}

#[test]
fn coordination_help_acceptance_executes_the_passed_binary_and_preserves_report() {
    let candidate = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(candidate)
        .args(["__coordination-cli-help-acceptance", "--binary", candidate])
        .output()
        .expect("run rendered help acceptance against the supplied candidate");
    assert!(
        output.status.success(),
        "rendered help acceptance failed: exit={:?}, stdout={}, stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("rendered help acceptance report");
    assert_eq!(
        report["coordinationCliCommands"],
        serde_json::json!([
            "acknowledge",
            "check-environment-drift",
            "help",
            "inspect",
            "pause-unknown-composition",
            "publish-outcome",
            "record-environment-drift",
            "recover",
            "register",
            "report-impact",
            "request-pause",
            "resume",
            "track-unknown-composition"
        ])
    );
    let slot_commands = report["slotCliCommands"]
        .as_array()
        .expect("slot commands in report");
    for command in ["acquire", "release", "list"] {
        assert!(slot_commands.iter().any(|value| value == command));
    }
    assert_eq!(
        report["compositionCliArgsDiscovered"],
        serde_json::json!([
            "--repo",
            "--id",
            "--generation",
            "--input",
            "--retry-attempt"
        ])
    );
}

#[test]
fn recovery_help_exposes_real_arguments_and_the_outcome_recheck() {
    let outcome = help(&["work-item", "outcome"]);
    assert!(outcome.contains("--repo <REPO> --id <ID>"));
    assert!(outcome.contains("--json"));
    let recover = help(&["work-item", "recover"]);
    assert!(recover.contains("--repo <REPO> --id <ID> --input <INPUT>"));
    assert!(recover.contains("RecoveryDecisionReceipt"));
    assert!(recover.contains("work-item outcome --repo <REPO> --id <ID> --json"));
    let composition = help(&["work-item", "composition"]);
    assert!(
        composition.contains("--repo <REPO> --id <ID> --generation <GENERATION> --input <INPUT>")
    );
    assert!(composition.contains("--retry-attempt <RETRY_ATTEMPT>"));

    for command in ["track-unknown-composition", "pause-unknown-composition"] {
        let help = help(&["work-item", "coordination", command]);
        assert!(
            help.contains("--repo <REPO> --id <ID> --attempt <ATTEMPT>"),
            "{help}"
        );
        assert!(
            help.contains("Exact composition attempt ID reported by Outcome"),
            "{help}"
        );
        assert!(
            help.contains("work-item outcome --repo <REPO> --id <ID> --json"),
            "{help}"
        );
    }
}

fn json_invocation(arguments: &[&str], directory: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(arguments)
        .current_dir(directory)
        .env("PATH", "")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .expect("invoke installed CLI help outside any repository")
}

fn json_catalog(arguments: &[&str], directory: &std::path::Path) -> serde_json::Value {
    let output = json_invocation(arguments, directory);
    assert!(
        output.status.success(),
        "{arguments:?}: {:?}",
        output.stderr
    );
    assert!(
        output.stderr.is_empty(),
        "{arguments:?}: {:?}",
        output.stderr
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("exactly one JSON document on stdout");
    assert_eq!(parsed["schemaVersion"], 1);
    assert_eq!(parsed["executable"], "ai-cockpit");
    assert!(parsed["commands"].is_array());
    parsed
}

#[test]
fn public_help_json_matches_all_text_pages_and_public_aliases() {
    let empty = tempfile::tempdir().expect("temporary working directory");
    let command = ["help", "--format", "json"];
    let catalog = json_catalog(&command, empty.path());
    assert_eq!(
        json_invocation(&command, empty.path()).stdout,
        json_invocation(&command, empty.path()).stdout,
        "help is byte-deterministic across processes"
    );
    let pages = catalog["commands"].as_array().unwrap();
    let mut paths = std::collections::BTreeMap::new();
    for page in pages {
        let path = page["path"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry.as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(paths.insert(path, page).is_none());
    }
    let root_text = help(&[]);
    let (_, index) = root_text
        .split_once("Public command index (run ai-cockpit help <command path> for usage):\n")
        .unwrap();
    let mut expected = vec![(Vec::new(), Vec::new()), (vec!["help"], Vec::new())];
    for row in index.lines().filter(|line| !line.trim().is_empty()) {
        let (path, description) = row.trim_start().split_once("  ").unwrap();
        let aliases = description
            .rsplit_once(" [aliases: ")
            .map(|(_, names)| names.strip_suffix(']').unwrap().split(", ").collect())
            .unwrap_or_default();
        expected.push((path.split_whitespace().collect(), aliases));
    }
    assert_eq!(paths.len(), expected.len());
    for (path, aliases) in expected {
        let page = paths.get(&path).expect("all public paths are in JSON");
        let text = help(&path);
        let (description, usage) = text.split_once("Usage: ").unwrap();
        let usage = usage.lines().next().unwrap().trim();
        assert_eq!(
            page["usage"].as_str().unwrap().lines().next().unwrap(),
            usage,
            "{path:?}"
        );
        assert!(
            description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains(
                    &page["description"]
                        .as_str()
                        .unwrap()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            "description for {path:?} is missing from the text page"
        );
        assert_eq!(page["aliases"], serde_json::json!(aliases), "{path:?}");
        if path != ["help"] {
            let text_values = text.split("[possible values: ").skip(1).map(|block| {
                let values = block.split_once(']').unwrap().0;
                values.split_whitespace().collect::<Vec<_>>().join(" ")
            });
            let json_values = page["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|argument| {
                    let values = argument["allowedValues"].as_array().unwrap();
                    (!values.is_empty()).then(|| {
                        values
                            .iter()
                            .map(|value| value.as_str().unwrap())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                });
            let counts = |items: Vec<String>| {
                let mut counts = std::collections::BTreeMap::new();
                for item in items {
                    *counts.entry(item).or_insert(0) += 1;
                }
                counts
            };
            assert_eq!(
                counts(text_values.collect()),
                counts(json_values.collect()),
                "{path:?}"
            );
        }
        if path.is_empty() {
            continue;
        }
        let mut query = command.to_vec();
        query.extend(path.iter().copied());
        assert_eq!(
            json_catalog(&query, empty.path())["commands"],
            serde_json::json!([page])
        );
        for alias in aliases {
            *query.last_mut().unwrap() = alias;
            assert_eq!(
                json_catalog(&query, empty.path())["commands"],
                serde_json::json!([page])
            );
        }
    }
    assert_eq!(empty.path().read_dir().unwrap().count(), 0);
}

#[test]
fn public_help_json_reports_argument_shapes_and_rejects_invalid_queries() {
    let empty = tempfile::tempdir().expect("temporary working directory");
    let page = |names: &[&str]| {
        let mut command = vec!["help", "--format", "json"];
        command.extend_from_slice(names);
        json_catalog(&command, empty.path())["commands"][0].clone()
    };
    let inspect = page(&["inspect"]);
    let arg = |page: &serde_json::Value, flag: &str| {
        page["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|argument| {
                argument["flags"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(flag))
            })
            .unwrap_or_else(|| panic!("missing {flag}"))
            .clone()
    };
    let repo = arg(&inspect, "--repo");
    assert_eq!(repo["required"], true);
    assert_eq!(repo["takesValue"], true);
    assert_eq!(repo["position"], serde_json::Value::Null);
    assert!(!repo["description"].as_str().unwrap().is_empty());
    assert_eq!(arg(&inspect, "--json")["takesValue"], false);
    let managed = page(&["verify-managed"]);
    for flag in ["--runtime", "--repo", "--work-item"] {
        assert_eq!(arg(&managed, flag)["required"], true);
    }
    for flag in [
        "--task-caller",
        "--workers",
        "--stage",
        "--timeout-seconds",
        "--base-revision",
        "--plan-only",
    ] {
        assert_eq!(arg(&managed, flag)["required"], false);
    }
    assert_eq!(arg(&managed, "--plan-only")["takesValue"], false);
    assert_eq!(
        arg(&page(&["help"]), "--format")["allowedValues"],
        serde_json::json!(["json"])
    );
    assert_eq!(
        arg(&page(&["work-item", "outcome"]), "--view")["allowedValues"],
        serde_json::json!(["summary", "full"])
    );
    let help_page = page(&["help"]);
    let positional = help_page["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|argument| argument["position"] == 1)
        .expect("optional public help path");
    assert_eq!(positional["valueNames"], serde_json::json!(["COMMAND"]));
    assert_eq!(positional["flags"], serde_json::json!([]));
    assert_eq!(positional["repeatable"], true);
    assert_eq!(positional["required"], false);
    assert_eq!(
        json_catalog(&["help", "--format=json", "inspect"], empty.path())["commands"][0],
        inspect
    );
    for args in [
        vec!["help", "--format"],
        vec!["help", "--format", "yaml"],
        vec!["help", "--format", "json", "--format", "json"],
        vec!["help", "--format", "json", "__repository-prechecks"],
        vec!["help", "--format", "json", "verify-managed", "missing"],
        vec!["help", "--format", "json", "--repo", "."],
    ] {
        let output = json_invocation(&args, empty.path());
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn public_help_catalog_can_be_bound_to_the_observed_runtime_version() {
    use sha2::{Digest, Sha256};

    let outside = tempfile::tempdir().unwrap();
    let observe_version = || {
        let output = json_invocation(&["--version"], outside.path());
        assert!(output.status.success(), "{:?}", output.stderr);
        String::from_utf8(output.stdout).unwrap()
    };
    let read_catalog = || {
        let output = json_invocation(&["help", "--format", "json"], outside.path());
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
        output.stdout
    };
    let version = observe_version();
    assert_eq!(
        version.trim(),
        concat!("ai-cockpit ", env!("CARGO_PKG_VERSION"))
    );
    let catalog = read_catalog();
    assert_eq!(read_catalog(), catalog);
    assert_eq!(observe_version(), version);
    let document: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
    assert_eq!(document["schemaVersion"], 1);
    assert_eq!(document["executable"], "ai-cockpit");
    let commands = document["commands"].as_array().unwrap();
    assert!(
        commands
            .iter()
            .any(|entry| entry["path"] == serde_json::json!(["verify-managed"]))
    );
    assert!(commands.len() > 1);
    assert_eq!(outside.path().read_dir().unwrap().count(), 0);
    println!(
        "{}; schema 1; {} catalog entries; sha256:{:x}",
        version.trim(),
        commands.len(),
        Sha256::digest(&catalog)
    );
}

#[test]
fn public_help_catalog_identifies_exactly_one_required_argument_for_each_choice() {
    let empty = tempfile::tempdir().unwrap();
    let catalog = json_catalog(&["help", "--format", "json"], empty.path());
    let commands = catalog["commands"].as_array().unwrap();
    for (path, members) in [
        (["work-item", "status"], &["--id", "--all"][..]),
        (
            ["work-item", "reopen"],
            &[
                "--input",
                "--delegated",
                "--prepare-delegated",
                "--resume-prepared",
            ][..],
        ),
    ] {
        let command = commands
            .iter()
            .find(|item| item["path"] == serde_json::json!(path))
            .unwrap();
        assert_eq!(
            command["argumentGroups"],
            serde_json::json!([{"members":members,"required":true,"multiple":false}])
        );
        for argument in command["arguments"].as_array().unwrap() {
            if argument["flags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|flag| flag.as_str().is_some_and(|flag| members.contains(&flag)))
            {
                assert_eq!(argument["required"], false);
            }
        }
    }
}

#[test]
fn public_help_route_value_metadata_uses_the_gate_planners_authoritative_choices() {
    use cockpit_verification::gate_plan::STAGES;

    let empty = tempfile::tempdir().unwrap();
    let catalog = json_catalog(&["help", "--format", "json"], empty.path());
    let commands = catalog["commands"].as_array().unwrap();
    let (path, flag, values) = ("gate-plan", "--stage", STAGES.as_slice());
    let command = commands
        .iter()
        .find(|item| item["path"] == serde_json::json!([path]))
        .unwrap();
    let argument = command["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["flags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == flag)
        })
        .unwrap();
    assert_eq!(argument["allowedValues"], serde_json::json!(values));
    assert_eq!(argument["required"], false);
}

#[test]
fn public_help_selected_contracts() {
    const DIRECT: &[&str] = &[
        "public_help_pages_are_reachable_in_the_packaged_cli",
        "public_help_gate_plan_describes_the_native_manifest_route",
        "public_help_rejects_missing_description_or_usage",
        "public_help_json_matches_all_text_pages_and_public_aliases",
        "public_help_json_reports_argument_shapes_and_rejects_invalid_queries",
        "public_help_catalog_can_be_bound_to_the_observed_runtime_version",
        "public_help_catalog_identifies_exactly_one_required_argument_for_each_choice",
        "public_help_route_value_metadata_uses_the_gate_planners_authoritative_choices",
        "public_help_selected_contracts",
        "public_help_inventory::public_help_catalog_matches_each_reference_inventory",
        "public_help_inventory::public_help_inventory_detects_missing_extra_and_ambiguous_rows",
    ];
    const INDIRECT: &[&str] = &[
        "root_and_direct_managed_help_match_the_invocable_command",
        "outcome_view_values_in_help_match_the_actual_parser",
        "coordination_help_acceptance_executes_the_passed_binary_and_preserves_report",
        "recovery_help_exposes_real_arguments_and_the_outcome_recheck",
    ];

    fn check_listing(listing: &str, expected: &[&str]) -> Result<(), String> {
        let mut names = listing
            .lines()
            .map(|line| {
                line.strip_suffix(": test")
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| format!("unexpected libtest entry {line:?}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        names.sort_unstable();
        let mut required = expected.to_vec();
        required.sort_unstable();
        if names != required || names.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(format!("expected {required:?}, listed {names:?}"));
        }
        Ok(())
    }

    fn verify_inventory(args: &[&str], expected: &[&str]) {
        let output = Command::new(std::env::current_exe().expect("public_help test executable"))
            .args(["--list", "--format", "terse"])
            .args(args)
            .output()
            .expect("list public_help tests");
        assert!(
            output.status.success(),
            "listing {args:?} failed: {output:?}"
        );
        let listing = std::str::from_utf8(&output.stdout).expect("UTF-8 libtest inventory");
        check_listing(listing, expected)
            .unwrap_or_else(|error| panic!("listing {args:?}: {error}"));
    }

    assert!(check_listing("first: test\n", &["first", "second"]).is_err());
    assert!(check_listing("first: test\nfirst: test\n", &["first", "second"]).is_err());
    verify_inventory(&[], &[DIRECT, INDIRECT].concat());
    verify_inventory(&["public_help"], DIRECT);
    verify_inventory(&["--ignored"], &[]);

    root_and_direct_managed_help_match_the_invocable_command();
    outcome_view_values_in_help_match_the_actual_parser();
    coordination_help_acceptance_executes_the_passed_binary_and_preserves_report();
    recovery_help_exposes_real_arguments_and_the_outcome_recheck();
}

mod public_help_inventory {
    use cockpit_cli::{PUBLIC_CLI_INVENTORY_BEGIN as BEGIN, PUBLIC_CLI_INVENTORY_END as END};
    use serde_json::Value;
    use std::collections::BTreeMap;

    type Inventory = BTreeMap<String, (String, String)>;

    fn values(value: &Value) -> Vec<&str> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap())
            .collect()
    }

    fn catalog_rows(catalog: &Value) -> Inventory {
        let mut result = Inventory::new();
        let mut synthetic_help = 0;
        for page in catalog["commands"].as_array().unwrap() {
            let path = values(&page["path"]);
            if path == ["help"] {
                synthetic_help += 1;
                continue;
            }
            let mut flags = vec!["`-h / --help`".to_owned()];
            if path.is_empty() {
                flags.push("`-V / --version`".to_owned());
            }
            for arg in page["arguments"].as_array().unwrap() {
                let mut names = values(&arg["flags"]);
                if names.is_empty() {
                    names = values(&arg["valueNames"]);
                }
                assert!(!names.is_empty(), "{path:?}");
                names.extend(values(&arg["aliases"]));
                flags.push(format!("`{}`", names.join(" / ")));
            }
            flags.sort();
            let aliases = values(&page["aliases"])
                .into_iter()
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>();
            let name = std::iter::once("ai-cockpit")
                .chain(path)
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                result
                    .insert(name.clone(), (flags.join(", "), aliases.join(", ")))
                    .is_none(),
                "duplicate JSON page {name}"
            );
        }
        assert_eq!(synthetic_help, 1);
        assert!(result.contains_key("ai-cockpit"));
        result
    }

    fn inventory_rows(document: &str) -> Option<Inventory> {
        if document.matches(BEGIN).count() != 1 || document.matches(END).count() != 1 {
            return None;
        }
        let region = document.split_once(BEGIN)?.1.split_once(END)?.0;
        let mut table = region
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with('|'));
        table.next()?;
        let divider = table.next()?;
        if divider.replace(' ', "") != "|---|---|---|" {
            return None;
        }
        let mut rows = Inventory::new();
        for line in table {
            let mut cells = line
                .strip_prefix('|')?
                .strip_suffix('|')?
                .split('|')
                .map(str::trim);
            let path = cells.next()?.strip_prefix('`')?.strip_suffix('`')?;
            let facts = (cells.next()?.to_owned(), cells.next()?.to_owned());
            if cells.next().is_some() || rows.insert(path.to_owned(), facts).is_some() {
                return None;
            }
        }
        Some(rows)
    }

    #[test]
    fn public_help_catalog_matches_each_reference_inventory() {
        let empty = tempfile::tempdir().unwrap();
        let catalog = super::json_catalog(&["help", "--format", "json"], empty.path());
        let expected = catalog_rows(&catalog);
        for (locale, text) in [
            ("en", include_str!("../../../docs/reference/commands.md")),
            ("ja", include_str!("../../../docs/reference/commands.ja.md")),
            (
                "zh-CN",
                include_str!("../../../docs/reference/commands.zh-CN.md"),
            ),
        ] {
            let actual =
                inventory_rows(text).unwrap_or_else(|| panic!("invalid inventory in {locale}"));
            assert_eq!(actual, expected, "{locale}");
        }
    }

    #[test]
    fn public_help_inventory_detects_missing_extra_and_ambiguous_rows() {
        let root = "|`ai-cockpit`|`-h / --help`||";
        let child = "|`ai-cockpit show`|`--id`, `-h / --help`|`view`|";
        let render =
            |rows: &str| format!("{BEGIN}\n|Command|Flags|Aliases|\n|---|---|---|\n{rows}\n{END}");
        let full = render(&format!("{root}\n{child}"));
        let expected = inventory_rows(&full).unwrap();
        assert_eq!(expected.len(), 2);
        assert_eq!(expected["ai-cockpit show"].1, "`view`");
        for changed in [
            render(root),
            full.replace("show", "inspect"),
            full.replace("--id", "--name"),
            full.replace("`view`", ""),
            render(&format!("{root}\n{child}\n|`ai-cockpit extra`|||")),
        ] {
            assert_ne!(inventory_rows(&changed).unwrap(), expected);
        }
        assert!(inventory_rows(&render(&format!("{root}\n{root}"))).is_none());
        assert!(inventory_rows(&format!("{full}\n{full}")).is_none());
        assert!(inventory_rows(&full.replace(END, "")).is_none());
    }
}
